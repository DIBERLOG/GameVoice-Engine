use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    io::Write,
    path::PathBuf,
    time::SystemTime,
};

const MAX_ENTRY: usize = 8 * 1024 * 1024;
const MAX_TOTAL: u64 = 128 * 1024 * 1024;
const MAX_FILES: usize = 512;

pub fn valid_wav(data: &[u8]) -> bool {
    data.len() >= 44
        && &data[..4] == b"RIFF"
        && &data[8..12] == b"WAVE"
        && u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize + 8 == data.len()
}

pub struct DiskCache {
    dir: PathBuf,
    namespace: String,
}
impl DiskCache {
    pub fn new(dir: PathBuf, namespace: String) -> Self {
        Self { dir, namespace }
    }
    fn key(&self, key: &str) -> (String, PathBuf) {
        let full = format!("{}\0{}", self.namespace, key);
        let mut hash = DefaultHasher::new();
        full.hash(&mut hash);
        let file = self.dir.join(format!("voice-{:016x}.gvc", hash.finish()));
        (full, file)
    }
    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        let (key, file) = self.key(key);
        let meta = fs::symlink_metadata(&file).ok()?;
        if !meta.is_file() || meta.len() > (MAX_ENTRY + 8192) as u64 {
            return None;
        }
        let data = fs::read(file).ok()?;
        let n = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
        let end = n.checked_add(4)?;
        if data.get(4..end)? != key.as_bytes() {
            return None;
        }
        let wav = data.get(end..)?;
        if valid_wav(wav) {
            Some(wav.to_vec())
        } else {
            None
        }
    }
    pub fn put(&self, key: &str, wav: &[u8]) {
        if wav.len() >= MAX_ENTRY || !valid_wav(wav) {
            return;
        }
        let (key, file) = self.key(key);
        if key.len() > 8192 || fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let Ok(mut temp) = tempfile::NamedTempFile::new_in(&self.dir) else {
            return;
        };
        if temp.write_all(&(key.len() as u32).to_le_bytes()).is_err()
            || temp.write_all(key.as_bytes()).is_err()
            || temp.write_all(wav).is_err()
        {
            return;
        }
        if temp.persist(&file).is_err() {
            return;
        }
        self.prune();
    }
    fn prune(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut files: Vec<_> = entries
            .flatten()
            .filter_map(|e| {
                let n = e.file_name();
                let n = n.to_str()?;
                if !n.starts_with("voice-") || !n.ends_with(".gvc") || n.len() != 26 {
                    return None;
                }
                let m = fs::symlink_metadata(e.path()).ok()?;
                if !m.is_file() {
                    return None;
                }
                Some((
                    m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    m.len(),
                    e.path(),
                ))
            })
            .collect();
        files.sort_by_key(|f| f.0);
        let mut bytes = files.iter().map(|f| f.1).sum::<u64>();
        let mut count = files.len();
        for (_, size, path) in files {
            if bytes <= MAX_TOTAL && count <= MAX_FILES {
                break;
            }
            if fs::remove_file(path).is_ok() {
                bytes = bytes.saturating_sub(size);
                count -= 1;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn wav() -> Vec<u8> {
        let mut v = vec![0; 44];
        v[..4].copy_from_slice(b"RIFF");
        v[4..8].copy_from_slice(&36u32.to_le_bytes());
        v[8..12].copy_from_slice(b"WAVE");
        v
    }
    #[test]
    fn survives_reopen_and_distinguishes_voices_and_model() {
        let tmp = tempfile::tempdir().unwrap();
        let c = DiskCache::new(tmp.path().into(), "model-a".into());
        c.put("Serena\0Привет", &wav());
        drop(c);
        let c = DiskCache::new(tmp.path().into(), "model-a".into());
        assert_eq!(c.get("Serena\0Привет"), Some(wav()));
        assert!(c.get("Vivian\0Привет").is_none());
        assert!(c.get("Serena\0Пока").is_none());
        let other = DiskCache::new(tmp.path().into(), "model-b".into());
        assert!(other.get("Serena\0Привет").is_none());
    }
    #[test]
    fn corrupt_entry_is_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let c = DiskCache::new(tmp.path().into(), "model".into());
        c.put("Serena", &wav());
        let (_, file) = c.key("Serena");
        fs::write(file, b"bad").unwrap();
        assert!(c.get("Serena").is_none());
    }
}
