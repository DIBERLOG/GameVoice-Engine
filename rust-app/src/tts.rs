use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub const VOICES: [(&str, &str); 9] = [
    ("Serena · женский", "Serena"),
    ("Vivian · женский", "Vivian"),
    ("Ono Anna · женский", "Ono_Anna"),
    ("Sohee · женский", "Sohee"),
    ("Ryan · мужской", "Ryan"),
    ("Dylan · мужской", "Dylan"),
    ("Aiden · мужской", "Aiden"),
    ("Eric · мужской", "Eric"),
    ("Uncle Fu · мужской", "Uncle_Fu"),
];
pub fn voice_id(label: &str) -> &str {
    VOICES
        .iter()
        .find(|(name, _)| *name == label)
        .map(|(_, id)| *id)
        .unwrap_or("Serena")
}
pub fn model_path() -> Option<PathBuf> {
    let cache = std::env::var_os("HF_HUB_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HF_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default())
                        .join(".cache/huggingface")
                })
                .join("hub")
        });
    let dirs =
        std::fs::read_dir(cache.join("models--Qwen--Qwen3-TTS-12Hz-1.7B-CustomVoice/snapshots"))
            .ok()?;
    dirs.flatten().map(|e| e.path()).find(|p| {
        p.join("model.safetensors").is_file()
            && p.join("speech_tokenizer/model.safetensors").is_file()
            && p.join("config.json").is_file()
    })
}
enum Backend {
    Voicebox,
    Cuda {
        python: String,
        torch_site: String,
        model: PathBuf,
    },
}

impl Backend {
    fn resolve(
        root: &Path,
        locate_model: impl FnOnce() -> Option<PathBuf>,
    ) -> Result<Self, String> {
        let local = match std::fs::read_to_string(root.join("tts.local.json")) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::Voicebox),
            Err(_) => {
                return Err(
                    "Не удалось прочитать tts.local.json: проверьте доступ и кодировку UTF-8"
                        .into(),
                )
            }
        };
        let cfg: Value =
            serde_json::from_str(local.trim_start_matches('\u{feff}')).map_err(|e| {
                format!(
                    "Некорректный JSON в tts.local.json: строка {}, столбец {}",
                    e.line(),
                    e.column()
                )
            })?;
        let field = |key: &str| {
            cfg.get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("Укажите непустое поле {key} в tts.local.json"))
        };
        Ok(Self::Cuda {
            python: field("python")?,
            torch_site: field("torch_site")?,
            model: locate_model().ok_or("Модель Qwen не найдена в локальном кэше")?,
        })
    }

    fn cache_namespace(&self) -> Option<String> {
        match self {
            Self::Cuda { model, .. } => model
                .file_name()
                .map(|name| format!("qwen-1.7b-ru-complete-v2:{}", name.to_string_lossy())),
            Self::Voicebox => None,
        }
    }
}

