//! Reads the printed mark in front of a question, such as `3.`, `(4)`, `2a)` or `Aufgabe 5:`.

use crate::helpers::fold_latin_diacritics;

/// Words that stand before the number of one question.
const QUESTION_WORDS: &[&str] = &[
    "question",
    "problem",
    "task",
    "q",
    "exercise",
    "card",
    "item",
    "pregunta",
    "ejercicio",
    "problema",
    "tarea",
    "tarjeta",
    "exercice",
    "probleme",
    "carte",
    "aufgabe",
    "frage",
    "ubung",
    "domanda",
    "esercizio",
    "questao",
    "exercicio",
    "\u{554f}",
    "\u{554f}\u{984c}",
    "\u{7b2c}",
    "\u{bb38}\u{c81c}",
    "\u{bb38}\u{d56d}",
];

/// Words that stand before the number or letter of a part with its own questions.
const PART_WORDS: &[&str] = &[
    "part",
    "section",
    "teil",
    "abschnitt",
    "partie",
    "parte",
    "seccion",
    "sezione",
    "secao",
    "\u{5927}\u{554f}",
];

/// Words used for a question on some sheets and for a part on others.
const EITHER_WORDS: &[&str] = &[
    "exercise",
    "exercice",
    "ejercicio",
    "esercizio",
    "exercicio",
    "aufgabe",
    "ubung",
    "activity",
    "actividad",
    "activite",
    "task",
    "set",
    "page",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `3. What` or `3) What`.
    List,
    /// `3.What`.
    Tight,
    /// `(3) What`.
    Paren,
    /// `3: What`.
    Colon,
    /// `5.1 What`.
    Dotted,
    /// `Question 3: What`.
    Word,
}

/// A printed mark at the start of a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    /// Printed number without leading zeros.
    pub number: String,
    pub sub: Option<char>,
    pub kind: Kind,
    /// Word before the number, folded.
    pub word: String,
    /// Bytes of the mark, with the space after it.
    pub len: usize,
}

impl Mark {
    /// The number, when it is a plain one.
    pub fn value(&self) -> Option<u32> {
        self.number.parse().ok()
    }
}

fn digit(c: char) -> Option<char> {
    match c {
        '0'..='9' => Some(c),
        '\u{ff10}'..='\u{ff19}' => char::from_digit(c as u32 - 0xff10, 10),
        _ => None,
    }
}

/// Reads one to three digits. Returns the number and the bytes it takes.
fn digits(text: &str) -> Option<(String, usize)> {
    let mut number = String::new();
    let mut len = 0;
    for c in text.chars() {
        let Some(d) = digit(c) else { break };
        number.push(d);
        len += c.len_utf8();
        if number.len() > 3 {
            return None;
        }
    }
    let number = number.trim_start_matches('0').to_owned();
    (!number.is_empty()).then_some((number, len))
}

/// `1.2`, read only where a space or the end follows.
fn dotted(text: &str) -> Option<(String, usize)> {
    let (major, a) = digits(text)?;
    let rest = text[a..].strip_prefix('.')?;
    let (minor, b) = digits(rest)?;
    let after = rest[b..].trim_start_matches(['.', ')', ':']);
    (after.is_empty() || after.starts_with(char::is_whitespace))
        .then(|| (format!("{major}.{minor}"), text.len() - after.len()))
}

fn spaces(text: &str) -> usize {
    text.len() - text.trim_start().len()
}

fn sub_letter(c: char) -> Option<char> {
    let c = c.to_ascii_lowercase();
    ('a'..='l').contains(&c).then_some(c)
}

/// Reads the mark of a lettered part or option: `a)`, `(a)`, `B.`. Returns the letter in lower
/// case and the bytes it takes, with the space after it.
pub(crate) fn letter(text: &str) -> Option<(char, usize)> {
    let inner = text.strip_prefix(['(', '\u{ff08}']);
    let body = inner.unwrap_or(text);
    let mut chars = body.chars();
    let sub = sub_letter(chars.next()?)?;
    let close = chars.next()?;
    let rest = chars.as_str();
    let fits = match close {
        ')' | '\u{ff09}' => true,
        '.' => inner.is_none() && (rest.is_empty() || rest.starts_with(char::is_whitespace)),
        _ => false,
    };
    fits.then(|| (sub, text.len() - rest.len() + spaces(rest)))
}

/// The text after a word such as `Question`.
pub(crate) fn after_question_word(text: &str) -> &str {
    let end = text.find(|c: char| !c.is_alphabetic()).unwrap_or(0);
    if QUESTION_WORDS.contains(&fold_latin_diacritics(&text[..end]).as_str()) {
        text[end..].trim_start()
    } else {
        text
    }
}

/// Small Roman numerals that number the parts of a question, in order.
const ROMAN: &[&str] = &[
    "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii",
];

