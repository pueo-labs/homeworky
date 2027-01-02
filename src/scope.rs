//! Decides whether an assignment is moderate enough for one direct draft.
//!
//! The reader here errs toward "long". A moderate assignment taken for a long one only costs
//! time, while a long one taken for a moderate one costs the student most of the work.

use crate::helpers::fold_latin_diacritics;
use crate::schema::{OutputMode, Requirements};

/// Longest work, in words, that one direct draft handles by default.
const MAX_WORDS: u64 = 1_000;
/// Longest work, in pages, that one direct draft handles by default.
const MAX_PAGES: u64 = 3;
/// Most separate tasks that one direct draft handles by default.
const MAX_TASKS: usize = 15;
/// Most questions of a sheet to fill in, when all of them are short.
const MAX_SHORT_QUESTIONS: usize = 40;
/// Longest text of a short question, in characters.
const SHORT_QUESTION: usize = 240;
/// Longest work in Chinese or Japanese characters, or Korean letters.
const MAX_CHARACTERS: u64 = 2_000;

const WORD_UNITS: &[&str] = &[
    "word",
    "words",
    "wordcount",
    "palabra",
    "palabras",
    "mot",
    "mots",
    "wort",
    "worte",
    "worter",
    "woerter",
    "wortzahl",
    "wortanzahl",
    "parola",
    "parole",
    "palavra",
    "palavras",
    "woord",
    "woorden",
    "слов",
    "слова",
    "slow",
    "słow",
    "słów",
    "ord",
    "kata",
    "từ",
    "كلمة",
    "كلمات",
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
    "strony",
    "stron",
    "sidor",
    "halaman",
    "trang",
    "صفحة",
    "صفحات",
];
/// Words between a unit and its number, as in "Word count: 2500" or "Page limit 10".
const LABELS: &[&str] = &[
    "count",
    "limit",
    "length",
    "maximum",
    "max",
    "minimum",
    "min",
    "total",
    "target",
    "range",
    "requirement",
    "of",
    "is",
    "between",
    "at",
    "most",
    "least",
    "up",
    "to",
    "about",
];
/// Words that join the two ends of a range.
const RANGE: &[&str] = &["to", "and", "or", "a", "y", "et", "und", "bis", "e"];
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
    "answers",
    "posts",
    "entries",
    "paragraphs",
    "sections",
    "parts",
    "ensayos",
    "informes",
    "cartas",
    "parrafos",
    "essais",
    "lettres",
    "rapports",
    "redactions",
    "paragraphes",
    "aufsatze",
    "berichte",
    "briefe",
    "absatze",
];
/// Words that make a length apply to every part.
const EACH: &[&str] = &[
    "each", "every", "apiece", "per", "cada", "chaque", "chacun", "chacune", "jeweils", "pro",
    "ciascuno", "ognuno",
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
    "a thesis on",
    "a thesis about",
    "my thesis on",
    "my thesis about",
    "your thesis on",
    "your thesis about",
    "my dissertation",
    "your dissertation",
    "a dissertation on",
    "a dissertation about",
    "extended essay",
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
    "seminararbeit",
    "facharbeit",
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Number(u64),
    Word(String),
    /// A colon or table border, which can stand between a label and its number.
    Mark,
    /// End of a sentence or line.
    Stop,
}

/// Lengths stated in a text. Zero means none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Lengths {
    words: u64,
    pages: u64,
    characters: u64,
    /// The length belongs to each of several parts.
    per_part: bool,
}

impl Lengths {
    fn stated(self) -> bool {
        self.words > 0 || self.pages > 0 || self.characters > 0
    }

    fn too_long(self) -> bool {
        self.words > MAX_WORDS || self.pages > MAX_PAGES || self.characters > MAX_CHARACTERS
    }

    fn largest(self, other: Self) -> Self {
        Self {
            words: self.words.max(other.words),
            pages: self.pages.max(other.pages),
            characters: self.characters.max(other.characters),
            per_part: self.per_part || other.per_part,
        }
    }

    fn plus(self, other: Self) -> Self {
        Self {
            words: self.words.saturating_add(other.words),
            pages: self.pages.saturating_add(other.pages),
            characters: self.characters.saturating_add(other.characters),
            per_part: self.per_part || other.per_part,
        }
    }
}

