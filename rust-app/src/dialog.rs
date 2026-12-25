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
        let line = lines[1..].join(" ");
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
        if key == self.candidate {
            self.count = self.count.saturating_add(1)
        } else {
            self.candidate = key.clone();
            self.count = 1
        }
        if self.count >= 2 && key != self.last {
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