/// Reads a part with a small Roman numeral: `ii)`, `(ii)` or `ii.`. Returns its place from 0 and
/// the bytes it takes, with the space after it.
pub(crate) fn roman(text: &str) -> Option<(usize, usize)> {
    let inner = text.strip_prefix('(');
    let body = inner.unwrap_or(text);
    let end = body.find(|c: char| !matches!(c, 'i' | 'v' | 'x'))?;
    let at = ROMAN.iter().position(|r| *r == &body[..end])?;
    let close = body[end..].chars().next()?;
    let rest = &body[end + close.len_utf8()..];
    let fits = close == ')'
        || matches!(close, '.' | ':')
            && inner.is_none()
            && (rest.is_empty() || rest.starts_with(char::is_whitespace));
    fits.then(|| (at, text.len() - rest.len() + spaces(rest)))
}

/// The Roman numeral at this place, counted from 0.
pub(crate) fn roman_numeral(at: usize) -> Option<&'static str> {
    ROMAN.get(at).copied()
}

/// Reads the mark at the start of `text`.
pub(crate) fn read(text: &str) -> Option<Mark> {
    let first = text.chars().next()?;
    if let Some(rest) = text.strip_prefix(['(', '\u{ff08}']) {
        let (number, len) = digits(rest)?;
        let after = rest[len..].strip_prefix([')', '\u{ff09}'])?;
        return Some(Mark {
            number,
            sub: None,
            kind: Kind::Paren,
            word: String::new(),
            len: text.len() - after.trim_start().len(),
        });
    }
    if ('\u{2460}'..='\u{2473}').contains(&first) {
        let after = &text[first.len_utf8()..];
        return Some(Mark {
            number: (first as u32 - 0x2460 + 1).to_string(),
            sub: None,
            kind: Kind::Paren,
            word: String::new(),
            len: text.len() - after.trim_start().len(),
        });
    }
    if digit(first).is_some() {
        return plain(text);
    }
    worded(text)
}

fn plain(text: &str) -> Option<Mark> {
    let mark = |number, sub, kind, rest: &str| Mark {
        number,
        sub,
        kind,
        word: String::new(),
        len: text.len() - rest.trim_start().len(),
    };
    if let Some((number, len)) = dotted(text) {
        return Some(mark(number, None, Kind::Dotted, &text[len..]));
    }
    let (number, len) = digits(text)?;
    let rest = &text[len..];
    // `2a)`, `2a.`, `2(a)` and `2.a)`.
    let compact = rest.strip_prefix('.').unwrap_or(rest);
    if let Some((sub, used)) = letter(compact)
        && (compact.len() == rest.len() || compact[..used].contains(')'))
    {
        return Some(mark(number, Some(sub), Kind::List, &compact[used..]));
    }
    // `1 - Name a planet`, but not `12 - 5 =`.
    if let Some(after) = [" - ", " \u{2013} "]
        .iter()
        .find_map(|d| rest.strip_prefix(d))
        && after
            .chars()
            .filter(|c| !c.is_whitespace())
            .take(2)
            .filter(|c| c.is_alphabetic())
            .count()
            == 2
    {
        return Some(mark(number, None, Kind::Colon, after));
    }
    let mut chars = rest.chars();
    let close = chars.next()?;
    let mut after = chars.as_str();
    if !matches!(
        close,
        '.' | ')' | ':' | ']' | '\u{ff0e}' | '\u{ff09}' | '\u{3001}'
    ) {
        return None;
    }
    if close == '.' {
        after = after.strip_prefix(')').unwrap_or(after);
    }
    let kind = match after.chars().next() {
        None => Kind::List,
        Some(c) if c.is_whitespace() => Kind::List,
        Some(_) if close == ':' || close == ']' => return None,
        Some(c) if digit(c).is_some() => {
            if close == '.' {
                return None;
            }
            Kind::Tight
        }
        Some(c) if c.is_alphabetic() || "\u{bf}\u{a1}\"\u{201c}'(_$\u{ab}\u{300c}".contains(c) => {
            Kind::Tight
        }
        Some(_) => return None,
    };
    let kind = if close == ':' { Kind::Colon } else { kind };
    Some(mark(number, None, kind, after))
}

