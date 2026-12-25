"""Offline Voicebox Qwen CustomVoice adapter, using only the installed executable.
The subprocess is dedicated to GameVoice: isolated temporary data, loopback,
no cloud, no model downloads, no use of Microsoft's TTS.
"""
from __future__ import annotations

import io
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import threading
import time
import urllib.request
import wave
from collections import OrderedDict
from cuda_tts import CudaTTS, configuration as cuda_configuration

MODEL = "qwen-custom-voice-1.7B"
ENGINE = "qwen_custom_voice"
VOICES = {
    "Serena · женский": "Serena",
    "Vivian · женский": "Vivian",
    "Ono Anna · женский": "Ono_Anna",
    "Sohee · женский": "Sohee",
    "Ryan · мужской": "Ryan",
    "Dylan · мужской": "Dylan",
    "Aiden · мужской": "Aiden",
    "Eric · мужской": "Eric",
    "Uncle Fu · мужской": "Uncle_Fu",
}
DEFAULT_VOICE = "Serena · женский"
DEFAULT_FEMALE = DEFAULT_VOICE
MAX_WAV_SIZE = 8*1024*1024


def discover():
    root=Path(os.environ.get("ProgramFiles",r"C:\Program Files"))/"Voicebox"
    cuda=Path(os.environ.get("APPDATA",str(Path.home()/"AppData/Roaming")))/"sh.voicebox.app/backends/cuda/voicebox-server-cuda.exe"
    cpu=root/"voicebox-server.exe"
    exe=cuda if cuda.is_file() else cpu
    cache=Path(os.environ.get("HF_HUB_CACHE",str(Path(os.environ.get("HF_HOME",str(Path.home()/".cache/huggingface")))/"hub")))
    snapshots=cache/"models--Qwen--Qwen3-TTS-12Hz-1.7B-CustomVoice/snapshots"
    try:
        model=any((s/"model.safetensors").stat().st_size>100_000_000 and
                  (s/"speech_tokenizer/model.safetensors").is_file() and (s/"config.json").is_file()
                  for s in snapshots.iterdir() if (s/"model.safetensors").is_file())
    except OSError: model=False
    direct=cuda_configuration()
    return {"available":bool((direct or exe.is_file()) and model),"exe":str(exe),"gpu_candidate":bool(direct or exe==cuda),"direct_cuda":bool(direct),"model_cached":model}


