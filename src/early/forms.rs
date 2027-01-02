//! The question forms a child can be given, each matched against the whole text.
//!
//! A form accounts for every word, number and sign. Whatever is left over means that the
//! question was not understood, and the grown-up gets it.

use super::hear::{number_value, words};
use super::lines::{Direction, direction, is_title, segments};
use super::read::{Piece, sentences};
use super::{Card, HIGHEST_NUMBER, Picture, Task};

pub(super) const MAX_OPTIONS: usize = 8;
pub(super) const MAX_OPTION: usize = 40;
/// No question for a young child is longer.
const MAX_SOURCE: usize = 2_000;
const MAX_TOKENS: usize = 90;
const MAX_ROW: u32 = 50;

pub(super) const PAPER: &str =
    "This one needs a pencil, crayons or scissors. Please do it on paper.";
pub(super) const PICTURE: &str =
    "This one needs the picture on the paper, and I cannot see it. Please do it together.";
pub(super) const UNKNOWN: &str =
    "I could not turn this into a question to tap. Please ask it yourself.";
pub(super) const TABLE: &str =
    "This one has a table, and I cannot ask about tables. Please do it together.";
const EARLIER: &str =
    "This one needs the question before it. Please do them together, or write it out in full.";
pub(super) const NO_STORY: &str =
    "This one asks about a story or a picture, and I cannot tell which one. Please look.";
const TOO_MANY: &str = "This one has too many choices for one page. Please do it on paper.";
const TOO_BIG: &str = "The numbers here are too big to tap. Please do it on paper.";

type Cards = Result<Vec<Card>, &'static str>;

/// What a question may lean on.
#[derive(Clone, Default)]
pub(super) struct Around {
    /// The story it may be about.
    pub story: Option<String>,
    /// The instruction right above it.
    pub heading: String,
    /// What was counted in the question before it.
    pub before: Option<Counted>,
    /// Whether a grown-up looks at the result before a child does. Then it is enough that the
    /// words are complete, and not that nothing else is needed.
    pub proposal: bool,
}

/// Things that were just counted.
#[derive(Clone)]
pub(super) struct Counted {
    count: u32,
    shape: &'static str,
    noun: String,
}

// Words and signs

/// Whether `word` is one of the words in `list`.
pub(super) fn listed(list: &str, word: &str) -> bool {
    list.split(' ').any(|w| w == word)
}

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

pub(super) fn grown_up(source: &str, why: &str) -> Card {
    Card {
        id: String::new(),
        source: source.trim().to_owned(),
        show: source.trim().to_owned(),
        say: String::new(),
        story: None,
        task: Task::GrownUp { why: why.into() },
        picture: None,
        answer: None,
        above: String::new(),
        proposal: None,
    }
}

