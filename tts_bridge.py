"""Optional Rust IPC bridge for a locally installed Voicebox backend."""
import contextlib
import json
import sys
import time
from neural_tts import make_tts

def emit(d):
    print(json.dumps(d,ensure_ascii=True),flush=True)

if __name__=="__main__":
    try:
        with contextlib.redirect_stdout(sys.stderr):
            backend=make_tts(lambda _: None)
            backend.start()
        emit({"ok":True,"event":"ready","gpu":"Voicebox local"})
        with backend:
            for line in sys.stdin:
                try:
                    r=json.loads(line)
                    if r.get("op")=="quit": break
                    if r.get("op")!="tts": raise ValueError("Invalid request")
                    start=time.monotonic()
                    with contextlib.redirect_stdout(sys.stderr):
                        backend.synthesize(r["text"],r["voice"],r["path"])
                    emit({"ok":True,"ms":round((time.monotonic()-start)*1000)})
                except Exception as e: emit({"ok":False,"error":str(e)})
    except Exception as e:
        emit({"ok":False,"error":str(e)})
