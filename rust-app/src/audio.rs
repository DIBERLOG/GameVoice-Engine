//! Explicit, app-local audio routing. No change to Windows system volume or default device.
use cpal::traits::{DeviceTrait, HostTrait};
use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink, Source};
use std::{
    fs::File,
    io::BufReader,
    path::Path,
    sync::{Arc, OnceLock},
    time::Duration,
};

pub fn devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut output = vec!["Системное устройство по умолчанию".into()];
    if let Ok(devices) = host.output_devices() {
        for d in devices {
            if let Ok(name) = d.name() {
                if !output.contains(&name) {
                    output.push(name)
                }
            }
        }
    }
    output
}
pub fn default_device() -> String {
    cpal::default_host()
        .default_output_device()
        .and_then(|d| d.name().ok())
        .unwrap_or("Не определено".into())
}
pub fn preferred() -> String {
    devices()
        .into_iter()
        .find(|x| x.to_lowercase().contains("jbl quantum350"))
        .unwrap_or_else(|| "Системное устройство по умолчанию".into())
}

/// One output stream for a dubbing run. Keep it alive while its clips play.
pub struct AudioSession {
    stream: OutputStream,
    failure: Arc<OnceLock<String>>,
    pub device: String,
}

pub struct Playback {
    // Drop the sink before the owned standalone session (if any).
    sink: Sink,
    failure: Arc<OnceLock<String>>,
    pub device: String,
    _session: Option<AudioSession>,
}

impl AudioSession {
    pub fn connect(name: &str) -> Result<Self, String> {
        let host = cpal::default_host();
        let is_default = name.is_empty() || name == "Системное устройство по умолчанию";
        let d = if is_default {
            host.default_output_device()
                .ok_or("Windows не имеет устройства воспроизведения")?
        } else {
            host.output_devices()
                .map_err(|e| e.to_string())?
                .find(|d| d.name().ok().as_deref() == Some(name))
                .ok_or_else(|| format!("Устройство недоступно: {name}"))?
        };
        let device = d.name().map_err(|e| e.to_string())?;
        // Never silently fall back to another output if the user's device fails.
        let failure = Arc::new(OnceLock::new());
        let callback_failure = Arc::clone(&failure);
        let mut stream = OutputStreamBuilder::from_device(d)
            .map_err(|e| e.to_string())?
            .with_error_callback(move |e| {
                let _ = callback_failure.set(e.to_string());
            })
            .open_stream()
            .map_err(|e| e.to_string())?;
        stream.log_on_drop(false);
        Ok(Self {
            stream,
            failure,
            device,
        })
    }

    fn playback(&self) -> Result<Playback, String> {
        if let Some(error) = self.failure.get() {
            return Err(format!("{}: {error}", self.device));
        }
        Ok(Playback {
            sink: Sink::connect_new(self.stream.mixer()),
            failure: Arc::clone(&self.failure),
            device: self.device.clone(),
            _session: None,
        })
    }

    pub fn file(&self, path: &Path) -> Result<Playback, String> {
        let file = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
        let decoder = Decoder::try_from(file).map_err(|e| e.to_string())?;
        let audio = self.playback()?;
        audio.sink.append(decoder);
        Ok(audio)
    }
}

impl Playback {
    pub fn file(name: &str, path: &Path) -> Result<Self, String> {
        let session = AudioSession::connect(name)?;
        let mut audio = session.file(path)?;
        audio._session = Some(session);
        Ok(audio)
    }

    pub fn tone(name: &str) -> Result<Self, String> {
        let session = AudioSession::connect(name)?;
        let mut audio = session.playback()?;
        audio.sink.append(
            rodio::source::SineWave::new(520.0)
                .take_duration(Duration::from_millis(650))
                .amplify(0.10),
        );
        audio._session = Some(session);
        Ok(audio)
    }

    /// The backend can fail asynchronously, e.g. if wireless headphones disconnect.
    pub fn error(&self) -> Option<&str> {
        self.failure.get().map(String::as_str)
    }

    pub fn finished(&self) -> bool {
        self.sink.empty()
    }
    pub fn stop(&self) {
        self.sink.stop()
    }
    pub fn pause(&self) {
        self.sink.pause()
    }
    pub fn resume(&self) {
        self.sink.play()
    }
}