/// Returns `true` when one direct draft and its checks suit the assignment better than writing
/// it section by section. Supplied readings are the caller's decision.
#[must_use]
pub fn one_draft_is_enough(reqs: &Requirements, assignment: &str) -> bool {
    let short = reqs.output_mode == Some(OutputMode::Fill)
        && reqs
            .tasks
            .iter()
            .all(|t| t.description.chars().count() <= SHORT_QUESTION);
    let most = if short {
        MAX_SHORT_QUESTIONS
    } else {
        MAX_TASKS
    };
    if crate::pairing::question_count(&reqs.tasks) > most {
        return false;
    }
    let tokens = tokenize(assignment);
    let rules = &reqs.format_rules;
    let stated = lengths(&tokens).largest(Lengths {
        words: rules.word_count_max.or(rules.word_count_min).unwrap_or(0),
        pages: rules.page_count_max.or(rules.page_count_min).unwrap_or(0),
        characters: 0,
        per_part: false,
    });
    let in_parts = reqs.tasks.iter().fold(Lengths::default(), |sum, task| {
        sum.plus(lengths(&tokenize(&task.description)))
    });
    // One draft has one length. Parts with their own lengths are written part by part.
    if stated.too_long() || in_parts.too_long() || stated.per_part {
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
            Token::Mark | Token::Stop => text.push('|'),
        }
        text.push(' ');
    }
    LONG_FORMS.iter().any(|form| {
        text.match_indices(&format!(" {form} ")).any(|(at, found)| {
            // "Explain what a literature review is" asks for an explanation.
            !["is ", "means ", "page ", "# "]
                .iter()
                .any(|next| text[at + found.len()..].starts_with(next))
        })
    })
}

/// Total length stated in the text. Different lengths are added up, because they usually belong
/// to different sections, and a repeated length counts once.
fn lengths(tokens: &[Token]) -> Lengths {
    let mut found: Vec<Lengths> = Vec::new();
    for i in 0..tokens.len() {
        let one = number_before_unit(tokens, i).or_else(|| number_after_label(tokens, i));
        if let Some(one) = one
            && !found.contains(&one)
        {
            found.push(one);
        }
    }
    found.into_iter().fold(Lengths::default(), Lengths::plus)
}

/// Reads "2500 words", "10 double spaced pages" and "1500 or more words".
fn number_before_unit(tokens: &[Token], i: usize) -> Option<Lengths> {
    if let Token::Word(w) = &tokens[i]
        && let Some(characters) = han_number(w)
    {
        return Some(Lengths {
            characters,
            ..Lengths::default()
        });
    }
    let (value, used) = number_at(tokens, i)?;
    // Inside a longer number, such as "hundred" in "five hundred".
    if i > 0
        && matches!(tokens[i], Token::Word(_))
        && number_at(tokens, i - 1).is_some_and(|(_, n)| n > 1)
    {
        return None;
    }
    let mut found = Lengths::default();
    let mut end = i + used;
    while let Some(Token::Word(w)) = tokens.get(end)
        && end < i + used + 4
    {
        let unit = &tokens[end];
        end += 1;
        if is_any(unit, WORD_UNITS) {
            found.words = value;
        } else if is_any(unit, PAGE_UNITS) {
            // "Chapter 12, pages 40 to 55" names a place, not a length.
            let after = &tokens[end..tokens.len().min(end + 4)];
            if matches!(after.first(), Some(Token::Number(_)))
                && !after.iter().any(|t| is_any(t, WORD_UNITS))
            {
                return None;
            }
            found.pages = value;
        } else if ["字", "个字", "個字", "文字", "자"]
            .iter()
            .any(|u| w.starts_with(u))
        {
            found.characters = value;
        } else if ["ページ", "頁", "页", "枚", "페이지", "쪽", "장"]
            .iter()
            .any(|u| w.starts_with(u))
        {
            found.pages = value;
        }
        if found.stated() {
            break;
        }
    }
    found.per_part = applies_to_parts(tokens, i, end);
    found.stated().then_some(found)
}

/// Reads "Word count: 2500", "Length (words): 2500-3000" and "| Pages | 10 |".
fn number_after_label(tokens: &[Token], i: usize) -> Option<Lengths> {
    let words = is_any(&tokens[i], WORD_UNITS);
    if !words && !is_any(&tokens[i], PAGE_UNITS) {
        return None;
    }
    // In "| 500 words | 10% |" the number before the unit is the length.
    let has_number = tokens[..i]
        .iter()
        .rev()
        .take(3)
        .take_while(|t| matches!(t, Token::Number(_) | Token::Word(_)))
        .any(|t| matches!(t, Token::Number(_)));
    if has_number {
        return None;
    }
    let between = tokens[i + 1..]
        .iter()
        .take(5)
        .take_while(|t| **t == Token::Mark || (is_any(t, LABELS)))
        .count();
    // "Pages 40 to 55" names a place, so pages need a label.
    if between == 0 && !words {
        return None;
    }
    let at = i + 1 + between;
    let (mut value, used) = number_at(tokens, at)?;
    let mut end = at + used;
    if tokens.get(end).is_some_and(|t| is_any(t, RANGE)) {
        end += 1;
    }
    if let Some((upper, n)) = number_at(tokens, end) {
        value = value.max(upper);
        end += n;
    }
    let mut found = Lengths::default();
    if words {
        found.words = value;
    } else {
        found.pages = value;
    }
    found.per_part = applies_to_parts(tokens, i, end);
    Some(found)
}

