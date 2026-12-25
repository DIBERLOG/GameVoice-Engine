"""Basic Tk lifecycle smoke on Windows with no real game or audio."""
import tkinter as tk
import time
from app import App

def main():
    root=tk.Tk()
    root.withdraw()
    App.refresh_games=lambda self: None
    app=App(root)
    app.save_profile=lambda: None
    deadline=time.monotonic()+25
    while not app.bridge_info and time.monotonic()<deadline:
        root.update()
        time.sleep(.05)
    assert app.bridge_info, app.status.get()
    assert str(app.start_button["state"])=="normal", app.status.get()
    app.exe.set("gamevoice_nonexistent_fixture.exe")
    app.start()
    for _ in range(16):
        root.update(); time.sleep(.05)
    assert "Ожидание окна" in app.status.get(),app.status.get()
    app.halt()
    deadline=time.monotonic()+30
    while app.worker.is_alive() and time.monotonic()<deadline:
        root.update(); time.sleep(.05)
    assert not app.worker.is_alive()
    root.update()
    assert str(app.start_button["state"])=="normal",app.status.get()
    root.destroy()
    print("GUI START / WAIT / STOP PASS")

if __name__=="__main__":
    main()
