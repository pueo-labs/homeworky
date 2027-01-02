//! The question forms, each matched against the whole text.
//!
//! A form turns the words of a worksheet into something to tap or say. What fits no form is for
//! the grown-up. [`doubt`] says which questions may need more than their own words.

use super::hear::{number_value, words};
use super::lines::{Direction, direction, is_title, segments};
use super::read::{Piece, sentences};
use super::{Card, HIGHEST_NUMBER, Picture, Stand, Task};

pub(super) const MAX_OPTIONS: usize = 8;
pub(super) const MAX_OPTION: usize = 40;
/// No question for a young child is longer.
const MAX_SOURCE: usize = 2_000;
const MAX_TOKENS: usize = 90;
const MAX_ROW: u32 = 50;

pub(super) const PAPER: &str = "For a pencil, crayons or scissors. Please do it on paper.";
pub(super) const UNKNOWN: &str = "I could not turn this into something to tap. Press Change to write it yourself, or do it on paper.";
const GROUPS: &str = "There may be more than one group to count. Please do it together.";
const TABLE: &str = "I cannot ask about a table. Please do it together.";
const TOO_MANY: &str = "Too many choices for one page. Please do it on paper.";
const TOO_BIG: &str = "The numbers are too big to tap. Please do it on paper.";
pub(super) const NO_WORDS: &str =
    "There are no words here, so it is probably a picture. Please do it together.";
pub(super) const NO_STORY: &str =
    "The story is not on this page. Read it to your child first, or do these together.";
const LEANS: &str = "These may need a picture, a story or another question. I see only the words.";

type Cards = Result<Vec<Card>, &'static str>;

/// What a question may lean on.
#[derive(Clone, Default)]
pub(super) struct Around {
    /// The direction right above it.
    pub told: String,
    /// Words to choose from that stand above several questions.
    pub bank: Vec<String>,
    /// What was counted in the question before it.
    pub before: Option<Counted>,
}

/// Things that were just counted.
#[derive(Clone)]
pub(super) struct Counted {
    /// The question that asked for it.
    asked: String,
    count: u32,
    shape: &'static str,
    noun: String,
}

// Words and signs

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Tok {
    Word(String),
    Num(u32),
    Blank,
    /// Any other sign. `#` stands for a time, price, fraction or decimal.
    Mark(char),
}

pub(super) fn tokens(text: &str) -> Vec<Tok> {
    let chars: Vec<char> = text.chars().collect();
    let at = |i: usize| chars.get(i).copied().unwrap_or(' ');
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let from = i;
        if c.is_ascii_digit() {
            while at(i).is_ascii_digit() {
                i += 1;
            }
            let joined = matches!(at(i), '.' | ':' | ',' | '/') && at(i + 1).is_ascii_digit();
            if at(i).is_alphabetic() || joined {
                while !at(i).is_whitespace() {
                    i += 1;
                }
                out.push(Tok::Mark('#'));
                continue;
            }
            let digits: String = chars[from..i].iter().collect();
            out.push(digits.parse().map_or(Tok::Mark('#'), Tok::Num));
        } else if c.is_alphabetic() {
            while at(i).is_alphanumeric()
                || matches!(at(i), '\'' | '-') && at(i + 1).is_alphabetic()
            {
                i += 1;
            }
            let word: String = chars[from..i].iter().filter(|c| **c != '\'').collect();
            out.push(Tok::Word(word.to_lowercase()));
        } else if c == '_' {
            while at(i) == '_' {
                i += 1;
            }
            // "c_t" and "_at" miss a letter.
            let inside = at(i).is_alphabetic() || from > 0 && at(from - 1).is_alphabetic();
            out.push(if inside { Tok::Mark('_') } else { Tok::Blank });
        } else if c == '/' && at(i + 1).is_alphabetic() && from > 0 && at(from - 1) == ' ' {
            // The sound /m/ or /sh/.
            let len = (1..4).find(|n| at(i + 1 + n) == '/');
            if let Some(len) = len.filter(|n| (1..=*n).all(|k| at(i + k).is_alphabetic())) {
                let sound: String = chars[i + 1..=i + len].iter().collect();
                out.push(Tok::Word(sound.to_lowercase()));
                i += len + 2;
            } else {
                out.push(Tok::Mark('/'));
                i += 1;
            }
        } else {
            i += 1;
            if !c.is_whitespace() && !matches!(c, '"' | '`') {
                out.push(Tok::Mark(c));
            }
        }
    }
    out
}

/// How many places for an answer `text` has, however long each line is.
pub(super) fn gaps(text: &str) -> usize {
    tokens(text).iter().filter(|t| **t == Tok::Blank).count()
}

/// Drops what only marks the place for an answer: blanks, an arrow, an empty pair of brackets.
pub(super) fn without_answer_space(toks: &mut Vec<Tok>) {
    loop {
        let keep = match &toks[..] {
            [rest @ .., Tok::Mark('-'), Tok::Mark('>')]
            | [rest @ .., Tok::Mark('('), Tok::Mark(')')]
            | [rest @ .., Tok::Blank | Tok::Mark('.' | ':' | '!')] => rest.len(),
            _ => return,
        };
        toks.truncate(keep);
    }
}

fn plain(toks: &[Tok]) -> bool {
    toks.iter().all(|t| matches!(t, Tok::Word(_) | Tok::Num(_)))
}
pub(super) fn singular(word: &str) -> String {
    for (many, one) in [
        ("children", "child"),
        ("people", "person"),
        ("mice", "mouse"),
        ("feet", "foot"),
        ("teeth", "tooth"),
        ("geese", "goose"),
        ("leaves", "leaf"),
    ] {
        if word == many {
            return one.into();
        }
    }
    if let Some(stem) = word.strip_suffix("ies").filter(|s| s.len() > 1) {
        return format!("{stem}y");
    }
    for end in ["xes", "ches", "shes", "sses"] {
        if word.ends_with(end) {
            return word[..word.len() - 2].into();
        }
    }
    match word.strip_suffix('s') {
        Some(stem) if stem.len() > 1 && !stem.ends_with(['s', 'u', 'i']) => stem.into(),
        _ => word.into(),
    }
}

pub(super) fn is_plural(word: &str) -> bool {
    singular(word) != word || matches!(word, "fish" | "sheep" | "deer" | "men" | "women")
}

// Patterns

/// Matches `pattern` against all of `toks` and gives what the slots stand for.
///
/// A pattern is a list of `word`, `this|that`, `{slot}`, `.`, `?` and `( group )`. A `~` at the
/// end makes an item optional. Slots: `{n}` and `{m}` are numbers, `{c}` a color or size, `{P}`
/// a pronoun or the person in `{A}`, all others one word. A slot that comes again must be the
/// same word.
pub(super) fn fits(pattern: &str, toks: &[Tok]) -> Option<Vec<(char, String)>> {
    let items: Vec<&str> = pattern.split_whitespace().collect();
    let mut found = Vec::new();
    step(&items, toks, &mut found).then_some(found)
}

pub(super) fn fits_any(patterns: &[&str], toks: &[Tok]) -> Option<Vec<(char, String)>> {
    patterns.iter().find_map(|p| fits(p, toks))
}

fn step(items: &[&str], toks: &[Tok], found: &mut Vec<(char, String)>) -> bool {
    let Some((&item, rest)) = items.split_first() else {
        return toks.is_empty();
    };
    let known = found.len();
    if item == "(" {
        let mut depth = 1;
        let Some(end) = rest.iter().position(|i| {
            depth += i32::from(*i == "(") - i32::from(i.starts_with(')'));
            depth == 0
        }) else {
            return false;
        };
        let after = &rest[end + 1..];
        let inside: Vec<&str> = rest[..end].iter().chain(after).copied().collect();
        if step(&inside, toks, found) {
            return true;
        }
        found.truncate(known);
        return rest[end] == ")~" && step(after, toks, found);
    }
    let (item, optional) = item.strip_suffix('~').map_or((item, false), |i| (i, true));
    if let Some((tok, left)) = toks.split_first()
        && one(item, tok, found)
    {
        if step(rest, left, found) {
            return true;
        }
        found.truncate(known);
    }
    optional && step(rest, toks, found)
}

fn one(item: &str, tok: &Tok, found: &mut Vec<(char, String)>) -> bool {
    const COLORS: [&str; 15] = [
        "red", "blue", "green", "yellow", "orange", "pink", "purple", "brown", "black", "white",
        "big", "small", "little", "new", "toy",
    ];
    let Some(name) = item
        .strip_prefix('{')
        .and_then(|i| i.strip_suffix('}'))
        .and_then(|i| i.chars().next())
    else {
        return match tok {
            Tok::Word(word) => item.split('|').any(|i| i == word),
            Tok::Mark(mark) => item.chars().eq([*mark]),
            _ => false,
        };
    };
    if matches!(name, 'n' | 'm') {
        let value = match tok {
            Tok::Num(n) => Some(*n),
            Tok::Word(word) => number_value(word),
            _ => None,
        };
        return value.is_some_and(|n| {
            found.push((name, n.to_string()));
            true
        });
    }
    let Tok::Word(word) = tok else { return false };
    if number_value(word).is_some() {
        return false;
    }
    let get = |name: char| found.iter().find(|f| f.0 == name).map(|f| f.1.clone());
    let fine = match name {
        'c' => COLORS.contains(&word.as_str()),
        'P' => {
            let person = matches!(word.as_str(), "he" | "she" | "they");
            get('A').as_ref() == Some(word)
                || person && get('P').is_none_or(|p| p == *word || Some(&p) == get('A').as_ref())
        }
        'x' => true,
        'A' | 'B' => !matches!(
            word.as_str(),
            "each" | "every" | "everyone" | "everybody" | "nobody"
        ),
        _ => get(name).is_none_or(|w| singular(&w) == singular(word)),
    };
    if fine {
        found.push((name, word.clone()));
    }
    fine
}

