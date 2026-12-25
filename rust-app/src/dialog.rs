use std::time::{Duration, Instant};
pub fn normalize(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
pub fn split_dialogue(text: &str, name_line: bool) -> Option<(String, String)> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    if name_line {
        // Multi Turret Academy places a coloured speaker name above the dialogue.
        if lines.len() < 2 {
            return None;
        }
        let name = lines[0];
        if name.chars().count() > 45
            || name.contains(['.', '!', '?'])
            || name.chars().any(|c| c.is_ascii_digit())
        {
            return None;
        }
        let raw = lines[1..].join(" ");
        // This named-line layout is the game's dialogue box. Its separate
        // right-hand promotional panel must not be sent to a voice model.
        let lower = raw.to_lowercase();
        let marker = [
            "если вам нравится эта игра",
            "добавляйте в список желаемого",
            "присоединяйтесь к discord",
        ]
        .iter()
        .filter_map(|m| lower.find(m))
        .min();
        let line = marker.map(|i| raw[..i].trim().to_string()).unwrap_or(raw);
        if line.chars().filter(|c| c.is_alphabetic()).count() < 3 {
            return None;
        }
        return Some((name.into(), line));
    }
    let text = lines.join(" ");
    if let Some((name, line)) = text.split_once(':') {
        if name.chars().count() <= 36
            && name.split_whitespace().count() <= 5
            && !name.contains(['.', '!', '?'])
            && !line.trim().is_empty()
        {
            return Some((name.trim().into(), line.trim().into()));
        }
    }
    if text.chars().filter(|c| c.is_alphabetic()).count() < 3 {
        None
    } else {
        Some((String::new(), text))
    }
}
/// Preserve text and punctuation, splitting at sentence boundaries and
/// at word boundaries for unusually long sentences. Short first chunks
/// get to the audio output without waiting for a whole dialogue paragraph.
pub fn speech_chunks(text: &str, limit: usize) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let chars =
            current.chars().count() + usize::from(!current.is_empty()) + word.chars().count();
        if chars > limit && !current.is_empty() {
            result.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
        if current.ends_with(['.', '!', '?', '…', ';']) && current.chars().count() >= 8 {
            result.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        result.push(current)
    }
    result
}
/// Treat small OCR variations as the same visible dialogue, but don't
/// merge short, genuinely distinct phrases.
pub fn same_dialogue(a: &str, b: &str) -> bool {
    if a == b {
        return !a.is_empty();
    }
    let Some((an, at)) = a.split_once(':') else {
        return false;
    };
    let Some((bn, bt)) = b.split_once(':') else {
        return false;
    };
    if an != bn {
        return false;
    }
    let normalize_body = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<Vec<_>>()
    };
    let x = normalize_body(at);
    let y = normalize_body(bt);
    if x == y {
        return !x.is_empty();
    }
    let n = x.len().max(y.len());
    if n < 20 || n > 1200 {
        return false;
    }
    let limit = (n / 25).max(1);
    if x.len().abs_diff(y.len()) > limit {
        return false;
    }
    let mut row: Vec<usize> = (0..=y.len()).collect();
    for (i, c) in x.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, d) in y.iter().enumerate() {
            let tmp = row[j + 1];
            row[j + 1] = (row[j + 1] + 1)
                .min(row[j] + 1)
                .min(prev + usize::from(c != d));
            prev = tmp;
        }
    }
    row[y.len()] <= limit
}
#[derive(Default)]
pub struct Gate {
    candidate: String,
    count: u8,
    last: String,
    blank: Option<Instant>,
}
impl Gate {
    pub fn feed(&mut self, text: &str, name_line: bool, now: Instant) -> Option<(String, String)> {
        let Some((name, line)) = split_dialogue(text, name_line) else {
            if self.blank.is_none() {
                self.blank = Some(now)
            }
            if now.duration_since(self.blank.unwrap()) >= Duration::from_millis(2500) {
                self.last.clear()
            }
            self.candidate.clear();
            self.count = 0;
            return None;
        };
        self.blank = None;
        let key = normalize(&format!("{name}: {line}"));
        if same_dialogue(&key, &self.candidate) {
            self.count = self.count.saturating_add(1)
        } else {
            self.candidate = key.clone();
            self.count = 1
        }
        if self.count >= 2 && !same_dialogue(&key, &self.last) {
            self.last = key;
            Some((name, line))
        } else {
            None
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn named_dialogue() {
        assert_eq!(
            split_dialogue("Комиссар\nПривет, командир!\nКак дела?", true),
            Some(("Комиссар".into(), "Привет, командир! Как дела?".into()))
        );
    }
    #[test]
    fn fuzzy_ocr() {
        assert!(same_dialogue(
            "комиссар: прекрасный товарищ командир",
            "комиссар: прекрасный товарищ комайдир"
        ));
        assert!(!same_dialogue("комиссар: идти", "комиссар: уйти"));
    }
    #[test]
    fn mta_promos_excluded() {
        let (_, t) = split_dialogue(
            "Комиссар\nС возвращением. Если вам нравится эта игра присоединяйтесь к Discord",
            true,
        )
        .unwrap();
        assert_eq!(t, "С возвращением.");
    }
    #[test]
    fn chunk_preserves_text() {
        let t = "С возвращением, товарищ командир. Ученики ждут вас.";
        let c = speech_chunks(t, 80);
        assert_eq!(c.len(), 2);
        assert_eq!(c.join(" "), t);
    }
    #[test]
    fn no_interface() {
        assert!(split_dialogue("Меню", true).is_none());
    }
    #[test]
    fn stable_dedup() {
        let mut g = Gate::default();
        let n = Instant::now();
        assert!(g.feed("Комиссар\nПривет", true, n).is_none());
        assert!(g.feed("Комиссар\nПривет", true, n).is_some());
        assert!(g.feed("Комиссар\nПривет", true, n).is_none());
    }
}
