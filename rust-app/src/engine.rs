use crate::{
    audio::Playback,
    dialog::{self, Gate},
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
    pub output_device: String,
}
pub enum Event {
    Status(String),
    Tts(String),
    Ocr(f32),
    Assigned(String, String),
    Detected(String, String, String),
    Spoken(f32, String),
    Log(String),
    Preview(Frame, String),
    Done,
}
struct Job {
    name: String,
    voice: String,
    text: String,
    at: Instant,
    key: String,
}

#[derive(Default)]
struct Scene {
    active: bool,
    key: String,
    // A changed line is accepted only after the stable-text gate.
    observed: String,
}
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Decision {
    Play,
    Wait,
    Skip,
}
fn decision(scene: &Scene, key: &str) -> Decision {
    if !scene.active {
        return Decision::Wait;
    }
    if scene.key.is_empty() {
        return Decision::Wait;
    }
    if !dialog::same_dialogue(&scene.key, key) {
        return Decision::Skip;
    }
    if !dialog::same_dialogue(&scene.observed, key) {
        return Decision::Wait;
    }
    Decision::Play
}

// Reserve each unused preset for a distinct, recognized character first.
fn resolve_voice(
    map: &mut BTreeMap<String, String>,
    name: &str,
    fallback: &str,
    previous: &str,
) -> (String, bool) {
    let name = dialog::normalize(name);
    if name.is_empty() {
        return (fallback.into(), false);
    }
    if let Some(voice) = map.get(&name) {
        if crate::tts::VOICES.iter().any(|(label, _)| *label == voice) {
            return (voice.clone(), false);
        }
    }
    let count = |label: &str| map.values().filter(|v| v.as_str() == label).count();
    let chosen = crate::tts::VOICES
        .iter()
        .min_by_key(|(label, _)| (count(label), *label == previous))
        .unwrap()
        .0
        .to_string();
    map.insert(name, chosen.clone());
    (chosen, true)
}