fn slot(found: &[(char, String)], name: char) -> Option<&str> {
    found.iter().find(|f| f.0 == name).map(|f| f.1.as_str())
}

pub(super) fn is_generic(text: &str) -> bool {
    text.trim().is_empty()
        || direction(text).is_some_and(|all| {
            use Direction::{Add, Any, Missing, Solve, Subtract};
            all.iter()
                .all(|d| matches!(d, Any | Solve | Add | Subtract | Missing))
        })
}

// Text for the screen and for the voice

/// The question without answer space and quote marks, in words for tapping.
fn on_screen(text: &str) -> String {
    let mut out = text.to_owned();
    for (from, to) in [("->", " "), ("( )", " "), ("()", " "), ("`", ""), ("*", "")] {
        out = out.replace(from, to);
    }
    let mut out = out
        .split_whitespace()
        .map(|w| {
            let core = w.trim_matches(['.', ',', ':', '?']);
            match core.strip_prefix('/').and_then(|c| c.strip_suffix('/')) {
                Some(sound) if !sound.is_empty() => w.replace(core, &format!("\"{sound}\"")),
                _ => w.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    for (word, tap) in [
        ("Circle ", "Tap "),
        ("Underline ", "Tap "),
        ("Tick ", "Tap "),
        ("Check ", "Tap "),
        ("Mark ", "Tap "),
    ] {
        if let Some(rest) = out.strip_prefix(word) {
            out = format!("{tap}{rest}");
        }
    }
    while let Some(rest) = out.strip_prefix("___") {
        out = rest.trim_start().to_owned();
    }
    while let Some(rest) = out.strip_suffix("___") {
        out = rest.trim_end().to_owned();
    }
    let mut out = out.trim().trim_end_matches([':', ',', ' ']).to_owned();
    if !out.is_empty() && !out.ends_with(['.', '?', '!']) {
        out.push('.');
    }
    capital(&out)
}

/// Only what a voice can say: no drawings and no marks, and "blank" for a gap.
#[must_use]
pub fn aloud(text: &str) -> String {
    let text = text
        .split_inclusive(char::is_whitespace)
        .map(|word| match word.trim() {
            "<" => " less than ",
            ">" => " greater than ",
            "=" => " equals ",
            _ => word,
        })
        .collect::<String>()
        .replace("___", " blank ")
        .replace('&', " and ")
        .replace('%', " percent");
    let chars: Vec<char> = text.chars().collect();
    let letter = |i: Option<usize>| {
        i.and_then(|i| chars.get(i))
            .is_some_and(|c| c.is_alphanumeric())
    };
    let kept: String = chars
        .iter()
        .enumerate()
        .map(|(i, c)| match c {
            '/' if letter(i.checked_sub(1)) || letter(Some(i + 1)) => ',',
            // Within a word, and not as a bullet.
            '-' | '\'' if letter(i.checked_sub(1)) && letter(Some(i + 1)) => *c,
            c if c.is_alphanumeric()
                || matches!(c, '.' | ',' | '?' | '!' | ':' | ';' | '+' | '=') =>
            {
                *c
            }
            _ => ' ',
        })
        .collect();
    let mut out = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    for mark in [".", ",", "?", "!", ":"] {
        out = out.replace(&format!(" {mark}"), mark);
    }
    out.trim_start_matches([',', '.', ':', ' ']).to_owned()
}

fn capital(word: &str) -> String {
    let mut c = word.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

// Cards
pub(super) fn card(source: &str, show: String, say: &str, task: Task) -> Card {
    Card {
        id: String::new(),
        mark: String::new(),
        source: source.trim().to_owned(),
        show,
        say: aloud(say),
        story: None,
        above: String::new(),
        task,
        stand: Stand::Check,
        picture: None,
        answer: None,
    }
}

/// A question that the child cannot answer on screen.
pub(super) fn on_paper(source: &str, why: &str) -> Card {
    Card {
        stand: Stand::Kept(why.to_owned()),
        ..card(source, source.trim().to_owned(), "", Task::Paper)
    }
}

fn known_number(
    source: &str,
    show: String,
    n: u32,
    picture: Option<Picture>,
) -> Result<Card, &'static str> {
    let highest = match n {
        0..=10 => 10,
        11..=20 => 20,
        21..=HIGHEST_NUMBER => HIGHEST_NUMBER,
        _ => return Err(TOO_BIG),
    };
    let say = show.clone();
    Ok(Card {
        picture,
        answer: Some(n),
        ..card(source, show, &say, Task::Number { highest })
    })
}

pub(super) fn choice(
    source: &str,
    show: String,
    options: Vec<String>,
    many: bool,
) -> Result<Card, &'static str> {
    if options.len() > MAX_OPTIONS || options.iter().any(|o| o.chars().count() > MAX_OPTION) {
        return Err(TOO_MANY);
    }
    let mut seen: Vec<String> = options.iter().map(|o| o.to_lowercase()).collect();
    seen.sort();
    seen.dedup();
    if options.len() < 2 || seen.len() < options.len() {
        return Err(UNKNOWN);
    }
    let say = match &options[..] {
        [a, b] if !many => format!("{show} {a}, or {b}?"),
        _ => format!("{show} {}.", options.join(". ")),
    };
    Ok(card(source, show, &say, Task::Choose { options, many }))
}

// Lists

fn option(raw: &str) -> Option<String> {
    let text: String = raw
        .replace(['`', '"'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let text = text.trim_end_matches(['.', '_', ' ', ':']).to_owned();
    let toks = tokens(&text);
    (!toks.is_empty() && plain(&toks)).then_some(text)
}

fn options_from(raw: &[String]) -> Option<Vec<String>> {
    raw.iter().map(|o| option(o)).collect()
}

/// `a, b or c`, `a / b`, or plain words with spaces between them.
fn list(raw: &str) -> Option<Vec<String>> {
    const PROSE: [&str; 20] = [
        "the", "is", "a", "an", "are", "and", "to", "of", "in", "was", "it", "he", "she", "they",
        "at", "on", "my", "i", "we", "you",
    ];
    let raw = raw.trim().trim_end_matches(['_', ' ']);
    let signs: Vec<char> = [',', ';', '/', '|']
        .into_iter()
        .filter(|s| raw.contains(*s))
        .collect();
    let parts: Vec<&str> = match signs[..] {
        [sign] => {
            let mut parts: Vec<&str> = raw.split(sign).map(str::trim).collect();
            let last = parts.pop()?;
            let bare = ["or ", "and "]
                .iter()
                .find_map(|p| last.strip_prefix(p))
                .unwrap_or(last);
            parts.extend(bare.split(" or "));
            parts
        }
        [] if raw.contains(" or ") => raw.split(" or ").collect(),
        // "polar bear  desk" are two things. With single spaces only, nobody can tell.
        [] if raw.contains("  ") => segments(raw).collect(),
        [] => {
            let parts: Vec<&str> = raw.split_whitespace().collect();
            if !parts
                .iter()
                .all(|p| p.chars().count() == 1 || p.bytes().all(|b| b.is_ascii_digit()))
            {
                return None;
            }
            parts
        }
        // "cat/hat, dog/sun" is a list of pairs.
        _ => return None,
    };
    let items: Vec<String> = parts.iter().map(|p| option(p)).collect::<Option<_>>()?;
    let words = |i: &String| i.split_whitespace().count();
    // "The dog ran." after a colon is a sentence.
    let sentence = signs.is_empty()
        && !raw.contains(" or ")
        && (raw.ends_with('.')
            || items
                .iter()
                .any(|i| i.chars().count() > 1 && PROSE.contains(&i.to_lowercase().as_str())));
    (items.len() > 1 && !sentence && items.iter().all(|i| words(i) <= 4)).then_some(items)
}

/// Splits `question (a, b, c) ___` or `question: a b c` into the question and its list.
fn with_list(text: &str) -> Option<(String, Vec<String>)> {
    let text = text.trim().trim_end_matches(['_', ' ', '>', '-', '.']);
    if let Some(at) = text.find('(') {
        let inner = text[at + 1..].strip_suffix(')')?;
        let lead = text[..at].trim().trim_end_matches(':');
        if inner.contains(['(', ')']) || lead.contains(':') {
            return None;
        }
        // Cards named one after another are a list only with something between them.
        let separated = inner.contains([',', '/', ';']) || inner.contains(" or ");
        return separated
            .then(|| list(inner))?
            .map(|items| (lead.to_owned(), items));
    }
    // "Which word is a color? red, run"
    if let Some((lead, raw)) = text.split_once('?') {
        let separated = raw.contains([',', '/']) || raw.contains(" or ") || raw.contains("  ");
        let good = separated && !raw.contains([':', '?']) && !lead.contains(':');
        return good
            .then(|| list(raw))?
            .map(|items| (format!("{lead}?"), items));
    }
    let (lead, raw) = text.split_once(':')?;
    // 8:00 is a time.
    let time = lead.ends_with(|c: char| c.is_ascii_digit())
        && raw.starts_with(|c: char| c.is_ascii_digit());
    if raw.contains(':') || time {
        return None;
    }
    list(raw).map(|items| (lead.to_owned(), items))
}

// Questions

/// Verbs for work on paper or with the body.
const HANDS: [&str; 22] = [
    "draw", "trace", "color", "colour", "cut", "glue", "paste", "match", "connect", "fold", "copy",
    "sing", "clap", "jump", "practice", "build", "cross", "shade", "stomp", "hop", "act", "dance",
];
/// Words that may come before an instruction.
const JOINS: [&str; 6] = ["then", "and", "now", "please", "next", "first"];
const PICKING: [&str; 9] = [
    "circle",
    "choose",
    "pick",
    "find",
    "underline",
    "tick",
    "check",
    "mark",
    "tap",
];
fn has_word(toks: &[Tok], list: &[&str]) -> bool {
    toks.iter()
        .any(|t| matches!(t, Tok::Word(w) if list.contains(&w.as_str())))
}

fn first_word(toks: &[Tok]) -> &str {
    match toks.first() {
        Some(Tok::Word(w)) => w,
        _ => "",
    }
}

/// Whether `text` starts with a word that tells someone to do something.
pub(super) fn is_task(text: &str) -> bool {
    const MORE: [&str; 13] = [
        "count", "add", "subtract", "sort", "put", "write", "tell", "say", "look", "read", "fill",
        "solve", "spell",
    ];
    let toks = tokens(text);
    let first = first_word(&toks);
    PICKING.contains(&first) || MORE.contains(&first) || HANDS.contains(&first)
}

/// Whether a word of a direction stands for something that only the paper shows.
pub(super) fn shows_more(word: &str) -> bool {
    SEEN.contains(&word) && !matches!(word, "problem" | "line" | "row" | "missing" | "page")
}

/// Whether a direction asks for a pencil, crayons or scissors.
pub(super) fn is_for_hands(text: &str) -> bool {
    HANDS.contains(&first_word(&tokens(text)))
}

/// Whether a direction asks to choose.
pub(super) fn is_picking(text: &str) -> bool {
    PICKING.contains(&first_word(&tokens(text)))
}

/// Takes a short heading such as `Counting Apples:` off the front.
fn drop_label(text: &str) -> &str {
    let Some((label, rest)) = text.split_once(':') else {
        return text;
    };
    let own: Vec<String> = words(rest).iter().map(|w| singular(w)).collect();
    // A topic, or words that the question says again: "Counting Apples: Count the apples".
    let heading = rest.chars().any(char::is_alphabetic)
        && !label.contains(['`', '"'])
        && !label.contains(" or ")
        && !is_task(label)
        && (is_title(label)
            || tokens(label).iter().all(|t| match t {
                Tok::Word(w) => own.contains(&singular(w)) || is_title(w) || w == "vs",
                Tok::Mark(mark) => *mark == '.',
                _ => false,
            }));
    if heading { rest.trim() } else { text }
}

/// Every question in `piece`.
pub(super) fn read_piece(piece: &Piece, around: &Around) -> Vec<Card> {
    let source = piece.source();
    let found = if source.len() > MAX_SOURCE {
        Err(UNKNOWN)
    } else if piece.table {
        Err(TABLE)
    } else {
        questions(piece, &source, around)
    };
    found.unwrap_or_else(|why| vec![on_paper(&source, why)])
}

fn questions(piece: &Piece, source: &str, around: &Around) -> Cards {
    let whole = piece.text.trim();
    let flat = whole.replace('\n', " ");
    let text = drop_label(&flat);
    let told = around.told.as_str();
    // "hop   hen   top" is a row of words.
    let own = if segments(text).count() > 2 { "" } else { text };
    if [own, told].into_iter().flat_map(sentences).any(|s| {
        let toks = tokens(&s);
        let start = toks
            .iter()
            .position(|t| !matches!(t, Tok::Word(w) if JOINS.contains(&w.as_str())));
        HANDS.contains(&first_word(&toks[start.unwrap_or(0)..]))
    }) {
        return Err(PAPER);
    }
    if !piece.options.is_empty() {
        if let Some(cards) = sorted(text, &piece.options, whole) {
            return cards;
        }
        // Small questions of their own under a plain instruction.
        if piece
            .options
            .iter()
            .any(|t| t.contains(['?', '=']) || t.contains("___") && t.contains(' '))
        {
            return if is_generic(text) {
                Ok(small_questions(whole, &piece.options, around))
            } else {
                Err(UNKNOWN)
            };
        }
        let options = options_from(&piece.options).ok_or(UNKNOWN)?;
        let judged = true_or_false(&options).is_some();
        let (lead, item) = if (text.is_empty() || is_one_thing(text)) && picks_or_asks(told) {
            (told, text)
        } else {
            (text, "")
        };
        if judged {
            return judge(text, source, &options).map(|c| vec![c]);
        }
        return choose(lead, item, options, source).map(|c| vec![c]);
    }
    if whole.contains(['=', '+']) || fits("what is {n} - {m} ?", &tokens(whole)).is_some() {
        let whole = whole.trim_end_matches('.');
        return sums(whole, source).or_else(|why| in_words(whole, source).ok_or(why));
    }
    if let Some(cards) = sorted(text, &[], whole) {
        return cards;
    }
    if let Some(card) = named_in_direction(text, source, told) {
        return card.map(|c| vec![c]);
    }
    if let Some(card) = counting(text, source, told) {
        return card.map(|c| vec![c]);
    }
    if let Some(card) = yes_or_true(text, source, told) {
        return card.map(|c| vec![c]);
    }
    if let Some((lead, options)) = with_list(text) {
        return choose(&lead, "", options, source).map(|c| vec![c]);
    }
    if let Some(card) = picked_on_one_line(text, source) {
        return card.map(|c| vec![c]);
    }
    if let Some(card) = numbers_with_a_gap(text, source, told) {
        return card.map(|c| vec![c]);
    }
    if let Some(card) = row_to_pick_from(text, source, told) {
        return card.map(|c| vec![c]);
    }
    let mut toks = tokens(text);
    // "What is your favorite color? ___" is not about the words in the box.
    let about_the_child = text.trim_end_matches(['_', ' ']).ends_with('?')
        && toks.last() == Some(&Tok::Blank)
        && has_word(&toks, &["your", "you"]);
    if !around.bank.is_empty()
        && !is_task(text)
        && toks.iter().filter(|t| **t == Tok::Blank).count() == 1
        && !about_the_child
    {
        return choose(text, "", around.bank.clone(), source).map(|c| vec![c]);
    }
    without_answer_space(&mut toks);
    if toks.len() > MAX_TOKENS {
        return Err(UNKNOWN);
    }
    if let Some(card) = follow_up(text, source, around) {
        return card.map(|c| vec![c]);
    }
    if finishes(text) {
        let show = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let say = format!("Finish the sentence. {show}");
        return Ok(vec![card(source, show, &say, Task::Say)]);
    }
    if has_word(&toks, &["many"]) {
        return how_many(&toks, text, source).map(|c| vec![c]);
    }
    if let Some(card) = this_or_that(&toks, text, source) {
        return card.map(|c| vec![c]);
    }
    say_it(&toks, text, source).map(|c| vec![c])
}

/// "1. cat   dog   hat   sun" under "Circle the word that rhymes with the first word."
fn row_to_pick_from(text: &str, source: &str, told: &str) -> Option<Result<Card, &'static str>> {
    let row: Vec<String> = segments(text).map(str::to_owned).collect();
    // "Read the words." asks for nothing more.
    let all = sentences(told);
    let ready = |s: &&String| direction(s) == Some(vec![Direction::Any]);
    let told = &all[all.iter().take_while(ready).count()..].join(" ");
    if row.len() < 2 || !picks_or_asks(told) || row.iter().any(|i| words(i).len() > 3) {
        return None;
    }
    // "tree   L   N" under "Circle L for living or N for nonliving."
    let named = words(told);
    let is_named = |cell: &String| words(cell).iter().all(|w| named.contains(w));
    let of_each = fits(
        "where|what does|do each|every {x} {x} {x}~ ?",
        &tokens(sentences(told).first().map_or("", String::as_str)),
    )
    .is_some();
    let (item, row) = match &row[..] {
        [item, rest @ ..] if rest.len() > 1 && !is_named(item) && rest.iter().all(is_named) => {
            (item.as_str(), rest)
        }
        // "bird   nest   cave   pond" under "Where does each animal live?"
        [item, rest @ ..] if rest.len() > 1 && of_each => (item.as_str(), rest),
        all => ("", all),
    };
    Some(
        options_from(row)
            .ok_or(UNKNOWN)
            .and_then(|options| choose(told, item, options, source)),
    )
}

/// "Circle the vowels.   a   b   e"
fn picked_on_one_line(text: &str, source: &str) -> Option<Result<Card, &'static str>> {
    let all: Vec<&str> = segments(text).collect();
    let (lead, row) = all.split_first()?;
    let good = is_picking(lead)
        && sentences(lead).len() == 1
        && words(lead).len() > 2
        && row.len() > 1
        && row.iter().all(|i| words(i).len() <= 3 && !is_task(i));
    if !good {
        return None;
    }
    let row: Vec<String> = row.iter().map(|i| (*i).to_owned()).collect();
    Some(
        options_from(&row)
            .ok_or(UNKNOWN)
            .and_then(|options| choose(lead, "", options, source)),
    )
}

/// `4 tens and 6 ones = ___`: a number that the child works out.
fn in_words(text: &str, source: &str) -> Option<Vec<Card>> {
    let (left, right) = text.split_once('=')?;
    let plain = !left.contains(['+', '-', '_', '?', '='])
        && left.contains(char::is_alphabetic)
        && tokens(right).iter().all(|t| *t == Tok::Blank);
    let toks = tokens(left);
    let small = amounts(&toks).iter().all(|n| *n <= HIGHEST_NUMBER);
    let big = has_word(&toks, &["hundred", "hundreds", "thousand", "thousands"]);
    let all = plain && small && !big && !amounts(&toks).is_empty() && !is_task(left);
    all.then(|| {
        let show = format!(
            "{} = ?",
            left.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        let say = format!("{} equals what number?", left.trim());
        let highest = HIGHEST_NUMBER;
        vec![card(source, show, &say, Task::Number { highest })]
    })
}

/// A word or a number under "Write even or odd.", "Write L for living or N for nonliving." and
/// "Write the number that comes before."
fn named_in_direction(text: &str, source: &str, told: &str) -> Option<Result<Card, &'static str>> {
    const TWO: [&str; 3] = [
        "write|circle|choose {a} or {b} ( for each|every {x} )~",
        "write|circle|choose {a} or {b} for each|every {n}",
        "write|circle {a} for {x} {x}~ or|and {b} for {x} {x}~",
    ];
    if direction(told).is_some() || !text.contains("___") {
        return None;
    }
    let mut toks = tokens(told);
    without_answer_space(&mut toks);
    let places = gaps(text);
    let item = text.trim_matches(['_', ' ', '.']);
    if fits("write the number that comes before|after", &toks).is_some() {
        let n: u32 = item.parse().ok()?;
        let before = has_word(&toks, &["before"]);
        let side = text.starts_with("___") == before && text.ends_with("___") != before;
        if places != 1 || !side || n >= HIGHEST_NUMBER || before && n == 0 {
            return Some(Err(UNKNOWN));
        }
        let side = if before { "before" } else { "after" };
        let show = format!("What number comes {side} {n}?");
        let highest = HIGHEST_NUMBER;
        return Some(Ok(card(
            source,
            show.clone(),
            &show,
            Task::Number { highest },
        )));
    }
    // "Will it sink or float? Write S for sink or F for float."
    let all = sentences(told);
    let (last, front) = all.split_last()?;
    let mut toks = tokens(last);
    without_answer_space(&mut toks);
    let found = fits_any(&TWO, &toks)?;
    if !front.iter().all(|s| s.ends_with('?')) {
        return None;
    }
    // As on the page: "L", and not "l".
    let as_written = |name: char| {
        let wanted = slot(&found, name)?;
        last.split(|c: char| !c.is_alphanumeric())
            .find(|w| w.to_lowercase() == wanted)
            .map(str::to_owned)
    };
    let options = vec![as_written('a')?, as_written('b')?];
    let before = front.join(" ");
    if places != 1 || item.is_empty() {
        return Some(Err(UNKNOWN));
    }
    if item.contains("___") {
        return Some(choose(text, "", options, source));
    }
    let lead = last.trim_start_matches(|c: char| c.is_alphabetic());
    let lead = format!("{before} Tap{lead}");
    Some(choose(lead.trim(), item, options, source))
}

/// "doctor" or "the dog", which a direction above asks about.
fn is_one_thing(text: &str) -> bool {
    !text.contains(['?', '_', '.']) && words(text).len() <= 3 && !is_task(text)
}

fn picks_or_asks(told: &str) -> bool {
    direction(told).is_none() && (is_picking(told) || told.contains('?'))
}

fn small_questions(lead: &str, items: &[String], around: &Around) -> Vec<Card> {
    let mut cards = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let piece = Piece {
            text: item.clone(),
            ..Piece::default()
        };
        for mut card in read_piece(&piece, around) {
            // The first one keeps the instruction, and so does anything for the grown-up.
            if (i == 0 || card.task == Task::Paper) && !lead.is_empty() {
                card.source = format!("{lead}\n- {}", card.source);
            }
            cards.push(card);
        }
    }
    cards
}

// Sums

enum Part {
    Num(u32),
    Blank,
    Sign(char),
    /// Two spaces or more, or a new line.
    Gap,
}

fn sum_parts(text: &str) -> Option<Vec<Part>> {
    let text = text.replace("[ ]", "___").replace('`', "");
    let mut out = Vec::new();
    let mut chars = text.trim().chars().peekable();
    while let Some(c) = chars.next() {
        let mut run = String::from(c);
        let mut same = |ok: fn(char) -> bool| {
            while let Some(n) = chars.next_if(|n| ok(*n)) {
                run.push(n);
            }
            run.clone()
        };
        match c {
            '0'..='9' => out.push(Part::Num(
                same(|c| c.is_ascii_digit())
                    .parse()
                    .ok()
                    .filter(|n| *n <= 10_000)?,
            )),
            '_' => {
                same(|c| c == '_');
                out.push(Part::Blank);
            }
            '+' | '-' | '=' => out.push(Part::Sign(c)),
            '?' => out.push(Part::Blank),
            c if c.is_whitespace() => {
                if same(char::is_whitespace).len() > 1 || c == '\n' {
                    out.push(Part::Gap);
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

struct Sum {
    a: Option<u32>,
    plus: bool,
    b: Option<u32>,
    c: Option<u32>,
}

/// One sum with one number missing, at the start of `parts`, and how long it is. After it comes
/// another sum or nothing.
fn first_sum(parts: &[Part]) -> Option<(Sum, usize)> {
    let mut at = 0;
    let gaps = |at: &mut usize| {
        while matches!(parts.get(*at), Some(Part::Gap)) {
            *at += 1;
        }
    };
    let term = |at: &mut usize| {
        gaps(at);
        let value = match parts.get(*at)? {
            Part::Num(n) => Some(*n),
            Part::Blank => None,
            _ => return None,
        };
        *at += 1;
        Some(value)
    };
    let sign = |at: &mut usize| {
        gaps(at);
        let Some(Part::Sign(c)) = parts.get(*at) else {
            return None;
        };
        *at += 1;
        Some(*c)
    };
    let a = term(&mut at)?;
    let plus = match sign(&mut at)? {
        '+' => true,
        '-' => false,
        _ => return None,
    };
    let b = term(&mut at)?;
    if sign(&mut at)? != '=' {
        return None;
    }
    // "3 + 4 =     5 + 2 =" has its answer space between the two sums.
    let c = match parts.get(at) {
        None | Some(Part::Gap) => None,
        Some(_) => term(&mut at)?,
    };
    let blank_later = matches!(parts.get(at), Some(Part::Gap))
        && matches!(parts.get(at + 1), Some(Part::Blank))
        && !matches!(parts.get(at + 2), Some(Part::Sign(_)));
    if blank_later && a.is_some() && b.is_some() && c.is_none() {
        at += 2;
    }
    gaps(&mut at);
    let missing = [a, b, c].iter().filter(|n| n.is_none()).count();
    (missing == 1).then_some((Sum { a, plus, b, c }, at))
}

impl Sum {
    /// The number for the blank. `None` when it is not a whole number from 0 up.
    fn answer(&self) -> Option<u32> {
        match (self.a, self.b, self.c, self.plus) {
            (Some(a), Some(b), None, true) => a.checked_add(b),
            (Some(a), Some(b), None, false) => a.checked_sub(b),
            (Some(known), None, Some(c), true) | (None, Some(known), Some(c), true) => {
                c.checked_sub(known)
            }
            (Some(a), None, Some(c), false) => a.checked_sub(c),
            (None, Some(b), Some(c), false) => b.checked_add(c),
            _ => None,
        }
    }

    fn words(&self) -> String {
        let name = |n: Option<u32>| n.map_or_else(|| "what number".to_owned(), |n| n.to_string());
        let sign = if self.plus { "plus" } else { "minus" };
        self.c.map_or_else(
            || format!("What is {} {sign} {}?", name(self.a), name(self.b)),
            |c| {
                capital(&format!(
                    "{} {sign} {} makes {c}?",
                    name(self.a),
                    name(self.b)
                ))
            },
        )
    }

    fn written(&self) -> String {
        let part = |n: Option<u32>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
        let sign = if self.plus { '+' } else { '-' };
        format!(
            "{} {sign} {} = {}",
            part(self.a),
            part(self.b),
            part(self.c)
        )
    }

    fn picture(&self) -> Option<Picture> {
        let (Some(a), Some(b), None) = (self.a, self.b, self.c) else {
            return None;
        };
        let small = self.answer()? <= 20 && a <= 20;
        small.then(|| Picture {
            shape: "circle",
            groups: if self.plus { vec![a, b] } else { vec![a] },
            taken: if self.plus { 0 } else { b },
            frame: self.plus,
        })
    }
}

/// Nothing but sums, after a plain instruction.
fn sums(text: &str, source: &str) -> Cards {
    // "9 = 4 + ___" is "4 + ___ = 9".
    let turned = match text.split('=').collect::<Vec<_>>()[..] {
        [left, right]
            if !left.contains(['+', '-', '?'])
                && matches!(tokens(left)[..], [Tok::Num(_) | Tok::Blank])
                && right.contains(['+', '-']) =>
        {
            Some(format!("{} = {}", right.trim(), left.trim()))
        }
        _ => None,
    };
    let text = turned.as_deref().unwrap_or(text);
    let start = text
        .find(|c: char| c.is_ascii_digit() || matches!(c, '_' | '['))
        .ok_or(UNKNOWN)?;
    let (lead, rest) = text.split_at(start);
    if fits("what is|does", &tokens(lead)).is_some()
        && let [
            Tok::Num(a),
            Tok::Mark(sign @ ('+' | '-')),
            Tok::Num(b),
            Tok::Mark('?'),
            space @ ..,
        ] = &tokens(rest)[..]
        && space.iter().all(|t| *t == Tok::Blank)
    {
        let sum = Sum {
            a: Some(*a),
            plus: *sign == '+',
            b: Some(*b),
            c: None,
        };
        let n = sum.answer().ok_or(UNKNOWN)?;
        let card = known_number(source, sum.written(), n, sum.picture())?;
        return Ok(vec![Card {
            say: sum.words(),
            ..card
        }]);
    }
    if !is_generic(lead) && !is_generic(drop_label(lead)) {
        return Err(UNKNOWN);
    }
    let parts = sum_parts(rest).ok_or(UNKNOWN)?;
    let mut all = Vec::new();
    let mut at = 0;
    while at < parts.len() {
        let (sum, len) = first_sum(&parts[at..]).ok_or(UNKNOWN)?;
        all.push(sum);
        at += len;
    }
    let alone = all.len() == 1;
    all.iter()
        .enumerate()
        .map(|(i, sum)| {
            // A row of several sums is taken apart for the grown-up too.
            let here = match i {
                _ if alone => source.to_owned(),
                0 => format!("{lead}{}", sum.written()),
                _ => sum.written(),
            };
            let n = sum.answer().ok_or(UNKNOWN);
            let made = n.and_then(|n| known_number(&here, sum.written(), n, sum.picture()));
            Ok(match made {
                Ok(card) => Card {
                    say: sum.words(),
                    ..card
                },
                Err(why) => on_paper(&here, why),
            })
        })
        .collect()
}

// Counting

/// Signs that stand for one thing: the sign, its shape in a drawing, and its names.
const SIGNS: [(&str, &str, &[&str]); 25] = [
    ("\u{2605}\u{2606}\u{2b50}\u{1f31f}*", "star", &["star"]),
    ("\u{2665}\u{2661}\u{2764}", "heart", &["heart"]),
    (
        "\u{25a0}\u{25a1}\u{25aa}\u{2b1b}\u{2b1c}",
        "square",
        &["square", "box", "block"],
    ),
    ("\u{25b2}\u{25b3}", "triangle", &["triangle"]),
    (
        "\u{25cf}\u{25cb}\u{26ab}\u{26aa}\u{1f534}\u{1f535}oO",
        "circle",
        &["circle", "dot", "counter"],
    ),
    ("\u{1f34e}\u{1f34f}", "apple", &["apple"]),
    (
        "\u{1f338}\u{1f33c}\u{1f33b}\u{1f337}",
        "flower",
        &["flower"],
    ),
    ("xX", "circle", &["x"]),
    ("\u{26bd}\u{1f3c0}", "circle", &["ball"]),
    ("\u{1f436}\u{1f415}", "circle", &["dog"]),
    ("\u{1f431}\u{1f408}", "circle", &["cat"]),
    ("\u{1f41f}\u{1f420}", "circle", &["fish"]),
    ("\u{1f426}", "circle", &["bird"]),
    ("\u{1f986}", "circle", &["duck"]),
    ("\u{1f438}", "circle", &["frog"]),
    ("\u{1f41d}", "circle", &["bee"]),
    ("\u{1f98b}", "circle", &["butterfly"]),
    ("\u{1f333}\u{1f332}", "circle", &["tree"]),
    ("\u{1f697}", "circle", &["car"]),
    ("\u{1f34c}", "circle", &["banana"]),
    ("\u{1f388}", "circle", &["balloon"]),
    ("\u{1f36a}", "circle", &["cookie"]),
    ("\u{1f353}", "circle", &["strawberry"]),
    ("\u{1f430}", "circle", &["bunny", "rabbit"]),
    ("\u{1f41e}", "circle", &["ladybug", "bug"]),
];
/// Names that fit anything that is drawn.
const ANYTHING: [&str; 5] = ["shape", "thing", "object", "picture", "item"];

/// A question that asks for the number of the things shown, and for nothing else.
const COUNT: [&str; 14] = [
    "count",
    "count them|these",
    "count the|each group|groups|row|set",
    "count the {N} ( in|on the {x} )~ ( and write|say|tell the number|answer )~",
    "count the {N} ( in|on the {x} )~ and write|say|tell how many ( there are )~",
    "count and write the number|answer",
    "count and write how many",
    "write the number",
    "write the~ how~ many|number ( on|in the line|blank|box )~",
    "how many ?~",
    "how many are there altogether~ ?~",
    "how many {N} ?",
    "how many {N} are there|here altogether~ ?",
    "how many {N} ( do you see|have )~ ( can you count|see )~ ( are in|on the {x} )~ ?",
];

/// The only run of one repeated sign, such as `* * * *`, and the text without it.
pub(super) struct Row {
    sign: char,
    count: u32,
    /// The text without the row.
    rest: String,
    /// Whether all signs stand at the same distance. If not, there may be several groups.
    even: bool,
}

pub(super) fn sign_row(text: &str) -> Option<Row> {
    let chars: Vec<char> = text.chars().collect();
    let alone = |i: usize| {
        (i == 0 || chars[i - 1].is_whitespace())
            && chars.get(i + 1).is_none_or(|c| c.is_whitespace())
    };
    let is_sign = |i: usize| {
        let c = chars[i];
        !c.is_ascii() && !c.is_alphanumeric() && !c.is_whitespace()
            || c == '*'
            || matches!(c, 'o' | 'O' | 'x' | 'X') && alone(i)
    };
    let from = (0..chars.len()).find(|i| is_sign(*i))?;
    let (sign, mut count, mut end) = (chars[from], 0, from);
    let mut steps: Vec<usize> = Vec::new();
    for (i, c) in chars.iter().enumerate().skip(from) {
        if *c == sign {
            if count > 0 {
                steps.push(i - end);
            }
            count += 1;
            end = i;
        } else if !c.is_whitespace() {
            break;
        }
    }
    let rest: String = chars[..from]
        .iter()
        .chain(&[' '])
        .chain(&chars[end + 1..])
        .collect();
    let even = steps.windows(2).all(|s| s[0] == s[1]);
    Some(Row {
        sign,
        count,
        rest,
        even,
    })
}

/// What all sentences of a counting question call the things, or an error when a sentence
/// asks for something else.
pub(super) fn counted_noun(text: &str) -> Result<Option<String>, ()> {
    let mut noun: Option<String> = None;
    let mut any = false;
    for sentence in sentences(text) {
        let mut toks = tokens(&joined_total(&sentence));
        without_answer_space(&mut toks);
        // The place for the answer may stand right after the row.
        if toks.first() == Some(&Tok::Blank) {
            toks.remove(0);
        }
        if toks.is_empty() {
            continue;
        }
        let found = fits_any(&COUNT, &toks).ok_or(())?;
        any = true;
        if let Some(n) = slot(&found, 'N').map(singular) {
            if noun.as_ref().is_some_and(|m| *m != n) {
                return Err(());
            }
            noun = Some(n);
        }
    }
    if any { Ok(noun) } else { Err(()) }
}

fn counting(text: &str, source: &str, told: &str) -> Option<Result<Card, &'static str>> {
    if let Some(Row {
        sign,
        count: n,
        rest,
        even,
    }) = sign_row(text)
    {
        let left = tokens(&rest);
        let bare = left
            .iter()
            .all(|t| matches!(t, Tok::Blank | Tok::Mark('.')));
        let places = left.windows(2).any(|t| t == [Tok::Blank, Tok::Blank]);
        let asked = if bare { told } else { &rest };
        let (_, shape, names) = SIGNS.iter().find(|s| s.0.contains(sign))?;
        // One sign may be a bullet or decoration.
        if n < 2 {
            return None;
        }
        if !even || places {
            return Some(Err(GROUPS));
        }
        let noun = counted_noun(asked).ok()?;
        let fits = noun.as_deref().is_none_or(|noun| {
            names.contains(&noun) || ANYTHING.contains(&noun) && !sign.is_ascii()
        });
        if !fits {
            return Some(Err(UNKNOWN));
        }
        let show = if bare {
            "Count.".to_owned()
        } else {
            on_screen(&rest)
        };
        return Some(count_card(source, &show, shape, names[0], n));
    }
    // Things written out as words: (apple, apple, apple).
    let (from, to) = (text.find('(')?, text.rfind(')')?);
    let items = list(text.get(from + 1..to)?)?;
    let thing = singular(&items[0].to_lowercase());
    if !items.iter().all(|i| singular(&i.to_lowercase()) == thing) {
        return None;
    }
    let rest = format!(
        "{} {}",
        text[..from].trim_end(),
        text[to + 1..].trim_start()
    );
    let noun = counted_noun(&rest).ok()?;
    if number_value(&thing).is_some() || noun.is_some_and(|n| n != thing) {
        return Some(Err(UNKNOWN));
    }
    let shape = SIGNS
        .iter()
        .find(|s| s.2.contains(&thing.as_str()))
        .map_or("circle", |s| s.1);
    let n = u32::try_from(items.len()).unwrap_or(u32::MAX);
    Some(count_card(source, &on_screen(&rest), shape, &thing, n))
}

fn count_card(
    source: &str,
    show: &str,
    shape: &'static str,
    thing: &str,
    n: u32,
) -> Result<Card, &'static str> {
    if n > MAX_ROW {
        return Err(TOO_BIG);
    }
    let mut show = show
        .replace(" and write the number", "")
        .replace(" and write how many", "");
    if shape == "circle" && !matches!(thing, "circle" | "dot" | "counter") {
        show = format!("{show} Each dot is one {thing}.");
    }
    let picture = Picture {
        shape,
        groups: vec![n],
        taken: 0,
        frame: false,
    };
    known_number(source, show, n, Some(picture))
}

/// What a counting card counted, for a question that goes on from it.
pub(super) fn counted(card: &Card) -> Option<Counted> {
    let picture = card.picture.as_ref().filter(|p| !p.frame && p.taken == 0)?;
    let [count] = picture.groups[..] else {
        return None;
    };
    let toks = tokens(&card.show);
    let noun = toks.iter().enumerate().find_map(|(i, t)| match t {
        Tok::Word(w) if w == "many" || w == "the" => match toks.get(i + 1) {
            Some(Tok::Word(noun)) => Some(singular(noun)),
            _ => None,
        },
        _ => None,
    })?;
    Some(Counted {
        asked: card.show.split(" Each dot is").next()?.to_owned(),
        count,
        shape: picture.shape,
        noun,
    })
}

/// "In all", "in total" and "all together" mean the same.
fn joined_total(text: &str) -> String {
    let mut out = text.to_lowercase();
    for total in ["all together", "in total", "in all"] {
        out = out.replace(total, "altogether");
    }
    out
}

/// `If we add 3 more apples, how many apples are there in total?` right after counting apples.
/// It is said together with the question before it, since a child forgets that one.
fn follow_up(text: &str, source: &str, around: &Around) -> Option<Result<Card, &'static str>> {
    const MORE: [&str; 2] = [
        "if we|you|i add|get|find|pick|buy {n} more {N}~ , how many {N}~ are|will there be~ altogether|now ?",
        "{n} more {N}~ come|join|hop|fly|swim|run|roll over|in~ . how many {N}~ are there altogether|now ?",
    ];
    const LESS: [&str; 2] = [
        "if we|you|i take|eat|give|lose {n} {N}~ away~ , how many {N}~ are left ?",
        "{n} {N}~ hop|fly|swim|run|walk|go|roll|jump away . how many {N}~ are left ?",
    ];
    let mut joined = tokens(&joined_total(text));
    without_answer_space(&mut joined);
    let (found, more) = fits_any(&MORE, &joined)
        .map(|f| (f, true))
        .or_else(|| fits_any(&LESS, &joined).map(|f| (f, false)))?;
    let Some(before) = &around.before else {
        return Some(Err(UNKNOWN));
    };
    if slot(&found, 'N').is_some_and(|n| singular(n) != before.noun) {
        return Some(Err(UNKNOWN));
    }
    let n: u32 = slot(&found, 'n')?.parse().ok()?;
    let answer = if more {
        before.count.checked_add(n)
    } else {
        before.count.checked_sub(n)
    };
    let Some(answer) = answer else {
        return Some(Err(UNKNOWN));
    };
    let picture = (before.count <= 20 && answer <= 20).then(|| Picture {
        shape: before.shape,
        groups: if more {
            vec![before.count, n]
        } else {
            vec![before.count]
        },
        taken: if more { 0 } else { n },
        frame: false,
    });
    let show = format!("{} {}", before.asked, on_screen(text));
    Some(known_number(source, show, answer, picture))
}

// Number stories

/// Stories whose number is certain: joining two amounts of the same thing.
const JOIN: [&str; 7] = [
    "{A} has|had {n} {c}~ {N} and {m} {c}~ {N} . how many {N} does|did {P} have altogether ?",
    "{A} has|had {n} {c}~ {N} . {P} gets|finds|buys|picks|got|found|bought|picked {m} more {N}~ . how many {N} does {P} have altogether|now ?",
    "there are|were {n} {c}~ {N} ( in|on|at the|a {x} )~ . {m} more {N}~ come|came|join|joined|fly|hop|swim ( over|in|to the~ {x}~ )~ . how many {N} are there altogether|now ?",
    "there are {n} {c} {N} and {m} {c} {N} ( in|on the|a {x} )~ . how many {N} are there altogether ?",
    "{A} has|had {n} {c}~ {N} . {B} has|had {m} {c}~ {N} . how many {N} do|did they have altogether ?",
    "{A} sees|saw {n} {c}~ {N} and {m} {c}~ {N} . how many {N} does|did {P} see altogether ?",
    "{A} has|had {n} {N} . {A} gets|got {m} more . how many {N} does {A} have altogether|now ?",
];
/// Taking some away.
const TAKE: [&str; 3] = [
    "there are|were {n} {c}~ {N} ( in|on|at the|a {x} )~ . {m} {N}~ ( of them )~ fly|flew|hop|hopped|swim|swam|run|ran|walk|walked|go|went|roll|rolled away . how many {N}~ are left ?",
    "{A} has|had {n} {c}~ {N} . {P} eats|ate|loses|lost|uses|used|breaks|broke|sells|sold {m} ( of them )~ {N}~ . how many {N}~ does {P} have left ?",
    "{A} has|had {n} {c}~ {N} . {P} gives|gave {m} {N}~ away~ ( to {x} {x}~ )~ . how many {N}~ does {P} have left ?",
];
/// Parts that everybody can count on a real one.
/// "Is it light or dark at night?"
const AT_A_TIME: &str = "is it {a} or {b} at|in {x} ?";
const PARTS: &str = "how many side|sides|corner|corners|leg|legs|eye|eyes|ear|ears|wheels|wings|arms|feet|paws|tails does|do a|an|one {x} have ?";

fn how_many(toks: &[Tok], text: &str, source: &str) -> Result<Card, &'static str> {
    let mut joined = tokens(&joined_total(text));
    without_answer_space(&mut joined);
    let amount = |found: &[(char, String)], name| slot(found, name).and_then(|n| n.parse().ok());
    for (patterns, plus) in [(&JOIN[..], true), (&TAKE[..], false)] {
        if let Some(found) = fits_any(patterns, &joined)
            && let (Some(a), Some(b)) = (amount(&found, 'n'), amount(&found, 'm'))
        {
            let (a, b): (u32, u32) = (a, b);
            let answer = if plus {
                a.checked_add(b)
            } else {
                a.checked_sub(b)
            }
            .ok_or(UNKNOWN)?;
            let picture = (answer <= 20 && a <= 20).then(|| Picture {
                shape: "circle",
                groups: if plus { vec![a, b] } else { vec![a] },
                taken: if plus { 0 } else { b },
                frame: false,
            });
            return known_number(source, on_screen(text), answer, picture);
        }
    }
    let clean = toks
        .iter()
        .all(|t| matches!(t, Tok::Word(_) | Tok::Num(_) | Tok::Mark('.' | '?' | ',')));
    if !clean || toks.iter().filter(|t| **t == Tok::Mark('?')).count() != 1 {
        return Err(UNKNOWN);
    }
    // No number of ours here. Whatever the sum is about, it must be possible to tap it.
    let from = amounts(toks);
    let sum = from.iter().fold(0u32, |a, n| a.saturating_add(*n));
    let product = from.iter().fold(1u32, |a, n| a.saturating_mul((*n).max(1)));
    if sum.max(product) > HIGHEST_NUMBER {
        return Err(TOO_BIG);
    }
    let show = on_screen(text);
    let highest = HIGHEST_NUMBER;
    Ok(card(source, show.clone(), &show, Task::Number { highest }))
}

fn amounts(toks: &[Tok]) -> Vec<u32> {
    let value = |t: &Tok| match t {
        Tok::Num(n) => Some(*n),
        Tok::Word(w) => number_value(w),
        _ => None,
    };
    toks.iter().filter_map(value).collect()
}

/// `2, 4, ___, 8`, and `12 ___ 15` under a direction with the signs `<` and `>`.
fn numbers_with_a_gap(text: &str, source: &str, told: &str) -> Option<Result<Card, &'static str>> {
    let toks = tokens(&text.replace(',', " "));
    let gaps = toks.iter().filter(|t| **t == Tok::Blank).count();
    let plain = toks.iter().all(|t| matches!(t, Tok::Num(_) | Tok::Blank));
    if gaps != 1 || !plain || toks.len() < 3 {
        return None;
    }
    if toks.len() == 3 {
        if toks[1] != Tok::Blank || !told.contains('<') || !told.contains('>') {
            return None;
        }
        let signs = ["<", ">", "="].map(str::to_owned).to_vec();
        let show = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let (Tok::Num(a), Tok::Num(b)) = (&toks[0], &toks[2]) else {
            return None;
        };
        let say = format!("Which sign goes between {a} and {b}? less than. greater than. equals.");
        return Some(choice(source, show, signs, false).map(|c| Card { say, ..c }));
    }
    let highest = HIGHEST_NUMBER;
    if amounts(&toks).iter().any(|n| *n > highest) {
        return Some(Err(TOO_BIG));
    }
    let show = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let say = format!("{show}. What number goes in the blank?");
    Some(Ok(card(source, show, &say, Task::Number { highest })))
}

// Choices

/// Whether the words ask for several choices. The grown-up sees it, and can change it.
fn wants_many(toks: &[Tok]) -> bool {
    const ENDS_NOUN: [&str; 10] = [
        "that", "which", "with", "in", "from", "of", "who", "you", "to", "for",
    ];
    let words: Vec<&str> = toks
        .iter()
        .filter_map(|t| match t {
            Tok::Word(w) => Some(w.as_str()),
            _ => None,
        })
        .collect();
    let Some((first, rest)) = words.split_first() else {
        return false;
    };
    if *first == "which" && rest.first().is_some_and(|w| matches!(*w, "two" | "three")) {
        return true;
    }
    if PICKING.contains(first) {
        let end = rest.iter().position(|w| ENDS_NOUN.contains(w));
        let named = &rest[..end.unwrap_or(rest.len())];
        return named.last().is_some_and(|noun| is_plural(noun))
            || named.iter().any(|w| matches!(*w, "all" | "two" | "three"));
    }
    *first == "which" && rest.first().is_some_and(|w| *w == "are" || is_plural(w))
}

fn is_no_choice(option: &str) -> bool {
    let toks = tokens(option);
    toks.len() > 1 && is_task(option)
        || fits_any(
            &["{n} point|points|pt|pts", "point|points|pt|pts {n}"],
            &toks,
        )
        .is_some()
}

/// A choice from a list. `item` is what a question above several rows is about.
fn choose(
    lead: &str,
    item: &str,
    options: Vec<String>,
    source: &str,
) -> Result<Card, &'static str> {
    const ONE: &str =
        "choose|pick|circle|mark|tick|check the|one|it best|right|correct~ answer|word|one~";
    const ALL: &str = "choose|pick|circle|mark|tick|check all that apply";
    // "Circle it." and "2 points" stand beside the choices and are none.
    if options.iter().any(|o| is_no_choice(o)) {
        return Err(UNKNOWN);
    }
    let mut asked: Vec<String> = Vec::new();
    let (mut one, mut all) = (false, false);
    for sentence in sentences(lead) {
        let mut toks = tokens(&sentence);
        without_answer_space(&mut toks);
        if fits(ONE, &toks).is_some() {
            one = true;
        } else if fits(ALL, &toks).is_some() {
            all = true;
        } else if !toks.is_empty() {
            asked.push(sentence);
        }
    }
    let question = asked.join(" ");
    let mut toks = tokens(&question);
    let gap = toks.contains(&Tok::Blank) && toks.len() > 2;
    without_answer_space(&mut toks);
    if toks.is_empty() {
        return Err(UNKNOWN);
    }
    let show = if gap {
        question.split_whitespace().collect::<Vec<_>>().join(" ")
    } else if question.ends_with(['.', '?', '!', ':', '_']) || is_task(&question) {
        on_screen(&question)
    } else {
        // "The sky is (blue / loud)" is finished by the choice.
        format!("{} ...", on_screen(&question).trim_end_matches('.'))
    };
    let show = if item.is_empty() {
        show
    } else {
        format!("{}. {show}", capital(item))
    };
    choice(source, show, options, (all || wants_many(&toks)) && !one)
}

