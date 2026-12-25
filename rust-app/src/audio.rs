//! Explicit, app-local audio routing. No change to Windows system volume or default device.
use cpal::traits::{DeviceTrait, HostTrait};
use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink, Source};
use std::{fs::File, io::BufReader, path::Path, time::Duration};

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

pub struct Playback {
    _stream: OutputStream,
    sink: Sink,
    pub device: String,
}
impl Playback {
    fn connect(name: &str) -> Result<Self, String> {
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
        let mut stream = OutputStreamBuilder::from_device(d)
            .map_err(|e| e.to_string())?
            .open_stream()
            .map_err(|e| e.to_string())?;
        stream.log_on_drop(false);
        let sink = Sink::connect_new(stream.mixer());
        Ok(Self {
            _stream: stream,
            sink,
            device,
        })
    }
    pub fn file(name: &str, path: &Path) -> Result<Self, String> {
        let audio = Self::connect(name)?;
        let file = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
        let decoder = Decoder::try_from(file).map_err(|e| e.to_string())?;
        audio.sink.append(decoder);
        Ok(audio)
    }
    pub fn tone(name: &str) -> Result<Self, String> {
        let audio = Self::connect(name)?;
        audio.sink.append(
            rodio::source::SineWave::new(520.0)
                .take_duration(Duration::from_millis(650))
                .amplify(0.10),
        );
        Ok(audio)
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
