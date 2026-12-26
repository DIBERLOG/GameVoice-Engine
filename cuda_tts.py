"""Direct GPU backend for a privately configured local CUDA Python runtime."""
from __future__ import annotations
import json
import os
from pathlib import Path
import queue
import subprocess
import threading
import time
import wave
from collections import OrderedDict

ROOT=Path(__file__).resolve().parent
CONFIG=ROOT/"tts.local.json"

def configuration():
    try:
        data=json.loads(CONFIG.read_text(encoding="utf-8-sig"))
        python=Path(data["python"])
        torch_site=Path(data["torch_site"])
        if not python.is_file() or not (torch_site/"torch"/"__init__.py").is_file(): return None
        return {"python":str(python),"torch_site":str(torch_site)}
    except (OSError,ValueError,TypeError,KeyError): return None

def snapshot():
    cache=Path(os.environ.get("HF_HUB_CACHE",str(Path(os.environ.get("HF_HOME",str(Path.home()/".cache/huggingface")))/"hub")))
    snaps=cache/"models--Qwen--Qwen3-TTS-12Hz-1.7B-CustomVoice/snapshots"
    try:
        for p in snaps.iterdir():
            if (p/"model.safetensors").is_file() and (p/"speech_tokenizer/model.safetensors").is_file() and (p/"config.json").is_file():
                return p
    except OSError: pass
    return None

class CudaTTS:
    def __init__(self,status=lambda _:None):
        self.status=status
        self.proc=None
        self.closed=threading.Event()
        self.lock=threading.Lock()
        self.responses=queue.Queue()
        self.cache=OrderedDict()

    def _read(self,proc):
        try:
            for line in proc.stdout:
                try: result=json.loads(line)
                except (ValueError,TypeError): continue
                if isinstance(result,dict) and "ok" in result: self.responses.put(result)
        finally: self.responses.put({"ok":False,"error":"CUDA worker stopped"})

    def _response(self,timeout):
        deadline=time.monotonic()+timeout
        while not self.closed.is_set():
            if time.monotonic()>=deadline: raise RuntimeError("Таймаут генерации CUDA")
            try: result=self.responses.get(timeout=.25)
            except queue.Empty: continue
            if not result.get("ok"): raise RuntimeError(result.get("error","CUDA worker error"))
            return result
        raise RuntimeError("Остановлено")

    def start(self):
        if self.proc is not None: return
        cfg=configuration(); model=snapshot()
        if not cfg or model is None: raise RuntimeError("Локальная конфигурация CUDA или модель недоступны")
        self.status("Загружаю Qwen3-TTS на RTX…")
        with self.lock:
            if self.closed.is_set(): raise RuntimeError("Остановлено")
            env=os.environ.copy()
            env.update(HF_HUB_OFFLINE="1",TRANSFORMERS_OFFLINE="1",HF_HUB_DISABLE_TELEMETRY="1",DO_NOT_TRACK="1",PYTHONIOENCODING="utf-8")
            self.proc=subprocess.Popen(
                [cfg["python"],"-B",str(ROOT/"gpu_worker.py"),"--torch-site",cfg["torch_site"],"--model",str(model)],
                stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,encoding="utf-8",
                text=True,creationflags=subprocess.CREATE_NO_WINDOW,env=env,cwd=ROOT)
            threading.Thread(target=self._read,args=(self.proc,),daemon=True).start()
        ready=self._response(90)
        if ready.get("event")!="ready" or not ready.get("gpu"): raise RuntimeError("CUDA не подтверждён")
        self.status(f"Qwen3-TTS · {ready['gpu']} · {ready['memory_mib']} МиБ")

    def synthesize(self,text,voice,path):
        if self.closed.is_set(): raise RuntimeError("Остановлено")
        if len(text)>600: raise RuntimeError("Реплика превышает допустимую длину; текст не обрезан")
        key=(voice,text)
        if key in self.cache:
            self.cache.move_to_end(key); Path(path).write_bytes(self.cache[key]); return
        self.start()
        self.status("Qwen3-TTS · генерация на GPU…")
        proc=self.proc
        proc.stdin.write(json.dumps({"op":"tts","text":text,"voice":voice,"path":str(Path(path).resolve())},ensure_ascii=True)+"\n")
        proc.stdin.flush()
        result=self._response(150)
        with wave.open(str(path),"rb") as wav:
            if not wav.getnframes(): raise RuntimeError("Qwen вернул пустой WAV")
        data=Path(path).read_bytes()
        if len(data)<=8*1024*1024:
            self.cache[key]=data
            while len(self.cache)>32 or sum(map(len,self.cache.values()))>24*1024*1024:
                self.cache.popitem(last=False)
        self.status(f"GPU · {result['ms']} мс · пик {result['peak_mib']} МиБ")

    def abort(self):
        self.closed.set()
        with self.lock:
            proc=self.proc
            if proc is not None and proc.poll() is None:
                proc.terminate()
                try: proc.wait(timeout=5)
                except subprocess.TimeoutExpired: proc.kill(); proc.wait(timeout=5)
            if proc is not None:
                for pipe in (proc.stdin,proc.stdout):
                    if pipe is not None:
                        try: pipe.close()
                        except OSError: pass
            self.proc=None

    def close(self):
        self.abort(); self.cache.clear()
    def __enter__(self): return self
    def __exit__(self,*_): self.close()