/// `Is an ant big or small?` and `Which is bigger, a cat or an ant?`
fn this_or_that(toks: &[Tok], text: &str, source: &str) -> Option<Result<Card, &'static str>> {
    let found = fits_any(
        &[
            "is|are a|an|the~ {N} {a} or {b} ?",
            "is the~ number~ {n} {a} or {b} ?",
            AT_A_TIME,
            "which is {c}~ {x}~ ,~ a|an|the~ {a} or a|an|the~ {b} ?",
        ],
        toks,
    )?;
    let options = vec![slot(&found, 'a')?.to_owned(), slot(&found, 'b')?.to_owned()];
    // The question names both already.
    let show = on_screen(text);
    Some(choice(source, show.clone(), options, false).map(|c| Card {
        say: aloud(&show),
        ..c
    }))
}

// Yes, no, true and false

/// The pair that `options` are, in the order yes and no.
fn true_or_false(options: &[String]) -> Option<[&'static str; 2]> {
    let [a, b] = options else { return None };
    [["True", "False"], ["Yes", "No"]]
        .into_iter()
        .find(|pair| a.eq_ignore_ascii_case(pair[0]) && b.eq_ignore_ascii_case(pair[1]))
}

/// Takes `(yes / no)`, `True   False` or `Circle true or false.` off the end or the start.
fn without_pair(text: &str) -> (&str, Option<[&'static str; 2]>) {
    const BETWEEN: [char; 7] = [' ', '/', ',', '_', '(', ')', '|'];
    for pair in [["True", "False"], ["Yes", "No"]] {
        let [a, b] = pair.map(str::to_lowercase);
        let lower = text.to_ascii_lowercase();
        let end = lower.trim_end_matches(['.', '?', ' ', '_', ')']);
        if let Some(rest) = end.strip_suffix(b.as_str()) {
            let rest = rest.trim_end_matches(BETWEEN);
            let rest = rest.strip_suffix(" or").unwrap_or(rest);
            if let Some(rest) = rest.trim_end_matches(BETWEEN).strip_suffix(a.as_str())
                && !rest.ends_with(char::is_alphanumeric)
            {
                let rest = rest.trim_end_matches(BETWEEN);
                let rest = ["circle", "write", "answer"]
                    .iter()
                    .find_map(|w| rest.strip_suffix(w))
                    .unwrap_or(rest);
                return (text[..rest.len()].trim(), Some(pair));
            }
        }
        for between in [" or ", "/", " / "] {
            let start = format!("{a}{between}{b}");
            if lower.starts_with(&start) {
                return (
                    text[start.len()..].trim_start_matches([':', '.', '?', ' ']),
                    Some(pair),
                );
            }
        }
    }
    (text, None)
}

fn yes_or_true(text: &str, source: &str, told: &str) -> Option<Result<Card, &'static str>> {
    const AUX: [&str; 13] = [
        "is", "are", "do", "does", "did", "can", "could", "was", "were", "has", "have", "will",
        "should",
    ];
    const OPEN: [&str; 8] = ["or", "what", "who", "where", "why", "how", "which", "when"];
    let (rest, mut pair) = without_pair(text);
    let toks = tokens(rest);
    let asked = AUX.contains(&first_word(&toks)) && !has_word(&toks, &OPEN);
    let question = rest.trim_end_matches(['_', ' ']).ends_with('?');
    if pair.is_none() {
        let by = direction(told).unwrap_or_default();
        let marks = [Direction::TrueFalse, Direction::YesNo];
        pair = marks
            .iter()
            .position(|m| by.contains(m))
            // "Is the sun hot or cold?" and "What warms the water?" are neither.
            .filter(|i| asked && *i == 1 || !question && !AUX.contains(&first_word(&toks)))
            .map(|i| [["True", "False"], ["Yes", "No"]][i])
            .or((asked && question).then_some(["Yes", "No"]));
    }
    Some(judge(rest, source, &pair?.map(str::to_owned)))
}

