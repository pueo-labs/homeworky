//! Decides whether an assignment is moderate enough for one direct draft.
//!
//! The reader here errs toward "long". A moderate assignment taken for a long one only costs
//! time, while a long one taken for a moderate one costs the student most of the work.

use crate::helpers::fold_latin_diacritics;
use crate::schema::Requirements;

/// Longest work, in words, that one direct draft handles by default.
const MAX_WORDS: u64 = 1_000;
/// Longest work, in pages, that one direct draft handles by default.
const MAX_PAGES: u64 = 3;
/// Most separate tasks that one direct draft handles by default.
const MAX_TASKS: usize = 15;
/// Longest work in Chinese or Japanese characters, or Korean letters.
const MAX_CHARACTERS: u64 = 2_000;

const WORD_UNITS: &[&str] = &[
    "word",
    "words",
    "palabra",
    "palabras",
    "mot",
    "mots",
    "wort",
    "worte",
    "worter",
    "woerter",
    "parola",
    "parole",
    "palavra",
    "palavras",
    "woord",
    "woorden",
    "слов",
    "слова",
];
const PAGE_UNITS: &[&str] = &[
    "page",
    "pages",
    "pp",
    "pg",
    "pgs",
    "pagina",
    "paginas",
    "pagine",
    "seite",
    "seiten",
    "страниц",
    "страницы",
];
/// Kinds of writing that an assignment may ask for several of.
const PIECES: &[&str] = &[
    "essays",
    "papers",
    "reports",
    "articles",
    "letters",
    "stories",
    "reflections",
    "responses",
    "ensayos",
    "informes",
    "cartas",
    "essais",
    "lettres",
    "rapports",
    "redactions",
    "aufsatze",
    "essays",
    "berichte",
    "briefe",
];
/// Words that make a length apply to every part.
const EACH: &[&str] = &[
    "each", "every", "apiece", "per", "cada", "chaque", "chacun", "chacune", "jeweils", "pro",
    "je", "ciascuno", "ognuno",
];
/// Names of work that is long even when no length is stated.
const LONG_FORMS: &[&str] = &[
    "research paper",
    "term paper",
    "seminar paper",
    "capstone",
    "master s thesis",
    "masters thesis",
    "master thesis",
    "bachelor s thesis",
    "bachelor thesis",
    "doctoral thesis",
    "phd thesis",
    "honors thesis",
    "senior thesis",
    "thesis chapter",
    "thesis proposal",
    "thesis on",
    "my dissertation",
    "your dissertation",
    "a dissertation on",
    "the dissertation",
    "doctoral dissertation",
    "dissertation chapter",
    "dissertation proposal",
    "literature review",
    "systematic review",
    "grant proposal",
    "memoire de master",
    "memoire de recherche",
    "these de doctorat",
    "tesis doctoral",
    "tesis de grado",
    "tesis de maestria",
    "tesis de master",
    "trabajo de fin de",
    "trabajo fin de",
    "revision bibliografica",
    "masterarbeit",
    "bachelorarbeit",
    "doktorarbeit",
    "hausarbeit",
    "facharbeit",
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Number(u64),
    Word(String),
    /// End of a sentence or line.
    Stop,
}

/// Lengths stated in a text. Zero means none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Lengths {
    words: u64,
    pages: u64,
    characters: u64,
}

impl Lengths {
    fn stated(self) -> bool {
        self != Self::default()
    }

    fn too_long(self) -> bool {
        self.words > MAX_WORDS || self.pages > MAX_PAGES || self.characters > MAX_CHARACTERS
    }

    fn largest(self, other: Self) -> Self {
        Self {
            words: self.words.max(other.words),
            pages: self.pages.max(other.pages),
            characters: self.characters.max(other.characters),
        }
    }

    fn plus(self, other: Self) -> Self {
        Self {
            words: self.words.saturating_add(other.words),
            pages: self.pages.saturating_add(other.pages),
            characters: self.characters.saturating_add(other.characters),
        }
    }

    fn times(self, n: u64) -> Self {
        Self {
            words: self.words.saturating_mul(n),
            pages: self.pages.saturating_mul(n),
            characters: self.characters.saturating_mul(n),
        }
    }
}

