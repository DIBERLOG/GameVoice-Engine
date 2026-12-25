use crate::{
    dialog::Gate,
    platform::{self, Frame, Ocr},
    tts::{voice_id, Tts},
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
#[derive(Clone)]
pub struct Settings {
    pub exe: String,
    pub region: [f32; 4],
    pub voice: String,
    pub voice_map: BTreeMap<String, String>,
    pub name_line: bool,
}
pub enum Event {
    Status(String),
    Tts(String),
    Ocr(f32),
    Detected(String, String),
    Spoken(f32, String),
    Log(String),
    Preview(Frame, String),
    Done,
}
struct Job {
    name: String,
    text: String,
    at: Instant,
    key: String,
}
pub fn start(root: PathBuf, settings: Settings, tx: mpsc::Sender<Event>, stop: Arc<AtomicBool>) {
    thread::spawn(move || {
        let pending = Arc::new(Mutex::new(None::<Job>));
        let current = Arc::new(Mutex::new(String::new()));
        let playing = Arc::new(AtomicBool::new(false));
        let speech = {
            let tx = tx.clone();
            let stop = stop.clone();
            let pending = pending.clone();
            let current = current.clone();
            let settings = settings.clone();
            let playing = playing.clone();
            thread::spawn(move || {
                let mut tts = None::<Tts>;
                let tmp = match tempfile::tempdir() {
                    Ok(x) => x,
                    Err(e) => {
                        let _ = tx.send(Event::Log(e.to_string()));
                        return;
                    }
                };
                let mut i = 0u32;
                while !stop.load(Ordering::Acquire) {
                    let job = pending.lock().unwrap().take();
                    let Some(job) = job else {
                        thread::sleep(Duration::from_millis(75));
                        continue;
                    };
                    if tts.is_none() {
                        let _ = tx.send(Event::Tts("Загрузка модели Qwen…".into()));
                        match Tts::spawn(&root, &stop) {
                            Ok((worker, ready)) => {
                                let _ = tx.send(Event::Tts(format!(
                                    "Готово · {}",
                                    ready
                                        .get("gpu")
                                        .and_then(|g| g.as_str())
                                        .unwrap_or("Qwen local")
                                )));
                                tts = Some(worker);
                            }
                            Err(e) => {
                                if !stop.load(Ordering::Acquire) {
                                    let _ = tx.send(Event::Log(format!("TTS: {e}")));
                                }
                                stop.store(true, Ordering::Release);
                                break;
                            }
                        }
                    }
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let voice = settings
                        .voice_map
                        .get(&job.name.to_lowercase())
                        .unwrap_or(&settings.voice);
                    let _ = tx.send(Event::Tts(format!("Синтез · {voice}")));
                    i += 1;
                    let path = tmp.path().join(format!("line-{i}.wav"));
                    match tts
                        .as_mut()
                        .unwrap()
                        .synthesize(&job.text, voice_id(voice), &path, &stop)
                    {
                        Ok(res) => {
                            if stop.load(Ordering::Acquire) {
                                break;
                            }
                            if platform::foreground_game(&settings.exe).is_none()
                                || *current.lock().unwrap() != job.key
                            {
                                let _ = tx.send(Event::Log(
                                    "Реплика изменилась: устаревший звук пропущен.".into(),
                                ));
                                continue;
                            }
                            if let Err(e) = platform::play(&path) {
                                let _ = tx.send(Event::Log(e));
                                continue;
                            }
                            playing.store(true, Ordering::Release);
                            let metric = job.at.elapsed().as_secs_f32() * 1000.;
                            let _ = tx.send(Event::Spoken(
                                metric,
                                format!(
                                    "{} · {}",
                                    if job.name.is_empty() {
                                        "Диалог"
                                    } else {
                                        &job.name
                                    },
                                    job.text
                                ),
                            ));
                            let _ = tx.send(Event::Tts(format!(
                                "Озвучено · {} мс{}",
                                res.get("ms").and_then(|x| x.as_u64()).unwrap_or(0),
                                if res.get("cache").and_then(|x| x.as_bool()) == Some(true) {
                                    " · кэш"
                                } else {
                                    ""
                                }
                            )));
                        }
                        Err(e) => {
                            if !stop.load(Ordering::Acquire) {
                                let _ = tx.send(Event::Log(format!("Qwen: {e}")));
                            }
                            stop.store(true, Ordering::Release);
                            break;
                        }
                    }
                }
                platform::stop_sound();
                drop(tts);
            })
        };
        let ocr = match Ocr::new("ru") {
            Ok(x) => x,
            Err(e) => {
                let _ = tx.send(Event::Log(format!("OCR: {e}")));
                stop.store(true, Ordering::Release);
                let _ = speech.join();
                let _ = tx.send(Event::Done);
                return;
            }
        };
        let mut gate = Gate::default();
        let mut last_bytes = Vec::<u8>::new();
        let mut last_text = String::new();
        let mut waiting = false;
        while !stop.load(Ordering::Acquire) {
            if platform::foreground_game(&settings.exe).is_none() {
                if playing.swap(false, Ordering::AcqRel) {
                    platform::stop_sound()
                }
                if !waiting {
                    let _ = tx.send(Event::Status(format!("Ожидаю окно {}", settings.exe)));
                    waiting = true;
                    *current.lock().unwrap() = String::new();
                    *pending.lock().unwrap() = None;
                    gate = Gate::default();
                    last_bytes.clear();
                }
                thread::sleep(Duration::from_millis(200));
                continue;
            }
            if waiting {
                let _ = tx.send(Event::Status("Захват и OCR активны".into()));
                waiting = false
            }
            let t = Instant::now();
            match platform::capture_game(&settings.exe, settings.region) {
                Ok(frame) => {
                    if last_bytes != frame.bgra {
                        match ocr.read(&frame) {
                            Ok(s) => {
                                last_text = s;
                                last_bytes = frame.bgra
                            }
                            Err(e) => {
                                let _ = tx.send(Event::Log(format!("OCR: {e}")));
                                thread::sleep(Duration::from_millis(300));
                                continue;
                            }
                        }
                    }
                    let _ = tx.send(Event::Ocr(t.elapsed().as_secs_f32() * 1000.));
                    if let Some((name, line)) =
                        crate::dialog::split_dialogue(&last_text, settings.name_line)
                    {
                        *current.lock().unwrap() =
                            crate::dialog::normalize(&format!("{name}: {line}"));
                    } else {
                        current.lock().unwrap().clear()
                    }
                    if let Some((name, text)) =
                        gate.feed(&last_text, settings.name_line, Instant::now())
                    {
                        let key = crate::dialog::normalize(&format!("{name}: {text}"));
                        let _ = tx.send(Event::Detected(name.clone(), text.clone()));
                        *pending.lock().unwrap() = Some(Job {
                            name,
                            text,
                            at: t,
                            key,
                        });
                    }
                }
                Err(e) => {
                    let _ = tx.send(Event::Status(e));
                }
            }
            for _ in 0..5 {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                thread::sleep(Duration::from_millis(40));
            }
        }
        stop.store(true, Ordering::Release);
        platform::stop_sound();
        let _ = speech.join();
        let _ = tx.send(Event::Done);
    });
}
pub fn preview(exe: String, region: [f32; 4], tx: mpsc::Sender<Event>) {
    thread::spawn(move || {
        let _ = tx.send(Event::Status(
            "Переключись в игру: снимок через 3 секунды".into(),
        ));
        thread::sleep(Duration::from_secs(3));
        match platform::capture_game(&exe, region).and_then(|frame| {
            let ocr = Ocr::new("ru")?;
            let text = ocr.read(&frame)?;
            Ok((frame, text))
        }) {
            Ok((f, t)) => {
                let _ = tx.send(Event::Preview(f, t));
            }
            Err(e) => {
                let _ = tx.send(Event::Status(e));
            }
        }
    });
}