/// One sentence to call true or false, or a question for yes or no.
fn judge(text: &str, source: &str, options: &[String]) -> Result<Card, &'static str> {
    let pair = true_or_false(options).ok_or(UNKNOWN)?;
    let all = sentences(text.trim_end_matches(['_', ' ']));
    let [sentence] = &all[..] else {
        return Err(UNKNOWN);
    };
    if words(sentence).len() < 3 || is_task(sentence) || sentence.contains("___") {
        return Err(UNKNOWN);
    }
    let options = pair.map(str::to_owned).to_vec();
    choice(source, on_screen(sentence), options, false)
}

// Sorting

const SORT: &str = "Where does it go?";

/// `Sort each item into pets and farm animals: cow, cat`, one card for each thing.
fn sorted(text: &str, items: &[String], lead: &str) -> Option<Cards> {
    let text = text.replace('`', "");
    let at = [" into ", " as "].iter().find_map(|p| {
        let at = text.find(p)?;
        let lead = tokens(&text[..at]);
        fits("sort|put|place|group each|the|these|every~ {x} {x}~", &lead).map(|_| at + p.len())
    })?;
    let mut rest = &text[at..];
    for groups in ["two groups:", "groups:", "the groups", "three groups:"] {
        rest = rest.trim_start().strip_prefix(groups).unwrap_or(rest);
    }
    let end = rest.find([':', '(']).unwrap_or(rest.len());
    let (names, after) = rest.split_at(end);
    let names = names.trim().trim_end_matches('.');
    let names = names.replace(", or ", ",").replace(", and ", ",");
    let names = names.replace(" or ", ",").replace(" and ", ",");
    let groups: Vec<String> = names.split(',').map(option).collect::<Option<_>>()?;
    let short = |g: &String| g.split_whitespace().count() <= 3 && g.chars().count() <= 24;
    if !(2..=4).contains(&groups.len()) || !groups.iter().all(short) {
        return None;
    }
    let after = after
        .trim()
        .trim_start_matches([':', '('])
        .trim_end_matches([')', '_', ' ', '.']);
    let things = match (items.is_empty(), after.is_empty()) {
        (false, true) => options_from(
            &items
                .iter()
                .map(|i| i.trim_end_matches(['_', ' ', ':', '-', '>']).to_owned())
                .collect::<Vec<_>>(),
        ),
        (true, false) => list(after),
        _ => None,
    };
    let Some(things) = things else {
        return Some(Err(UNKNOWN));
    };
    Some(
        things
            .iter()
            .enumerate()
            .map(|(i, thing)| {
                let mut here = format!("{thing}: {}?", groups.join(" or "));
                if i == 0 {
                    // The grown-up sees the instruction once.
                    here = format!("{lead}\n{here}");
                }
                let show = format!("{}. {SORT}", capital(thing));
                choice(&here, show, groups.clone(), false)
            })
            .collect(),
    )
}

