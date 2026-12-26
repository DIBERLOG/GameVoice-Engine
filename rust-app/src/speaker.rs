//! Conservative offline inference for fictional dialogue voices.
//! Names may be ambiguous or fictional; never infer from a name ending alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gender {
    Female,
    Male,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hint {
    Name(Gender),
    Speech(Gender),
    DefaultFemale,
}
impl Hint {
    pub fn gender(self) -> Gender {
        match self {
            Self::Name(g) | Self::Speech(g) => g,
            Self::DefaultFemale => Gender::Female,
        }
    }
    pub fn explanation(self) -> &'static str {
        match self {
            Self::Name(_) => "по имени",
            Self::Speech(_) => "по речи от первого лица",
            Self::DefaultFemale => "предпочтение женского голоса",
        }
    }
}

// A deliberately bounded bilingual lexicon. Unisex short forms such as
// Саша, Женя, Валя, Alex, Kim, Sam and Yuki are not in either list.
const FEMALE: &str = "анна мария екатерина елена александра татьяна наталья наталия ольга светлана ирина юлия юлиана анастасия виктория валерия елизавета алиса алина софия софья полина дарья ксения вероника варвара маргарита надежда любовь вера людмила галина лариса николь диана алёна алена инна евгения валентина аринка арина милана серафима василиса майя кристина ангелина карина яна зоя нина лилия лина регина стелла лиза катя маша таня наташа настя даша юля оля ира лена соня вика рита женевьева эмма оливия амелия элис элизабет эмили сара софи лили люси хлоя мия эва фиона мэри джейн джессика джулия серена анна сохи сакура хината аяме юна миса нацуми anna maria mary emily emma olivia amelia alice elizabeth sophia sophie sarah lucy lily chloe mia eva fiona jane jessica julia victoria serena isabella eva hannah rachel rebekah rebecca abigail natalie nicole diana clara laura elena julie kate katherine catherine ellie aurora rose grace helen irina sakura hinata ayame yuna misa natsumi";
const MALE: &str = "егор александр алексей андрей дмитрий сергей максим иван михаил николай владимир владислав павел петр пётр артур георгий константин вадим виктор леонид игорь юрий борис анатолий василий федор фёдор глеб руслан роман кирилл денис тимур степан артем артём илья никита данил даниил данила антон олег валерий валентин евгений станислав вячеслав геннадий григорий лев марк матвей захар семен семён савва эдвард ричард роберт джон джеймс джек джозеф майкл николас дэвид томас том питер уильям гарри генри джордж чарльз оливер ноа николя райан дилан эрик айден хиро такеши кэн кендзи коля миша дима леша лёша никита сережа серёжа петя ваня паша андрюша john james jack joseph michael nicholas david thomas tom peter william harry henry george charles oliver noah robert richard edward ryan dylan eric aiden daniel mark paul andrew anthony matthew luke lucas benjamin william ethan james victor alexander max maxim ivan pavel nikolai sergei hiro takeshi kenji";

// Normalize ё and harmless punctuation. Avoid using arbitrary substrings.
fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphabetic())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}
fn name_hint(name: &str) -> Option<Gender> {
    let list = words(name);
    let first = list.first()?.as_str();
    if [
        "мисс",
        "миссис",
        "госпожа",
        "леди",
        "miss",
        "mrs",
        "ms",
        "lady",
    ]
    .contains(&first)
    {
        return Some(Gender::Female);
    }
    if ["мистер", "господин", "сэр", "mr", "sir"].contains(&first) {
        return Some(Gender::Male);
    }
    // A patronymic is stronger than an ambiguous short first name.
    if list.len() >= 2 {
        let last = list.last().unwrap();
        if last.ends_with("овна") || last.ends_with("евна") || last.ends_with("ична") {
            return Some(Gender::Female);
        }
        if last.ends_with("ович") || last.ends_with("евич") {
            return Some(Gender::Male);
        }
    }
    let f = FEMALE.split_whitespace().any(|name| name == first);
    let m = MALE.split_whitespace().any(|name| name == first);
    match (f, m) {
        (true, false) => Some(Gender::Female),
        (false, true) => Some(Gender::Male),
        _ => None,
    }
}

