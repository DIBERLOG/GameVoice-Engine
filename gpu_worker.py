"""GPU worker: run in a configured, existing qwen-tts Python environment.
Uses local model files and an existing CUDA-enabled torch installation.
Stdout is reserved for the JSON-lines IPC; all diagnostics go to stderr.
"""
import argparse
import contextlib
import json
import os
import sys
import time

def emit(value):
    print(json.dumps(value,ensure_ascii=True),flush=True)

def token_budget(text):
    # Qwen generates codec frames, not text tokens. Leave ample room for
    # Russian words, punctuation and natural pauses; EOS still ends early.
    return max(128, min(2048, len(text) * 3 + 96))

def capped_audio(sample_count, samples_per_frame, budget):
    # Qwen's decoder returns one upsample block per generated codec frame.
    # Near the limit we cannot safely claim that the last word completed.
    return sample_count >= max(1, budget - 2) * samples_per_frame

def complete_audio(model, text, voice, seed):
    budget = token_budget(text)
    samples_per_frame = model.model.speech_tokenizer.get_decode_upsample_rate()
    for attempt in range(2):
        seed()
        waves, sr = model.generate_custom_voice(text=text, speaker=voice,
            language="Russian", instruct="Speak naturally and clearly in Russian.",
            max_new_tokens=budget)
        if not len(waves[0]):
            raise RuntimeError("Qwen returned empty audio")
        if not capped_audio(len(waves[0]), samples_per_frame, budget):
            return waves[0], sr
        if budget >= 2048 or attempt == 1:
            raise RuntimeError("Qwen reached the audio generation limit; incomplete clip discarded")
        budget = min(2048, budget * 2)
    raise RuntimeError("Qwen returned incomplete audio")

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--torch-site",required=True)
    parser.add_argument("--model",required=True)
    args=parser.parse_args()
    os.environ.update(HF_HUB_OFFLINE="1",TRANSFORMERS_OFFLINE="1",
                      HF_HUB_DISABLE_TELEMETRY="1",DO_NOT_TRACK="1")
    sys.path.append(args.torch_site)
    try:
        with contextlib.redirect_stdout(sys.stderr):
            import torch
            import transformers.utils.import_utils as iu
            iu._sklearn_available=False
            from qwen_tts import Qwen3TTSModel
            import soundfile as sf
            if not torch.cuda.is_available():
                raise RuntimeError("CUDA is unavailable; refusing CPU fallback")
            torch.set_num_threads(4)
            torch.manual_seed(42)
            t=time.monotonic()
            model=Qwen3TTSModel.from_pretrained(args.model,device_map="cuda:0",
                dtype=torch.bfloat16,attn_implementation="sdpa")
            torch.cuda.synchronize()
        emit({"ok":True,"event":"ready","gpu":torch.cuda.get_device_name(0),
              "load_ms":round((time.monotonic()-t)*1000),
              "memory_mib":torch.cuda.memory_allocated()//(1024**2)})
    except Exception as e:
        emit({"ok":False,"error":str(e)})
        return
    voices={"Serena","Vivian","Ono_Anna","Sohee","Ryan","Dylan","Aiden","Eric","Uncle_Fu"}
    for line in sys.stdin:
        try:
            request=json.loads(line)
            if request.get("op")=="quit": break
            if request.get("op")!="tts": raise ValueError("Invalid request")
            text=request["text"].strip()
            voice=request["voice"]
            if not text or len(text)>600 or voice not in voices: raise ValueError("Invalid text or voice")
            t=time.monotonic()
            with contextlib.redirect_stdout(sys.stderr),torch.inference_mode():
                # Reuse a repeatable sampling seed per preset to reduce variation.
                audio,sr=complete_audio(model,text,voice,
                    lambda: torch.manual_seed(42 + sum(voice.encode('utf-8'))))
                torch.cuda.synchronize()
                sf.write(request["path"],audio,sr,subtype="PCM_16")
            emit({"ok":True,"ms":round((time.monotonic()-t)*1000),
                  "audio_seconds":len(audio)/sr,
                  "peak_mib":torch.cuda.max_memory_reserved()//(1024**2)})
        except Exception as e:
            emit({"ok":False,"error":str(e)})

if __name__=="__main__": main()