// Answers in the child's own words

fn say_it(toks: &[Tok], text: &str, source: &str) -> Result<Card, &'static str> {
    const ASKS: [&str; 7] = ["what", "who", "where", "when", "why", "how", "which"];
    let all = sentences(text.trim_end_matches(['_', ' ']));
    let asks = all.last().is_some_and(|s| s.ends_with('?'))
        && has_word(toks, &ASKS)
        && !all.iter().any(|s| is_task(s));
    let tells = first_word(toks) == "tell" && all.len() == 1;
    let plain = toks.iter().all(|t| {
        matches!(
            t,
            Tok::Word(_) | Tok::Num(_) | Tok::Mark('.' | ',' | '?' | '!')
        )
    });
    let several = toks.iter().filter(|t| **t == Tok::Mark('?')).count() > 1;
    if !(asks || tells)
        || !plain
        || several
        || toks.len() > 40
        || has_word(toks, &["essay", "paragraph"])
    {
        return Err(UNKNOWN);
    }
    let show = on_screen(text);
    // "What is 10 more than 25?"
    if first_word(toks) == "what" && amounts(toks).len() == 2 {
        let highest = HIGHEST_NUMBER;
        return Ok(card(source, show.clone(), &show, Task::Number { highest }));
    }
    Ok(card(source, show.clone(), &show, Task::Say))
}