/// Whether the length in `start..end` belongs to each of several parts: "300 words each",
/// "for each question, 250 words" or "three essays of 600 words".
fn applies_to_parts(tokens: &[Token], start: usize, end: usize) -> bool {
    let same_sentence = |t: &&Token| **t != Token::Stop;
    // "10 points each" is about marks.
    let after = tokens[end..]
        .iter()
        .take_while(same_sentence)
        .take(3)
        .take_while(|t| matches!(t, Token::Word(_)));
    let before: Vec<&Token> = tokens[..start]
        .iter()
        .rev()
        .take_while(same_sentence)
        .take(6)
        .collect();
    if after.clone().any(|t| is_any(t, EACH)) || before.iter().any(|t| is_any(t, EACH)) {
        return true;
    }
    before.iter().take(3).any(|t| is_any(t, PIECES))
        && (1..=6).any(|back| {
            start
                .checked_sub(back)
                .and_then(|k| number_at(tokens, k))
                .is_some_and(|(n, _)| n > 1)
        })
}

fn is_any(token: &Token, list: &[&str]) -> bool {
    matches!(token, Token::Word(w) if list.contains(&w.as_str()))
}

/// Reads the number that starts at `i`, in digits or words, and how many tokens it takes.
fn number_at(tokens: &[Token], i: usize) -> Option<(u64, usize)> {
    let (mut total, mut current, mut used) = (0_u64, 0_u64, 0);
    loop {
        match tokens.get(i + used) {
            Some(Token::Number(n)) if used == 0 => current = *n,
            Some(Token::Word(w)) => match (scale(w), small_number(w)) {
                (Some(1_000), _) => {
                    total = total.saturating_add(current.max(1).saturating_mul(1_000));
                    current = 0;
                }
                (Some(s), _) => current = current.max(1).saturating_mul(s),
                (None, Some(n)) if used == 0 || !matches!(tokens[i], Token::Number(_)) => {
                    current = current.saturating_add(n);
                }
                _ => break,
            },
            _ => break,
        }
        used += 1;
    }
    (used > 0).then_some((total.saturating_add(current), used))
}

