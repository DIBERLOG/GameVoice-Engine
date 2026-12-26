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
/// Keep complete sentences together. Only exceptionally long sentences
/// are split, preferably at a natural clause boundary. Never strand one
/// or two ordinary words at the end merely to meet the target length.
pub fn speech_chunks(text: &str, target: usize) -> Vec<String> {
    let target = target.clamp(20, 200);
    let hard = (target * 3).min(600);
    let mut result = Vec::new();
    let mut sentence = Vec::new();
    let end_of_sentence = |word: &str| {
        word.trim_end_matches(['"', '\'', '»', '”', '’', ')', ']'])
            .ends_with(['.', '!', '?', '…'])
    };
    let flush = |words: &mut Vec<&str>, result: &mut Vec<String>| {
        while !words.is_empty() {
            let full = words.join(" ");
            if full.chars().count() <= hard || words.len() == 1 {
                result.push(full);
                words.clear();
                break;
            }
            // Prefer a clause punctuation mark; otherwise choose a balanced
            // word boundary, leaving at least three words when possible.
            let mut chars = 0;
            let mut best = None;
            let mut fallback = None;
            for (i, word) in words.iter().enumerate() {
                chars += word.chars().count() + usize::from(i != 0);
                if chars > hard || i + 1 == words.len() {
                    break;
                }
                let remaining = words.len() - i - 1;
                if remaining < 3 && i > 0 {
                    continue;
                }
                let score = chars.abs_diff(target * 2);
                if fallback.is_none_or(|(_, old)| score < old) {
                    fallback = Some((i + 1, score));
                }
                if chars >= target
                    && word
                        .trim_end_matches(['"', '»', '”', ')'])
                        .ends_with([',', ';', ':', '—', '–'])
                    && best.is_none_or(|(_, old)| score < old)
                {
                    best = Some((i + 1, score));
                }
            }
            let n = best.or(fallback).map(|(i, _)| i).unwrap_or(1);
            result.push(words.drain(..n).collect::<Vec<_>>().join(" "));
        }
    };
    for word in text.split_whitespace() {
        sentence.push(word);
        if end_of_sentence(word) {
            flush(&mut sentence, &mut result);
        }
    }
    flush(&mut sentence, &mut result);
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
    fn complete_sentence_not_split_at_eighty_characters() {
        let first = "Сегодня мы наконец смогли завершить все запланированные поставки и подготовить оборудование к завтрашней тренировке.";
        assert!(first.chars().count() > 80);
        let text = format!("{first} Всё готово!");
        assert_eq!(speech_chunks(&text, 80), vec![first, "Всё готово!"]);
    }
    #[test]
    fn short_sentence_and_closing_quotes_stay_intact() {
        assert_eq!(
            speech_chunks("Да! «Отлично!» Пора идти.", 80),
            vec!["Да!", "«Отлично!»", "Пора идти."]
        );
    }
    #[test]
    fn long_sentence_preserves_words_and_avoids_lonely_tail() {
        let text = format!(
            "{}последнее слово.",
            "Продолжаем работу над проектом, ".repeat(20)
        );
        let parts = speech_chunks(&text, 80);
        assert!(parts.len() > 1);
        assert_eq!(parts.join(" "), text);
        assert!(parts.iter().all(|p| p.chars().count() <= 240));
        assert!(parts.last().unwrap().split_whitespace().count() >= 3);
    }
    #[test]
    fn long_sentence_without_punctuation_preserves_text() {
        let text = format!(
            "{}завершено.",
            "продолжаем выполнять поставленную задачу ".repeat(20)
        );
        let parts = speech_chunks(&text, 80);
        assert_eq!(parts.join(" "), text);
        assert!(parts.iter().all(|p| p.chars().count() <= 240));
        assert!(parts.last().unwrap().split_whitespace().count() >= 3);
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