/// Returns `true` when one direct draft and its checks suit the assignment better than writing
/// it section by section. Supplied readings are the caller's decision.
#[must_use]
pub fn one_draft_is_enough(reqs: &Requirements, assignment: &str) -> bool {
    if reqs.tasks.len() > MAX_TASKS {
        return false;
    }
    let tokens = tokenize(assignment);
    let rules = &reqs.format_rules;
    let stated = lengths(&tokens, reqs.tasks.len()).largest(Lengths {
        words: rules.word_count_max.or(rules.word_count_min).unwrap_or(0),
        pages: rules.page_count_max.or(rules.page_count_min).unwrap_or(0),
        characters: 0,
    });
    let in_parts = reqs.tasks.iter().fold(Lengths::default(), |sum, task| {
        sum.plus(lengths(&tokenize(&task.description), 1))
    });
    if stated.too_long() || in_parts.too_long() {
        return false;
    }
    stated.stated() || !is_long_form(&tokenize(&format!("{}\n{assignment}", reqs.title)))
}

fn is_long_form(tokens: &[Token]) -> bool {
    let mut text = String::from(" ");
    for token in tokens {
        match token {
            Token::Word(w) => text.push_str(w),
            Token::Number(_) => text.push('#'),
            Token::Stop => text.push('|'),
        }
        text.push(' ');
    }
    LONG_FORMS
        .iter()
        .any(|form| text.contains(&format!(" {form} ")))
}

/// Largest length in the text, multiplied when it applies to each of several parts.
fn lengths(tokens: &[Token], tasks: usize) -> Lengths {
    let pieces = tokens
        .iter()
        .enumerate()
        .filter_map(|(i, _)| {
            let (n, used) = number_at(tokens, i)?;
            tokens
                .get(i + used..)?
                .iter()
                .take(3)
                .any(|t| is_any(t, PIECES))
                .then_some(n.min(50))
        })
        .max()
        .unwrap_or(1);
    let mut best = Lengths::default();
    for i in 0..tokens.len() {
        let Some((value, used)) = number_at(tokens, i) else {
            continue;
        };
        // "2500 words", "10 double spaced pages", "1500 or more words".
        let after = tokens[i + used..]
            .iter()
            .take(4)
            .take_while(|t| matches!(t, Token::Word(_)));
        let mut found = Lengths::default();
        for token in after {
            if is_any(token, WORD_UNITS) {
                found.words = value;
            } else if is_any(token, PAGE_UNITS) {
                found.pages = value;
            } else if let Token::Word(w) = token {
                // No space separates a number from its unit in these scripts.
                if w.starts_with('字') || w.starts_with("文字") || w.starts_with('자') {
                    found.characters = value;
                } else if ["ページ", "頁", "页", "枚", "페이지", "쪽", "장"]
                    .iter()
                    .any(|u| w.starts_with(u))
                {
                    found.pages = value;
                }
            }
            if found.stated() {
                break;
            }
        }
        if !found.stated() {
            continue;
        }
        let near = &tokens[i.saturating_sub(8)..(i + used + 8).min(tokens.len())];
        let parts = if near.iter().any(|t| is_any(t, EACH)) {
            pieces.max(tasks as u64).max(2)
        } else {
            pieces
        };
        best = best.largest(found.times(parts));
    }
    best
}

fn is_any(token: &Token, list: &[&str]) -> bool {
    matches!(token, Token::Word(w) if list.contains(&w.as_str()))
}

/// Reads the number that starts at `i`, in digits or words, and how many tokens it takes.
fn number_at(tokens: &[Token], i: usize) -> Option<(u64, usize)> {
    let word = |k: usize| match tokens.get(k) {
        Some(Token::Word(w)) => Some(w.as_str()),
        _ => None,
    };
    let (mut value, mut used) = match tokens.get(i)? {
        Token::Number(n) => (*n, 1),
        Token::Word(w) => match scale(w) {
            Some(s) => (s, 1),
            None => (small_number(w)?, 1),
        },
        Token::Stop => return None,
    };
    if let Some(s) = word(i + used).and_then(scale)
        && value < 1_000
    {
        value = value.saturating_mul(s);
        used += 1;
    }
    Some((value, used))
}

fn scale(word: &str) -> Option<u64> {
    match word {
        "thousand" | "mil" | "mille" | "tausend" | "k" => Some(1_000),
        "hundred" | "cent" | "cents" | "hundert" => Some(100),
        _ => None,
    }
}

