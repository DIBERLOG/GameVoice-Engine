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
struct Worker {
    child: Child,
    stdin: ChildStdin,
    rx: mpsc::Receiver<Value>,
}
impl Worker {
    pub fn spawn(root: &Path, stop: &AtomicBool) -> Result<(Self, Value), String> {
        let local = std::fs::read_to_string(root.join("tts.local.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).ok());
        let mut command;
        if let Some(cfg) = local {
            let py = cfg
                .get("python")
                .and_then(Value::as_str)
                .ok_or("Укажите Python в tts.local.json")?;
            let torch = cfg
                .get("torch_site")
                .and_then(Value::as_str)
                .ok_or("Укажите CUDA torch_site")?;
            let model = model_path().ok_or("Модель Qwen не найдена в локальном кэше")?;
            command = Command::new(py);
            command
                .arg("-B")
                .arg(root.join("gpu_worker.py"))
                .arg("--torch-site")
                .arg(torch)
                .arg("--model")
                .arg(model);
        } else {
            // Portable fallback invokes the original installed Voicebox backend only.
            command = Command::new("python");
            command.arg("-B").arg(root.join("tts_bridge.py"));
        }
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
        let limited: String = text.chars().take(600).collect();
        let request = json!({"op":"tts","text":limited,"voice":voice,"path":path});
        writeln!(self.stdin, "{}", request).map_err(|e| e.to_string())?;
        self.stdin.flush().map_err(|e| e.to_string())?;
        let result = self.response(stop, Duration::from_secs(70))?;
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
    worker: Option<Worker>,
    disk: Option<crate::cache::DiskCache>,
    cache: VecDeque<(String, Vec<u8>)>,
}
impl Tts {
    pub fn new(root: &Path) -> Self {
        // Only persist known pinned Qwen snapshots. Unversioned portable
        // Voicebox backends retain session RAM caching.
        let disk = if root.join("tts.local.json").is_file() {
            model_path().and_then(|model| {
                model.file_name().map(|name| {
                    crate::cache::DiskCache::new(
                        root.join(".gamevoice-cache"),
                        format!("qwen-1.7b-ru-seeded-v1:{}", name.to_string_lossy()),
                    )
                })
            })
        } else {
            None
        };
        Self {
            root: root.into(),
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
        let limited: String = text.chars().take(600).collect();
        let key = format!("{voice}\0{limited}");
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
            self.worker = Some(Worker::spawn(&self.root, stop)?.0);
        }
        let mut result = self
            .worker
            .as_mut()
            .unwrap()
            .synthesize(&limited, voice, path, stop)?;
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
