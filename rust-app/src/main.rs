#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod audio;
mod cache;
mod dialog;
mod engine;
mod platform;
mod speaker;
mod tts;
mod ui;
mod ui_art;
#[cfg(test)]
mod ui_snapshot;

use eframe::egui;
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
fn read_profile(root: &Path) -> std::io::Result<Value> {
    let path = root.join("profiles.local.json");
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(e),
    };
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Профиль повреждён; исходный файл сохранён",
        )
    })?;
    if !v.is_object() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Неверный формат профиля; исходный файл сохранён",
        ));
    }
    Ok(v)
}
fn load(root: &Path) -> Value {
    // Safe display fallback only: save still refuses to overwrite a malformed
    // profile; data must be explicitly recovered before replacement.
    read_profile(root).unwrap_or_else(|_| json!({}))
}
fn atomic_json(root: &Path, target: &Path, value: &Value) -> std::io::Result<()> {
    use std::io::Write;
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    let bytes = serde_json::to_vec_pretty(value)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(target).map_err(|e| e.error)?;
    Ok(())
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
            if r.iter().all(|v| v.is_finite())
                && r[0] >= 0.
                && r[1] >= 0.
                && r[2] >= 0.01
                && r[3] >= 0.01
                && r[0] + r[2] <= 1.0001
                && r[1] + r[3] <= 1.0001
            {
                return r;
            }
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
    if mta && !v["voice_map"].is_object() {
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
    let mut v = read_profile(root)?;
    let target = root.join("profiles.local.json");
    if target.is_file() {
        atomic_json(root, &root.join("profiles.local.json.bak"), &v)?;
    }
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
    atomic_json(root, &target, &v)
}
struct Catalog {
    games: Vec<Game>,
    partial: bool,
}
fn installed(root: PathBuf, tx: mpsc::Sender<Catalog>) {
    std::thread::spawn(move || {
        let mut result = platform::running_games();
        let mut partial = true;
        let data=Command::new("python").args(["-B","-c","import json;from inventory import installed_games;print(json.dumps([{'name':g.name,'exe':g.exe,'source':g.source} for g in installed_games()],ensure_ascii=True))"]).current_dir(root).creation_flags(0x08000000).output();
        if let Ok(out) = data {
            if out.status.success() {
                if let Ok(rows) = serde_json::from_slice::<Vec<Value>>(&out.stdout) {
                    partial = false;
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
        let _ = tx.send(Catalog {
            games: result,
            partial,
        });
    });
}
// Aggregate only GameVoice cache metadata, never read private dialogue keys.
fn cache_stats(root: &Path) -> (usize, u64) {
    let Ok(entries) = std::fs::read_dir(root.join(".gamevoice-cache")) else {
        return (0, 0);
    };
    entries
        .flatten()
        .filter_map(|e| {
            let n = e.file_name();
            let n = n.to_str()?;
            if n.len() != 26 || !n.starts_with("voice-") || !n.ends_with(".gvc") {
                return None;
            }
            let m = std::fs::symlink_metadata(e.path()).ok()?;
            m.is_file().then_some(m.len())
        })
        .fold((0usize, 0u64), |(n, b), x| (n + 1, b.saturating_add(x)))
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Activity {
    Idle,
    Dubbing,
    VoiceTest,
    AudioTest,
    Preview,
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
    activity: Activity,
    failure: Option<String>,
    profile_error: Option<String>,
    closing: bool,
    playback_active: bool,
    cache_entries: usize,
    cache_bytes: u64,
    ui_prefs: ui::UiPrefs,
    logs: Vec<String>,
    live_name: String,
    live_voice: String,
    live_text: String,
    ocr_ms: f32,
    tts_ms: f32,
    spoken: u32,
    game_list: Vec<Game>,
    game_rx: mpsc::Receiver<Catalog>,
    game_tx: mpsc::Sender<Catalog>,
    auto_select: bool,
    scanning: bool,
    partial_catalog: bool,
    search: String,
    speaker: String,
    mapping: String,
    preview: Option<egui::TextureHandle>,
    preview_text: String,
    last_watch: Instant,
    audio_devices: Vec<String>,
    system_output: String,
}
impl App {
    #[cfg(test)]
    fn fixture(root: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let (game_tx, game_rx) = mpsc::channel();
        let game = "Учебная игра".to_string();
        let exe = "Example.exe".to_string();
        let mut voice_map = BTreeMap::new();
        voice_map.insert("комиссар".into(), tts::VOICES[0].0.into());
        Self {
            root, settings: Settings { exe:exe.clone(), region:DEFAULT,voice:tts::VOICES[0].0.into(),voice_map,name_line:false,output_device:"Тестовые наушники".into()},
            game:game.clone(),status:"Диалог распознан".into(),phase:"Воспроизвожу 1/2".into(),
            tx,rx,stop:Arc::new(AtomicBool::new(false)),activity:Activity::Idle,failure:None,profile_error:None,closing:false,playback_active:false,
            cache_entries:12,cache_bytes:3*1024*1024,ui_prefs:ui::UiPrefs::default(),logs:vec!["Тестовая реплика выполнена".into()],
            live_name:"Комиссар".into(),live_voice:tts::VOICES[0].0.into(),live_text:"Привет! Проверяем отображение длинной реплики без захвата экрана и без запуска нейросети.".into(),
            ocr_ms:32.,tts_ms:1200.,spoken:3,
            game_list:vec![Game{name:game,exe,pid:42,source:"Проверка".into()},Game{name:"Другая игра".into(),exe:"Other.exe".into(),pid:0,source:"Steam".into()}],
            game_rx,game_tx,auto_select:true,scanning:false,partial_catalog:false,search:String::new(),speaker:String::new(),mapping:tts::VOICES[0].0.into(),
            preview:None,preview_text:String::new(),last_watch:Instant::now(),
            audio_devices:vec!["Тестовые наушники".into(),"Тестовые динамики".into()],system_output:"Тестовые наушники".into(),
        }
    }

    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let root = root();
        let ui_prefs = ui::UiPrefs::load(&root);
        ui::apply_theme(&cc.egui_ctx, &ui_prefs);
        let loaded = read_profile(&root);
        let profile_error = loaded.as_ref().err().map(|e| e.to_string());
        let data = loaded.unwrap_or_else(|_| json!({}));
        let settings = settings(&data);
        let (tx, rx) = mpsc::channel();
        let (game_tx, game_rx) = mpsc::channel();
        installed(root.clone(), game_tx.clone());
        let (cache_entries, cache_bytes) = cache_stats(&root);
        Self {
            root,
            settings,
            game: data["game"]
                .as_str()
                .unwrap_or("Многобашенная академия")
                .into(),
            status: "Озвучка выключена".into(),
            phase: String::new(),
            tx,
            rx,
            stop: Arc::new(AtomicBool::new(false)),
            activity: Activity::Idle,
            failure: None,
            profile_error,
            closing: false,
            playback_active: false,
            cache_entries,
            cache_bytes,
            ui_prefs,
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
            auto_select: true,
            scanning: true,
            partial_catalog: false,
            search: String::new(),
            speaker: String::new(),
            mapping: tts::VOICES[0].0.into(),
            preview: None,
            preview_text: String::new(),
            last_watch: Instant::now(),
            audio_devices: audio::devices(),
            system_output: audio::default_device(),
        }
    }
    fn persist(&mut self) {
        self.profile_error = save(&self.root, &self.game, &self.settings)
            .err()
            .map(|e| e.to_string());
    }
    fn busy(&self) -> bool {
        self.activity != Activity::Idle
    }
    fn select_manual(&mut self, g: &Game) {
        if !self.busy() && !g.exe.trim().is_empty() {
            self.auto_select = false;
            self.select(g);
        }
    }
    fn follow_running_game(&mut self) {
        if self.busy() || !self.auto_select {
            return;
        }
        let mut running = self.game_list.iter().filter(|g| g.pid != 0);
        if let (Some(game), None) = (running.next(), running.next()) {
            if !game.exe.eq_ignore_ascii_case(&self.settings.exe) {
                self.select(&game.clone());
            }
        }
    }
    fn reset_dialogue(&mut self) {
        self.live_name.clear();
        self.live_voice.clear();
        self.live_text.clear();
        self.ocr_ms = 0.;
        self.tts_ms = 0.;
        self.spoken = 0;
    }
    fn clear_preview(&mut self) {
        self.preview = None;
        self.preview_text.clear();
    }
    fn select(&mut self, g: &Game) {
        if self.busy() || g.exe.trim().is_empty() {
            return;
        }
        if !g.exe.eq_ignore_ascii_case(&self.settings.exe) {
            self.persist();
            if self.profile_error.is_some() {
                return;
            }
            self.reset_dialogue();
            self.clear_preview();
            self.speaker.clear();
            self.status = "Игра выбрана".into();
            self.phase.clear();
            self.failure = None;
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
            if self.settings.name_line && !old["voice_map"].is_object() {
                self.settings
                    .voice_map
                    .entry("товарищ комиссар".into())
                    .or_insert("Serena · женский".into());
            }
        }
        self.game = g.name.clone();
        self.persist()
    }
    fn begin(&mut self, activity: Activity, status: &str) -> bool {
        if self.busy() || self.closing {
            return false;
        }
        self.stop = Arc::new(AtomicBool::new(false));
        self.activity = activity;
        self.failure = None;
        self.status = status.into();
        self.phase.clear();
        self.playback_active = false;
        true
    }
    fn preview_region(&mut self) {
        if self.settings.exe.trim().is_empty()
            || !self.begin(
                Activity::Preview,
                "Переключись в игру. Снимок через 3 секунды",
            )
        {
            return;
        }
        self.clear_preview();
        engine::preview(
            self.settings.exe.clone(),
            self.settings.region,
            self.tx.clone(),
            self.stop.clone(),
        );
    }
    fn start(&mut self) {
        if self.settings.exe.trim().is_empty()
            || !self.begin(Activity::Dubbing, "Переключись в игру")
        {
            return;
        }
        self.persist();
        self.reset_dialogue();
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
    fn test_voice(&mut self, voice: String) {
        if !self.begin(Activity::VoiceTest, &format!("Проверка голоса · {voice}")) {
            return;
        }
        let tx = self.tx.clone();
        let root = self.root.clone();
        let stop = self.stop.clone();
        let output = self.settings.output_device.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<(), String> {
                let _ = tx.send(Event::Tts("Проверка кэша · Qwen при необходимости…".into()));
                let mut tts = tts::Tts::new(&root);
                let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
                let path = tmp.path().join("test.wav");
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
                let _ = tx.send(Event::PlaybackActive(true));
                let _ = tx.send(Event::Tts(format!("Воспроизвожу → {}", playback.device)));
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
                if !playback.finished() {
                    playback.stop();
                    return Err("Истекло время проверки голоса".into());
                }
                Ok(())
            })();
            if let Err(e) = result {
                if !stop.load(Ordering::Acquire) {
                    let _ = tx.send(Event::Failure(format!("Ошибка проверки голоса: {e}")));
                }
            }
            let _ = tx.send(Event::PlaybackActive(false));
            let _ = tx.send(Event::Done);
        });
    }
    fn test_output(&mut self) {
        if !self.begin(Activity::AudioTest, "Проверка звука") {
            return;
        }
        let stop = self.stop.clone();
        let tx = self.tx.clone();
        let output = self.settings.output_device.clone();
        std::thread::spawn(move || {
            match audio::Playback::tone(&output) {
                Ok(p) => {
                    let _ = tx.send(Event::PlaybackActive(true));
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
                        let _ = tx.send(Event::Failure(format!("Ошибка вывода: {e}")));
                    } else if p.finished() {
                        let _ = tx.send(Event::Log(format!(
                            "Тестовый сигнал завершён: {}",
                            p.device
                        )));
                    } else {
                        p.stop();
                        if !stop.load(Ordering::Acquire) {
                            let _ = tx.send(Event::Failure("Истекло время проверки звука".into()));
                        }
                    }
                }
                Err(e) => {
                    let _ = tx.send(Event::Failure(format!("Ошибка вывода: {e}")));
                }
            }
            let _ = tx.send(Event::PlaybackActive(false));
            let _ = tx.send(Event::Done);
        });
    }
    fn consume(&mut self, ctx: &egui::Context) {
        while let Ok(catalog) = self.game_rx.try_recv() {
            self.scanning = false;
            self.partial_catalog = catalog.partial;
            self.game_list = catalog.games;
            self.follow_running_game();
        }
        if self.last_watch.elapsed() > Duration::from_secs(5) {
            self.last_watch = Instant::now();
            (self.cache_entries, self.cache_bytes) = cache_stats(&self.root);
            let mut list = platform::running_games();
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
            self.follow_running_game();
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
                Event::PlaybackActive(active) => self.playback_active = active,
                Event::Spoken(ms, line) => {
                    self.spoken += 1;
                    self.logs.push(format!("{} мс · {line}", ms.round() as u32))
                }
                Event::Log(line) => self.logs.push(line),
                Event::Failure(message) => {
                    self.logs.push(message.clone());
                    self.failure = Some(message);
                }
                Event::Preview(f, t) => {
                    if self.activity != Activity::Preview || self.stop.load(Ordering::Acquire) {
                        continue;
                    }
                    let image = egui::ColorImage::from_rgba_unmultiplied([f.w, f.h], &f.rgba());
                    self.preview =
                        Some(ctx.load_texture("live_preview", image, egui::TextureOptions::LINEAR));
                    self.status = if t.trim().is_empty() {
                        "Текст не найден. Проверь область субтитров.".into()
                    } else {
                        "Текст распознан".into()
                    };
                    self.preview_text = if t.trim().is_empty() {
                        self.status.clone()
                    } else {
                        t
                    };
                }
                Event::Done => {
                    let activity = std::mem::replace(&mut self.activity, Activity::Idle);
                    self.playback_active = false;
                    self.phase.clear();
                    self.status = if let Some(message) = &self.failure {
                        if activity == Activity::Preview {
                            self.preview_text = message.clone();
                        }
                        message.clone()
                    } else if activity == Activity::Dubbing {
                        "Озвучка остановлена".into()
                    } else if self.stop.load(Ordering::Acquire) {
                        "Проверка отменена".into()
                    } else {
                        match activity {
                            Activity::VoiceTest => "Пример голоса воспроизведён".into(),
                            Activity::AudioTest => "Проверка звука завершена".into(),
                            _ => self.status.clone(),
                        }
                    };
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
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.consume(ctx);
        if ctx.input(|i| i.viewport().close_requested()) && self.busy() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing = true;
            self.halt();
        }
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        // Poll mpsc without animating or redrawing at 30Hz while idle.
        let interval =
            if self.playback_active && focused && !minimized && !self.ui_prefs.reduced_motion {
                Duration::from_millis(33)
            } else if self.busy() {
                Duration::from_millis(100)
            } else {
                Duration::from_millis(300)
            };
        ctx.request_repaint_after(interval);
        ui::show(self, ctx);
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
            .with_title(concat!("GameVoice Engine · v", env!("CARGO_PKG_VERSION")))
            .with_inner_size([1180., 810.])
            .with_min_inner_size([580., 460.])
            .with_decorations(false),
        ..Default::default()
    };
    eframe::run_native(
        "GameVoice Engine · Rust",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    #[test]
    fn manual_game_survives_catalog_refresh_and_clears_previous_dialogue() {
        let d = tempfile::tempdir().unwrap();
        let mut app = App::fixture(d.path().into());
        let games = app.game_list.clone();
        app.preview_text = "Старый снимок".into();
        app.select_manual(&games[1]);
        app.game_tx
            .send(Catalog {
                games,
                partial: false,
            })
            .unwrap();
        app.consume(&egui::Context::default());
        assert_eq!(app.settings.exe, "Other.exe");
        assert!(
            app.live_text.is_empty() && app.live_name.is_empty() && app.preview_text.is_empty()
        );
        assert_eq!((app.spoken, app.tts_ms, app.ocr_ms), (0, 0., 0.));
        assert!(app.settings.voice_map.is_empty());
        app.auto_select = true;
        app.follow_running_game();
        assert_eq!(app.settings.exe, "Example.exe");
        assert_eq!(app.settings.voice_map["комиссар"], tts::VOICES[0].0);
    }

    #[test]
    fn tests_and_cancellation_preserve_session_metrics_and_show_failures() {
        let d = tempfile::tempdir().unwrap();
        let mut app = App::fixture(d.path().into());
        let ctx = egui::Context::default();
        for operation in [
            Activity::VoiceTest,
            Activity::AudioTest,
            Activity::Dubbing,
            Activity::Preview,
        ] {
            assert!(app.begin(operation, "Запуск"));
            assert!(!app.begin(Activity::Dubbing, "Лишний запуск"));
            assert!(app.failure.is_none());
            app.tx
                .send(Event::Failure("Диагностика ошибки".into()))
                .unwrap();
            app.tx.send(Event::Done).unwrap();
            app.consume(&ctx);
            assert_eq!(app.status, "Диагностика ошибки");
            assert!(!app.busy() && !app.playback_active);
        }
        assert_eq!(app.preview_text, "Диагностика ошибки");
        assert!(app.begin(Activity::VoiceTest, "Тест"));
        app.halt();
        app.tx.send(Event::Done).unwrap();
        app.consume(&ctx);
        assert_eq!(app.status, "Проверка отменена");
        assert_eq!((app.spoken, app.tts_ms, app.ocr_ms), (3, 1200., 32.));
    }

    #[test]
    fn preview_locks_game_and_discards_late_frame_after_cancel() {
        let d = tempfile::tempdir().unwrap();
        let mut app = App::fixture(d.path().into());
        assert!(app.begin(Activity::Preview, "Снимок"));
        app.select_manual(&app.game_list[1].clone());
        assert_eq!(app.settings.exe, "Example.exe");
        app.halt();
        app.tx
            .send(Event::Preview(
                platform::Frame {
                    w: 1,
                    h: 1,
                    bgra: vec![0; 4],
                },
                "Старая игра".into(),
            ))
            .unwrap();
        app.tx.send(Event::Done).unwrap();
        app.consume(&egui::Context::default());
        assert!(app.preview.is_none() && app.preview_text.is_empty() && !app.busy());
    }

    #[test]
    fn unusable_regions_fall_back_to_safe_bounds() {
        for bad in [
            json!(["NaN", 0.5, 0.2, 0.2]),
            json!([0.75, 0.5, 0.6, 0.3]),
            json!([0., 0., 0., 1.]),
        ] {
            assert_eq!(region(&bad, DEFAULT), DEFAULT);
        }
        assert_eq!(
            region(&json!(["0.02", 0.5, 0.5, 0.5]), DEFAULT),
            [0.02, 0.5, 0.5, 0.5]
        );
    }

    fn fixture() -> Settings {
        Settings {
            exe: "Test.exe".into(),
            region: [0.1, 0.2, 0.3, 0.4],
            voice: tts::VOICES[0].0.into(),
            voice_map: BTreeMap::new(),
            name_line: false,
            output_device: "Fixture audio".into(),
        }
    }
    #[test]
    fn explicit_reset_of_default_character_survives_reload() {
        let temp = tempfile::tempdir().unwrap();
        let init = json!({"exe":"Multi Turret Academy.exe","output_device":"Fixture"});
        let mut cfg = settings(&init);
        assert!(cfg.voice_map.contains_key("товарищ комиссар"));
        cfg.voice_map.remove("товарищ комиссар");
        save(temp.path(), "Fixture", &cfg).unwrap();
        let restored = settings(&read_profile(temp.path()).unwrap());
        assert!(!restored.voice_map.contains_key("товарищ комиссар"));
    }
    #[test]
    fn malformed_profile_not_overwritten() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("profiles.local.json");
        std::fs::write(&file, b"{invalid").unwrap();
        assert!(save(temp.path(), "Game", &fixture()).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"{invalid");
        assert!(!temp.path().join("profiles.local.json.bak").exists());
    }
    #[test]
    fn valid_profile_backup_preserves_unknown_fields_and_voices() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("profiles.local.json");
        let prior = json!({"game":"First", "extra":{"keep":true}, "voice_map":{"character":"Serena · женский"}});
        std::fs::write(&file, serde_json::to_vec(&prior).unwrap()).unwrap();
        let mut cfg = fixture();
        cfg.voice_map
            .insert("character".into(), "Serena · женский".into());
        save(temp.path(), "Second", &cfg).unwrap();
        let current = read_profile(temp.path()).unwrap();
        assert_eq!(current["game"], "Second");
        assert_eq!(current["extra"]["keep"], true);
        assert_eq!(current["voice_map"]["character"], "Serena · женский");
        let backup: Value = serde_json::from_slice(
            &std::fs::read(temp.path().join("profiles.local.json.bak")).unwrap(),
        )
        .unwrap();
        assert_eq!(backup, prior);
    }
}