fn worded(text: &str) -> Option<Mark> {
    let (word, rest) = if let Some(rest) = text.strip_prefix('#') {
        // `#1` is a number. `# 1` is a heading.
        rest.starts_with(|c: char| digit(c).is_some())
            .then(|| ("#".to_owned(), rest))?
    } else {
        let end = text.find(|c: char| !c.is_alphabetic())?;
        let word = fold_latin_diacritics(&text[..end]);
        let rest = &text[end..];
        if word == "no" || word == "nr" || word == "n" {
            let rest = rest.strip_prefix(['.', '\u{b0}', '\u{ba}'])?;
            (word, rest.trim_start())
        } else if QUESTION_WORDS.contains(&word.as_str()) || EITHER_WORDS.contains(&word.as_str()) {
            (word, rest.trim_start_matches([' ', '#', '\u{a0}']))
        } else {
            return None;
        }
    };
    let (number, len) = dotted(rest)
        .map(|(n, _)| {
            let len = n.len().min(rest.len());
            (n, len)
        })
        .or_else(|| digits(rest))?;
    let mut rest = rest.get(len..)?;
    rest = rest
        .strip_prefix(['\u{554f}', '\u{984c}', '\u{9898}'])
        .unwrap_or(rest);
    let mut sub = None;
    if let Some(c) = rest.chars().next().and_then(sub_letter)
        && !rest[1..].starts_with(char::is_alphanumeric)
    {
        sub = Some(c);
        rest = &rest[1..];
    }
    let asian = word.chars().any(crate::quality::is_cjk);
    let trimmed = rest.trim_start();
    let after = match trimmed.chars().next() {
        None => "",
        Some('(') => trimmed,
        Some(c @ ('.' | ')' | ':' | '-' | '\u{2013}' | '\u{2014}' | '\u{ff1a}' | '\u{ff0e}')) => {
            let after = &trimmed[c.len_utf8()..];
            if c == '.' && after.starts_with(|c: char| digit(c).is_some()) {
                return None;
            }
            after
        }
        Some(_) if (asian || word == "#" || word == "q") && rest.len() > trimmed.len() => trimmed,
        Some(_) => return None,
    };
    Some(Mark {
        number,
        sub,
        kind: Kind::Word,
        word,
        len: text.len() - after.trim_start().len(),
    })
}

/// Whether a question word may also name a part with its own questions.
pub(crate) fn may_be_part(word: &str) -> bool {
    EITHER_WORDS.contains(&word) || matches!(word, "problem" | "question")
}

/// What identifies a part: its printed letter or number, or else its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PartKey {
    Id(String),
    Name(String),
}

/// `II` and `2` are the same part. Single letters other than I, V and X stay letters.
pub(crate) fn part_id(raw: &str) -> Option<String> {
    let upper = raw.to_uppercase();
    if let Some((number, len)) = digits(raw) {
        return (len == raw.len()).then_some(number);
    }
    let roman = [
        "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII",
    ];
    if let Some(at) = roman.iter().position(|r| *r == upper) {
        return Some((at + 1).to_string());
    }
    (upper.len() == 1 && upper.starts_with(|c: char| c.is_ascii_uppercase())).then_some(upper)
}

/// Letters and digits only, folded.
pub(crate) fn plain_text(text: &str) -> String {
    fold_latin_diacritics(text)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Reads `Part B`, `Teil 2: Lesen` or `Section III`. Returns the printed words up to the letter
/// or number.
pub(crate) fn part_heading(line: &str, either: bool) -> Option<(String, PartKey)> {
    let text = line.trim();
    if text.chars().count() > 120 {
        return None;
    }
    let end = text.find(|c: char| !c.is_alphabetic())?;
    let word = fold_latin_diacritics(&text[..end]);
    let known = PART_WORDS.contains(&word.as_str())
        || either && (EITHER_WORDS.contains(&word.as_str()) || may_be_part(&word));
    if !known {
        return None;
    }
    let rest = text[end..].trim_start();
    let id_len = rest
        .find(|c: char| !c.is_alphanumeric())
        .unwrap_or(rest.len());
    let id = part_id(&rest[..id_len])?;
    let after = rest[id_len..].trim_start();
    let fits = match after.chars().next() {
        Some('.') => !after[1..].starts_with(|c: char| digit(c).is_some()),
        None | Some(':' | ')' | '(' | '-' | '\u{2013}' | '\u{2014}' | '\u{ff1a}' | ',' | '|') => {
            true
        }
        Some(c) => c.is_uppercase() && !after.ends_with(['.', '?', ',']),
    };
    let shown = text[..text.len() - rest.len() + id_len].to_owned();
    fits.then_some((shown, PartKey::Id(id)))
}

/// Reads `II. Verbs` or `B) Grammar`, where the letter or number names a part.
pub(crate) fn short_part_heading(line: &str) -> Option<(String, PartKey)> {
    let text = line.trim();
    let end = text.find(['.', ')', ':'])?;
    let id = part_id(&text[..end])?;
    let rest = &text[end + 1..];
    let fits = id.len() <= 2
        && !text.starts_with(|c: char| digit(c).is_some())
        && text[..end].chars().all(char::is_uppercase)
        && text.chars().count() <= 60
        && rest.starts_with(char::is_whitespace)
        && rest.trim().chars().filter(|c| c.is_alphabetic()).count() >= 3
        && !rest.contains(['?', '_', '=']);
    fits.then(|| (text.to_owned(), PartKey::Id(id)))
}

/// The key of a part as it is stored in a label.
pub(crate) fn part_key(part: &str) -> PartKey {
    part_heading(part, true)
        .or_else(|| short_part_heading(part))
        .map_or_else(|| PartKey::Name(plain_text(part)), |(_, key)| key)
}