fn speech_hint(text: &str) -> Option<Gender> {
    // Match only the speaker's own explicit first-person clauses, not the
    // gender of someone addressed. Quoted passages are ignored entirely.
    let female = "была готова рада уверена согласна устала пришла пошла ушла вернулась сказала сделала знала узнала хотела могла думала решила видела слышала поняла успела родилась боялась должна обязана забыла вспомнила научилась";
    let male = "был готов рад уверен согласен устал пришел пошел ушел вернулся сказал сделал знал узнал хотел мог думал решил видел слышал понял успел родился боялся должен обязан забыл вспомнил научился";
    let mut result = None;
    // Do not infer inside direct speech quoted by this character.
    let mut quoted = false;
    let mut unquoted = String::new();
    for c in text.chars() {
        match c {
            '«' | '“' => quoted = true,
            '»' | '”' => {
                quoted = false;
                unquoted.push(' ');
            }
            '"' => {
                quoted = !quoted;
                unquoted.push(' ');
            }
            _ if !quoted => unquoted.push(c),
            _ => {}
        }
    }
    for clause in unquoted.split(['.', '!', '?', '…', ';', '\n']) {
        let tokens = words(clause);
        if tokens.first().map(String::as_str) != Some("я") {
            continue;
        }
        let Some(predicate) = tokens
            .iter()
            .skip(1)
            .skip_while(|x| {
                [
                    "не",
                    "уже",
                    "еще",
                    "очень",
                    "только",
                    "так",
                    "тоже",
                    "всегда",
                ]
                .contains(&x.as_str())
            })
            .next()
        else {
            continue;
        };
        let g = if female.split_whitespace().any(|x| x == predicate) {
            Gender::Female
        } else if male.split_whitespace().any(|x| x == predicate) {
            Gender::Male
        } else {
            continue;
        };
        if result.is_some_and(|r| r != g) {
            return None;
        }
        result = Some(g);
    }
    result
}

pub fn infer(name: &str, dialogue: &str) -> Hint {
    // Direct names take precedence: OCR can mix separate lines, and dialogue
    // may contain quotes. Use self-referential grammar for unknown names.
    if let Some(g) = name_hint(name) {
        Hint::Name(g)
    } else if let Some(g) = speech_hint(dialogue) {
        Hint::Speech(g)
    } else {
        Hint::DefaultFemale
    }
}
pub fn matches_voice(label: &str, gender: Gender) -> bool {
    match gender {
        Gender::Female => label.ends_with(" · женский"),
        Gender::Male => label.ends_with(" · мужской"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_names_titles_and_patronymics() {
        for name in [
            "Анна",
            "МАРИЯ Иванова",
            "Саша Сергеевна",
            "Lady Grey",
            "Emma",
            "Алиса",
        ] {
            assert_eq!(infer(name, ""), Hint::Name(Gender::Female), "{name}");
        }
        for name in [
            "Иван",
            "Александр Петров",
            "Женя Иванович",
            "Mr Jones",
            "John",
            "Егор",
        ] {
            assert_eq!(infer(name, ""), Hint::Name(Gender::Male), "{name}");
        }
    }
    #[test]
    fn ambiguous_names_and_first_person_grammar() {
        assert_eq!(
            infer("Саша", "Я была готова."),
            Hint::Speech(Gender::Female)
        );
        assert_eq!(infer("Саша", "Я уже готов."), Hint::Speech(Gender::Male));
        assert_eq!(
            infer("Tiger II", "Я вернулась домой."),
            Hint::Speech(Gender::Female)
        );
        assert_eq!(
            infer("Неизвестный", "Я не пришёл вовремя."),
            Hint::Speech(Gender::Male)
        );
        assert_eq!(infer("Саша", "Привет!"), Hint::DefaultFemale);
        assert_eq!(
            infer("Комиссар", "Командир, ты готов?"),
            Hint::DefaultFemale
        );
        assert_eq!(
            infer("Механик", "Он сказал: «Я был готов»."),
            Hint::DefaultFemale
        );
        assert_eq!(
            infer("Герой", "Я боялась. Я был здесь."),
            Hint::DefaultFemale
        );
    }
    #[test]
    fn name_not_overridden_by_dialogue() {
        assert_eq!(infer("Мария", "Я был готов."), Hint::Name(Gender::Female));
        assert_eq!(infer("Александр", "Я готова."), Hint::Name(Gender::Male));
    }
}
