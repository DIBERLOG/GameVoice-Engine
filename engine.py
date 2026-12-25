"""Local-only OCR/TTS pipeline for GameVoice Engine."""
from __future__ import annotations

import ctypes as C
from ctypes import wintypes as W
from difflib import SequenceMatcher
import json
from pathlib import Path
import re
import subprocess
import threading
import queue
import time
import unicodedata

ROOT = Path(__file__).resolve().parent


class NativeBridge:
    """One persistent Windows PowerShell worker, serialized per instance."""
    def __init__(self):
        system = Path(__import__("os").environ["SystemRoot"])
        exe = system / "System32/WindowsPowerShell/v1.0/powershell.exe"
        self.proc = subprocess.Popen(
            [str(exe), "-NoProfile", "-NonInteractive", "-Command", "& ./winrt_bridge.ps1"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            text=True, encoding="utf-8", cwd=ROOT, creationflags=subprocess.CREATE_NO_WINDOW,
        )
        self.lock = threading.Lock()
        self.responses = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        try:
            for line in self.proc.stdout:
                self.responses.put(line)
        finally:
            self.responses.put(None)

    def request(self, op, **kwargs):
        with self.lock:
            if self.proc.poll() is not None:
                raise RuntimeError("Windows OCR/TTS worker stopped")
            self.proc.stdin.write(json.dumps({"op": op, **kwargs}, ensure_ascii=True) + "\n")
            self.proc.stdin.flush()
            try:
                line = self.responses.get(timeout=22)
            except queue.Empty:
                self.proc.terminate()
                raise RuntimeError("Windows OCR/TTS worker timed out")
            if not line:
                raise RuntimeError("No response from Windows OCR/TTS")
            result = json.loads(line)
            if not result["ok"]:
                raise RuntimeError(result["error"])
            return result["data"]

    def close(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()
        for pipe in (self.proc.stdin, self.proc.stdout):
            pipe.close()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


def normalize(text):
    return " ".join(unicodedata.normalize("NFKC", text).casefold().split())


def similar(a, b):
    a, b = normalize(a), normalize(b)
    return bool(a and b and (a == b or
        min(len(a), len(b)) >= 15 and SequenceMatcher(None, a, b).ratio() >= .94))


def parse_subtitle(text):
    text = " ".join(text.split())
    match = re.match(r"^([^:：]{1,36})[:：]\s*(.+)$", text)
    if match and len(match[1].split()) <= 5 and not re.search(r"[.!?;0-9]", match[1]):
        return match[1].strip(), match[2].strip()
    return "", text


class SubtitleGate:
    """Require two stable reads. Allow a repeated line after a real blank gap."""
    def __init__(self, stable=2, blank_seconds=2.5):
        self.stable = stable
        self.blank_seconds = blank_seconds
        self.reset()

    def reset(self):
        self.candidate = self.last = ""
        self.count = 0
        self.blank_since = None

    def feed(self, text, now):
        text = " ".join(text.split())
        if len(re.findall(r"[\w]", text)) < 3:
            if self.blank_since is None:
                self.blank_since = now
            if now - self.blank_since >= self.blank_seconds:
                self.last = ""
            self.candidate = ""
            self.count = 0
            return None
        self.blank_since = None
        if similar(text, self.candidate):
            self.count += 1
        else:
            self.candidate, self.count = text, 1
        if self.count >= self.stable and not similar(text, self.last):
            # Avoid immediately speaking while OCR is still revealing a line.
            self.last = text
            return parse_subtitle(text)
        return None


def pixel_region(rect, region):
    """Normalized [left, top, width, height] in the game's client rectangle."""
    x0, y0, x1, y1 = rect
    x, y, w, h = region
    if not (0 <= x < 1 and 0 <= y < 1 and 0 < w <= 1-x+1e-8 and 0 < h <= 1-y+1e-8):
        raise ValueError("Invalid subtitle area")
    return (round(x0+x*(x1-x0)), round(y0+y*(y1-y0)),
            round(x0+(x+w)*(x1-x0)), round(y0+(y+h)*(y1-y0)))


def enable_dpi():
    try:
        C.windll.user32.SetProcessDpiAwarenessContext(C.c_void_p(-4))
    except (AttributeError, OSError):
        pass


def foreground_game(expected):
    """Read only the foreground window's executable name and screen rectangle."""
    u, k = C.windll.user32, C.windll.kernel32
    u.GetForegroundWindow.restype = W.HWND
    u.GetWindowThreadProcessId.argtypes = [W.HWND, C.POINTER(W.DWORD)]
    k.OpenProcess.argtypes = [W.DWORD, W.BOOL, W.DWORD]
    k.OpenProcess.restype = W.HANDLE
    k.QueryFullProcessImageNameW.argtypes = [W.HANDLE, W.DWORD, W.LPWSTR, C.POINTER(W.DWORD)]
    k.CloseHandle.argtypes = [W.HANDLE]
    u.GetClientRect.argtypes = [W.HWND, C.POINTER(W.RECT)]
    u.ClientToScreen.argtypes = [W.HWND, C.POINTER(W.POINT)]
    hwnd = u.GetForegroundWindow()
    if not hwnd:
        return None
    pid = W.DWORD()
    u.GetWindowThreadProcessId(hwnd, C.byref(pid))
    handle = k.OpenProcess(0x1000, False, pid.value)  # Query limited information only
    if not handle:
        return None
    try:
        buf, size = C.create_unicode_buffer(32768), W.DWORD(32768)
        if not k.QueryFullProcessImageNameW(handle, 0, buf, C.byref(size)):
            return None
        if Path(buf.value).name.casefold() != expected.casefold():
            return None
    finally:
        k.CloseHandle(handle)
    r = W.RECT()
    if not u.GetClientRect(hwnd, C.byref(r)):
        return None
    a, b = W.POINT(r.left, r.top), W.POINT(r.right, r.bottom)
    if not u.ClientToScreen(hwnd, C.byref(a)) or not u.ClientToScreen(hwnd, C.byref(b)):
        return None
    if b.x-a.x < 100 or b.y-a.y < 100:
        return None
    return (a.x, a.y, b.x, b.y)


def is_game_path(path, known_exes=()):
    """Recognize game install roots or a configured game executable."""
    normalized = re.sub(r"[\\/]+", lambda _: "\\", str(path)).casefold()
    exe = normalized.rsplit("\\", 1)[-1]
    if exe in {x.casefold() for x in known_exes}:
        return True
    roots = ("\\steamapps\\common\\", "\\xboxgames\\", "\\epic games\\", "\\gog games\\", "\\games\\")
    return exe.endswith(".exe") and any(root in normalized for root in roots) and not any(
        x in exe for x in ("crashhandler", "crashreport", "unins", "launcher", "setup", "redistributable")
    )


def running_games(known_exes=()):
    """Enumerate visible top-level windows, retaining game paths only.
    No window contents, injection or reads of game process memory.
    """
    u, k = C.windll.user32, C.windll.kernel32
    u.IsWindowVisible.argtypes = [W.HWND]
    u.GetWindowThreadProcessId.argtypes = [W.HWND, C.POINTER(W.DWORD)]
    u.GetWindowTextLengthW.argtypes = [W.HWND]
    u.GetWindowTextW.argtypes = [W.HWND, W.LPWSTR, C.c_int]
    k.OpenProcess.argtypes = [W.DWORD, W.BOOL, W.DWORD]
    k.OpenProcess.restype = W.HANDLE
    k.QueryFullProcessImageNameW.argtypes = [W.HANDLE, W.DWORD, W.LPWSTR, C.POINTER(W.DWORD)]
    k.CloseHandle.argtypes = [W.HANDLE]
    found = {}
    callback = C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)

    @callback
    def visit(hwnd, _):
        if not u.IsWindowVisible(hwnd):
            return True
        pid = W.DWORD()
        u.GetWindowThreadProcessId(hwnd, C.byref(pid))
        handle = k.OpenProcess(0x1000, False, pid.value)
        if not handle:
            return True
        try:
            path, size = C.create_unicode_buffer(32768), W.DWORD(32768)
            if not k.QueryFullProcessImageNameW(handle, 0, path, C.byref(size)):
                return True
        finally:
            k.CloseHandle(handle)
        if not is_game_path(path.value, known_exes):
            return True
        count = u.GetWindowTextLengthW(hwnd)
        if not count:
            return True
        title = C.create_unicode_buffer(count+1)
        u.GetWindowTextW(hwnd, title, count+1)
        exe = Path(path.value).name
        found[exe.casefold()] = {"exe": exe, "title": title.value, "pid": pid.value}
        return True

    u.EnumWindows.argtypes = [callback, W.LPARAM]
    u.EnumWindows(visit, 0)
    return list(found.values())
