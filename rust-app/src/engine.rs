use crate::{
    audio::AudioSession,
    dialog::{self, Gate},
    platform::{self, Frame, Ocr},
    speaker,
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
    AudioStart(f32),
    PlaybackActive(bool),
    Spoken(f32, String),
    Log(String),
    Failure(String),
    Preview(Frame, String),
    Done,
}
struct Job {
    id: u64,
    name: String,
    voice: String,
    text: String,
    at: Instant,
    key: String,
}

#[derive(Default)]
struct Scene {
    id: u64,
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
fn decision(scene: &Scene, id: u64, key: &str) -> Decision {
    if scene.id != id {
        return Decision::Skip;
    }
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
    dialogue: &str,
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
    let hint = speaker::infer(&name, dialogue);
    let count = |label: &str| map.values().filter(|v| v.as_str() == label).count();
    let chosen = crate::tts::VOICES
        .iter()
        .filter(|(label, _)| speaker::matches_voice(label, hint.gender()))
        .min_by_key(|(label, _)| (count(label), *label == previous))
        .unwrap()
        .0
        .to_string();
    map.insert(name, chosen.clone());
    (chosen, true)
}

struct ReadyPart {
    id: u64,
    key: String,
    name: String,
    voice: String,
    text: String,
    index: usize,
    total: usize,
    detected_at: Instant,
    started_at: Instant,
    path: PathBuf,
    result: serde_json::Value,
}
impl Drop for ReadyPart {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
fn invalidate(scene: &Mutex<Scene>, id: u64) {
    let mut scene = scene.lock().unwrap();
    // Never invalidate a more recent dialogue.
    if scene.id == id {
        scene.id = scene.id.wrapping_add(1);
    }
}
fn stale(scene: &Mutex<Scene>, part_id: u64) -> bool {
    scene.lock().unwrap().id != part_id
}
fn game_decision(scene: &Mutex<Scene>, exe: &str, part: &ReadyPart) -> Decision {
    let d = decision(&scene.lock().unwrap(), part.id, &part.key);
    if d == Decision::Skip {
        return d;
    }
    if platform::foreground_game(exe).is_none() {
        Decision::Wait
    } else {
        d
    }
}
// Rendezvous channel: the producer can synthesize one fragment while the
// consumer is playing the previous one, but cannot accumulate a backlog.
fn handoff(
    sender: &mpsc::SyncSender<ReadyPart>,
    mut part: ReadyPart,
    scene: &Mutex<Scene>,
    stop: &AtomicBool,
) -> bool {
    loop {
        if stop.load(Ordering::Acquire) || stale(scene, part.id) {
            return false;
        }
        match sender.try_send(part) {
            Ok(()) => return true,
            Err(mpsc::TrySendError::Full(p)) => part = p,
            Err(mpsc::TrySendError::Disconnected(_)) => return false,
        }
        thread::sleep(Duration::from_millis(15));
    }
}

pub fn start(root: PathBuf, settings: Settings, tx: mpsc::Sender<Event>, stop: Arc<AtomicBool>) {
    thread::spawn(move || {
        let tmp = match tempfile::tempdir() {
            Ok(x) => x,
            Err(e) => {
                let _ = tx.send(Event::Failure(format!(
                    "Не удалось создать временную папку: {e}"
                )));
                stop.store(true, Ordering::Release);
                let _ = tx.send(Event::Done);
                return;
            }
        };
        let pending = Arc::new(Mutex::new(None::<Job>));
        let scene = Arc::new(Mutex::new(Scene::default()));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<ReadyPart>(0);
        let speech = {
            let tx = tx.clone();
            let stop = stop.clone();
            let pending = pending.clone();
            let scene = scene.clone();
            let tmp_path = tmp.path().to_path_buf();
            thread::spawn(move || {
                let mut tts = Tts::new(&root);
                let mut serial = 0u64;
                while !stop.load(Ordering::Acquire) {
                    let job = pending.lock().unwrap().take();
                    let Some(job) = job else {
                        thread::sleep(Duration::from_millis(25));
                        continue;
                    };
                    let chunks = dialog::speech_chunks(&job.text, 80);
                    let total = chunks.len();
                    for (index, text) in chunks.into_iter().enumerate() {
                        if stop.load(Ordering::Acquire) || stale(&scene, job.id) {
                            break;
                        }
                        // Same voice for all pieces. Do not overwrite the audio
                        // player's status while preparing the next piece.
                        if index == 0 {
                            let _ =
                                tx.send(Event::Tts(format!("Подготовка реплики · {}", job.voice)));
                        }
                        let started_at = Instant::now();
                        serial = serial.wrapping_add(1);
                        let path = tmp_path.join(format!("line-{serial}.wav"));
                        let result = match tts.synthesize(&text, voice_id(&job.voice), &path, &stop)
                        {
                            Ok(result) => result,
                            Err(e) => {
                                let _ = std::fs::remove_file(&path);
                                if !stop.load(Ordering::Acquire) {
                                    let _ = tx.send(Event::Failure(format!("Ошибка синтеза: {e}")));
                                }
                                stop.store(true, Ordering::Release);
                                break;
                            }
                        };
                        let part = ReadyPart {
                            id: job.id,
                            key: job.key.clone(),
                            name: job.name.clone(),
                            voice: job.voice.clone(),
                            text,
                            index,
                            total,
                            detected_at: job.at,
                            started_at,
                            path,
                            result,
                        };
                        // The model call may complete after the player advances.
                        // Valid synthesis can be cached but stale audio never enters output.
                        if !handoff(&ready_tx, part, &scene, &stop) {
                            break;
                        }
                    }
                }
            })
        };
        let playback = {
            let tx = tx.clone();
            let stop = stop.clone();
            let scene = scene.clone();
            let exe = settings.exe.clone();
            let output = settings.output_device.clone();
            thread::spawn(move || {
                let mut session = None::<AudioSession>;
                let mut last_end = None::<(u64, Instant)>;
                while !stop.load(Ordering::Acquire) {
                    let part = match ready_rx.recv_timeout(Duration::from_millis(40)) {
                        Ok(part) => part,
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    let until = Instant::now() + Duration::from_secs(45);
                    let mut waiting = false;
                    let ready = loop {
                        if stop.load(Ordering::Acquire) || Instant::now() >= until {
                            break false;
                        }
                        match game_decision(&scene, &exe, &part) {
                            Decision::Play => break true,
                            Decision::Skip => break false,
                            Decision::Wait => {
                                if !waiting {
                                    let _ = tx.send(Event::Tts(
                                        "Звук готов — вернись к игровому диалогу".into(),
                                    ));
                                    waiting = true;
                                }
                            }
                        }
                        thread::sleep(Duration::from_millis(50));
                    };
                    if !ready {
                        invalidate(&scene, part.id);
                        continue;
                    }
                    // Connect once (on this audio thread) and reuse the endpoint.
                    // On an error retry only the same configured endpoint on a new line.
                    if session.is_none() {
                        match AudioSession::connect(&output) {
                            Ok(s) => session = Some(s),
                            Err(e) => {
                                let _ = tx.send(Event::Log(format!("Ошибка аудиовыхода: {e}")));
                                let _ =
                                    tx.send(Event::Tts(format!("Аудиоустройство недоступно: {e}")));
                                invalidate(&scene, part.id);
                                continue;
                            }
                        }
                    }
                    // Audio opening can race a focus switch. Wait for the same
                    // dialogue rather than invalidating on a temporary focus loss.
                    let ready = loop {
                        if stop.load(Ordering::Acquire) || Instant::now() >= until {
                            break false;
                        }
                        match game_decision(&scene, &exe, &part) {
                            Decision::Play => break true,
                            Decision::Skip => break false,
                            Decision::Wait => thread::sleep(Duration::from_millis(40)),
                        }
                    };
                    if !ready {
                        invalidate(&scene, part.id);
                        continue;
                    }
                    let play = match session.as_ref().unwrap().file(&part.path) {
                        Ok(p) => p,
                        Err(e) => {
                            let _ = tx.send(Event::Log(format!("Ошибка вывода: {e}")));
                            session = None;
                            invalidate(&scene, part.id);
                            continue;
                        }
                    };
                    let now = Instant::now();
                    let latency = now
                        .duration_since(if part.index == 0 {
                            part.detected_at
                        } else {
                            part.started_at
                        })
                        .as_secs_f32()
                        * 1000.;
                    if part.index == 0 {
                        let _ = tx.send(Event::AudioStart(latency));
                    } else if let Some((id, ended)) = last_end {
                        if id == part.id {
                            let gap = now.duration_since(ended).as_millis();
                            let _ = tx.send(Event::Log(format!("Пауза между частями: {gap} мс")));
                        }
                    }
                    let _ = tx.send(Event::Tts(format!(
                        "Воспроизвожу {}/{} → {}",
                        part.index + 1,
                        part.total,
                        play.device
                    )));
                    let _ = tx.send(Event::PlaybackActive(true));
                    let mut paused = false;
                    let mut completed = false;
                    let mut device_failed = false;
                    let deadline = Instant::now() + Duration::from_secs(90);
                    loop {
                        if stop.load(Ordering::Acquire) || Instant::now() >= deadline {
                            play.stop();
                            break;
                        }
                        if let Some(error) = play.error() {
                            let _ =
                                tx.send(Event::Log(format!("Аудиоустройство отключено: {error}")));
                            let _ = tx.send(Event::Tts(
                                "Аудиовыход недоступен · жду следующую реплику".into(),
                            ));
                            device_failed = true;
                            play.stop();
                            break;
                        }
                        // Check identity before completion so even a rapid scene
                        // advance is never recorded as a successful old playback.
                        match game_decision(&scene, &exe, &part) {
                            Decision::Skip => {
                                play.stop();
                                break;
                            }
                            Decision::Wait => {
                                if !paused {
                                    play.pause();
                                    paused = true;
                                    let _ = tx.send(Event::PlaybackActive(false));
                                    let _ = tx.send(Event::Tts("Пауза · вернись в игру".into()));
                                }
                            }
                            Decision::Play => {
                                if paused {
                                    play.resume();
                                    paused = false;
                                    let _ = tx.send(Event::PlaybackActive(true));
                                    let _ = tx.send(Event::Tts(format!(
                                        "Воспроизвожу → {}",
                                        play.device
                                    )));
                                }
                            }
                        }
                        if play.finished() {
                            completed = true;
                            break;
                        }
                        thread::sleep(Duration::from_millis(35));
                    }
                    let _ = tx.send(Event::PlaybackActive(false));
                    if completed {
                        last_end = Some((part.id, Instant::now()));
                        let _ = tx.send(Event::Spoken(
                            latency,
                            format!(
                                "{} · {} · {}",
                                if part.name.is_empty() {
                                    "Диалог"
                                } else {
                                    &part.name
                                },
                                part.voice,
                                part.text
                            ),
                        ));
                        let source = match part.result.get("cache_source").and_then(|v| v.as_str())
                        {
                            Some("disk") => " · кэш диска",
                            Some("ram") => " · кэш RAM",
                            _ => "",
                        };
                        let ms = part.result.get("ms").and_then(|v| v.as_u64()).unwrap_or(0);
                        let _ = tx.send(Event::Tts(format!(
                            "Готово {}/{} · {} мс{}",
                            part.index + 1,
                            part.total,
                            ms,
                            source
                        )));
                    } else {
                        invalidate(&scene, part.id);
                        if !stop.load(Ordering::Acquire) {
                            let _ = tx.send(Event::Log(
                                "Реплика прервана: сцена изменилась или окно недоступно.".into(),
                            ));
                        }
                    }
                    // Release the decoder before ReadyPart removes the WAV.
                    drop(play);
                    if device_failed {
                        session = None;
                    }
                }
            })
        };
        let ocr = match Ocr::new("ru") {
            Ok(x) => x,
            Err(e) => {
                let _ = tx.send(Event::Failure(format!("Ошибка запуска OCR: {e}")));
                stop.store(true, Ordering::Release);
                let _ = speech.join();
                let _ = playback.join();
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
                                let mut state = scene.lock().unwrap();
                                state.active = false;
                                state.observed.clear();
                                drop(state);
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
                    let scene_id = {
                        let mut state = scene.lock().unwrap();
                        state.active = true;
                        state.observed = observed;
                        if let Some((name, text)) = accepted.as_ref() {
                            state.id = state.id.wrapping_add(1);
                            state.key = dialog::normalize(&format!("{name}: {text}"));
                        }
                        state.id
                    };
                    if let Some((name, text)) = accepted {
                        let key = dialog::normalize(&format!("{name}: {text}"));
                        let (voice, assigned) = resolve_voice(
                            &mut voice_map,
                            &name,
                            &text,
                            &settings.voice,
                            &previous_voice,
                        );
                        previous_voice = voice.clone();
                        if assigned {
                            let hint = speaker::infer(&name, &text);
                            let _ = tx.send(Event::Log(format!(
                                "Автоподбор: {name} → {voice} ({})",
                                hint.explanation()
                            )));
                            let _ =
                                tx.send(Event::Assigned(dialog::normalize(&name), voice.clone()));
                        }
                        let _ = tx.send(Event::Detected(name.clone(), text.clone(), voice.clone()));
                        *pending.lock().unwrap() = Some(Job {
                            id: scene_id,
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
        let _ = playback.join();
        let _ = tx.send(Event::Done);
    });
}
pub fn preview(exe: String, region: [f32; 4], tx: mpsc::Sender<Event>, stop: Arc<AtomicBool>) {
    thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !stop.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(50));
        }
        if stop.load(Ordering::Acquire) {
            let _ = tx.send(Event::Done);
            return;
        }
        let _ = tx.send(Event::Status("Распознаю субтитры…".into()));
        let result = platform::capture_game(&exe, region).and_then(|frame| {
            let ocr = Ocr::new("ru")?;
            let text = ocr.read(&frame)?;
            Ok((frame, text))
        });
        if !stop.load(Ordering::Acquire) {
            let _ = tx.send(match result {
                Ok((f, t)) => Event::Preview(f, t),
                Err(e) => Event::Failure(format!("Снимок не получен: {e}")),
            });
        }
        let _ = tx.send(Event::Done);
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_preview_completes_without_capturing() {
        let (tx, rx) = mpsc::channel();
        preview(
            "AbsentFixture.exe".into(),
            crate::DEFAULT,
            tx,
            Arc::new(AtomicBool::new(true)),
        );
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(2)),
            Ok(Event::Done)
        ));
    }

    #[test]
    fn stable_distinct_voice_assignments() {
        let mut map = BTreeMap::new();
        let fallback = crate::tts::VOICES[0].0;
        map.insert("комиссар".into(), fallback.into());
        let (a, added) = resolve_voice(&mut map, " Комиссар ", "", fallback, "");
        assert!(!added);
        let (b, added) = resolve_voice(&mut map, "Механик", "", fallback, &a);
        assert!(added);
        assert_ne!(a, b);
        assert_eq!(
            resolve_voice(&mut map, "  МЕХАНИК ", "", fallback, &a),
            (b.clone(), false)
        );
        // A restart loads the persisted map; never reassign known speakers.
        let mut restored: BTreeMap<String, String> =
            serde_json::from_str(&serde_json::to_string(&map).unwrap()).unwrap();
        assert_eq!(
            resolve_voice(&mut restored, "Комиссар", "", fallback, &b).0,
            a
        );
        assert_eq!(
            resolve_voice(&mut restored, "", "", fallback, &b),
            (fallback.into(), false)
        );
    }
    #[test]
    fn gender_aware_assignments_are_stable_and_manual_overrides_win() {
        use speaker::{matches_voice, Gender};
        let mut map = BTreeMap::new();
        let fallback = crate::tts::VOICES[0].0;
        let (male, _) = resolve_voice(&mut map, "Иван", "", fallback, "");
        assert!(matches_voice(&male, Gender::Male));
        let (female, _) = resolve_voice(&mut map, "Анна", "", fallback, &male);
        assert!(matches_voice(&female, Gender::Female));
        let (unknown, _) = resolve_voice(&mut map, "Tiger II", "Привет!", fallback, &female);
        assert!(matches_voice(&unknown, Gender::Female));
        assert_ne!(unknown, female);
        let (context, _) = resolve_voice(&mut map, "Саша", "Я был готов.", fallback, &unknown);
        assert!(matches_voice(&context, Gender::Male));
        assert_eq!(
            resolve_voice(&mut map, "Саша", "Я была готова.", fallback, &male),
            (context, false)
        );
        map.insert("иван".into(), fallback.into());
        assert_eq!(
            resolve_voice(&mut map, "Иван", "Я готов.", fallback, ""),
            (fallback.into(), false)
        );
    }
    #[test]
    fn exhausting_female_voices_does_not_assign_a_male_voice() {
        let mut map = BTreeMap::new();
        let fallback = crate::tts::VOICES[0].0;
        for i in 0..10 {
            let (voice, _) = resolve_voice(&mut map, &format!("Персонаж {i}"), "", fallback, "");
            assert!(speaker::matches_voice(&voice, speaker::Gender::Female));
        }
    }
    #[test]
    fn waits_for_game_not_drops() {
        let key = "комиссар: привет товарищ командир";
        let mut s = Scene {
            id: 1,
            key: key.into(),
            observed: key.into(),
            active: false,
        };
        assert_eq!(decision(&s, 1, key), Decision::Wait);
        s.active = true;
        assert_eq!(decision(&s, 1, key), Decision::Play);
    }
    #[test]
    fn stops_if_new_dialogue() {
        let s = Scene {
            id: 2,
            active: true,
            key: "имя: второй новый текст".into(),
            observed: "имя: второй новый текст".into(),
        };
        assert_eq!(decision(&s, 1, "имя: старый текст"), Decision::Skip);
    }
    #[test]
    fn same_text_new_occurrence_does_not_play_old_audio() {
        let key = "имя: одинаковая реплика";
        let state = Mutex::new(Scene {
            id: 11,
            active: true,
            key: key.into(),
            observed: key.into(),
        });
        assert_eq!(decision(&state.lock().unwrap(), 10, key), Decision::Skip);
        assert_eq!(decision(&state.lock().unwrap(), 11, key), Decision::Play);
        invalidate(&state, 10);
        assert_eq!(state.lock().unwrap().id, 11);
        invalidate(&state, 11);
        assert_eq!(decision(&state.lock().unwrap(), 11, key), Decision::Skip);
    }
    fn fixture_part(id: u64, path: PathBuf) -> ReadyPart {
        ReadyPart {
            id,
            key: "имя: тест".into(),
            name: "Имя".into(),
            voice: "Serena".into(),
            text: "Тест".into(),
            index: 0,
            total: 1,
            detected_at: Instant::now(),
            started_at: Instant::now(),
            path,
            result: serde_json::json!({}),
        }
    }
    #[test]
    fn stale_handoff_drops_temp_file_without_delivering() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("old.wav");
        std::fs::write(&path, b"fixture").unwrap();
        let state = Mutex::new(Scene {
            id: 2,
            ..Scene::default()
        });
        let (tx, rx) = mpsc::sync_channel(0);
        let stop = AtomicBool::new(false);
        assert!(!handoff(&tx, fixture_part(1, path.clone()), &state, &stop));
        assert!(!path.exists());
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn handoff_order_and_drop() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("ready.wav");
        std::fs::write(&path, b"fixture").unwrap();
        let state = Mutex::new(Scene {
            id: 1,
            ..Scene::default()
        });
        let (tx, rx) = mpsc::sync_channel(0);
        let stop = AtomicBool::new(false);
        thread::scope(|scope| {
            let p = path.clone();
            scope.spawn(|| {
                assert!(handoff(&tx, fixture_part(1, p), &state, &stop));
            });
            let part = rx.recv_timeout(Duration::from_secs(1)).unwrap();
            assert_eq!(part.text, "Тест");
            assert!(path.exists());
            drop(part);
        });
        assert!(!path.exists());
    }
}
