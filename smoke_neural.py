"""Real offline Qwen CPU/CUDA smoke: one short Russian utterance, no playback."""
import tempfile
import time
import wave
from pathlib import Path
from neural_tts import make_tts, discover

if __name__ == "__main__":
    assert discover()["available"], "No installed Qwen + Voicebox"
    with make_tts(print) as b, tempfile.TemporaryDirectory() as tmp:
        path=Path(tmp)/"test.wav"
        start=time.monotonic()
        b.synthesize("Привет!", "Serena", path)
        with wave.open(str(path),"rb") as wav:
            assert wav.getnframes()>0
            print("Qwen", round(time.monotonic()-start,2), "s including startup;",
                  round(wav.getnframes()/wav.getframerate(),2), "s audio", flush=True)
        start=time.monotonic()
        b.synthesize("Привет!","Serena",path)
        print("RAM cache",round((time.monotonic()-start)*1000,2),"ms",flush=True)
    print("NEURAL TTS PASS")