// What a question needs besides its own words

/// Words for what is on the paper. The last four may also be in a story with numbers.
const SEEN: [&str; 24] = [
    "picture", "pictures", "image", "drawing", "above", "below", "map", "chart", "graph", "clock",
    "shown", "this", "these", "here", "page", "pattern", "missing", "see", "ruler", "problem",
    "box", "boxes", "line", "row",
];
const PEOPLE: [&str; 14] = [
    "it",
    "its",
    "they",
    "them",
    "their",
    "he",
    "she",
    "his",
    "her",
    "him",
    "story",
    "author",
    "character",
    "characters",
];
/// Things there is only one of.
const ONLY_ONE: [&str; 16] = [
    "sun", "moon", "sky", "earth", "world", "sea", "ocean", "alphabet", "week", "year", "day",
    "morning", "night", "winter", "summer", "water",
];

/// Whether a question may need a picture, a story or another question, as far as its words tell.
/// This is no proof either way, so the grown-up looks at all of them.
pub(super) fn leans(card: &Card, from_bank: bool) -> Option<&'static str> {
    const GOES_ON: [&str; 4] = ["then", "next", "now", "after"];
    /// How a sentence about all things of a kind starts. "Max likes to swim" is about one.
    const ALL_KINDS: [&str; 8] = ["a", "an", "the", "all", "some", "most", "every", "no"];
    let toks = tokens(&card.show);
    if GOES_ON.contains(&first_word(&toks)) && toks.get(1) != Some(&Tok::Mark(',')) {
        return Some(LEANS);
    }
    if card.answer.is_some() || card.show.ends_with(SORT) {
        return None;
    }
    let first = sentences(&card.show)
        .first()
        .map_or_else(Vec::new, |s| tokens(s));
    let leans = match &card.task {
        Task::Paper => false,
        Task::Number { .. } => {
            let enough = amounts(&toks).len() > 1 || card.story.is_some();
            let known = fits(PARTS, &toks).is_some()
                || fits("what number comes before|after {n} ?", &toks).is_some();
            let amounts = amounts(&toks);
            let too_big =
                has_word(&toks, &["than"]) && amounts.iter().sum::<u32>() > HIGHEST_NUMBER;
            too_big
                || !(enough || known)
                || has_word(&toks, &["your"])
                || has_word(&first[..first.len().min(3)], &PEOPLE)
                || has_word(&toks, &SEEN[..SEEN.len() - 4])
        }
        Task::Choose { .. } if from_bank || fits(AT_A_TIME, &toks).is_some() => false,
        Task::Choose { options, .. } => {
            let name = options[0] == "True"
                && card.story.is_none()
                && !matches!(toks.first(), Some(Tok::Word(w)) if is_plural(w) || ALL_KINDS.contains(&w.as_str()));
            // "How many apples?" and "What comes next?" have nothing to count or to go on.
            let empty = card.story.is_none()
                && (counted_noun(&card.show).is_ok()
                    || fits("what|which {x}~ comes|goes next|first|last ?~", &toks).is_some()
                    || fits("tap the {x} that comes|goes next|first|last .~", &toks).is_some()
                    || first_word(&toks) == "who"
                        && options.iter().all(|o| o.starts_with(char::is_uppercase))
                    || fits(
                        "tap the first|last|beginning|ending|middle sound|letter .~",
                        &toks,
                    )
                    .is_some()
                    || fits("which {x}~ is longer|shorter|taller ?~", &toks).is_some()
                    || has_word(&toks, &["hear"]));
            name || empty || are_places(options, &toks) || points(card, options)
        }
        // "Which one is different?" and "What is 1 more?"
        Task::Say if finishes(&card.show) => false,
        Task::Say => {
            let open = has_word(&toks, &["which"]) && !has_word(&toks, &["or"]);
            points(card, &[])
                || card.story.is_none()
                    && (!is_for_everyone(&toks)
                        || first_word(&toks) == "why"
                        || open
                        || !amounts(&toks).is_empty())
        }
    };
    leans.then_some(LEANS)
}