class VoiceboxTTS:
    def __init__(self,status=lambda _:None):
        self.status=status
        self.proc=None
        self.temp=None
        self.port=None
        self.profiles={}
        self.cache=OrderedDict()
        self.closed=threading.Event()
        self.lock=threading.Lock()
        self.opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def _open(self,route,body=None,timeout=4):
        if self.port is None: raise RuntimeError("Voicebox не запущен")
        data=None if body is None else json.dumps(body,ensure_ascii=True).encode("utf-8")
        req=urllib.request.Request(f"http://127.0.0.1:{self.port}"+route,data=data,
                                   headers={"Content-Type":"application/json"})
        return self.opener.open(req,timeout=timeout)

    def json(self,route,body=None,timeout=4):
        with self._open(route,body,timeout) as rsp:
            return json.load(rsp)

    def start(self):
        if self.proc is not None: return
        cfg=discover()
        if not cfg["available"]:
            raise RuntimeError("Qwen CustomVoice или локальный Voicebox не установлены. Microsoft TTS отключён.")
        self.status("Запускаю Qwen3-TTS 1.7B локально…")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1",0)); self.port=sock.getsockname()[1]
        with self.lock:
            if self.closed.is_set(): raise RuntimeError("Остановлено")
            self.temp=tempfile.TemporaryDirectory(prefix="gamevoice-qwen-")
            env=os.environ.copy()
            env.update(HF_HUB_OFFLINE="1",TRANSFORMERS_OFFLINE="1",HF_HUB_DISABLE_TELEMETRY="1",DO_NOT_TRACK="1")
            self.proc=subprocess.Popen(
                [cfg["exe"],"--host","127.0.0.1","--port",str(self.port),
                 "--data-dir",self.temp.name,"--parent-pid",str(os.getpid())],
                cwd=str(Path(cfg["exe"]).parent),env=env,stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW)
        deadline=time.monotonic()+80
        health=None
        while time.monotonic()<deadline and not self.closed.is_set():
            if self.proc.poll() is not None: raise RuntimeError("Voicebox завершился при запуске")
            try:
                health=self.json("/health",timeout=1)
                if health.get("status")=="healthy": break
            except (OSError,ValueError): pass
            self.closed.wait(.35)
        if self.closed.is_set(): raise RuntimeError("Остановлено")
        if not health or health.get("status")!="healthy": raise RuntimeError("Локальный Voicebox не запустился")
        if health.get("cloud_enabled") is not False: raise RuntimeError("Облачный TTS не разрешён")
        if cfg["gpu_candidate"] and not health.get("gpu_available"): raise RuntimeError("CUDA запрошена, но GPU недоступен. CPU fallback отключён.")
        models=self.json("/models/status",timeout=10).get("models",[])
        if not any(x.get("model_name")==MODEL and x.get("downloaded") is True for x in models):
            raise RuntimeError("Кэш Qwen недоступен. Автоматические загрузки отключены.")
        device="GPU" if health.get("gpu_available") else "CPU"
        self.status(f"Qwen3-TTS · {device} · модель в локальном кэше")

    def synthesize(self,text,voice,path):
        if voice not in VOICES.values(): raise ValueError("Неизвестный нейроголос")
        if self.closed.is_set(): raise RuntimeError("Остановлено")
        key=(voice,text)
        if key in self.cache:
            self.cache.move_to_end(key)
            Path(path).write_bytes(self.cache[key]); return
        self.start()
        if voice not in self.profiles:
            profile=self.json("/profiles",{"name":"GameVoice "+voice,"language":"ru",
                "voice_type":"preset","preset_engine":ENGINE,"preset_voice_id":voice,"default_engine":ENGINE},timeout=10)
            self.profiles[voice]=profile["id"]
        self.status("Qwen3-TTS · синтезирую реплику…")
        with self._open("/generate/stream",{"profile_id":self.profiles[voice],"text":text[:600],
                "language":"ru","engine":ENGINE,"model_size":"1.7B","personality":False},timeout=65) as rsp:
            data=rsp.read(MAX_WAV_SIZE+1)
        if self.closed.is_set(): raise RuntimeError("Остановлено")
        if len(data)>MAX_WAV_SIZE: raise RuntimeError("Слишком большой WAV")
        with wave.open(io.BytesIO(data),"rb") as wav:
            if wav.getnframes()==0: raise RuntimeError("Qwen вернул пустой звук")
        Path(path).write_bytes(data)
        self.cache[key]=data
        while len(self.cache)>32 or sum(map(len,self.cache.values()))>24*1024*1024:
            self.cache.popitem(last=False)

    def abort(self):
        # Called from a background shutdown thread; never touch an external Voicebox.
        self.closed.set()
        with self.lock:
            proc=self.proc
            if proc is not None and proc.poll() is None:
                try: self.json("/shutdown",{},timeout=2)
                except Exception: pass
                try: proc.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    # Windows frozen sidecar has a child process. Kill only this owned process tree.
                    if proc.poll() is None:
                        subprocess.run(["taskkill","/PID",str(proc.pid),"/T","/F"],stdout=subprocess.DEVNULL,
                                       stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW,timeout=8)
                    try: proc.wait(timeout=3)
                    except subprocess.TimeoutExpired: proc.terminate()
            self.proc=None

    def close(self):
        self.abort()
        if self.temp is not None:
            try: self.temp.cleanup()
            except OSError: pass
            self.temp=None
        self.cache.clear()

    def __enter__(self): return self
    def __exit__(self,*_): self.close()


def make_tts(status=lambda _:None):
    return CudaTTS(status) if cuda_configuration() else VoiceboxTTS(status)