pub fn start(root: PathBuf, settings: Settings, tx: mpsc::Sender<Event>, stop: Arc<AtomicBool>) {
    thread::spawn(move || {
        let pending = Arc::new(Mutex::new(None::<Job>));
        let scene = Arc::new(Mutex::new(Scene::default()));
        let speech = {
            let tx = tx.clone();
            let stop = stop.clone();
            let pending = pending.clone();
            let scene = scene.clone();
            let settings = settings.clone();
            thread::spawn(move || {
                let mut tts = Tts::new(&root);
                let tmp = match tempfile::tempdir() {
                    Ok(x) => x,
                    Err(e) => {
                        let _ = tx.send(Event::Log(e.to_string()));
                        stop.store(true, Ordering::Release);
                        return;
                    }
                };
                let mut i = 0u32;
                while !stop.load(Ordering::Acquire) {
                    let job = pending.lock().unwrap().take();
                    let Some(job) = job else {
                        thread::sleep(Duration::from_millis(60));
                        continue;
                    };
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    // Capture the assigned voice once, for every chunk of this job.
                    let voice = &job.voice;
                    let chunks = dialog::speech_chunks(&job.text, 80);
                    let total = chunks.len();
                    'parts: for (part, chunk) in chunks.into_iter().enumerate() {
                        if stop.load(Ordering::Acquire)
                            || decision(&scene.lock().unwrap(), &job.key) == Decision::Skip
                        {
                            break 'parts;
                        }
                        let part_at = Instant::now();
                        let _ = tx.send(Event::Tts(format!(
                            "Кэш / генерация {}/{} · {voice}",
                            part + 1,
                            total
                        )));
                        i += 1;
                        let path = tmp.path().join(format!("line-{i}.wav"));
                        match tts.synthesize(&chunk, voice_id(voice), &path, &stop) {
                            Ok(res) => {
                                if stop.load(Ordering::Acquire) {
                                    break;
                                }
                                let _ = tx
                                    .send(Event::Tts("WAV готов · проверка игрового окна…".into()));
                                let until = Instant::now() + Duration::from_secs(45);
                                let mut waiting = false;
                                let ready = loop {
                                    if stop.load(Ordering::Acquire) || Instant::now() >= until {
                                        break false;
                                    }
                                    let state =
                                        if platform::foreground_game(&settings.exe).is_none() {
                                            Decision::Wait
                                        } else {
                                            decision(&scene.lock().unwrap(), &job.key)
                                        };
                                    match state {
                                        Decision::Play => break true,
                                        Decision::Skip => {
                                            let _ = tx.send(Event::Log(
                                            "Диалог изменился — предыдущая реплика не проиграна."
                                                .into(),
                                        ));
                                            break false;
                                        }
                                        Decision::Wait => {
                                            if !waiting {
                                                let _ = tx.send(Event::Tts(
                                                    "Звук готов — вернись к игровому диалогу"
                                                        .into(),
                                                ));
                                                waiting = true
                                            }
                                        }
                                    }
                                    thread::sleep(Duration::from_millis(100));
                                };
                                if !ready {
                                    let _ = std::fs::remove_file(&path);
                                    break 'parts;
                                }
                                // Play directly to the chosen endpoint; don't silently use a virtual cable.
                                let playback = match Playback::file(&settings.output_device, &path)
                                {
                                    Ok(p) => p,
                                    Err(e) => {
                                        let _ =
                                            tx.send(Event::Log(format!("Ошибка аудиовыхода: {e}")));
                                        let _ = tx.send(Event::Tts(
                                            "Не удалось открыть выбранное устройство".into(),
                                        ));
                                        let _ = std::fs::remove_file(&path);
                                        break 'parts;
                                    }
                                };
                                let latency = if part == 0 { job.at } else { part_at }
                                    .elapsed()
                                    .as_secs_f32()
                                    * 1000.0;
                                let _ = tx.send(Event::Tts(format!(
                                    "Воспроизвожу → {}",
                                    playback.device
                                )));
                                let mut paused = false;
                                let mut completed = false;
                                let deadline = Instant::now() + Duration::from_secs(90);
                                loop {
                                    if stop.load(Ordering::Acquire) || Instant::now() >= deadline {
                                        playback.stop();
                                        break;
                                    }
                                    if playback.finished() {
                                        completed = true;
                                        break;
                                    }
                                    let state =
                                        if platform::foreground_game(&settings.exe).is_none() {
                                            Decision::Wait
                                        } else {
                                            decision(&scene.lock().unwrap(), &job.key)
                                        };
                                    match state {
                                        Decision::Skip => {
                                            playback.stop();
                                            break;
                                        }
                                        Decision::Wait => {
                                            if !paused {
                                                playback.pause();
                                                paused = true;
                                                let _ = tx.send(Event::Tts(
                                                    "Пауза · вернись в игру".into(),
                                                ));
                                            }
                                        }
                                        Decision::Play => {
                                            if paused {
                                                playback.resume();
                                                paused = false;
                                                let _ = tx.send(Event::Tts(format!(
                                                    "Воспроизвожу → {}",
                                                    playback.device
                                                )));
                                            }
                                        }
                                    }
                                    thread::sleep(Duration::from_millis(80));
                                }
                                if completed {
                                    let _ = tx.send(Event::Spoken(
                                        latency,
                                        format!(
                                            "{} · {} · {}",
                                            if job.name.is_empty() {
                                                "Диалог"
                                            } else {
                                                &job.name
                                            },
                                            voice,
                                            chunk
                                        ),
                                    ));
                                    let _ = tx.send(Event::Tts(format!(
                                        "Воспроизведение завершено · {} мс{}",
                                        res.get("ms").and_then(|x| x.as_u64()).unwrap_or(0),
                                        if res.get("cache").and_then(|x| x.as_bool()) == Some(true)
                                        {
                                            if res.get("cache_source").and_then(|x| x.as_str())
                                                == Some("disk")
                                            {
                                                " · кэш диска"
                                            } else {
                                                " · кэш RAM"
                                            }
                                        } else {
                                            ""
                                        }
                                    )));
                                } else if !stop.load(Ordering::Acquire) {
                                    let _=tx.send(Event::Log("Воспроизведение прервано: диалог сменился или окно было недоступно.".into()));
                                }
                                drop(playback);
                                let _ = std::fs::remove_file(&path);
                                if !completed {
                                    break 'parts;
                                }
                            }
                            Err(e) => {
                                if !stop.load(Ordering::Acquire) {
                                    let _ = tx.send(Event::Log(format!("Qwen: {e}")));
                                    let _ = tx.send(Event::Tts(format!("Ошибка синтеза: {e}")));
                                }
                                stop.store(true, Ordering::Release);
                                break;
                            }
                        }
                    }
                }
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
        let mut voice_map = settings.voice_map.clone();
        let mut previous_voice = String::new();
        let mut last_bytes = Vec::<u8>::new();
        let mut last_text = String::new();
        let mut waiting = false;
        while !stop.load(Ordering::Acquire) {
            if platform::foreground_game(&settings.exe).is_none() {
                if !waiting {
                    let _ = tx.send(Event::Status(format!("Ожидаю окно {}", settings.exe)));
                    waiting = true;
                    let mut state = scene.lock().unwrap();
                    state.active = false;
                    state.observed.clear();
                    last_bytes.clear();
                }
                thread::sleep(Duration::from_millis(160));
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
                    let now = Instant::now();
                    let observed = dialog::split_dialogue(&last_text, settings.name_line)
                        .map(|(name, line)| dialog::normalize(&format!("{name}: {line}")))
                        .unwrap_or_default();
                    let accepted = gate.feed(&last_text, settings.name_line, now);
                    {
                        let mut state = scene.lock().unwrap();
                        state.active = true;
                        state.observed = observed;
                        if let Some((name, text)) = accepted.as_ref() {
                            state.key = dialog::normalize(&format!("{name}: {text}"));
                        }
                    }
                    if let Some((name, text)) = accepted {
                        let key = dialog::normalize(&format!("{name}: {text}"));
                        let (voice, assigned) =
                            resolve_voice(&mut voice_map, &name, &settings.voice, &previous_voice);
                        previous_voice = voice.clone();
                        if assigned {
                            let _ =
                                tx.send(Event::Assigned(dialog::normalize(&name), voice.clone()));
                        }
                        let _ = tx.send(Event::Detected(name.clone(), text.clone(), voice.clone()));
                        *pending.lock().unwrap() = Some(Job {
                            name,
                            voice,
                            text,
                            at: t,
                            key,
                        });
                    }
                }
                Err(e) => {
                    scene.lock().unwrap().active = false;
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
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_distinct_voice_assignments() {
        let mut map = BTreeMap::new();
        let fallback = crate::tts::VOICES[0].0;
        map.insert("комиссар".into(), fallback.into());
        let (a, added) = resolve_voice(&mut map, " Комиссар ", fallback, "");
        assert!(!added);
        let (b, added) = resolve_voice(&mut map, "Механик", fallback, &a);
        assert!(added);
        assert_ne!(a, b);
        assert_eq!(
            resolve_voice(&mut map, "  МЕХАНИК ", fallback, &a),
            (b.clone(), false)
        );
        // A restart loads the persisted map; never reassign known speakers.
        let mut restored: BTreeMap<String, String> =
            serde_json::from_str(&serde_json::to_string(&map).unwrap()).unwrap();
        assert_eq!(resolve_voice(&mut restored, "Комиссар", fallback, &b).0, a);
        assert_eq!(
            resolve_voice(&mut restored, "", fallback, &b),
            (fallback.into(), false)
        );
    }
    #[test]
    fn waits_for_game_not_drops() {
        let key = "комиссар: привет товарищ командир";
        let mut s = Scene {
            key: key.into(),
            observed: key.into(),
            active: false,
        };
        assert_eq!(decision(&s, key), Decision::Wait);
        s.active = true;
        assert_eq!(decision(&s, key), Decision::Play);
    }
    #[test]
    fn stops_if_new_dialogue() {
        let s = Scene {
            active: true,
            key: "имя: второй новый текст".into(),
            observed: "имя: второй новый текст".into(),
        };
        assert_eq!(decision(&s, "имя: старый текст"), Decision::Skip);
    }
}