/// Reads a length such as 三千字 that is written as one word.
fn han_number(word: &str) -> Option<u64> {
    let (digits, _) = word.split_once('字')?;
    let digits = digits.trim_end_matches(['个', '個', '文']);
    let other = |c: char| !"一二三四五六七八九十百千万萬两兩".contains(c);
    let digits = digits.rsplit(other).next().unwrap_or("");
    if digits.is_empty() {
        return None;
    }
    let (mut total, mut current) = (0_u64, 0_u64);
    for c in digits.chars() {
        if let Some(n) = "一二三四五六七八九".chars().position(|d| d == c) {
            current = n as u64 + 1;
            continue;
        }
        let scale = match c {
            '十' => 10,
            '百' => 100,
            '千' => 1_000,
            '万' | '萬' => 10_000,
            '两' | '兩' => {
                current = 2;
                continue;
            }
            _ => return None,
        };
        total = total.saturating_add(current.max(1).saturating_mul(scale));
        current = 0;
    }
    Some(total.saturating_add(current))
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
        "one" => 1,
        "two" | "dos" | "deux" | "zwei" | "due" | "dois" | "duas" => 2,
        "three" | "tres" | "trois" | "drei" | "tre" => 3,
        "four" | "cuatro" | "quatre" | "vier" | "quattro" | "quatro" => 4,
        "five" | "cinco" | "cinq" | "funf" | "cinque" => 5,
        "six" | "seis" | "sechs" | "sei" => 6,
        "seven" | "siete" | "sept" | "sieben" | "sette" | "sete" => 7,
        "eight" | "ocho" | "huit" | "acht" | "otto" | "oito" => 8,
        "nine" | "nueve" | "neuf" | "neun" | "nove" => 9,
        "ten" | "diez" | "dix" | "zehn" | "dieci" | "dez" => 10,
        "eleven" | "once" | "onze" | "elf" => 11,
        "thirteen" => 13,
        "fourteen" => 14,
        "sixteen" => 16,
        "eighteen" => 18,
        "thirty" | "treinta" | "trente" | "dreissig" => 30,
        "forty" | "cuarenta" | "quarante" | "vierzig" => 40,
        "fifty" | "cincuenta" | "cinquante" | "funfzig" => 50,
        "sixty" => 60,
        "seventy" => 70,
        "eighty" => 80,
        "ninety" => 90,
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
            // The fraction of a decimal number matters only in "1.5k".
            let mut tenths = 0;
            if matches!(chars.get(i), Some('.' | ',')) && digits_from(i + 1) > 0 {
                tenths = u64::from(chars[i + 1].to_digit(10).unwrap_or(0));
                i += 1 + digits_from(i + 1);
            }
            let mut value = number.parse().unwrap_or(u64::MAX);
            if chars.get(i) == Some(&'k') && !chars.get(i + 1).is_some_and(|c| c.is_alphabetic()) {
                value = value.saturating_mul(1_000).saturating_add(tenths * 100);
                i += 1;
            }
            tokens.push(Token::Number(value));
        } else if c.is_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
            tokens.push(Token::Word(chars[start..i].iter().collect()));
        } else {
            if matches!(c, ':' | '：' | '|') {
                tokens.push(Token::Mark);
            }
            let ends = match c {
                '\n' | '?' | '!' | ';' | '。' => true,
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
        lengths(&tokenize(text))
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
            ("Write 2.5k words", 2500),
            ("Write 400 to 600 words.", 600),
            ("Word count: 2500", 2500),
            ("Word limit: 3,000", 3000),
            ("Length (words): 2500-3000", 3000),
            ("| Words | 2500 |", 2500),
            ("Nombre de mots : 1500", 1500),
            ("one thousand five hundred words", 1500),
            ("fifteen hundred words", 1500),
            (
                "Introduction (300 words)\nMethod (600 words)\nDiscussion (800 words)",
                1700,
            ),
            ("Write 500 words.\n| Length is 500 words | 10% |", 500),
            ("Napisz 1500 s\u{142}\u{f3}w.", 1500),
            ("It was 1984. Words matter.", 0),
            ("Use 3 sources. Each is worth 10 points.", 0),
        ] {
            assert_eq!(read(text).words, words, "{text}");
        }
        for (text, pages) in [
            ("a 10-page essay", 10),
            ("8-10 pp.", 10),
            ("ten double-spaced pages", 10),
            ("2 pages", 2),
            ("Page count: 10", 10),
            ("thirty pages", 30),
            ("an eleven-page report", 11),
            ("Write 12 pages, 3000 words.", 12),
            ("Read Chapter 12, pages 40 to 55.", 0),
            ("Underline the thesis on page 4.", 0),
            ("5ページ", 5),
            ("5페이지", 5),
        ] {
            assert_eq!(read(text).pages, pages, "{text}");
        }
        assert_eq!(read("2400字以内で述べよ。").characters, 2400);
        assert_eq!(read("３０００字程度").characters, 3000);
        assert_eq!(read("3000자 이내").characters, 3000);
        assert_eq!(read("写一篇三千字的文章").characters, 3000);
        assert_eq!(read("三千字").characters, 3000);
        assert_eq!(read("3000个字").characters, 3000);
    }

    #[test]
    fn a_length_for_each_part_is_recognized() {
        for text in [
            "Write three essays of 600 words each.",
            "Write three essays of 600 words.",
            "Answer each question in 250 words.",
            "Write 8 discussion posts (250 words each).",
            "Write five paragraphs of 300 words.",
            "Escribe 200 palabras para cada pregunta.",
        ] {
            assert!(read(text).per_part, "{text}");
        }
        for text in [
            "Write one essay of 600 words.",
            "Write a five-paragraph essay of 500 words.",
            "Write 500 words.\nFour questions, 10 points each.",
            "Tu dois \u{e9}crire 300 mots.",
        ] {
            assert!(!read(text).per_part, "{text}");
        }
    }

    #[test]
    fn long_forms_match_whole_phrases() {
        for text in [
            "Write a term paper on tides.",
            "Write my dissertation on tides.",
            "Write a thesis on tides.",
            "Write my thesis about tides.",
            "Write an extended essay on tides.",
            "R\u{e9}digez votre m\u{e9}moire de master.",
        ] {
            assert!(is_long_form(&tokenize(text)), "{text}");
        }
        for text in [
            "Explain photosynthesis.",
            "State your hypothesis.",
            "Underline the thesis statement.",
            "Underline the thesis on page 4.",
            "Explain what a literature review is.",
            "Resume la tesis del autor.",
            "R\u{e9}digez une dissertation sur la libert\u{e9}.",
        ] {
            assert!(!is_long_form(&tokenize(text)), "{text}");
        }
    }
}