struct Worker {
    child: Child,
    stdin: ChildStdin,
    rx: mpsc::Receiver<Value>,
}
impl Worker {
    fn spawn(root: &Path, backend: &Backend, stop: &AtomicBool) -> Result<(Self, Value), String> {
        let mut command = match backend {
            Backend::Cuda {
                python,
                torch_site,
                model,
            } => {
                let mut cmd = Command::new(python);
                cmd.arg("-B")
                    .arg(root.join("gpu_worker.py"))
                    .arg("--torch-site")
                    .arg(torch_site)
                    .arg("--model")
                    .arg(model);
                cmd
            }
            Backend::Voicebox => {
                let mut cmd = Command::new("python");
                cmd.arg("-B").arg(root.join("tts_bridge.py"));
                cmd
            }
        };
        let mut child = command
            .current_dir(root)
            .env("HF_HUB_OFFLINE", "1")
            .env("TRANSFORMERS_OFFLINE", "1")
            .env("HF_HUB_DISABLE_TELEMETRY", "1")
            .env("DO_NOT_TRACK", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let stdin = child.stdin.take().ok_or("No worker stdin")?;
        let stdout = child.stdout.take().ok_or("No worker stdout")?;
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    if v.get("ok").is_some() && tx.send(v).is_err() {
                        break;
                    }
                }
            }
        });
        let mut engine = Self { child, stdin, rx };
        let result = engine.response(stop, Duration::from_secs(100))?;
        Ok((engine, result))
    }
    fn response(&mut self, stop: &AtomicBool, timeout: Duration) -> Result<Value, String> {
        let start = Instant::now();
        loop {
            if stop.load(Ordering::Acquire) {
                return Err("Остановлено".into());
            }
            if start.elapsed() > timeout {
                return Err("Таймаут синтеза Qwen".into());
            }
            match self.rx.recv_timeout(Duration::from_millis(150)) {
                Ok(v) => {
                    if v.get("ok").and_then(Value::as_bool) == Some(true) {
                        return Ok(v);
                    } else {
                        return Err(v
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("TTS error")
                            .into());
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("Процесс Qwen завершился".into())
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
    pub fn synthesize(
        &mut self,
        text: &str,
        voice: &str,
        path: &Path,
        stop: &AtomicBool,
    ) -> Result<Value, String> {
        if text.chars().count() > 600 {
            return Err("Реплика превышает допустимую длину; текст не обрезан".into());
        }
        let request = json!({"op":"tts","text":text,"voice":voice,"path":path});
        writeln!(self.stdin, "{}", request).map_err(|e| e.to_string())?;
        self.stdin.flush().map_err(|e| e.to_string())?;
        let result = self.response(stop, Duration::from_secs(150))?;
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        if !crate::cache::valid_wav(&data) {
            return Err("Некорректный WAV".into());
        }
        Ok(result)
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            // The configured GPU worker has no subprocesses; portable Voicebox
            // bridge uses --parent-pid, and receives a graceful quit request.
            let _ = writeln!(self.stdin, "{{\"op\":\"quit\"}}");
            let _ = self.stdin.flush();
            for _ in 0..15 {
                if self.child.try_wait().ok().flatten().is_some() {
                    return;
                }
                thread::sleep(Duration::from_millis(100));
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub struct Tts {
    root: PathBuf,
    backend: Result<Backend, String>,
    worker: Option<Worker>,
    disk: Option<crate::cache::DiskCache>,
    cache: VecDeque<(String, Vec<u8>)>,
}
impl Tts {
    pub fn new(root: &Path) -> Self {
        Self::with_backend(root, Backend::resolve(root, model_path))
    }
    fn with_backend(root: &Path, backend: Result<Backend, String>) -> Self {
        // Only the worker's pinned Qwen snapshot may persist synthesized speech.
        let disk = backend
            .as_ref()
            .ok()
            .and_then(Backend::cache_namespace)
            .map(|ns| crate::cache::DiskCache::new(root.join(".gamevoice-cache"), ns));
        Self {
            root: root.into(),
            backend,
            worker: None,
            disk,
            cache: VecDeque::new(),
        }
    }
    pub fn synthesize(
        &mut self,
        text: &str,
        voice: &str,
        path: &Path,
        stop: &AtomicBool,
    ) -> Result<Value, String> {
        if stop.load(Ordering::Acquire) {
            return Err("Остановлено".into());
        }
        let backend = self.backend.as_ref().map_err(Clone::clone)?;
        if text.chars().count() > 600 {
            return Err("Реплика превышает допустимую длину; текст не обрезан".into());
        }
        let key = format!("{voice}\0{text}");
        if let Some(i) = self.cache.iter().position(|(k, _)| k == &key) {
            let item = self.cache.remove(i).unwrap();
            std::fs::write(path, &item.1).map_err(|e| e.to_string())?;
            self.cache.push_back(item);
            return Ok(json!({"ok":true,"ms":0,"cache":true,"cache_source":"ram","voice":voice}));
        }
        let start = Instant::now();
        if let Some(data) = self.disk.as_ref().and_then(|disk| disk.get(&key)) {
            std::fs::write(path, &data).map_err(|e| e.to_string())?;
            return Ok(
                json!({"ok":true,"ms":start.elapsed().as_millis() as u64,"cache":true,"cache_source":"disk","voice":voice}),
            );
        }
        if self.worker.is_none() {
            self.worker = Some(Worker::spawn(&self.root, backend, stop)?.0);
        }
        let mut result = self
            .worker
            .as_mut()
            .unwrap()
            .synthesize(text, voice, path, stop)?;
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        if let Some(disk) = &self.disk {
            disk.put(&key, &data);
        }
        if data.len() < 8 * 1024 * 1024 {
            self.cache.push_back((key, data));
            while self.cache.len() > 32
                || self.cache.iter().map(|(_, v)| v.len()).sum::<usize>() > 24 * 1024 * 1024
            {
                self.cache.pop_front();
            }
        }
        result["voice"] = json!(voice);
        Ok(result)
    }
}

#[cfg(test)]
mod backend_tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn only_absent_config_selects_portable_without_disk_cache() {
        let root = tempdir().unwrap();
        let backend =
            Backend::resolve(root.path(), || panic!("portable must not resolve CUDA")).unwrap();
        assert!(matches!(backend, Backend::Voicebox));
        assert!(backend.cache_namespace().is_none());
    }

    #[test]
    fn malformed_or_unreadable_config_does_not_fall_back_or_use_cache() {
        let root = tempdir().unwrap();
        let config = root.path().join("tts.local.json");
        for bad in [
            br#"{"broken":"private_value""#.as_slice(),
            b"null",
            b"[]",
            b"{}",
            br#"{"python":"p","torch_site":" "}"#,
            &[0xff, 0xff],
        ] {
            fs::write(&config, bad).unwrap();
            let mut tts = Tts::new(root.path());
            assert!(tts.disk.is_none());
            let output = root.path().join("unexpected.wav");
            let err = tts
                .synthesize("text", "Serena", &output, &AtomicBool::new(false))
                .unwrap_err();
            assert!(err.contains("tts.local.json") && !err.contains("private_value"));
            assert!(tts.worker.is_none() && !output.exists());
        }
    }

    #[test]
    fn direct_config_pins_model_and_reuses_current_cache_keys() {
        let root = tempdir().unwrap();
        fs::write(
            root.path().join("tts.local.json"),
            "\u{feff}{\"python\":\"test-python\",\"torch_site\":\"test-torch\"}",
        )
        .unwrap();
        assert!(Backend::resolve(root.path(), || None).is_err());
        let snapshot = root.path().join("snapshot-abc");
        let backend = Backend::resolve(root.path(), || Some(snapshot.clone())).unwrap();
        assert!(
            matches!(&backend, Backend::Cuda { python, torch_site, model } if python == "test-python" && torch_site == "test-torch" && model == &snapshot)
        );
        let cache = crate::cache::DiskCache::new(
            root.path().join(".gamevoice-cache"),
            "qwen-1.7b-ru-complete-v2:snapshot-abc".to_string(),
        );
        let mut wav = [0; 44];
        wav[..4].copy_from_slice(b"RIFF");
        wav[4..8].copy_from_slice(&36u32.to_le_bytes());
        wav[8..12].copy_from_slice(b"WAVE");
        let legacy = crate::cache::DiskCache::new(
            root.path().join(".gamevoice-cache"),
            "qwen-1.7b-ru-seeded-v1:snapshot-abc".to_string(),
        );
        legacy.put("Vivian\0legacy", &wav);
        assert!(cache.get("Vivian\0legacy").is_none());
        cache.put("Vivian\0hello", &wav);
        let mut tts = Tts::with_backend(root.path(), Ok(backend));
        fs::write(root.path().join("tts.local.json"), "{").unwrap(); // current session remains pinned
        let output = root.path().join("cached.wav");
        let result = tts
            .synthesize("hello", "Vivian", &output, &AtomicBool::new(false))
            .unwrap();
        assert_eq!(result["cache_source"], "disk");
        assert_eq!(fs::read(output).unwrap(), wav);
        assert!(tts.worker.is_none());
    }
}
