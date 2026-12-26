#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod audio;
mod cache;
mod dialog;
mod engine;
mod platform;
mod tts;

use eframe::egui::{self, Align2, Color32 as C, FontId, RichText, Stroke};
use engine::{Event, Settings};
use platform::Game;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

const BG: C = C::from_rgb(9, 15, 24);
const CARD: C = C::from_rgb(20, 30, 44);
const LINE: C = C::from_rgb(36, 56, 74);
const ACC: C = C::from_rgb(51, 221, 195);
const TEXT: C = C::from_rgb(232, 241, 248);
const MUTED: C = C::from_rgb(139, 159, 180);
const MTA: [f32; 4] = [0.27, 0.765, 0.60, 0.225];
const DEFAULT: [f32; 4] = [0.1, 0.68, 0.8, 0.27];

fn root() -> PathBuf {
    if let Ok(p) = std::env::current_dir() {
        if p.join("gpu_worker.py").is_file() {
            return p;
        }
    }
    if let Ok(p) = std::env::current_exe() {
        for a in p.ancestors() {
            if a.join("gpu_worker.py").is_file() {
                return a.to_path_buf();
            }
        }
    }
    PathBuf::from(".")
}
fn load(root: &Path) -> Value {
    std::fs::read_to_string(root.join("profiles.local.json"))
        .ok()
        .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_else(|| json!({}))
}
fn region(v: &Value, fallback: [f32; 4]) -> [f32; 4] {
    if let Some(a) = v.as_array() {
        if a.len() == 4 {
            let mut r = [0.; 4];
            for i in 0..4 {
                r[i] = a[i]
                    .as_f64()
                    .map(|x| x as f32)
                    .or_else(|| a[i].as_str()?.parse().ok())
                    .unwrap_or(fallback[i])
            }
            return r;
        }
    }
    fallback
}
fn settings(v: &Value) -> Settings {
    let exe = v["exe"]
        .as_str()
        .unwrap_or("Multi Turret Academy.exe")
        .to_string();
    let mta = exe.eq_ignore_ascii_case("Multi Turret Academy.exe");
    let mut voice_map: BTreeMap<String, String> =
        serde_json::from_value(v["voice_map"].clone()).unwrap_or_default();
    if mta {
        voice_map
            .entry("товарищ комиссар".into())
            .or_insert("Serena · женский".into());
    }
    let voice = v["voice"]
        .as_str()
        .filter(|s| tts::VOICES.iter().any(|(x, _)| x == s))
        .unwrap_or(tts::VOICES[0].0)
        .to_string();
    Settings {
        exe,
        region: region(&v["region"], if mta { MTA } else { DEFAULT }),
        voice,
        voice_map,
        name_line: mta,
        output_device: v["output_device"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(audio::preferred),
    }
}
fn save(root: &Path, game: &str, s: &Settings) -> std::io::Result<()> {
    let mut v = load(root);
    v["game"] = json!(game);
    v["exe"] = json!(s.exe);
    v["region"] = json!(s.region.map(|x| x.to_string()));
    v["voice"] = json!(s.voice);
    v["voice_map"] = json!(s.voice_map);
    v["lang"] = json!("ru");
    v["output_device"] = json!(s.output_device);
    if !v["game_profiles"].is_object() {
        v["game_profiles"] = json!({})
    }
    v["game_profiles"][s.exe.to_lowercase()] = json!({"region":s.region.map(|x|x.to_string()),"voice":s.voice,"voice_map":s.voice_map,"lang":"ru"});
    let target = root.join("profiles.local.json");
    std::fs::write(&target, serde_json::to_string_pretty(&v)?)
}
fn installed(root: PathBuf, tx: mpsc::Sender<Vec<Game>>) {
    std::thread::spawn(move || {
        let mut result = platform::running_games();
        let data=Command::new("python").args(["-B","-c","import json;from inventory import installed_games;print(json.dumps([{'name':g.name,'exe':g.exe,'source':g.source} for g in installed_games()],ensure_ascii=True))"]).current_dir(root).creation_flags(0x08000000).output();
        if let Ok(out) = data {
            if out.status.success() {
                if let Ok(rows) = serde_json::from_slice::<Vec<Value>>(&out.stdout) {
                    for r in rows {
                        let exe = r["exe"].as_str().unwrap_or("");
                        if !exe.is_empty() && result.iter().any(|x| x.exe.eq_ignore_ascii_case(exe))
                        {
                            continue;
                        }
                        result.push(Game {
                            name: r["name"].as_str().unwrap_or("Игра").into(),
                            exe: exe.into(),
                            pid: 0,
                            source: r["source"].as_str().unwrap_or("Локальная").into(),
                        });
                    }
                }
            }
        }
        let _ = tx.send(result);
    });
}
struct App {
    root: PathBuf,
    settings: Settings,
    game: String,
    status: String,
    phase: String,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    stop: Arc<AtomicBool>,
    busy: bool,
    closing: bool,
    logs: Vec<String>,
    live_name: String,
    live_voice: String,
    live_text: String,
    ocr_ms: f32,
    tts_ms: f32,
    spoken: u32,
    game_list: Vec<Game>,
    game_rx: mpsc::Receiver<Vec<Game>>,
    game_tx: mpsc::Sender<Vec<Game>>,
    search: String,
    speaker: String,
    mapping: String,
    preview: Option<egui::TextureHandle>,
    preview_text: String,
    started: Instant,
    last_watch: Instant,
    audio_devices: Vec<String>,
    system_output: String,
}
impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let mut style = (*cc.egui_ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = BG;
        style.visuals.window_fill = CARD;
        style.visuals.widgets.noninteractive.bg_fill = CARD;
        style.visuals.widgets.inactive.bg_fill = C::from_rgb(28, 44, 61);
        style.visuals.widgets.hovered.bg_fill = C::from_rgb(36, 67, 81);
        style.visuals.widgets.active.bg_fill = C::from_rgb(20, 115, 113);
        style.visuals.selection.bg_fill = C::from_rgb(20, 106, 100);
        style.visuals.override_text_color = Some(TEXT);
        style.visuals.extreme_bg_color = BG;
        style.visuals.faint_bg_color = C::from_rgb(15, 24, 36);
        style.visuals.code_bg_color = BG;
        style.visuals.window_stroke = Stroke::new(1.0_f32, LINE);
        style.visuals.selection.stroke = Stroke::new(1.0_f32, TEXT);
        for widget in [
            &mut style.visuals.widgets.noninteractive,
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
            &mut style.visuals.widgets.open,
        ] {
            widget.weak_bg_fill = widget.bg_fill;
            widget.fg_stroke = Stroke::new(1.0_f32, TEXT);
            widget.bg_stroke = Stroke::new(1.0_f32, LINE);
        }
        style.visuals.widgets.open.bg_fill = CARD;
        style.visuals.widgets.open.weak_bg_fill = CARD;
        style.spacing.item_spacing = egui::vec2(10., 10.);
        style.spacing.button_padding = egui::vec2(12., 8.);
        cc.egui_ctx.set_style_of(egui::Theme::Dark, style.clone());
        cc.egui_ctx.set_style_of(egui::Theme::Light, style);
        let root = root();
        let data = load(&root);
        let settings = settings(&data);
        let (tx, rx) = mpsc::channel();
        let (game_tx, game_rx) = mpsc::channel();
        installed(root.clone(), game_tx.clone());
        Self {
            root,
            settings,
            game: data["game"]
                .as_str()
                .unwrap_or("Многобашенная академия")
                .into(),
            status: "Готово к захвату".into(),
            phase: "Qwen3-TTS · CUDA".into(),
            tx,
            rx,
            stop: Arc::new(AtomicBool::new(false)),
            busy: false,
            closing: false,
            logs: vec![],
            live_name: String::new(),
            live_voice: String::new(),
            live_text: String::new(),
            ocr_ms: 0.,
            tts_ms: 0.,
            spoken: 0,
            game_list: vec![],
            game_rx,
            game_tx,
            search: String::new(),
            speaker: String::new(),
            mapping: tts::VOICES[0].0.into(),
            preview: None,
            preview_text: String::new(),
            started: Instant::now(),
            last_watch: Instant::now(),
            audio_devices: audio::devices(),
            system_output: audio::default_device(),
        }
    }
    fn persist(&mut self) {
        if let Err(e) = save(&self.root, &self.game, &self.settings) {
            self.status = e.to_string()
        }
    }
    fn select(&mut self, g: &Game) {
        if self.busy {
            return;
        }
        if g.exe != self.settings.exe {
            self.persist();
            let stored = load(&self.root);
            self.settings.exe = g.exe.clone();
            self.settings.name_line = g.exe.eq_ignore_ascii_case("Multi Turret Academy.exe");
            let old = &stored["game_profiles"][g.exe.to_lowercase()];
            let fallback = if self.settings.name_line {
                MTA
            } else {
                DEFAULT
            };
            self.settings.region = region(&old["region"], fallback);
            self.settings.voice = old["voice"]
                .as_str()
                .filter(|v| tts::VOICES.iter().any(|(n, _)| n == v))
                .unwrap_or(tts::VOICES[0].0)
                .to_string();
            self.settings.voice_map =
                serde_json::from_value(old["voice_map"].clone()).unwrap_or_default();
            if self.settings.name_line {
                self.settings
                    .voice_map
                    .entry("товарищ комиссар".into())
                    .or_insert("Serena · женский".into());
            }
        }
        self.game = g.name.clone();
        self.persist()
    }
    fn start(&mut self) {
        if self.busy || self.settings.exe.is_empty() {
            return;
        }
        self.persist();
        self.stop = Arc::new(AtomicBool::new(false));
        self.busy = true;
        self.spoken = 0;
        self.live_voice.clear();
        self.ocr_ms = 0.;
        self.tts_ms = 0.;
        self.status = "Переключись в игру".into();
        self.phase = "Ожидание первой реплики".into();
        engine::start(
            self.root.clone(),
            self.settings.clone(),
            self.tx.clone(),
            self.stop.clone(),
        )
    }
    fn halt(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.status = "Останавливаю…".into();
    }
    fn test_voice(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.stop = Arc::new(AtomicBool::new(false));
        let tx = self.tx.clone();
        let root = self.root.clone();
        let stop = self.stop.clone();
        let voice = self.settings.voice.clone();
        let output = self.settings.output_device.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<(), String> {
                let _ = tx.send(Event::Tts("Проверка кэша · Qwen при необходимости…".into()));
                let mut tts = tts::Tts::new(&root);
                let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
                let path = tmp.path().join("test.wav");
                let t = Instant::now();
                tts.synthesize(
                    "Привет! Проверка игрового голоса.",
                    tts::voice_id(&voice),
                    &path,
                    &stop,
                )?;
                if stop.load(Ordering::Acquire) {
                    return Ok(());
                }
                let playback = audio::Playback::file(&output, &path)?;
                let _ = tx.send(Event::Tts(format!("Воспроизвожу → {}", playback.device)));
                let latency = t.elapsed().as_secs_f32() * 1000.0;
                let _ = tx.send(Event::AudioStart(latency));
                let deadline = Instant::now() + Duration::from_secs(30);
                while !playback.finished()
                    && playback.error().is_none()
                    && !stop.load(Ordering::Acquire)
                    && Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(80));
                }
                if let Some(e) = playback.error() {
                    return Err(e.to_string());
                }
                if playback.finished() {
                    let _ = tx.send(Event::Spoken(latency, "Тест голоса завершён".into()));
                } else {
                    playback.stop();
                }
                Ok(())
            })();
            if let Err(e) = result {
                if !stop.load(Ordering::Acquire) {
                    let _ = tx.send(Event::Log(e));
                }
            }
            let _ = tx.send(Event::Done);
        });
    }
    fn test_output(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.stop = Arc::new(AtomicBool::new(false));
        let stop = self.stop.clone();
        let tx = self.tx.clone();
        let output = self.settings.output_device.clone();
        std::thread::spawn(move || {
            match audio::Playback::tone(&output) {
                Ok(p) => {
                    let _ = tx.send(Event::Status(format!("Тестовый сигнал → {}", p.device)));
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while !p.finished()
                        && p.error().is_none()
                        && !stop.load(Ordering::Acquire)
                        && Instant::now() < deadline
                    {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    if let Some(e) = p.error() {
                        let _ = tx.send(Event::Log(format!("Ошибка вывода: {e}")));
                        let _ = tx.send(Event::Tts(format!("Ошибка аудио: {e}")));
                    } else if p.finished() {
                        let _ = tx.send(Event::Log(format!(
                            "Тестовый сигнал завершён: {}",
                            p.device
                        )));
                    } else {
                        p.stop();
                    }
                }
                Err(e) => {
                    let _ = tx.send(Event::Log(format!("Ошибка вывода: {e}")));
                    let _ = tx.send(Event::Tts(format!("Ошибка аудио: {e}")));
                }
            }
            let _ = tx.send(Event::Done);
        });
    }
    fn consume(&mut self, ctx: &egui::Context) {
        while let Ok(games) = self.game_rx.try_recv() {
            self.game_list = games;
            if !self.busy
                && !self
                    .game_list
                    .iter()
                    .any(|g| g.exe == self.settings.exe && g.pid != 0)
            {
                let running: Vec<_> = self
                    .game_list
                    .iter()
                    .filter(|g| g.pid != 0)
                    .cloned()
                    .collect();
                if running.len() == 1 {
                    self.select(&running[0])
                }
            }
        }
        if self.last_watch.elapsed() > Duration::from_secs(5) {
            self.last_watch = Instant::now();
            let running = platform::running_games();
            let mut list = running.clone();
            for mut g in self.game_list.drain(..) {
                if g.pid != 0 {
                    g.pid = 0;
                    g.source = "Недавно запущена".into()
                }
                if !list
                    .iter()
                    .any(|r| r.exe.eq_ignore_ascii_case(&g.exe) && !r.exe.is_empty())
                {
                    list.push(g)
                }
            }
            self.game_list = list;
            if !self.busy
                && running.len() == 1
                && !running[0].exe.eq_ignore_ascii_case(&self.settings.exe)
            {
                self.select(&running[0])
            }
        }
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Event::Status(s) => self.status = s,
                Event::Tts(s) => self.phase = s,
                Event::Ocr(ms) => self.ocr_ms = ms,
                Event::Assigned(name, voice) => {
                    self.settings.voice_map.insert(name.clone(), voice.clone());
                    self.persist();
                    self.logs.push(format!("Голос закреплён: {name} → {voice}"));
                }
                Event::Detected(n, t, voice) => {
                    self.live_name = n;
                    self.live_voice = voice;
                    self.live_text = t;
                    self.status = "Диалог распознан".into()
                }
                Event::AudioStart(ms) => self.tts_ms = ms,
                Event::Spoken(ms, line) => {
                    self.spoken += 1;
                    self.logs.push(format!("{} мс · {line}", ms.round() as u32))
                }
                Event::Log(line) => self.logs.push(line),
                Event::Preview(f, t) => {
                    let image = egui::ColorImage::from_rgba_unmultiplied([f.w, f.h], &f.rgba());
                    self.preview =
                        Some(ctx.load_texture("live_preview", image, egui::TextureOptions::LINEAR));
                    self.preview_text = t.clone();
                    self.status = if t.trim().is_empty() {
                        "Текст не найден".into()
                    } else {
                        "OCR реального кадра ✓".into()
                    };
                    if let Some((n, line)) = dialog::split_dialogue(&t, self.settings.name_line) {
                        self.live_name = n;
                        self.live_voice.clear();
                        self.live_text = line;
                    }
                }
                Event::Done => {
                    self.busy = false;
                    self.phase = "Qwen остановлен · память освобождена".into();
                    self.status = "Готово".into();
                    if self.closing {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close)
                    }
                }
            }
        }
        if self.logs.len() > 120 {
            self.logs.drain(..self.logs.len() - 120);
        }
    }
    fn header(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            let (r, response) = ui.allocate_exact_size(
                egui::vec2((ui.available_width() - 155.).max(200.), 56.),
                egui::Sense::drag(),
            );
            if response.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if response.double_clicked() {
                let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
            }
            let paint = ui.painter();
            let icon = egui::Rect::from_min_size(r.min + egui::vec2(4., 4.), egui::vec2(46., 46.));
            paint.rect_filled(icon, 12., ACC);
            paint.text(
                icon.center(),
                Align2::CENTER_CENTER,
                "GV",
                FontId::proportional(21.),
                BG,
            );
            paint.text(
                r.min + egui::vec2(64., 4.),
                Align2::LEFT_TOP,
                "GameVoice Engine",
                FontId::proportional(26.),
                TEXT,
            );
            paint.text(
                r.min + egui::vec2(65., 35.),
                Align2::LEFT_TOP,
                "RUST  /  LOCAL AI  /  CUDA",
                FontId::proportional(11.),
                MUTED,
            );
            if ui.button("—").clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true))
            }
            if ui.button("□").clicked() {
                let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max))
            }
            if ui.button("×").clicked() {
                self.closing = true;
                if self.busy {
                    self.halt()
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close)
                }
            }
        });
    }
    fn rail(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("01  ЗАХВАТ").color(ACC).strong());
                ui.label(RichText::new("›").color(MUTED));
                ui.label(RichText::new("02  OCR").color(ACC).strong());
                ui.label(RichText::new("›").color(MUTED));
                ui.label(RichText::new("03  ПЕРСОНАЖ").color(ACC).strong());
                ui.label(RichText::new("›").color(MUTED));
                ui.label(RichText::new("04  CUDA TTS").color(ACC).strong());
            });
            let (r, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 19.), egui::Sense::hover());
            let t = self.started.elapsed().as_secs_f32();
            for i in 0..48 {
                let x = r.left() + i as f32 * r.width() / 48.;
                let wave = if self.busy {
                    ((t * 5. + i as f32 * 0.29).sin() + 1.) * 0.5
                } else {
                    ((t * 1.6 + i as f32 * 0.19).sin() + 1.) * 0.15
                };
                let h = 2. + wave * 15.;
                let color = if self.busy {
                    C::from_rgb(40, (137. + wave * 80.) as u8, (140. + wave * 45.) as u8)
                } else {
                    C::from_rgb(36, 69, 77)
                };
                ui.painter().line_segment(
                    [
                        egui::pos2(x, r.center().y - h / 2.),
                        egui::pos2(x, r.center().y + h / 2.),
                    ],
                    Stroke::new(3.0_f32, color),
                );
            }
        });
    }
    fn left(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            section(ui, "01", "Игра и захват");
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Найдено: {} · запущено: {}",
                        self.game_list.len(),
                        self.game_list.iter().filter(|g| g.pid != 0).count()
                    ))
                    .color(ACC),
                );
                if ui.button("Обновить").clicked() {
                    installed(self.root.clone(), self.game_tx.clone())
                }
            });
            ui.text_edit_singleline(&mut self.search);
            let mut select = None;
            egui::ComboBox::from_id_salt("game_list")
                .selected_text(&self.game)
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for g in &self.game_list {
                        if !self.search.is_empty()
                            && !g.name.to_lowercase().contains(&self.search.to_lowercase())
                        {
                            continue;
                        }
                        if ui
                            .selectable_label(
                                g.exe == self.settings.exe,
                                format!("{}  [{}]", g.name, g.source),
                            )
                            .clicked()
                        {
                            select = Some(g.clone())
                        }
                    }
                });
            if let Some(g) = select {
                self.select(&g)
            }
            ui.label(RichText::new("Процесс (.exe)").color(MUTED));
            ui.add_enabled(
                !self.busy,
                egui::TextEdit::singleline(&mut self.settings.exe).desired_width(f32::INFINITY),
            );
            self.settings.name_line = self
                .settings
                .exe
                .eq_ignore_ascii_case("Multi Turret Academy.exe");
            ui.separator();
            ui.label(RichText::new("Область диалога · доли игрового окна").strong());
            let mut changed = false;
            ui.horizontal(|ui| {
                for i in 0..4 {
                    ui.vertical(|ui| {
                        ui.label(["X", "Y", "Ширина", "Высота"][i]);
                        changed |= ui
                            .add_enabled(
                                !self.busy,
                                egui::DragValue::new(&mut self.settings.region[i])
                                    .range(0.0..=1.0)
                                    .speed(0.005)
                                    .max_decimals(3),
                            )
                            .changed();
                    });
                }
            });
            if changed {
                self.persist()
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.busy, egui::Button::new("Авто-область"))
                    .clicked()
                {
                    self.settings.region = if self.settings.name_line {
                        MTA
                    } else {
                        DEFAULT
                    };
                    self.persist();
                    self.status = if self.settings.name_line {
                        "Калибровка Многобашенной академии применена"
                    } else {
                        "Область нижних субтитров применена"
                    }
                    .into();
                }
                if ui
                    .add_enabled(!self.busy, egui::Button::new("Снимок + OCR (3 сек.)"))
                    .clicked()
                {
                    engine::preview(
                        self.settings.exe.clone(),
                        self.settings.region,
                        self.tx.clone(),
                    )
                }
            });
        });
        card(ui, |ui| {
            section(ui, "02", "Нейроголоса Qwen");
            ui.label(RichText::new("Новые персонажи получают разные голоса автоматически. Назначения сохраняются по играм.").color(MUTED));
            ui.label("Голос диалога без имени");
            egui::ComboBox::from_id_salt("voice")
                .width(ui.available_width())
                .selected_text(&self.settings.voice)
                .show_ui(ui, |ui| {
                    for (name, _) in tts::VOICES {
                        ui.selectable_value(&mut self.settings.voice, name.into(), name);
                    }
                });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.busy, egui::Button::new("Тест голоса"))
                    .clicked()
                {
                    self.test_voice()
                }
                if ui.button("Сохранить").clicked() {
                    self.persist()
                }
            });
            ui.separator();
            ui.label("Персонаж → голос");
            if self.busy {
                ui.label(
                    RichText::new("Останови озвучку для ручного изменения голоса").color(MUTED),
                );
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.speaker)
                    .hint_text("Имя из субтитров")
                    .desired_width(f32::INFINITY),
            );
            egui::ComboBox::from_id_salt("map")
                .selected_text(&self.mapping)
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (name, _) in tts::VOICES {
                        ui.selectable_value(&mut self.mapping, name.into(), name);
                    }
                });
            if ui
                .add_enabled(!self.busy, egui::Button::new("Назначить"))
                .clicked()
                && !self.speaker.trim().is_empty()
            {
                self.settings
                    .voice_map
                    .insert(dialog::normalize(&self.speaker), self.mapping.clone());
                self.persist()
            }
            for (name, voice) in &self.settings.voice_map {
                ui.label(RichText::new(format!("{name} → {voice}")).color(MUTED));
            }
        });
    }
    fn right(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            section(ui, "03", "Панель управления");
            ui.label(RichText::new("Аудиовыход").strong());
            let mut changed = false;
            ui.add_enabled_ui(!self.busy, |ui| {
                egui::ComboBox::from_id_salt("audio_output")
                    .selected_text(&self.settings.output_device)
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for device in &self.audio_devices {
                            changed |= ui
                                .selectable_value(
                                    &mut self.settings.output_device,
                                    device.clone(),
                                    device,
                                )
                                .changed();
                        }
                    });
            });
            if changed {
                self.persist();
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.busy, egui::Button::new("Проверить звук"))
                    .clicked()
                {
                    self.test_output();
                }
                if ui
                    .add_enabled(!self.busy, egui::Button::new("Обновить устройства"))
                    .clicked()
                {
                    self.audio_devices = audio::devices();
                    self.system_output = audio::default_device();
                }
            });
            ui.label(
                RichText::new(format!("По умолчанию Windows: {}", self.system_output))
                    .color(MUTED)
                    .size(11.),
            );
            ui.label(RichText::new(&self.status).strong().size(17.));
            ui.label(RichText::new(&self.phase).color(ACC));
            ui.horizontal(|ui| {
                let start =
                    egui::Button::new(RichText::new("▶  НАЧАТЬ ОЗВУЧКУ").color(BG).strong())
                        .fill(ACC)
                        .min_size(egui::vec2(230., 42.));
                if ui.add_enabled(!self.busy, start).clicked() {
                    self.start()
                }
                if ui
                    .add_enabled(
                        self.busy,
                        egui::Button::new("■ СТОП").min_size(egui::vec2(92., 42.)),
                    )
                    .clicked()
                {
                    self.halt()
                }
            });
            ui.columns(3, |cs| {
                metric(
                    &mut cs[0],
                    "ЦИКЛ OCR",
                    if self.ocr_ms > 0. {
                        format!("{:0.0} мс", self.ocr_ms)
                    } else {
                        "—".into()
                    },
                );
                metric(
                    &mut cs[1],
                    "ДО ВЫВОДА",
                    if self.tts_ms > 0. {
                        format!("{:0.1} с", self.tts_ms / 1000.)
                    } else {
                        "—".into()
                    },
                );
                metric(&mut cs[2], "ФРАГМЕНТЫ", self.spoken.to_string());
            });
        });
        card(ui, |ui| {
            section(ui, "04", "Текущий диалог");
            if self.live_text.is_empty() {
                ui.label(RichText::new("Ожидание субтитров…").color(MUTED));
            } else {
                ui.label(RichText::new(&self.live_name).size(16.).strong().color(ACC));
                if !self.live_voice.is_empty() {
                    ui.label(RichText::new(format!("Голос: {}", self.live_voice)).color(MUTED));
                }
                ui.label(&self.live_text);
            }
            if let Some(tex) = &self.preview {
                let size = tex.size_vec2();
                let w = ui.available_width();
                ui.add(
                    egui::Image::new(tex)
                        .fit_to_exact_size(egui::vec2(w, (size.y * w / size.x).min(160.))),
                );
                ui.label(RichText::new(&self.preview_text).color(MUTED).size(11.));
            }
        });
        card(ui, |ui| {
            section(ui, "05", "Журнал");
            if ui.button("Очистить").clicked() {
                self.logs.clear()
            }
            egui::ScrollArea::vertical()
                .max_height(190.)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    if self.logs.is_empty() {
                        ui.label(RichText::new("Реплики появятся здесь.").color(MUTED));
                    }
                    for log in &self.logs {
                        ui.label(log);
                        ui.separator();
                    }
                });
        });
    }
}
fn section(ui: &mut egui::Ui, n: &str, title: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(n).color(ACC).strong());
        ui.label(RichText::new(title).size(19.).strong());
    });
}
fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(12.)
        .inner_margin(14.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
    ui.add_space(8.);
}
fn metric(ui: &mut egui::Ui, title: &str, value: String) {
    egui::Frame::new()
        .fill(BG)
        .corner_radius(8.)
        .inner_margin(9.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(value).color(ACC).size(20.).strong());
            ui.label(RichText::new(title).color(MUTED).size(10.));
        });
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.consume(ctx);
        if ctx.input(|i| i.viewport().close_requested()) && self.busy {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing = true;
            self.halt();
        }
        let interval = if self.busy {
            Duration::from_millis(33)
        } else {
            Duration::from_millis(100)
        };
        ctx.request_repaint_after(interval);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(18.))
            .show(ctx, |ui| {
                self.header(ui, ctx);
                ui.add_space(7.);
                self.rail(ui);
                ui.columns(2, |cols| {
                    egui::ScrollArea::vertical()
                        .id_salt("left_scroll")
                        .show(&mut cols[0], |ui| self.left(ui));
                    egui::ScrollArea::vertical()
                        .id_salt("right_scroll")
                        .show(&mut cols[1], |ui| self.right(ui));
                });
            });
    }
}
impl Drop for App {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
fn cli(root: &Path) -> Result<bool, String> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|x| x == "--audio-devices") {
        println!(
            "{}",
            json!({"default":audio::default_device(),"preferred":audio::preferred(),"devices":audio::devices()})
        );
        return Ok(true);
    }
    if args.iter().any(|x| x == "--pipeline-smoke") {
        // Quiet synthetic calibration signal; no game audio, model or system
        // volume changes. Exercise two clips through one explicit endpoint.
        let cfg = settings(&load(root));
        let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = tmp.path().join("quiet-probe.wav");
        let samples = 4800u32;
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + samples * 2).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(24000u32.to_le_bytes());
        wav.extend(48000u32.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend((samples * 2).to_le_bytes());
        for i in 0..samples {
            let fade = (i.min(samples - 1 - i) as f32 / 240.).min(1.);
            let v =
                (0.03 * 32767. * fade * (std::f32::consts::TAU * 520. * i as f32 / 24000.).sin())
                    as i16;
            wav.extend(v.to_le_bytes());
        }
        std::fs::write(&path, wav).map_err(|e| e.to_string())?;
        let t = Instant::now();
        let audio = audio::AudioSession::connect(&cfg.output_device)?;
        println!(
            "SESSION {} opened {} ms",
            audio.device,
            t.elapsed().as_millis()
        );
        for clip in 1..=2 {
            let t = Instant::now();
            let play = audio.file(&path)?;
            let submit = t.elapsed().as_millis();
            let deadline = Instant::now() + Duration::from_secs(3);
            while !play.finished() && play.error().is_none() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            if let Some(e) = play.error() {
                return Err(e.into());
            }
            if !play.finished() {
                return Err("Audio stream did not complete".into());
            }
            println!(
                "CLIP {clip} submitted {submit} ms finished {} ms",
                t.elapsed().as_millis()
            );
        }
        println!("PIPELINE AUDIO COMPLETE");
        return Ok(true);
    }
    if args.iter().any(|x| x == "--audio-test") {
        let name = audio::preferred();
        let playback = audio::Playback::tone(&name)?;
        println!("OUTPUT {}", playback.device);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !playback.finished() && playback.error().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        if let Some(e) = playback.error() {
            return Err(e.to_string());
        }
        if !playback.finished() {
            return Err("Audio stream did not complete".into());
        }
        println!("TEST TONE COMPLETE");
        return Ok(true);
    }
    if args.iter().any(|x| x == "--ocr-live") {
        let s = settings(&load(root));
        let t = Instant::now();
        let frame = platform::capture_game(&s.exe, s.region)?;
        let ocr = platform::Ocr::new("ru")?;
        let text = ocr.read(&frame)?;
        println!(
            "Rust capture+OCR {:0.0}ms: {:?}",
            t.elapsed().as_secs_f32() * 1000.,
            dialog::split_dialogue(&text, s.name_line)
        );
        return Ok(true);
    }
    if args.iter().any(|x| x == "--tts-smoke") {
        let stop = AtomicBool::new(false);
        let mut tts = tts::Tts::new(root);
        println!("READY (lazy model)");
        let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = tmp.path().join("test.wav");
        println!("TTS {}", tts.synthesize("Привет!", "Serena", &path, &stop)?);
        println!(
            "CACHE {}",
            tts.synthesize("Привет!", "Serena", &path, &stop)?
        );
        return Ok(true);
    }
    Ok(false)
}
fn main() -> eframe::Result {
    let root = root();
    match cli(&root) {
        Ok(true) => return Ok(()),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
        _ => {}
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("GameVoice Engine · Rust")
            .with_inner_size([1130., 790.])
            .with_min_inner_size([900., 620.])
            .with_decorations(false),
        ..Default::default()
    };
    eframe::run_native(
        "GameVoice Engine · Rust",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