/// "My favorite color is ___." and "I like to eat ___." are about the child.
fn finishes(text: &str) -> bool {
    const RESULT: [&str; 5] = ["answer", "number", "total", "sum", "guess"];
    let w = words(text);
    let about = match &w[..] {
        [my, ..] if my == "my" => true,
        [.., i, feel] if i == "i" && feel.len() > 1 => true,
        all => all.windows(2).any(|p| {
            p[0] == "i"
                && matches!(
                    p[1].as_str(),
                    "am" | "like" | "love" | "want" | "feel" | "live"
                )
        }),
    };
    about
        && gaps(text) == 1
        && sentences(text).len() == 1
        && !text.contains(['(', '?', '/', '='])
        && !w
            .iter()
            .any(|w| SEEN.contains(&w.as_str()) || RESULT.contains(&w.as_str()))
}

/// `A`, `B` and `1`, `2`, `3` may be names of pictures, and "the first one" is a place.
fn are_places(options: &[String], toks: &[Tok]) -> bool {
    const SAYS_SO: [&str; 8] = [
        "letter", "letters", "vowel", "vowels", "sound", "sounds", "number", "numbers",
    ];
    const PLACES: [&str; 2] = [
        "the~ first|second|third|last|left|right|top|bottom|middle one~",
        "the one on|at the left|right|top|bottom",
    ];
    let letters = options
        .iter()
        .all(|o| o.chars().count() == 1 && o.starts_with(char::is_alphabetic));
    // "Tap L for living or N for nonliving." says what the letters are.
    let explained = options
        .iter()
        .all(|o| has_word(toks, &[o.to_lowercase().as_str()]));
    let in_order = (1..)
        .zip(options)
        .all(|(n, o): (usize, _)| *o == n.to_string());
    (letters || in_order) && !explained && !has_word(toks, &SAYS_SO)
        || options
            .iter()
            .all(|o| fits_any(&PLACES, &tokens(o)).is_some())
}

