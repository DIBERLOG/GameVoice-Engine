"""Windows desktop UI; no game injection, network calls or automatic installs."""
import json
from pathlib import Path
import queue
import tempfile
import threading
import time
import tkinter as tk
from tkinter import ttk, messagebox
import winsound

from PIL import Image, ImageGrab, ImageOps, ImageTk
from inventory import installed_games
from neural_tts import make_tts, discover, VOICES, DEFAULT_VOICE, DEFAULT_FEMALE
from engine import NativeBridge, SubtitleGate, foreground_game, pixel_region, enable_dpi, ROOT, running_games

PROFILE = ROOT / "profiles.local.json"
PRESETS = {"Crimson Desert": "CrimsonDesert.exe", "Escape from Duckov": "Duckov.exe", "Многобашенная академия": "Multi Turret Academy.exe"}
DEFAULT_REGION = (.10, .68, .80, .27)


class App:
    def __init__(self, root):
        self.root = root
        self.stop = threading.Event()
        self.events = queue.Queue()
        self.worker = None
        self.generation = 0
        self.test_worker = None
        self.voice_map = {}
        self.preview = None
        self.bridge_info = None
        self.tts_backend = None
        self.tts_status = tk.StringVar(value="Qwen: проверка модели…")
        self.tts_config = None
        self.root.title("GameVoice Engine · v0.1")
        self.root.geometry("1100x850")
        self.root.minsize(1000, 710)
        self.root.configure(bg="#0b1019")
        self.game = tk.StringVar(value="Crimson Desert")
        self.exe = tk.StringVar(value=PRESETS["Crimson Desert"])
        self.lang = tk.StringVar(value="ru")
        self.region = [tk.StringVar(value=str(v)) for v in DEFAULT_REGION]
        self.default_voice = tk.StringVar(value=DEFAULT_VOICE)
        self.speaker = tk.StringVar()
        self.voice_name = tk.StringVar(value=DEFAULT_FEMALE)
        self.status = tk.StringVar(value="Проверка локальных голосов и OCR…")
        self.detected = tk.StringVar(value="Поиск запущенных игр…")
        self.ocr_metric = tk.StringVar(value="—")
        self.tts_metric = tk.StringVar(value="—")
        self.lines_metric = tk.StringVar(value="0")
        self.lines_count = 0
        self.game_options = dict(PRESETS)
        self.inventory_entries = {}
        self.scan_in_progress = False
        self.cached_inventory = []
        self.running_signature = None
        self.watch_in_progress = False
        self.game_search = tk.StringVar()
        self.game_profiles = {}
        self.active_exe = self.exe.get()
        self._style()

        frame=ttk.Frame(root,padding=(24,18))
        frame.pack(fill="both",expand=True)
        header=ttk.Frame(frame); header.pack(fill="x")
        ttk.Label(header,text="GV",style="Logo.TLabel").pack(side="left",padx=(0,12))
        title=ttk.Frame(header); title.pack(side="left")
        ttk.Label(title,text="GameVoice Engine",style="Hero.TLabel").pack(anchor="w")
        ttk.Label(title,text="Живая озвучка игровых диалогов",style="Muted.TLabel").pack(anchor="w")
        ttk.Label(header,text="●  QWEN  /  OFFLINE",style="Badge.TLabel").pack(side="right",anchor="n",pady=6)
        pipeline=ttk.Frame(frame,style="Card.TFrame",padding=(12,10))
        pipeline.pack(fill="x",pady=(18,12))
        for i,(name,desc) in enumerate((("01  ЗАХВАТ","Игровое окно"),("02  OCR","Субтитры"),("03  ПЕРСОНАЖ","Имя → голос"),("04  TTS","Локальный звук"))):
            if i: ttk.Label(pipeline,text="›",style="Accent.Card.TLabel").grid(row=0,column=2*i-1,rowspan=2,padx=10)
            pipeline.columnconfigure(2*i,weight=1)
            ttk.Label(pipeline,text=name,style="Tiny.Card.TLabel").grid(row=0,column=2*i,sticky="w")
            ttk.Label(pipeline,text=desc,style="Card.TLabel").grid(row=1,column=2*i,sticky="w")

        ttk.Label(frame,text="  ●  Данные и синтез остаются на ПК     •     Игра не модифицируется     •     Вывод: устройство Windows",style="Muted.TLabel").pack(side="bottom",anchor="w",pady=(10,0))
        body=ttk.Frame(frame); body.pack(fill="both",expand=True)
        body.columnconfigure(0,weight=6,uniform="column")
        body.columnconfigure(1,weight=5,uniform="column")
        body.rowconfigure(0,weight=1)
        left_shell=ttk.Frame(body); left_shell.grid(row=0,column=0,sticky="nsew",padx=(0,8))
        left_shell.columnconfigure(0,weight=1); left_shell.rowconfigure(0,weight=1)
        left_canvas=tk.Canvas(left_shell,bg="#0b1019",highlightthickness=0,borderwidth=0)
        left_canvas.grid(row=0,column=0,sticky="nsew")
        left_scroll=ttk.Scrollbar(left_shell,orient="vertical",command=left_canvas.yview)
        left_scroll.grid(row=0,column=1,sticky="ns")
        left_canvas.configure(yscrollcommand=left_scroll.set)
        left=ttk.Frame(left_canvas)
        left_window=left_canvas.create_window((0,0),window=left,anchor="nw")
        def update_scroll(_=None):
            left_canvas.configure(scrollregion=left_canvas.bbox("all"))
        left.bind("<Configure>",update_scroll)
        left_canvas.bind("<Configure>",lambda e: left_canvas.itemconfigure(left_window,width=e.width))
        def scroll_left(event):
            left_canvas.yview_scroll(-int(event.delta/120),"units")
        left_canvas.bind("<MouseWheel>",scroll_left)
        left.bind("<MouseWheel>",scroll_left)

        right=ttk.Frame(body); right.grid(row=0,column=1,sticky="nsew",padx=(8,0))

        game_card=self._card(left,"01", "Игра и захват")
        game_card.columnconfigure(0,weight=1)
        ttk.Label(game_card,text="ИГРОВОЕ ОКНО",style="Tiny.Card.TLabel").grid(row=1,column=0,sticky="w",pady=(10,3))
        select=ttk.Frame(game_card,style="Card.TFrame"); select.grid(row=2,column=0,sticky="ew")
        select.columnconfigure(0,weight=1)
        self.preset=ttk.Combobox(select,textvariable=self.game,values=list(PRESETS),state="readonly")
        self.preset.grid(row=0,column=0,sticky="ew",padx=(0,6))
        self.preset.bind("<<ComboboxSelected>>",lambda _: self.select_game(self.game.get()))
        ttk.Button(select,text="Обнаружить",command=self.refresh_games,style="Secondary.TButton").grid(row=0,column=1)
        ttk.Label(game_card,textvariable=self.detected,style="Accent.Card.TLabel",wraplength=415).grid(row=3,column=0,sticky="w",pady=(5,4))
        findrow=ttk.Frame(game_card,style="Card.TFrame"); findrow.grid(row=4,column=0,sticky="ew",pady=(0,5))
        ttk.Label(findrow,text="Поиск",style="Muted.Card.TLabel").pack(side="left",padx=(0,8))
        ttk.Entry(findrow,textvariable=self.game_search).pack(side="left",fill="x",expand=True)
        self.game_search.trace_add("write",lambda *_: self.filter_games())
        ttk.Label(game_card,text="Имя процесса (.exe)",style="Muted.Card.TLabel").grid(row=5,column=0,sticky="w")
        self.exe_picker=ttk.Combobox(game_card,textvariable=self.exe)
        self.exe_picker.grid(row=6,column=0,sticky="ew",pady=(3,8))
        region_title=ttk.Frame(game_card,style="Card.TFrame")
        region_title.grid(row=7,column=0,sticky="ew")
        ttk.Label(region_title,text="ОБЛАСТЬ СУБТИТРОВ",style="Tiny.Card.TLabel").pack(side="left")
        ttk.Label(region_title,text="Доли игрового окна",style="Muted.Card.TLabel").pack(side="right")
        region_row=ttk.Frame(game_card,style="Card.TFrame"); region_row.grid(row=8,column=0,sticky="ew",pady=5)
        for i,label in enumerate(("X","Y","Ширина","Высота")):
            region_row.columnconfigure(i,weight=1,uniform="roi")
            ttk.Label(region_row,text=label,style="Muted.Card.TLabel").grid(row=0,column=i,sticky="w",padx=(0,6))
            ttk.Entry(region_row,textvariable=self.region[i],width=6).grid(row=1,column=i,sticky="ew",padx=(0,6))
        ttk.Button(game_card,text="◫  Выбрать область на снимке (3 сек.)",command=self.calibrate,style="Secondary.TButton").grid(row=9,column=0,sticky="ew",pady=(3,2))

        voice_card=self._card(left,"02","Голоса персонажей")
        voice_card.columnconfigure(0,weight=1)
        vrow=ttk.Frame(voice_card,style="Card.TFrame"); vrow.grid(row=1,column=0,sticky="ew",pady=(9,8))
        vrow.columnconfigure(0,weight=1); vrow.columnconfigure(1,weight=2)
        ttk.Label(vrow,text="Язык OCR",style="Muted.Card.TLabel").grid(row=0,column=0,sticky="w")
        ttk.Label(vrow,text="Qwen · голос по умолчанию",style="Muted.Card.TLabel").grid(row=0,column=1,sticky="w",padx=7)
        ttk.Combobox(vrow,textvariable=self.lang,values=("ru","en-US"),width=9,state="readonly").grid(row=1,column=0,sticky="ew",pady=3)
        self.voices=ttk.Combobox(vrow,textvariable=self.default_voice,state="readonly")
        self.voices.grid(row=1,column=1,sticky="ew",padx=7,pady=3)
        ttk.Button(vrow,text="▶ Тест",command=self.test_voice,style="Secondary.TButton").grid(row=1,column=2,pady=3)
        ttk.Label(voice_card,text="ИМЯ ПЕРСОНАЖА  →  ГОЛОС",style="Tiny.Card.TLabel").grid(row=2,column=0,sticky="w")
        mapping=ttk.Frame(voice_card,style="Card.TFrame"); mapping.grid(row=3,column=0,sticky="ew",pady=5)
        mapping.columnconfigure(0,weight=1); mapping.columnconfigure(1,weight=1)
        ttk.Entry(mapping,textvariable=self.speaker,width=12).grid(row=0,column=0,sticky="ew")
        self.mapping_voice=ttk.Combobox(mapping,textvariable=self.voice_name,state="readonly",width=15)
        self.mapping_voice.grid(row=0,column=1,sticky="ew",padx=5)
        ttk.Button(mapping,text="Добавить",command=self.assign,style="Secondary.TButton").grid(row=0,column=2)
        self.map_label=ttk.Label(voice_card,text="Нет назначений. Имя ищется в субтитрах.",style="Muted.Card.TLabel",wraplength=410)
        self.map_label.grid(row=4,column=0,sticky="w",pady=(4,0))

        monitor=self._card(right,"03","Панель управления")
        monitor.columnconfigure(0,weight=1)
        self.status_label=ttk.Label(monitor,textvariable=self.status,style="Status.Card.TLabel",wraplength=370)
        self.status_label.grid(row=1,column=0,sticky="ew",pady=(10,4))
        ttk.Label(monitor,textvariable=self.tts_status,style="Accent.Card.TLabel",wraplength=390).grid(row=2,column=0,sticky="ew",pady=(0,8))
        controls=ttk.Frame(monitor,style="Card.TFrame"); controls.grid(row=3,column=0,sticky="ew")
        controls.columnconfigure(0,weight=3); controls.columnconfigure(1,weight=1)
        self.start_button=ttk.Button(controls,text="▶  НАЧАТЬ ОЗВУЧКУ",command=self.start,state="disabled",style="Primary.TButton")
        self.start_button.grid(row=0,column=0,sticky="ew",padx=(0,6))
        ttk.Button(controls,text="■  Стоп",command=self.halt,style="Secondary.TButton").grid(row=0,column=1,sticky="ew")
        metrics=ttk.Frame(monitor,style="Card.TFrame"); metrics.grid(row=4,column=0,sticky="ew",pady=(12,0))
        for i,(name,var) in enumerate((("Цикл OCR",self.ocr_metric),("До звука",self.tts_metric),("Реплики",self.lines_metric))):
            metrics.columnconfigure(i,weight=1,uniform="metric")
            item=ttk.Frame(metrics,style="Metric.TFrame",padding=(10,8))
            item.grid(row=0,column=i,sticky="ew",padx=(0,5 if i<2 else 0))
            ttk.Label(item,textvariable=var,style="MetricValue.TLabel").pack(anchor="w")
            ttk.Label(item,text=name,style="MetricLabel.TLabel").pack(anchor="w")

        log_card=self._card(right,"04","Журнал реплик",expand=True)
        log_card.columnconfigure(0,weight=1); log_card.rowconfigure(2,weight=1)
        tools=ttk.Frame(log_card,style="Card.TFrame"); tools.grid(row=1,column=0,sticky="ew",pady=(8,4))
        ttk.Label(tools,text="Локальный журнал · без сохранения текста",style="Muted.Card.TLabel").pack(side="left")
        ttk.Button(tools,text="Очистить",command=self.clear_log,style="Secondary.TButton").pack(side="right")
        log_box=ttk.Frame(log_card,style="Card.TFrame"); log_box.grid(row=2,column=0,sticky="nsew")
        log_box.columnconfigure(0,weight=1); log_box.rowconfigure(0,weight=1)
        self.log=tk.Text(log_box,height=7,wrap="word",state="disabled",font=("Segoe UI",10),bg="#0c121e",fg="#e2ecf6",relief="flat",borderwidth=0,padx=12,pady=10,insertbackground="#e2ecf6")
        self.log.grid(row=0,column=0,sticky="nsew")
        sb=ttk.Scrollbar(log_box,orient="vertical",command=self.log.yview)
        sb.grid(row=0,column=1,sticky="ns"); self.log.configure(yscrollcommand=sb.set)

        self.load_profile()
        self.active_exe = self.exe.get()
        self.root.after(100,self.dark_titlebar)
        self.root.after(500,self.refresh_games)
        self.root.after(6000,self.watch_games)
        root.protocol("WM_DELETE_WINDOW",self.close)
        root.after(100,self.poll)
        threading.Thread(target=self.check,daemon=True).start()


    @staticmethod
    def migrate_voice(voice):
        if voice in VOICES: return voice
        return DEFAULT_FEMALE if voice=="Microsoft Irina" else DEFAULT_VOICE

    def dark_titlebar(self,window=None):
        # Native Windows title bar retains accessibility, resizing, and system buttons.
        import ctypes as c
        from ctypes import wintypes as w
        try:
            window=window or self.root
            if not window.winfo_exists(): return
            window.update_idletasks()
            c.windll.user32.GetParent.argtypes=[w.HWND]
            c.windll.user32.GetParent.restype=w.HWND
            hwnd=c.windll.user32.GetParent(window.winfo_id()) or window.winfo_id()
            dwm=c.windll.dwmapi.DwmSetWindowAttribute
            dwm.argtypes=[w.HWND,w.DWORD,c.c_void_p,w.DWORD]
            flag=c.c_int(1)
            if dwm(hwnd,20,c.byref(flag),c.sizeof(flag))!=0:
                dwm(hwnd,19,c.byref(flag),c.sizeof(flag))
            # COLORREF: dark caption, light caption text, dark border.
            for attr,val in ((35,0x19100b),(36,0xf6ece2),(34,0x2c1e15)):
                color=c.c_uint(val)
                dwm(hwnd,attr,c.byref(color),c.sizeof(color))
        except (OSError,AttributeError): pass

    def _style(self):
        style=ttk.Style(self.root); style.theme_use("clam")
        bg,card,muted,fg,accent="#0b1019","#151e2c","#94a8bb","#e2ecf6","#5eead4"
        style.configure(".",font=("Segoe UI",10),background=bg,foreground=fg)
        style.configure("TFrame",background=bg)
        style.configure("Card.TFrame",background=card)
        style.configure("Metric.TFrame",background="#0c1522")
        style.configure("TLabel",background=bg,foreground=fg)
        style.configure("Hero.TLabel",font=("Segoe UI",24,"bold"))
        style.configure("Logo.TLabel",background="#14b8a6",foreground="#04231e",font=("Segoe UI",23,"bold"),padding=(13,9))
        style.configure("Badge.TLabel",background="#133b3a",foreground=accent,font=("Segoe UI",9,"bold"),padding=(12,6))
        style.configure("Muted.TLabel",foreground=muted)
        for name,color,font in (
            ("Card",fg,("Segoe UI",11,"bold")),
            ("Muted.Card",muted,("Segoe UI",9)),
            ("Tiny.Card",muted,("Segoe UI",9,"bold")),
            ("Accent.Card",accent,("Segoe UI",10,"bold")),
            ("Status.Card",fg,("Segoe UI",12,"bold")),
            ("Section.Card",fg,("Segoe UI",15,"bold")),
        ):
            style.configure(name+".TLabel",background=card,foreground=color,font=font)
        style.configure("MetricValue.TLabel",background="#0c1522",foreground=accent,font=("Segoe UI",15,"bold"))
        style.configure("MetricLabel.TLabel",background="#0c1522",foreground=muted,font=("Segoe UI",9))
        style.configure("TEntry",fieldbackground="#0e1623",foreground=fg,insertcolor=fg,bordercolor="#354458",lightcolor="#354458",darkcolor="#354458",padding=7)
        style.configure("TCombobox",fieldbackground="#0e1623",foreground=fg,arrowcolor=accent,bordercolor="#354458",lightcolor="#354458",darkcolor="#354458",padding=6)
        style.map("TCombobox",fieldbackground=[("readonly","#0e1623")],foreground=[("readonly",fg)],selectbackground=[("readonly","#0e1623")],selectforeground=[("readonly",fg)])
        self.root.option_add("*TCombobox*Listbox.background","#0e1623")
        self.root.option_add("*TCombobox*Listbox.foreground",fg)
        self.root.option_add("*TCombobox*Listbox.selectBackground","#235052")
        style.configure("Primary.TButton",background="#14b8a6",foreground="#04231e",borderwidth=0,font=("Segoe UI",11,"bold"),padding=(12,13))
        style.map("Primary.TButton",background=[("disabled","#344554"),("active","#5eead4"),("pressed","#0d9488")],foreground=[("disabled","#94a8bb")])
        style.configure("Secondary.TButton",background="#223347",foreground=fg,borderwidth=0,padding=(9,7))
        style.map("Secondary.TButton",background=[("active","#314b61"),("pressed","#1c2938")])
        style.configure("Vertical.TScrollbar",background="#26384a",troughcolor="#0b1019",arrowcolor="#94a8bb",bordercolor="#0b1019",lightcolor="#26384a",darkcolor="#26384a",gripcount=0,borderwidth=0,arrowsize=12)
        style.map("Vertical.TScrollbar",background=[("active","#3a5369"),("pressed","#14b8a6")])

    def _card(self,parent,num,title,expand=False):
        c=ttk.Frame(parent,style="Card.TFrame",padding=(14,11))
        c.pack(fill="both" if expand else "x",expand=expand,pady=(0,10))
        header=ttk.Frame(c,style="Card.TFrame"); header.grid(row=0,column=0,sticky="ew")
        ttk.Label(header,text=num,style="Accent.Card.TLabel").pack(side="left",padx=(0,8))
        ttk.Label(header,text=title,style="Section.Card.TLabel").pack(side="left")
        return c

    def clear_log(self):
        self.log.configure(state="normal"); self.log.delete("1.0","end"); self.log.configure(state="disabled")

    def snapshot_profile(self):
        return {"region":[x.get() for x in self.region], "voice_map":dict(self.voice_map), "lang":self.lang.get(), "voice":self.default_voice.get()}

    def select_game(self,name):
        if self.worker and self.worker.is_alive():
            self.status.set("Сначала останови текущую озвучку.")
            return
        if name not in self.game_options: return
        exe=self.game_options[name]
        if hasattr(self,"exe_picker"): self.exe_picker["values"]=self.inventory_entries.get(name,())
        if not exe:
            self.game.set(name); self.exe.set(""); self.status.set("Выбери EXE из предложенных кандидатов или введи имя вручную.")
            return
        old=self.active_exe.casefold()
        if exe.casefold()!=old:
            self.game_profiles[old]=self.snapshot_profile()
            saved=self.game_profiles.get(exe.casefold(),{})
            for var,value in zip(self.region,saved.get("region",DEFAULT_REGION)): var.set(str(value))
            self.voice_map={k:self.migrate_voice(v) for k,v in saved.get("voice_map",{}).items()}; self.update_map()
            self.lang.set(saved.get("lang","ru"))
            self.default_voice.set(self.migrate_voice(saved.get("voice",DEFAULT_VOICE)))
        self.active_exe=exe
        self.game.set(name); self.exe.set(exe)
        self.save_profile()

    def filter_games(self):
        q=self.game_search.get().casefold().strip()
        self.preset["values"]=[name for name in self.game_options if not q or q in name.casefold()]

    def refresh_games(self):
        if self.scan_in_progress: return
        self.scan_in_progress=True
        self.detected.set("Ищу запущенные и установленные игры…")
        def scan():
            try:
                found=running_games(PRESETS.values())
                inventory=installed_games()
                self.events.put(("games",(found,inventory)))
            except Exception as e: self.events.put(("game_error",str(e)))
        threading.Thread(target=scan,daemon=True).start()

    def watch_games(self):
        if not self.scan_in_progress and not self.watch_in_progress:
            self.watch_in_progress=True
            def run():
                try: self.events.put(("running_games",running_games(PRESETS.values())))
                except Exception: self.events.put(("running_games",None))
            threading.Thread(target=run,daemon=True).start()
        self.root.after(5000,self.watch_games)

    def apply_games(self,found,inventory):
        self.scan_in_progress=False
        self.cached_inventory=inventory
        self.running_signature=tuple(sorted((g['exe'].casefold(),g['pid']) for g in found))
        choices={}
        matches=[]
        entries={}
        for game in found:
            name=next((x for x,v in PRESETS.items() if v.casefold()==game["exe"].casefold()),game["title"])
            label="● "+name+" [запущена]"
            choices[label]=game["exe"]; matches.append(label); entries[label]=(game["exe"],)
        for game in inventory:
            if game.exe and any(g["exe"].casefold()==game.exe.casefold() for g in found): continue
            name=f"{game.name} [{game.source}]"
            if name in choices: name+=f" · {game.directory.drive}"
            choices[name]=game.exe
            entries[name]=game.candidates
        for name,exe in PRESETS.items():
            if exe.casefold() not in {v.casefold() for v in choices.values()}:
                choices[name]=exe; entries[name]=(exe,)
        self.game_options=choices
        self.inventory_entries=entries
        self.filter_games()
        self.detected.set(f"●  Запущено: {len(matches)}  ·  Найдено установленных: {len(inventory)}")
        if len(matches)==1 and not (self.worker and self.worker.is_alive()):
            self.select_game(matches[0])
        elif not (self.worker and self.worker.is_alive()):
            current=self.exe.get().casefold()
            label=next((name for name,exe in choices.items() if exe and exe.casefold()==current),None)
            if label: self.select_game(label)

    def check(self):
        try:
            with NativeBridge() as b:
                info=b.request("info"); info["qwen"]=discover(); self.events.put(("info",info))
        except Exception as e:
            self.events.put(("status",str(e)))

    def poll(self):
        try:
            while True:
                k,v=self.events.get_nowait()
                if k=="info":
                    self.bridge_info=v
                    self.tts_config=v["qwen"]
                    names=list(VOICES) if self.tts_config["available"] else []
                    self.voices["values"]=self.mapping_voice["values"]=names
                    if names and "ru" in v["languages"]:
                        if self.default_voice.get() not in names: self.default_voice.set(DEFAULT_VOICE)
                        if self.voice_name.get() not in names: self.voice_name.set(DEFAULT_FEMALE)
                        self.start_button["state"]="normal"
                        self.status.set("Готово: русский OCR • 9 нейроголосов")
                        device="CUDA · NVIDIA" if self.tts_config["gpu_candidate"] else "CPU (медленнее реального времени)"
                        self.tts_status.set("Qwen3-TTS 1.7B · "+device)
                    else:
                        self.status.set("Не найден локальный Qwen или русский OCR.")
                        self.tts_status.set("Microsoft TTS отключён.")
                elif k=="tts_status": self.tts_status.set(v)
                elif k=="games": self.apply_games(*v)
                elif k=="running_games":
                    self.watch_in_progress=False
                    if v is not None and not self.scan_in_progress:
                        signature=tuple(sorted((g["exe"].casefold(),g["pid"]) for g in v))
                        if signature!=self.running_signature: self.apply_games(v,self.cached_inventory)
                elif k=="game_error":
                    self.scan_in_progress=False; self.detected.set("Поиск игр: "+v)
                elif k=="status": self.status.set(v)
                elif k=="done":
                    self.status.set(v)
                    self.start_button["state"]="normal"
                elif k=="metrics":
                    self.ocr_metric.set(f"{v:.0f} мс")
                elif k=="spoken":
                    self.lines_count+=1; self.lines_metric.set(str(self.lines_count)); self.tts_metric.set(f"{v:.0f} мс")
                elif k=="log":
                    self.log["state"]="normal"; self.log.insert("end",v+"\n"); self.log.see("end")
                    self.log["state"]="disabled"
                elif k=="preview": self.show_preview(v)
        except queue.Empty: pass
        self.root.after(100,self.poll)

    def options(self):
        exe=self.exe.get().strip()
        if not exe.lower().endswith(".exe") or Path(exe).name!=exe: raise ValueError("Укажите только имя EXE.")
        region=tuple(float(x.get().replace(",",".")) for x in self.region)
        pixel_region((0,0,1000,1000),region)
        if not self.bridge_info: raise ValueError("Ожидайте проверки Windows.")
        if not self.tts_config or not self.tts_config["available"]: raise ValueError("Локальная Qwen3-TTS недоступна.")
        voices=VOICES
        if self.default_voice.get() not in voices: raise ValueError("Выберите доступный голос.")
        return exe, self.lang.get(),region,voices[self.default_voice.get()],{k:voices[v] for k,v in self.voice_map.items() if v in voices}

    def assign(self):
        name=self.speaker.get().strip().casefold()
        if not name or not self.voice_name.get(): return
        self.voice_map[name]=self.voice_name.get()
        self.update_map()
        self.save_profile()

    def update_map(self):
        self.map_label["text"]="Персонажи: "+(", ".join(f"{k} → {v}" for k,v in self.voice_map.items()) or "нет назначений")

    def load_profile(self):
        try:
            d=json.loads(PROFILE.read_text(encoding="utf-8"))
            self.game.set(d.get("game",self.game.get())); self.exe.set(d.get("exe",self.exe.get()))
            self.lang.set(d.get("lang","ru")); self.default_voice.set(self.migrate_voice(d.get("voice",self.default_voice.get())))
            for var,value in zip(self.region,d.get("region",DEFAULT_REGION)): var.set(str(value))
            self.voice_map={k:self.migrate_voice(v) for k,v in d.get("voice_map",{}).items()}; self.game_profiles=d.get("game_profiles",{}); self.update_map()
        except (OSError,ValueError,TypeError): pass

    def save_profile(self):
        try:
            PROFILE.write_text(json.dumps({"game":self.game.get(),"exe":self.exe.get(),"lang":self.lang.get(),
                "region":[x.get() for x in self.region],"voice":self.default_voice.get(),"voice_map":self.voice_map,"game_profiles":self.game_profiles},
                ensure_ascii=False,indent=2),encoding="utf-8")
        except OSError as e: self.status.set(str(e))

    def test_voice(self):
        if (self.worker and self.worker.is_alive()) or (self.test_worker and self.test_worker.is_alive()): return
        try: _,_,_,voice,_=self.options()
        except Exception as e: messagebox.showerror("Настройки",str(e)); return
        def run():
            try:
                with make_tts(lambda x:self.events.put(("tts_status",x))) as b, tempfile.TemporaryDirectory(prefix="gamevoice-test-") as tmp:
                    self.tts_backend=b
                    path=str(Path(tmp)/"test.wav")
                    b.synthesize("Привет! Проверка голоса.",voice,path)
                    if not b.closed.is_set(): winsound.PlaySound(path,winsound.SND_FILENAME)
                self.events.put(("status","Тест голоса завершён."))
            except Exception as e: self.events.put(("status",str(e)))
            finally: self.tts_backend=None
        self.test_worker=threading.Thread(target=run,daemon=True); self.test_worker.start()

    def calibrate(self):
        if self.worker and self.worker.is_alive(): return
        exe=self.exe.get().strip()
        self.status.set("Переключись в игру. Снимок будет сделан через 3 секунды.")
        def take():
            rect=foreground_game(exe)
            if not rect:
                self.status.set("Игра не на переднем плане — снимок не сделан."); return
            try:
                image=ImageGrab.grab(bbox=rect,all_screens=True)
                if foreground_game(exe)!=rect:
                    self.status.set("Игровое окно изменилось — снимок отброшен."); return
                self.show_preview(image)
            except Exception as e: self.status.set(str(e))
        self.root.after(3000,take)

    def show_preview(self,image):
        top=tk.Toplevel(self.root); top.title("Выдели прямоугольник субтитров")
        top.configure(bg="#0b1019"); top.after(100,lambda:self.dark_titlebar(top))
        image.thumbnail((960,540))
        pic=ImageTk.PhotoImage(image)
        canvas=tk.Canvas(top,width=image.width,height=image.height,highlightthickness=0,bg="#0b1019")
        canvas.pack(); canvas.create_image(0,0,image=pic,anchor="nw")
        canvas.image=pic
        start=[]; box=[None]
        def press(e):
            start[:]=[e.x,e.y]
            if box[0]: canvas.delete(box[0])
            box[0]=canvas.create_rectangle(e.x,e.y,e.x,e.y,outline="#44ff99",width=3)
        def move(e):
            if start: canvas.coords(box[0],*start,e.x,e.y)
        def release(e):
            if not start: return
            x0,x1=sorted([start[0],e.x]); y0,y1=sorted([start[1],e.y])
            x0=max(0,x0); y0=max(0,y0); x1=min(image.width,x1); y1=min(image.height,y1)
            if x1-x0<10 or y1-y0<10: return
            for var,val in zip(self.region,(x0/image.width,y0/image.height,(x1-x0)/image.width,(y1-y0)/image.height)):
                var.set(f"{val:.5f}")
            self.save_profile(); top.destroy(); self.status.set("Область сохранена. Запусти озвучку и вернись в игру.")
        canvas.bind("<ButtonPress-1>",press); canvas.bind("<B1-Motion>",move); canvas.bind("<ButtonRelease-1>",release)
        ttk.Label(top,text="Нажми и протяни мышью по области, в которой появляются реплики.",style="Muted.TLabel").pack(pady=10)

    def start(self):
        if (self.worker and self.worker.is_alive()) or (self.test_worker and self.test_worker.is_alive()): return
        try: opts=self.options()
        except Exception as e: messagebox.showerror("Настройки",str(e)); return
        self.save_profile(); self.stop.clear()
        self.lines_count=0; self.lines_metric.set("0"); self.ocr_metric.set("—"); self.tts_metric.set("—")
        self.start_button["state"]="disabled"
        self.worker=threading.Thread(target=self.run,args=opts,daemon=True); self.worker.start()

    def halt(self):
        self.stop.set()
        backend=self.tts_backend
        if backend is not None: threading.Thread(target=backend.abort,daemon=True).start()
        try: winsound.PlaySound(None,0)
        except RuntimeError: pass

    def run(self,exe,language,region,default_voice,voice_map):
        gate=SubtitleGate()
        jobs=queue.Queue(maxsize=1)
        active=threading.Event()
        speech=None
        self.generation+=1
        gen=self.generation
        def clear_queue():
            try:
                while True: jobs.get_nowait()
            except queue.Empty: pass
        def say():
            try:
                with make_tts(lambda x:self.events.put(("tts_status",x))) as b, tempfile.TemporaryDirectory(prefix="gamevoice-tts-") as tmp:
                    self.tts_backend=b
                    i=0
                    while not self.stop.is_set():
                        try: speaker,text,t0=jobs.get(timeout=.15)
                        except queue.Empty: continue
                        voice=voice_map.get(speaker.casefold(),default_voice)
                        i+=1
                        file=Path(tmp)/f"{i%2}.wav"
                        b.synthesize(text[:600],voice,str(file))
                        if self.stop.is_set() or not active.is_set() or not foreground_game(exe): continue
                        if not jobs.empty():
                            self.events.put(("log","Qwen: прошлая реплика устарела, перехожу к новой.")); continue
                        winsound.PlaySound(str(file),winsound.SND_FILENAME|winsound.SND_ASYNC)
                        elapsed=(time.monotonic()-t0)*1000
                        self.events.put(("spoken",elapsed))
                        self.events.put(("log",f"[{elapsed:.0f} мс]  {speaker or 'Говорящий не найден'}\n{text}\n"))
            except Exception as e:
                if not self.stop.is_set(): self.events.put(("log","Qwen: "+str(e)))
                self.stop.set()
            finally: self.tts_backend=None
        try:
            speech=threading.Thread(target=say,daemon=True); speech.start()
            with NativeBridge() as ocr,tempfile.TemporaryDirectory(prefix="gamevoice-ocr-") as tmp:
                png=Path(tmp)/"region.png"
                last_frame=None
                waiting=False
                while not self.stop.is_set():
                    rect=foreground_game(exe)
                    if rect is None:
                        if active.is_set(): winsound.PlaySound(None,0)
                        active.clear(); clear_queue(); gate.reset(); last_frame=None
                        if not waiting: self.events.put(("status","Ожидание окна "+exe+"…")); waiting=True
                        self.stop.wait(.25); continue
                    active.set(); waiting=False
                    t0=time.monotonic()
                    img=ImageGrab.grab(bbox=pixel_region(rect,region),all_screens=True)
                    if foreground_game(exe)!=rect: continue
                    img=ImageOps.autocontrast(img.convert("L"))
                    if img.width<1300: img=img.resize((img.width*2,img.height*2),Image.Resampling.BICUBIC)
                    data=img.tobytes()
                    if data==last_frame:
                        text=last_text
                    else:
                        img.save(png)
                        text=ocr.request("ocr",path=str(png),language=language)["text"]
                        last_frame,last_text=data,text
                    if self.stop.is_set() or foreground_game(exe)!=rect: continue
                    self.events.put(("metrics",(time.monotonic()-t0)*1000))
                    self.events.put(("status",f"●  Озвучка активна · {exe}"))
                    result=gate.feed(text,time.monotonic())
                    if result:
                        speaker,line=result
                        clear_queue()
                        jobs.put_nowait((speaker,line,t0))
                    self.stop.wait(.25)
            final="Озвучка остановлена."
        except Exception as e: final="Ошибка: "+str(e)
        finally:
            self.stop.set(); active.clear(); clear_queue()
            winsound.PlaySound(None,0)
            backend=self.tts_backend
            if backend is not None: backend.abort()
            if speech: speech.join(timeout=75)
            self.events.put(("done",final))
            self.events.put(("tts_status","Qwen остановлен · модель освобождена"))

    def close(self):
        self.halt()
        self.save_profile()
        self.start_button["state"]="disabled"
        self.status.set("Останавливаю локальные процессы…")
        def finish():
            if any(w and w.is_alive() for w in (self.worker,self.test_worker)):
                self.root.after(100,finish)
            else: self.root.destroy()
        finish()


if __name__=="__main__":
    enable_dpi()
    root=tk.Tk()
    App(root)
    root.mainloop()