fn small_number(word: &str) -> Option<u64> {
    Some(match word {
        "two" | "dos" | "deux" | "zwei" | "due" | "dois" | "duas" => 2,
        "three" | "tres" | "trois" | "drei" | "tre" => 3,
        "four" | "cuatro" | "quatre" | "vier" | "quattro" | "quatro" => 4,
        "five" | "cinco" | "cinq" | "funf" | "cinque" => 5,
        "six" | "seis" | "sechs" | "sei" => 6,
        "seven" | "siete" | "sept" | "sieben" | "sette" | "sete" => 7,
        "eight" | "ocho" | "huit" | "acht" | "otto" | "oito" => 8,
        "nine" | "nueve" | "neuf" | "neun" | "nove" => 9,
        "ten" | "diez" | "dix" | "zehn" | "dieci" | "dez" => 10,
        "twelve" | "doce" | "douze" | "zwolf" => 12,
        "fifteen" | "quince" | "quinze" | "funfzehn" => 15,
        "twenty" | "veinte" | "vingt" | "zwanzig" => 20,
        _ => return None,
    })
}

fn tokenize(text: &str) -> Vec<Token> {
    let chars: Vec<char> = fold_latin_diacritics(text)
        .to_lowercase()
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            _ => c,
        })
        .collect();
    let digits_from = |start: usize| {
        chars[start..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() {
            let first = digits_from(i);
            let mut number: String = chars[i..i + first].iter().collect();
            i += first;
            // Thousands: 2,500 or 2.500 or 2 500 or 2'500.
            while first <= 3
                && chars.get(i).is_some_and(|c| {
                    matches!(c, ',' | '.' | ' ' | '\'' | '’' | '\u{a0}' | '\u{202f}')
                })
                && digits_from(i + 1) == 3
            {
                number.extend(&chars[i + 1..i + 4]);
                i += 4;
            }
            // The fraction of a decimal number does not matter here.
            if matches!(chars.get(i), Some('.' | ',')) && digits_from(i + 1) > 0 {
                i += 1 + digits_from(i + 1);
            }
            tokens.push(Token::Number(number.parse().unwrap_or(u64::MAX)));
        } else if c.is_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
            tokens.push(Token::Word(chars[start..i].iter().collect()));
        } else {
            let ends = match c {
                '\n' | '?' | '!' | ';' | '。' | '|' => true,
                '.' => chars.get(i + 1).is_none_or(|n| n.is_whitespace()),
                _ => false,
            };
            if ends {
                tokens.push(Token::Stop);
            }
            i += 1;
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Lengths {
        lengths(&tokenize(text), 1)
    }

    #[test]
    fn lengths_are_read_in_many_forms() {
        for (text, words) in [
            ("Write a 2,500-word essay.", 2500),
            ("Write 2000\u{2013}2500 words.", 2500),
            ("at least 800 and no more than 2000 words", 2000),
            ("Escribe 2.500 palabras.", 2500),
            ("R\u{e9}digez 2 500 mots.", 2500),
            ("Schreibe 1500 W\u{f6}rter.", 1500),
            ("Scrivi 1200 parole.", 1200),
            ("Write two thousand words.", 2000),
            ("Escribe mil palabras.", 1000),
            ("Write 2.5k words", 2000),
            ("Write 400 to 600 words.", 600),
            ("It was 1984. Words matter.", 0),
        ] {
            assert_eq!(read(text).words, words, "{text}");
        }
        for (text, pages) in [
            ("a 10-page essay", 10),
            ("8-10 pp.", 10),
            ("ten double-spaced pages", 10),
            ("2 pages", 2),
            ("5ページ", 5),
            ("5페이지", 5),
        ] {
            assert_eq!(read(text).pages, pages, "{text}");
        }
        assert_eq!(read("2400字以内で述べよ。").characters, 2400);
        assert_eq!(read("３０００字程度").characters, 3000);
        assert_eq!(read("3000자 이내").characters, 3000);
    }

    #[test]
    fn a_length_for_each_part_counts_for_all_parts() {
        assert_eq!(read("Write three essays of 600 words each.").words, 1800);
        assert_eq!(read("Write three essays of 600 words.").words, 1800);
        assert_eq!(
            lengths(&tokenize("Answer in 400 words each."), 4).words,
            1600
        );
        assert_eq!(read("Write one essay of 600 words.").words, 600);
    }

    #[test]
    fn long_forms_match_whole_phrases() {
        for text in [
            "Write a term paper on tides.",
            "Write my dissertation on tides.",
            "Write a thesis on tides.",
            "R\u{e9}digez votre m\u{e9}moire de master.",
        ] {
            assert!(is_long_form(&tokenize(text)), "{text}");
        }
        for text in [
            "Explain photosynthesis.",
            "State your hypothesis.",
            "Underline the thesis statement.",
            "Resume la tesis del autor.",
            "R\u{e9}digez une dissertation sur la libert\u{e9}.",
        ] {
            assert!(!is_long_form(&tokenize(text)), "{text}");
        }
    }
}
