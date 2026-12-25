"""Offline native integration: synthetic Russian subtitle -> OCR."""
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import time
import wave
from PIL import Image, ImageDraw, ImageFont
from engine import NativeBridge, parse_subtitle

with TemporaryDirectory(prefix="gamevoice-smoke-") as tmp, NativeBridge() as b:
    info=b.request("info"); print("languages",info["languages"])
    image=Image.new("RGB",(1100,180),"black")
    font=ImageFont.truetype(str(Path(os.environ["SystemRoot"])/"Fonts/arial.ttf"),48)
    expected="Клифф: Мы отправляемся в город."
    ImageDraw.Draw(image).text((25,50),expected,font=font,fill="white")
    png=Path(tmp)/"subtitle.png"; image.save(png)
    start=time.monotonic()
    text=b.request("ocr",path=str(png),language="ru")["text"]
    print("OCR",text,round((time.monotonic()-start)*1000),"ms")
    speaker,line=parse_subtitle(text)
    assert speaker=="Клифф" and line.rstrip(".")=="Мы отправляемся в город",text
    print("OCR PASS")