pub(super) fn card(source: &str, show: String, say: &str, task: Task) -> Card {
    Card {
        id: String::new(),
        source: source.trim().to_owned(),
        show,
        say: aloud(say),
        story: None,
        task,
        picture: None,
        answer: None,
        above: String::new(),
        proposal: None,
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
fn with_list(text: &str) -> Option<(String, Vec<String>, bool)> {
    let text = text.trim().trim_end_matches(['_', ' ', '>', '-', '.']);
    if let Some(at) = text.find('(') {
        let inner = text[at + 1..].strip_suffix(')')?;
        let lead = text[..at].trim().trim_end_matches(':');
        if inner.contains(['(', ')']) || lead.contains(':') {
            return None;
        }
        // Cards named one after another are a list only with something between them.
        let separated = inner.contains([',', '/', ';']) || inner.contains(" or ");
        let strong = inner.contains('/') || inner.contains(" or ");
        return separated
            .then(|| list(inner))?
            .map(|items| (lead.to_owned(), items, strong));
    }
    // "Which word is a color? red, run"
    if let Some((lead, raw)) = text.split_once('?') {
        let separated = raw.contains([',', '/']) || raw.contains(" or ") || raw.contains("  ");
        let good = separated && !raw.contains([':', '?']) && !lead.contains(':');
        return good
            .then(|| list(raw))?
            .map(|items| (format!("{lead}?"), items, false));
    }
    let (lead, raw) = text.split_once(':')?;
    // 8:00 is a time.
    let time = lead.ends_with(|c: char| c.is_ascii_digit())
        && raw.starts_with(|c: char| c.is_ascii_digit());
    if raw.contains(':') || time {
        return None;
    }
    list(raw).map(|items| (lead.to_owned(), items, false))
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
/// Words that ask for a second thing, or start another instruction.
const SECOND: [&str; 15] = [
    "and", "then", "each", "write", "count", "say", "tell", "put", "spell", "explain", "show",
    "sort", "order", "if", "both",
];
/// Words that point at something only the paper shows.
const SEEN: [&str; 24] = [
    "picture", "pictures", "image", "drawing", "above", "below", "map", "chart", "graph", "clock",
    "shown", "this", "these", "here", "page", "box", "boxes", "line", "row", "pattern", "missing",
    "next", "ruler", "tally",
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

fn has_word(toks: &[Tok], list: &[&str]) -> bool {
    toks.iter()
        .any(|t| matches!(t, Tok::Word(w) if list.contains(&w.as_str())))
}

/// Work for the hands later in a sentence. "What color" is not.
fn hands_inside(toks: &[Tok]) -> bool {
    toks.windows(2).any(|pair| {
        let [Tok::Word(before), Tok::Word(word)] = pair else {
            return false;
        };
        let color = matches!(word.as_str(), "color" | "colour")
            && matches!(
                before.as_str(),
                "what" | "which" | "the" | "a" | "same" | "favorite"
            );
        HANDS.contains(&word.as_str()) && !color
    })
}

fn first_word(toks: &[Tok]) -> &str {
    match toks.first() {
        Some(Tok::Word(w)) => w,
        _ => "",
    }
}

/// Whether a question stands on its own, with the story when it has one.
fn stands_alone(toks: &[Tok], text: &str, around: &Around) -> Result<(), &'static str> {
    if around.proposal {
        return Ok(());
    }
    // "Was the frog in the box?" means the box of the story. "Use a word from the box." does not.
    let told = around.story.as_deref().map_or_default(words);
    let looks_back = ["was", "were", "did"].iter().any(|w| has_word(toks, &[*w]))
        && !has_word(toks, &["word", "words", "letter", "number"]);
    let on_paper = |w: &str| {
        let of_story = looks_back && w == "box" && told.iter().any(|t| t == w);
        SEEN.contains(&w) && !of_story
    };
    if toks
        .iter()
        .any(|t| matches!(t, Tok::Word(w) if on_paper(w)))
    {
        return Err(PICTURE);
    }
    if around.story.is_none() && has_word(toks, &PEOPLE) {
        return Err(NO_STORY);
    }
    if !is_known(text, around.story.as_deref()) {
        return Err(NO_STORY);
    }
    Ok(())
}

/// Things there is only one of.
const ONLY_ONE: &str = "\
    sun moon sky earth world sea ocean alphabet week year day morning afternoon evening \
    night winter summer spring fall water air mail";

/// "The opposite of up": the rest of the question says which one.
const EXPLAINED: &str = "\
    opposite name number numbers word words letter letters sound sounds color shape same \
    plural";

/// Words that go on to say which one.
const EXPLAINS: &str = "\
    of that for after before between which with as who";

/// Parts of a story.
const ABOUT_STORY: &str = "\
    story end beginning author passage poem";

/// Names with a capital letter that are no person.
const CALENDAR: &str = "\
    i monday tuesday wednesday thursday friday saturday sunday january february march april \
    may june july august september october november december";

/// Verbs for what always is so.
const ALWAYS: &str = "\
    is are am do does can has have will would should could may isnt isn't arent aren't dont don't \
    doesnt doesn't cant can't rhyme rhymes start starts begin begins end ends come comes mean \
    means go goes make makes live lives eat eats fly flies swim swims need needs grow grows say \
    says sound sounds belong belongs give gives lay lays keep keeps name names";

/// Whether everyone and everything a question points at is known: from the story, or because
/// there is only one in the world. "Where is the cat?" needs a story or a picture.
fn is_known(text: &str, story: Option<&str>) -> bool {
    const PAST: [&str; 4] = ["did", "was", "were", "had"];
    let told: Option<Vec<String>> = story.map(|s| {
        words(&s.replace("'s", "").replace("\u{2019}s", ""))
            .iter()
            .map(|w| singular(w))
            .collect()
    });
    let in_story = |w: &str| told.as_ref().is_some_and(|t| t.contains(&singular(w)));
    let text = text.replace("'s", "");
    let all: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-')
        .filter(|w| !w.is_empty())
        .collect();
    let lower: Vec<String> = all.iter().map(|w| w.to_lowercase()).collect();
    // "What did you like today?" asks the child. "What did Tom lose?" asks about a story.
    let asks_child = lower.iter().any(|w| w == "you" || w == "your");
    if told.is_none() && !asks_child && lower.iter().any(|w| PAST.contains(&w.as_str())) {
        return false;
    }
    let picks = lower.first().is_some_and(|w| PICKING.contains(&w.as_str()));
    // "What happened first?" and "Who got the cake?" ask about something that was told. What
    // needs no story says so with a verb for what always is: "Which word rhymes with cat?"
    if told.is_none()
        && !asks_child
        && !picks
        && text.trim_end().ends_with('?')
        && !lower.iter().any(|w| listed(ALWAYS, w))
    {
        return false;
    }
    // "Circle the fruits" means the choices.
    let choices = lower.iter().position(|w| w == "the").filter(|_| picks);
    lower.iter().enumerate().all(|(i, word)| {
        let name = i > 0
            && all[i].starts_with(char::is_uppercase)
            && all[i].chars().any(char::is_lowercase)
            && !listed(CALENDAR, word.as_str());
        if name {
            return in_story(word);
        }
        if word != "the" || choices == Some(i) {
            return true;
        }
        let Some(next) = lower.get(i + 1).map(String::as_str) else {
            return false;
        };
        listed(ONLY_ONE, next)
            || next.len() > 4 && next.ends_with("est")
            || next == "most"
            || in_story(next)
            || told.is_some() && listed(ABOUT_STORY, next)
            // "the /m/ sound", "the letter b"
            || next.chars().count() <= 2
            || listed(EXPLAINED, next)
                && lower[i + 2..]
                    .iter()
                    .any(|w| listed(EXPLAINS, w.as_str()) || w.chars().count() == 1)
    })
}

/// How a sentence of a story may begin, apart from a name.
const STARTS: &str = "\
    a an the there he she they it we i you his her their my our its each every some one both \
    on in at last after before then now later soon today yesterday two this all only but and";

/// What people and things in a story have or do.
const VERBS: &str = "\
    has have had is are was were get gets got find finds found give gives gave eat eats ate \
    buy buys bought see sees saw picks picked puts put lose loses lost make makes made take \
    takes took want wants reads bake bakes baked plants planted go goes went come comes came \
    fly flies flew swim swims swam hops hopped run runs ran walk walks walked join joins \
    joined sit sits sat sleep sing collects collected catches caught brings brought sells \
    sold uses used breaks broke drops dropped fall fell shares costs";

/// A sentence that tells something, and is no instruction: it starts with someone or something
/// and has a verb that says what they have or do.
fn tells(sentence: &str) -> bool {
    let toks = tokens(sentence);
    let word = |i: usize| match toks.get(i) {
        Some(Tok::Word(w)) => w.as_str(),
        _ => "",
    };
    let verb = |i: usize| listed(VERBS, word(i));
    let capital = sentence.trim().starts_with(char::is_uppercase);
    let starts = matches!(toks.first(), Some(Tok::Num(_)))
        || listed(STARTS, word(0))
        || number_value(word(0)).is_some()
        // "Ana has", "Ana and Leo have", "Mrs. Lee has", "Ana's dog has"
        || capital
            && (verb(1)
                || word(1) == "and" && verb(3)
                || matches!(word(0), "mr" | "mrs" | "ms")
                || sentence.split_whitespace().next().is_some_and(|w| w.ends_with("'s")));
    let orders = (0..toks.len()).any(|i| {
        let wish = i > 0 && word(i - 1) == "to" && matches!(word(i), "pick" | "find" | "read");
        is_order(word(i)) && !verb(i) && !wish
    });
    starts && !orders && (0..toks.len()).any(verb)
}

/// The first sentence of a number story. It may not lean on something before it.
fn begins_a_story(sentence: &str) -> bool {
    const LEANS: [&str; 22] = [
        "then", "now", "later", "more", "back", "another", "other", "others", "again", "rest",
        "too", "also", "still", "away", "them", "him", "he", "she", "they", "it", "this", "but",
    ];
    let toks = tokens(sentence);
    let pronoun = ["he", "she", "they", "it", "his", "her", "their", "its"];
    tells(sentence)
        && !pronoun.contains(&first_word(&toks))
        && !toks.iter().enumerate().any(|(i, t)| {
            matches!(t, Tok::Word(w) if LEANS.contains(&w.as_str())
                && (i == 0 || !pronoun.contains(&w.as_str())))
        })
}

pub(super) fn is_task(text: &str) -> bool {
    is_order(first_word(&tokens(text)))
}

/// Whether a direction asks to choose.
pub(super) fn picks(text: &str) -> bool {
    PICKING.contains(&first_word(&tokens(text)))
}

/// A word that tells someone to do something.
fn is_order(word: &str) -> bool {
    const MORE: [&str; 15] = [
        "count", "add", "subtract", "sort", "put", "write", "tell", "say", "which", "how", "look",
        "read", "fill", "solve", "spell",
    ];
    PICKING.contains(&word) || MORE.contains(&word) || HANDS.contains(&word)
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
        && !is_task(label)
        && (is_title(label)
            || tokens(label).iter().all(|t| match t {
                Tok::Word(w) => own.contains(&singular(w)) || is_title(w) || w == "vs",
                Tok::Mark(mark) => *mark == '.',
                _ => false,
            }));
    if heading { rest.trim() } else { text }
}

/// Every question in `piece`, or the reason why it is for the grown-up.
pub(super) fn read_piece(piece: &Piece, around: &Around) -> Vec<Card> {
    let source = piece.source();
    if source.len() > MAX_SOURCE {
        return vec![grown_up(&source, UNKNOWN)];
    }
    if piece.table {
        return vec![grown_up(&source, TABLE)];
    }
    questions(piece, &source, around).unwrap_or_else(|why| {
        let toks = tokens(&piece.text);
        let on_paper = [
            "picture", "pictures", "chart", "graph", "map", "clock", "above", "below",
        ];
        let why = match why {
            UNKNOWN if has_word(&toks, &on_paper) => PICTURE,
            UNKNOWN if matches!(first_word(&toks), "write" | "spell" | "fill") => PAPER,
            why => why,
        };
        vec![grown_up(&source, why)]
    })
}

fn questions(piece: &Piece, source: &str, around: &Around) -> Cards {
    let whole = piece.text.trim();
    let flat = whole.replace('\n', " ");
    let text = drop_label(&flat);
    if sentences(text).iter().any(|s| {
        let toks = tokens(s);
        let start = toks
            .iter()
            .position(|t| !matches!(t, Tok::Word(w) if JOINS.contains(&w.as_str())));
        HANDS.contains(&first_word(&toks[start.unwrap_or(0)..]))
    }) {
        return Err(PAPER);
    }
    let asks = |t: &String| t.contains(['?', '=']) || t.contains("___") && t.contains(' ');
    let items: Vec<String> = piece
        .options
        .iter()
        .chain(&piece.bullets)
        .cloned()
        .collect();
    if !piece.options.is_empty() && !piece.bullets.is_empty() {
        return Err(UNKNOWN);
    }
    if !items.is_empty() {
        if let Some(cards) = sorted(text, &items, whole) {
            return cards;
        }
        // Small questions of their own under a plain instruction.
        if items.iter().any(asks) {
            return if is_generic(text) {
                Ok(small_questions(whole, &items, around))
            } else {
                Err(UNKNOWN)
            };
        }
        let options = options_from(&items).ok_or(UNKNOWN)?;
        return choose(text, options, true, false, source, around).map(|c| vec![c]);
    }
    if whole.contains(['=', '+']) || fits("what is {n} - {m} ?", &tokens(whole)).is_some() {
        return sums(whole.trim_end_matches('.'), source);
    }
    if let Some(cards) = sorted(text, &[], whole) {
        return cards;
    }
    if let Some(card) = counting(text, source, around) {
        return card.map(|c| vec![c]);
    }
    if let Some(card) = yes_or_true(text, source, around) {
        return card.map(|c| vec![c]);
    }
    if let Some((lead, options, strong)) = with_list(text) {
        return choose(&lead, options, false, strong, source, around).map(|c| vec![c]);
    }
    let mut toks = tokens(text);
    without_answer_space(&mut toks);
    if toks.len() > MAX_TOKENS {
        return Err(UNKNOWN);
    }
    if let Some(card) = follow_up(&toks, text, source, around) {
        return card.map(|c| vec![c]);
    }
    if has_word(&toks, &["many"]) {
        return how_many(&toks, text, source, around).map(|c| vec![c]);
    }
    this_or_that(&toks, text, source, around)
        .unwrap_or_else(|| say_it(&toks, text, source, around))
        .map(|c| vec![c])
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
            if (i == 0 || matches!(card.task, Task::GrownUp { .. })) && !lead.is_empty() {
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
                Err(why) => grown_up(&here, why),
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
const COUNT: [&str; 12] = [
    "count",
    "count them|these",
    "count the {N} ( in|on the {x} )~ ( and write|say|tell the number|answer )~",
    "count the {N} ( in|on the {x} )~ and write|say|tell how many ( there are )~",
    "count and write the number|answer",
    "count and write how many",
    "write the~ how~ many|number ( on|in the line|blank|box )~",
    "how many ?~",
    "how many are there altogether~ ?~",
    "how many {N} ?",
    "how many {N} are there|here altogether~ ?",
    "how many {N} ( do you see|have )~ ( can you count|see )~ ( are in|on the {x} )~ ?",
];

/// The only run of one repeated sign, such as `* * * *`, and the text without it.
fn sign_row(text: &str) -> Option<(char, u32, String)> {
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
    let (sign, mut n, mut end) = (chars[from], 0, from);
    for (i, c) in chars.iter().enumerate().skip(from) {
        if *c == sign {
            n += 1;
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
    Some((sign, n, rest))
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

fn counting(text: &str, source: &str, around: &Around) -> Option<Result<Card, &'static str>> {
    if let Some((sign, n, rest)) = sign_row(text) {
        let bare = tokens(&rest)
            .iter()
            .all(|t| matches!(t, Tok::Blank | Tok::Mark('.')));
        let asked = if bare { around.heading.as_str() } else { &rest };
        let (_, shape, names) = SIGNS.iter().find(|s| s.0.contains(sign))?;
        // One sign may be a bullet or decoration.
        if n < 2 {
            return None;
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
fn follow_up(
    toks: &[Tok],
    text: &str,
    source: &str,
    around: &Around,
) -> Option<Result<Card, &'static str>> {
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
    let _ = toks;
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
    Some(known_number(source, on_screen(text), answer, picture))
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
const PARTS: &str = "how many leg|legs|eye|eyes|ear|ears|wheels|wings|arms|feet|paws|tails does|do a|an|one {x} have ?";

fn how_many(toks: &[Tok], text: &str, source: &str, around: &Around) -> Result<Card, &'static str> {
    // Amounts that stand for other numbers.
    const SIZED: [&str; 24] = [
        "dozen", "hundred", "thousand", "half", "pair", "pairs", "week", "weeks", "year", "years",
        "month", "months", "hour", "hours", "minutes", "cents", "dollar", "dollars", "dime",
        "dimes", "nickel", "nickels", "quarter", "quarters",
    ];
    let mut parts = sentences(text);
    parts.retain(|s| tokens(s).iter().any(|t| *t != Tok::Blank));
    // "Then 3 ducks come back" needs the question before it.
    if !around.proposal && parts.len() > 1 && !parts[0].contains('?') && !begins_a_story(&parts[0])
    {
        return Err(EARLIER);
    }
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
    let mut all = sentences(text);
    all.retain(|s| tokens(s).iter().any(|t| *t != Tok::Blank));
    let (question, before) = all.split_last().ok_or(UNKNOWN)?;
    let question = tokens(question);
    let asked_once = first_word(&question) == "how"
        && toks.iter().filter(|t| **t == Tok::Mark('?')).count() == 1
        && toks.last() == Some(&Tok::Mark('?'));
    let clean = toks
        .iter()
        .all(|t| matches!(t, Tok::Word(_) | Tok::Num(_) | Tok::Mark('.' | '?' | ',')));
    if !asked_once
        || !clean
        || has_word(toks, &SIZED)
        || has_word(toks, &["about", "more"]) && before.is_empty()
    {
        return Err(UNKNOWN);
    }
    // "In the box" means the box of the story when the numbers are right here.
    let needs_paper = if before.is_empty() {
        has_word(toks, &SEEN)
    } else {
        has_word(
            toks,
            &[
                "this", "these", "picture", "shown", "above", "below", "here",
            ],
        )
    };
    if needs_paper && !around.proposal {
        return Err(PICTURE);
    }
    if !around.proposal && !before.iter().all(|s| tells(s)) {
        return Err(UNKNOWN);
    }
    let value = |t: &Tok| match t {
        Tok::Num(n) => Some(*n),
        Tok::Word(w) => number_value(w),
        _ => None,
    };
    let from: Vec<u32> = if before.is_empty() {
        if let Some(story) = &around.story {
            if has_word(&tokens(story), &SIZED) {
                return Err(UNKNOWN);
            }
            if !around.proposal && !is_known(text, Some(story)) {
                return Err(NO_STORY);
            }
            tokens(story).iter().filter_map(value).collect()
        } else if fits(PARTS, toks).is_some() {
            vec![1]
        } else {
            return Err(UNKNOWN);
        }
    } else {
        toks.iter().filter_map(value).collect()
    };
    if from.is_empty() {
        return Err(UNKNOWN);
    }
    // No number of ours here. Whatever the sum is about, it must be possible to tap it.
    let sum = from.iter().fold(0u32, |a, n| a.saturating_add(*n));
    let product = from.iter().fold(1u32, |a, n| a.saturating_mul((*n).max(1)));
    if sum.max(product) > HIGHEST_NUMBER {
        return Err(TOO_BIG);
    }
    let show = on_screen(text);
    let highest = HIGHEST_NUMBER;
    Ok(card(source, show.clone(), &show, Task::Number { highest }))
}

// Choices

/// Whether several choices may be right, from the grammar. `None` when that is not certain.
fn wants_many(toks: &[Tok], explicit: bool) -> Option<bool> {
    const ENDS_NOUN: [&str; 15] = [
        "that", "which", "with", "in", "from", "of", "who", "you", "to", "on", "for", "we",
        "whose", "is", "are",
    ];
    const ONE_DOES: [&str; 32] = [
        "is", "has", "can", "does", "rhymes", "starts", "begins", "ends", "comes", "means", "goes",
        "makes", "lives", "eats", "was", "would", "will", "did", "should", "lays", "flies",
        "swims", "names", "says", "sounds", "belongs", "grows", "gives", "needs", "could", "keeps",
        "had",
    ];
    const SINGLE: [&str; 20] = [
        "word",
        "number",
        "letter",
        "shape",
        "animal",
        "sentence",
        "answer",
        "one",
        "color",
        "name",
        "vowel",
        "consonant",
        "noun",
        "verb",
        "thing",
        "insect",
        "season",
        "month",
        "day",
        "bird",
    ];
    const MANY_DO: [&str; 18] = [
        "are", "have", "can", "do", "rhyme", "start", "begin", "end", "mean", "go", "make", "live",
        "eat", "were", "would", "will", "need", "grow",
    ];
    let words: Vec<&str> = toks
        .iter()
        .map(|t| match t {
            Tok::Word(w) => Some(w.as_str()),
            Tok::Num(_) => Some("#"),
            Tok::Mark('?') => Some("?"),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let rest = words.get(1..)?;
    // "Where did Ben find the frog?" picks nothing.
    let asked = words.last() == Some(&"?");
    if hands_inside(toks)
        || rest
            .iter()
            .any(|w| SECOND.contains(w) || !asked && PICKING.contains(w))
    {
        return None;
    }
    let first = words[0];
    if PICKING.contains(&first) {
        let end = rest
            .iter()
            .position(|w| ENDS_NOUN.contains(w))
            .unwrap_or(rest.len());
        let named = &rest[..end];
        let noun = named.last()?;
        if words.contains(&"?") || *noun == "the" {
            return None;
        }
        if is_plural(noun)
            || named
                .iter()
                .any(|w| matches!(*w, "all" | "two" | "three" | "every"))
        {
            return Some(true);
        }
        // "Circle the fruit" may mean one or several.
        return SINGLE.contains(noun).then_some(false);
    }
    if *words.last()? != "?" || words.iter().filter(|w| **w == "?").count() != 1 {
        return None;
    }
    if first == "which" {
        return match rest {
            ["is" | "one", ..] => Some(false),
            ["are", ..] => Some(true),
            [noun, verb, ..] if !is_plural(noun) && ONE_DOES.contains(verb) => Some(false),
            [noun, verb, ..] if is_plural(noun) && MANY_DO.contains(verb) => Some(true),
            _ => None,
        };
    }
    let open = matches!(first, "what" | "who" | "where" | "when" | "why" | "how");
    let several = rest.iter().any(|w| {
        matches!(
            *w,
            "two" | "three" | "all" | "some" | "many" | "things" | "#"
        )
    });
    let how_many = words.starts_with(&["how", "many"]);
    (explicit && open && (!several || how_many)).then_some(false)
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

/// A choice from a list. `explicit` choices have a letter, a box or a line of their own.
/// `strong` ones are separated in a way that only choices are.
fn choose(
    lead: &str,
    options: Vec<String>,
    explicit: bool,
    strong: bool,
    source: &str,
    around: &Around,
) -> Result<Card, &'static str> {
    const ONE: [&str; 2] = [
        "choose|pick|circle|mark|tick|check the best|right|correct answer|word|one",
        "choose|pick|circle|mark|tick|check one|it",
    ];
    const ALL: [&str; 1] = ["choose|pick|circle|mark|tick|check all that apply"];
    // "Circle it." and "2 points" stand beside the choices and are none.
    if options.iter().any(|o| is_no_choice(o)) {
        return Err(UNKNOWN);
    }
    // "Which one is bigger?   A   B" means two things on the paper.
    let letters = options
        .iter()
        .all(|o| o.chars().count() == 1 && o.starts_with(char::is_alphabetic));
    let about_letters = [
        "letter",
        "letters",
        "vowel",
        "vowels",
        "consonant",
        "consonants",
        "sound",
    ];
    if letters && !has_word(&tokens(lead), &about_letters) {
        return Err(PICTURE);
    }
    // "The first one" and "the one on the left" are places on the paper.
    let place = "the~ first|second|third|last|left|right|top|bottom|middle one~";
    let places = [place, "the one on|at the left|right|top|bottom"];
    if options
        .iter()
        .all(|o| fits_any(&places, &tokens(o)).is_some())
    {
        return Err(PICTURE);
    }
    let mut asked: Vec<String> = Vec::new();
    let (mut one, mut all) = (false, false);
    for sentence in sentences(lead) {
        let mut toks = tokens(&sentence);
        without_answer_space(&mut toks);
        if toks.is_empty() {
            continue;
        }
        if fits_any(&ONE, &toks).is_some() {
            one = true;
        } else if fits_any(&ALL, &toks).is_some() {
            all = true;
        } else {
            asked.push(sentence);
        }
    }
    let [question] = &asked[..] else {
        return Err(UNKNOWN);
    };
    let mut toks = tokens(question);
    // "The cat sat on the ___." with words to fill in.
    let gaps = toks.iter().filter(|t| **t == Tok::Blank).count();
    let inner_gap = gaps == 1 && toks.len() > 3 && !is_task(question);
    let show = if inner_gap {
        let words: Vec<Tok> = toks
            .iter()
            .filter(|t| !matches!(t, Tok::Blank | Tok::Mark('.')))
            .cloned()
            .collect();
        if !plain(&words) {
            return Err(UNKNOWN);
        }
        toks = words;
        question.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        without_answer_space(&mut toks);
        on_screen(question)
    };
    // "Which of these is a fruit?" means the choices.
    if let Some(at) = toks
        .windows(2)
        .position(|w| matches!(w, [Tok::Word(a), Tok::Word(b)] if a == "of" && b == "these"))
    {
        toks.drain(at..at + 2);
    }
    if !inner_gap || has_word(&toks, &SEEN) {
        stands_alone(&toks, question, around)?;
    }
    let many = if inner_gap {
        false
    } else if let Some(many) = wants_many(&toks, explicit) {
        many
    } else if (strong || around.proposal)
        && plain(&toks)
        && toks.len() > 1
        && !is_task(question)
        && !matches!(question.trim_end().chars().last(), Some('.' | '?' | '!'))
    {
        // "The sky is (blue / loud)" is finished by the choice.
        let show = format!("{} ...", show.trim_end_matches('.'));
        return choice(source, show, options, false);
    } else if around.proposal && (question.ends_with('?') || picks(question)) {
        // The grown-up sees whether several may be chosen, and can change it.
        !one && (picks(question) || has_word(&toks, &["two", "three", "all"]))
    } else {
        return Err(UNKNOWN);
    };
    if all && (one || inner_gap) {
        return Err(UNKNOWN);
    }
    choice(source, show, options, (many || all) && !one)
}

/// `Is an ant big or small?` and `Which is bigger, a cat or an ant?`
fn this_or_that(
    toks: &[Tok],
    text: &str,
    source: &str,
    around: &Around,
) -> Option<Result<Card, &'static str>> {
    let found = fits_any(
        &[
            "is|are a|an|the~ {N} {a} or {b} ?",
            "which is {c}~ {x}~ ,~ a|an|the~ {a} or a|an|the~ {b} ?",
        ],
        toks,
    )?;
    if let Err(why) = stands_alone(toks, text, around) {
        return Some(Err(why));
    }
    let options = vec![slot(&found, 'a')?.to_owned(), slot(&found, 'b')?.to_owned()];
    // The question names both already.
    let show = on_screen(text);
    Some(choice(source, show.clone(), options, false).map(|c| Card {
        say: aloud(&show),
        ..c
    }))
}

// Yes, no, true and false

fn yes_or_true(text: &str, source: &str, around: &Around) -> Option<Result<Card, &'static str>> {
    const AUX: [&str; 13] = [
        "is", "are", "do", "does", "did", "can", "could", "was", "were", "has", "have", "will",
        "should",
    ];
    const OPEN: [&str; 8] = ["or", "what", "who", "where", "why", "how", "which", "when"];
    let mut rest = text.trim().trim_end_matches(['_', ' ']).to_owned();
    let mut told = None;
    for (a, b, yes) in [("true", "false", false), ("yes", "no", true)] {
        for (open, close) in [
            ("circle ", "."),
            ("write ", "."),
            ("(", ")"),
            ("", ":"),
            ("", ""),
        ] {
            for between in [" or ", "/", " / ", "   ", ", ", " ___ "] {
                let words = format!("{open}{a}{between}{b}{close}");
                let lower = rest.to_ascii_lowercase();
                if told.is_none()
                    && let Some(left) = lower.strip_suffix(&words)
                {
                    rest.truncate(left.len());
                    told = Some(yes);
                } else if told.is_none() && lower.starts_with(&words) {
                    rest = rest[words.len()..].to_owned();
                    told = Some(yes);
                }
            }
        }
    }
    let rest = rest.trim().trim_start_matches([':', '.', ' ']).trim();
    let all = sentences(rest);
    let [sentence] = &all[..] else {
        return told.map(|_| Err(UNKNOWN));
    };
    let mut toks = tokens(sentence);
    without_answer_space(&mut toks);
    let question = toks.last() == Some(&Tok::Mark('?'));
    if question {
        toks.pop();
    }
    let first = first_word(&toks);
    let asked = question && AUX.contains(&first);
    if told.is_none() && (!asked || has_word(&toks, &OPEN)) {
        return None;
    }
    let right_kind = if told == Some(false) {
        !question
    } else {
        asked
    };
    let for_someone = matches!(&toks[..], [Tok::Word(a), Tok::Word(b), ..]
        if matches!(a.as_str(), "can" | "could" | "will") && matches!(b.as_str(), "you" | "i" | "we"));
    if !right_kind
        || !plain(&toks)
        || toks.len() < 3
        || for_someone
        || has_word(&toks, &["or"])
        || is_task(sentence)
    {
        return Some(Err(UNKNOWN));
    }
    if let Err(why) = stands_alone(&toks, sentence, around) {
        return Some(Err(why));
    }
    let options = if told == Some(false) {
        ["True", "False"]
    } else {
        ["Yes", "No"]
    };
    Some(choice(
        source,
        on_screen(sentence),
        options.map(str::to_owned).to_vec(),
        false,
    ))
}

// Sorting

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
                let show = format!("{}. Where does it go?", capital(thing));
                choice(&here, show, groups.clone(), false)
            })
            .collect(),
    )
}

// Answers in the child's own words

fn say_it(toks: &[Tok], text: &str, source: &str, around: &Around) -> Result<Card, &'static str> {
    let first = first_word(toks);
    let (body, question) = match toks {
        [body @ .., Tok::Mark('?')] => (body, true),
        _ => (toks, false),
    };
    let asks = question
        && matches!(
            first,
            "what" | "who" | "where" | "when" | "why" | "how" | "which"
        );
    let tells = !question
        && fits_any(
            &["tell me|us|someone~"],
            &body[..body
                .iter()
                .position(|t| *t == Tok::Word("about".into()))
                .unwrap_or(0)],
        )
        .is_some();
    let time = fits_any(&["what time is it", "how do you know"], body).is_some();
    if !(asks || tells) || !plain(body) || body.len() < 3 || body.len() > 24 || time {
        return Err(UNKNOWN);
    }
    if hands_inside(body) || has_word(&body[1..], &["and", "essay", "paragraph"]) {
        return Err(UNKNOWN);
    }
    stands_alone(body, text, around)?;
    let show = on_screen(text);
    Ok(card(source, show.clone(), &show, Task::Say))
}