/// "What do you like?" and "What do cats eat?" need nothing else. "Who is the tallest?" does.
fn is_for_everyone(toks: &[Tok]) -> bool {
    let words: Vec<&str> = toks
        .iter()
        .filter_map(|t| match t {
            Tok::Word(w) => Some(w.as_str()),
            _ => None,
        })
        .collect();
    let about = words
        .iter()
        .position(|w| matches!(*w, "do" | "does" | "is" | "are" | "can"))
        .and_then(|at| {
            let rest = &words[at + 1..];
            let a = rest
                .first()
                .is_some_and(|w| matches!(*w, "a" | "an" | "the"));
            rest.get(usize::from(a))
        });
    words.iter().any(|w| matches!(*w, "you" | "your"))
        || about.is_some_and(|w| {
            w.len() > 2
                && !w.ends_with("er")
                && !w.ends_with("est")
                && !matches!(*w, "there" | "first" | "last" | "next")
        })
}

/// Whether the words point at someone or something that neither the question nor its story names.
fn points(card: &Card, options: &[String]) -> bool {
    const PAST: [&str; 6] = ["did", "was", "were", "had", "happened", "got"];
    const CALENDAR: [&str; 20] = [
        "i",
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let bare = |t: &str| t.replace("'s", "");
    let told: Option<Vec<String>> = card
        .story
        .as_ref()
        .map(|s| words(&bare(s)).iter().map(|w| singular(w)).collect());
    let in_story = |w: &str| told.as_ref().is_some_and(|t| t.contains(&singular(w)));
    let figures = !options.is_empty()
        && options
            .iter()
            .all(|o| o.chars().all(|c| c.is_ascii_digit()));
    let text = bare(&card.show);
    let raw: Vec<&str> = text.split_whitespace().collect();
    let lower: Vec<String> = raw
        .iter()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .collect();
    let has = |list: &[&str]| lower.iter().any(|w| list.contains(&w.as_str()));
    let most = |w: &str| w.len() > 4 && w.ends_with("est") || w == "most";
    if told.is_none() {
        let there = lower.windows(2).any(|w| {
            w.contains(&"there".to_owned())
                && (w[0] == "is" || w[1] == "is" || w.contains(&"are".to_owned()))
        });
        let parts = sentences(&text);
        // "Rock. Will it sink or float?" says what "it" is.
        let named = parts.len() > 1 && parts[0].ends_with('.') && words(&parts[0]).len() <= 3;
        let someone = lower
            .iter()
            .any(|w| PEOPLE.contains(&w.as_str()) && !(named && w == "it"));
        if someone || there || has(&PAST) && !has(&["you", "your"]) {
            return true;
        }
    }
    lower.iter().enumerate().any(|(i, word)| {
        let before = i.checked_sub(1).map_or("", |at| lower[at].as_str());
        let next = lower.get(i + 1).map_or("", String::as_str);
        let after = lower.get(i + 2).map_or("", String::as_str);
        if SEEN.contains(&word.as_str()) {
            // "Which word is in the box?"
            return !in_story(word) || has(&["word", "words", "letter"]);
        }
        let name = i > 0
            && raw[i].starts_with(char::is_uppercase)
            && raw[i].chars().any(char::is_lowercase)
            && !raw[i - 1].ends_with(['.', '?', '!', ':'])
            && !CALENDAR.contains(&word.as_str());
        if name {
            return !in_story(word);
        }
        if before == "is" && (most(word) || matches!(word.as_str(), "first" | "last")) {
            return !figures;
        }
        word == "the"
            && !(ONLY_ONE.contains(&next)
                || next.chars().count() <= 2
                || in_story(next)
                // "the short o sound" is in the words.
                || matches!(next, "short" | "long") && lower.get(i + 3).is_some_and(|w| w == "sound")
                || most(next) && figures
                // "Tap the fruits."
                || (i == 1 || i == 2 && before == "all") && is_picking(&text) && !most(next)
                // "the opposite of up"
                || !most(next)
                    && matches!(
                        after,
                        "of" | "that" | "for" | "after" | "before" | "between" | "as" | "word"
                            | "letter" | "number" | "sound"
                    ))
    })
}
