//! Worksheet text to single questions, with fixed rules.
//!
//! The text is split into numbered blocks, each block into pieces that ask one thing, and each
//! piece is matched against a short list of forms. No form fits: the grown-up gets the piece.

use super::hear::{number_value, words};
use super::{Card, HIGHEST_NUMBER, Picture, Task, Worksheet};
use crate::language::{Detected, Lang, detect};

const MAX_TEXT: usize = 64 * 1024;
const MAX_CARDS: usize = 60;
const MAX_LINES: usize = 2_000;
const MAX_OPTIONS: usize = 8;
const MAX_OPTION: usize = 40;
const MAX_SHOW: usize = 220;
const MAX_STORY: usize = 1_500;

const PAPER: &str = "This one needs a pencil, crayons or scissors. Please do it on paper.";
const PICTURE: &str =
    "This one needs the picture on the paper, and I cannot see it. Please do it together.";
const UNKNOWN: &str = "I could not turn this into a question to tap. Please ask it yourself.";
const TABLE: &str = "This one has a table, and I cannot ask about tables. Please do it together.";
const TOO_MANY: &str = "This one has too many choices for one page. Please do it on paper.";
const TOO_BIG: &str = "The numbers here are too big to tap. Please do it on paper.";

/// Turns worksheet text into questions.
#[must_use]
pub fn read_worksheet(text: &str) -> Worksheet {
    let mut sheet = Worksheet::default();
    let mut end = text.len().min(MAX_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    if end < text.len() || text[..end].lines().count() > MAX_LINES {
        sheet
            .notes
            .push("This worksheet is very long. I read only the first part.".into());
    }
    let lines: Vec<String> = text[..end]
        .lines()
        .take(MAX_LINES)
        .map(clean_line)
        .collect();
    let Page {
        blocks,
        story: mut latest_story,
        has_end,
        other,
    } = split_blocks(&lines);
    if !other.is_empty() {
        sheet.notes.push(format!(
            "The page also says: {}",
            shorten(&other.join(" "), MAX_SHOW)
        ));
    }
    if has_end {
        sheet
            .notes
            .push("I left out the part after the questions (rubric or answer key).".into());
    }
    // "Count. Write how many." above rows of things to count.
    let counting = words(&other.join(" ")).iter().any(|w| w == "count");
    let asked: String = blocks
        .iter()
        .flat_map(|b| &b.lines)
        .flat_map(|l| [l.as_str(), "\n"])
        .collect();
    let english = is_english(&asked);
    for block in &blocks {
        let cards = if english {
            read_block(block, &mut latest_story, counting)
        } else {
            vec![grown_up(
                &block.lines.join("\n"),
                "I can only ask questions in English for now. Please ask this one yourself.",
            )]
        };
        let single = cards.len() == 1;
        for (i, mut card) in cards.into_iter().enumerate() {
            card.id = unique_id(&sheet.cards, &block.number, (!single).then_some(i));
            sheet.cards.push(card);
        }
        if sheet.cards.len() > MAX_CARDS {
            sheet.cards.truncate(MAX_CARDS);
            sheet.notes.push(format!(
                "I stopped after {MAX_CARDS} questions. Please do the rest on paper."
            ));
            break;
        }
    }
    if sheet.cards.is_empty() {
        sheet
            .notes
            .push("I found no questions on this worksheet.".into());
    }
    sheet
}

/// Language detection can be wrong about a page of a few words, so two plain English question
/// words are enough.
fn is_english(text: &str) -> bool {
    const PLAIN: [&str; 16] = [
        "the", "is", "are", "what", "how", "many", "which", "does", "with", "your", "count",
        "write", "circle", "draw", "read", "there",
    ];
    let found = words(text);
    PLAIN
        .iter()
        .filter(|plain| found.iter().any(|w| w == *plain))
        .count()
        >= 2
        || matches!(detect(text), Detected::Known(Lang::En) | Detected::Unclear)
}

/// `1`, `1b`, and `1-2` when a worksheet starts its numbers again.
fn unique_id(cards: &[Card], number: &str, part: Option<usize>) -> String {
    let letter = part.map_or_else(String::new, |i| {
        u8::try_from(i)
            .ok()
            .filter(|i| *i < 26)
            .map_or_else(|| format!(".{i}"), |i| char::from(b'a' + i).to_string())
    });
    let plain = format!("{number}{letter}");
    std::iter::once(plain.clone())
        .chain((2..=MAX_CARDS + 1).map(|n| format!("{plain}-{n}")))
        .find(|id| cards.iter().all(|c| c.id != *id))
        .unwrap_or(plain)
}

// Lines and blocks

fn clean_line(raw: &str) -> String {
    let mut line: String = raw
        .chars()
        .map(|c| match c {
            '\t' | '\u{a0}' | '\u{2003}' => ' ',
            '\u{2212}' | '\u{2013}' | '\u{2014}' => '-',
            '\u{201c}' | '\u{201d}' => '"',
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{ff1a}' => ':',
            other => other,
        })
        .filter(|c| !c.is_control() && !matches!(c, '\u{fe0f}' | '\u{200b}' | '\u{feff}'))
        .collect();
    if line.chars().any(char::is_alphabetic) {
        line = line.replace("**", "").replace("__", "\u{1}");
        // A run of underscores is a blank to fill in, not emphasis.
        while line.contains("\u{1}_") || line.contains("\u{1}\u{1}") {
            line = line
                .replace("\u{1}_", "\u{1}")
                .replace("\u{1}\u{1}", "\u{1}");
        }
        line = line.replace('\u{1}', "___");
    }
    line.trim().trim_start_matches(['#', '>']).trim().to_owned()
}

struct Block {
    number: String,
    lines: Vec<String>,
}

/// `3.`, `3)`, `(3)`, `Q3:`, `Question 3.` and the text after it.
fn numbered(line: &str) -> Option<(String, &str)> {
    let lower = line.to_ascii_lowercase();
    let skip = ["question ", "problem ", "number ", "no. ", "q", "#", "("]
        .iter()
        .find(|p| lower.starts_with(**p))
        .map_or(0, |p| p.len());
    let rest = &line[skip..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if !(1..=3).contains(&digits) {
        return None;
    }
    let after = &rest[digits..];
    let tail = after.strip_prefix(['.', ')', ':'])?;
    // 3.5 is a number and 10:30 is a time.
    if tail.starts_with(|c: char| c.is_ascii_digit()) && !after.starts_with(')') {
        return None;
    }
    Some((rest[..digits].to_owned(), tail.trim_start()))
}

fn is_header(line: &str) -> bool {
    const LABELS: [&str; 13] = [
        "title", "course", "name", "date", "level", "grade", "teacher", "class", "due", "due date",
        "school", "subject", "time",
    ];
    let label = line
        .split([':', '_'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let lower = line.to_ascii_lowercase();
    let name_line = ["name:", "name _", "date:", "date _"]
        .iter()
        .any(|p| lower.contains(p))
        && line.contains("___")
        && !line.contains('?');
    name_line || (line.contains(':') || line.contains("__")) && LABELS.contains(&label.as_str())
}

fn is_end(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    [
        "rubric",
        "checklist rubric",
        "grading",
        "scoring",
        "answer key",
        "answers:",
        "for the teacher",
        "teacher notes",
        "notes for the teacher",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
}

fn story_start(line: &str) -> Option<&str> {
    let (label, rest) = line.split_once(':')?;
    matches!(
        label.trim().to_ascii_lowercase().as_str(),
        "story" | "passage" | "text" | "the story" | "short story"
    )
    .then(|| rest.trim())
}

fn tells_to_read(line: &str) -> bool {
    let w = words(line);
    w.first().is_some_and(|f| f == "read" || f == "listen")
        && w.iter()
            .any(|x| matches!(x.as_str(), "story" | "passage" | "poem" | "text"))
}

fn asks(line: &str) -> bool {
    line.contains('?') || line.contains("___")
}

struct Page {
    /// Parts that may ask something.
    blocks: Vec<Block>,
    /// A story from the top of the page.
    story: Option<String>,
    /// Whether a rubric or answer key was cut off.
    has_end: bool,
    /// Lines that ask nothing, such as general instructions.
    other: Vec<String>,
}

fn split_blocks(lines: &[String]) -> Page {
    let has_numbers = lines
        .iter()
        .take_while(|l| !is_end(l))
        .any(|l| numbered(l).is_some());
    let mut blocks: Vec<Block> = Vec::new();
    let mut story: Option<String> = None;
    let mut other = Vec::new();
    let (mut in_story, mut open, mut has_end) = (false, false, false);
    for line in lines {
        if line.is_empty() {
            // Without numbers, an empty line ends a question.
            open &= has_numbers;
            continue;
        }
        if is_end(line) {
            has_end = true;
            break;
        }
        if is_header(line) {
            continue;
        }
        if let Some((number, rest)) = numbered(line) {
            in_story = false;
            open = true;
            blocks.push(Block {
                number,
                lines: if rest.is_empty() {
                    Vec::new()
                } else {
                    vec![rest.to_owned()]
                },
            });
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let heading = ["part ", "section "].iter().any(|p| lower.starts_with(p));
        if heading {
            open = false;
            in_story =
                tells_to_read(line.split_once(':').map_or("", |(_, r)| r)) && blocks.is_empty();
            continue;
        }
        if open && let Some(block) = blocks.last_mut() {
            block.lines.push(line.clone());
            continue;
        }
        if let Some(rest) = story_start(line) {
            story = Some(rest.to_owned());
            in_story = true;
        } else if tells_to_read(line) && !asks(line) {
            in_story = true;
        } else if in_story && !asks(line) {
            let text = story.get_or_insert_default();
            if text.len() < MAX_STORY {
                text.push(' ');
                text.push_str(line);
            }
        } else if asks(line) || !has_numbers && is_task(line) {
            in_story = false;
            open = true;
            blocks.push(Block {
                number: (blocks.len() + 1).to_string(),
                lines: vec![line.clone()],
            });
        } else {
            other.push(line.clone());
        }
    }
    let story = story.map(|s| tidy_story(&s)).filter(|s| !s.is_empty());
    Page {
        blocks,
        story,
        has_end,
        other,
    }
}

fn tidy_story(text: &str) -> String {
    let text: String = text.chars().take(MAX_STORY).collect();
    text.trim().trim_matches('"').trim().to_owned()
}

// Pieces

#[derive(Default)]
struct Piece {
    text: String,
    options: Vec<String>,
    bullets: Vec<String>,
    table: bool,
}

impl Piece {
    fn source(&self) -> String {
        let mut out = self.text.clone();
        for (mark, items) in [("", &self.options), ("- ", &self.bullets)] {
            for item in items {
                for part in ["\n", mark, item] {
                    out.push_str(part);
                }
            }
        }
        out.trim().to_owned()
    }
}

fn bullet(line: &str) -> Option<&str> {
    line.strip_prefix(['-', '*', '\u{2022}', '\u{25e6}'])
        .filter(|r| r.starts_with(' '))
        .map(str::trim)
        // "* * * *" is a row of stars to count.
        .filter(|r| r.chars().any(char::is_alphanumeric))
}

/// `A) cat  B) dog` or `[ ] cat`, as choices.
fn option_line(line: &str) -> Option<Vec<String>> {
    for mark in ["[ ]", "( )", "\u{2610}", "\u{25a1} ", "\u{25cb} "] {
        if line.starts_with(mark) && line.chars().any(char::is_alphanumeric) {
            let items: Vec<String> = line
                .split(mark)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            // "○ ○ ○ How many?" is a row to count.
            return (items.len() == line.matches(mark).count()).then_some(items);
        }
    }
    let marks = option_marks(line);
    if marks.first()?.0 != 0 {
        return None;
    }
    let ends = marks
        .iter()
        .skip(1)
        .map(|m| m.0)
        .chain(std::iter::once(line.len()));
    let items: Vec<String> = marks
        .iter()
        .zip(ends)
        .map(|((_, text), end)| line[*text..end].trim().to_owned())
        .collect();
    items.iter().all(|i| !i.is_empty()).then_some(items)
}

/// Where `A)`, `B)` and so on start, and where the text after each starts.
fn option_marks(line: &str) -> Vec<(usize, usize)> {
    let bytes = line.as_bytes();
    let mut marks: Vec<(usize, usize)> = Vec::new();
    let mut last = 0u8;
    for i in 0..bytes.len() {
        let letter = bytes[i].to_ascii_lowercase();
        let starts = i == 0 || bytes[i - 1] == b' ' || bytes[i - 1] == b'(';
        let next = if last == 0 {
            (b'a'..=b'h').contains(&letter)
        } else {
            letter == last + 1 && letter <= b'h'
        };
        if starts
            && next
            && matches!(bytes.get(i + 1), Some(b')' | b'.'))
            && bytes.get(i + 2) == Some(&b' ')
        {
            let start = if i > 0 && bytes[i - 1] == b'(' {
                i - 1
            } else {
                i
            };
            marks.push((start, i + 2));
            last = letter;
        }
    }
    marks
}

fn split_pieces(block: &Block) -> (Vec<Piece>, Option<String>) {
    let mut pieces: Vec<Piece> = vec![Piece::default()];
    let mut story: Option<String> = None;
    let mut in_story = false;
    for line in &block.lines {
        let line = line.as_str();
        if line.starts_with('|') {
            if let Some(piece) = pieces.last_mut() {
                piece.table = true;
                piece.text.push('\n');
                piece.text.push_str(line);
            }
            continue;
        }
        if let Some(rest) = story_start(line) {
            story = Some(rest.to_owned());
            in_story = !rest.ends_with('"');
            continue;
        }
        let piece = pieces.last_mut().expect("never empty");
        if let Some(item) = bullet(line) {
            in_story = false;
            piece.bullets.push(item.to_owned());
        } else if let Some(items) = option_line(line) {
            in_story = false;
            piece.options.extend(items);
        } else if in_story && !asks(line) {
            let text = story.get_or_insert_default();
            if text.len() < MAX_STORY {
                text.push(' ');
                text.push_str(line);
            }
        } else {
            in_story = false;
            let done = !piece.options.is_empty() || !piece.bullets.is_empty();
            if done || piece.text.ends_with("___") || piece.text.ends_with('?') {
                pieces.push(Piece {
                    text: line.to_owned(),
                    ..Piece::default()
                });
            } else if !piece.text.is_empty() {
                piece.text.push(' ');
                piece.text.push_str(line);
            } else {
                piece.text.push_str(line);
            }
        }
    }
    let mut out = Vec::new();
    for mut piece in pieces {
        // Choices written in the same line as the question.
        let marks = option_marks(&piece.text);
        if marks.len() > 1 && piece.options.is_empty() {
            let at = marks[0].0;
            if let Some(items) = option_line(&piece.text[at..]) {
                piece.options = items;
                piece.text.truncate(at);
            }
        }
        let parts = if piece.table {
            vec![piece.text.clone()]
        } else {
            split_after_blanks(&piece.text)
        };
        let last = parts.len().saturating_sub(1);
        for (i, text) in parts.into_iter().enumerate() {
            let mut part = Piece {
                text,
                table: piece.table,
                ..Piece::default()
            };
            if i == last {
                part.options = std::mem::take(&mut piece.options);
                part.bullets = std::mem::take(&mut piece.bullets);
            }
            out.push(part);
        }
    }
    out.retain(|p| !p.source().is_empty());
    (out, story.map(|s| tidy_story(&s)).filter(|s| !s.is_empty()))
}

/// `Count them: ___ If 3 more come, how many? ___` asks two things. `I see ___ cats` asks one.
fn split_after_blanks(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut from = 0;
    for (at, blank) in text.match_indices("___") {
        let end = at + blank.len();
        let rest = text[end..].trim_start_matches(['.', ' ']);
        // "O O O ___ How many?" is one question: the row before the blank asks nothing.
        let part = &text[from..end];
        let complete = words(part).iter().any(|w| w.chars().count() > 1) || sum(part).is_some();
        if complete && (rest.starts_with(|c: char| c.is_uppercase()) || starts_sum(rest)) {
            parts.push(text[from..end].trim().to_owned());
            from = end;
        }
    }
    parts.push(
        text[from..]
            .trim_start_matches(['.', ' '])
            .trim()
            .to_owned(),
    );
    parts.retain(|p| !p.is_empty());
    parts
}

fn starts_sum(text: &str) -> bool {
    let text = numbered(text).map_or(text, |(_, rest)| rest);
    sum(text).is_some_and(|s| s.at == 0)
}

// Questions

/// What a question may need from the one before it.
#[derive(Clone)]
struct Before {
    count: u32,
    shape: &'static str,
}

/// `story` is the latest story on the page. Later questions are often still about it.
fn read_block(block: &Block, story: &mut Option<String>, counting: bool) -> Vec<Card> {
    let (pieces, own_story) = split_pieces(block);
    if own_story.is_some() {
        *story = own_story;
    }
    let mut cards: Vec<Card> = Vec::new();
    let mut before: Option<Before> = None;
    for piece in &pieces {
        let only_a_row = counting && !words(&piece.text).iter().any(|w| w.chars().count() > 1);
        let made = match row_of_signs(&piece.text) {
            Ok(Some((sign, n, row))) if only_a_row => {
                let text = format!("Count. {row}");
                vec![counting_card(&text, &piece.source(), &sign, n, &row)]
            }
            _ => read_piece(piece, before.as_ref()),
        };
        before = made.last().and_then(|c| {
            Some(Before {
                count: c.answer?,
                shape: c.picture.as_ref().map_or("circle", |p| p.shape),
            })
        });
        cards.extend(made);
    }
    if cards.is_empty() {
        let text = block.lines.join("\n");
        // A number with no text is often a picture that was not read.
        cards.push(if text.is_empty() {
            grown_up(&format!("Question {}", block.number), PICTURE)
        } else {
            grown_up(&text, UNKNOWN)
        });
    }
    if let Some(story) = story {
        for card in &mut cards {
            // Sums need no story.
            if !matches!(card.task, Task::GrownUp { .. }) && card.answer.is_none() {
                card.story = Some(story.clone());
            }
        }
    }
    cards
}

fn grown_up(source: &str, why: &str) -> Card {
    Card {
        id: String::new(),
        source: source.trim().to_owned(),
        show: shorten(source.trim(), MAX_SHOW),
        say: String::new(),
        story: None,
        task: Task::GrownUp { why: why.into() },
        picture: None,
        answer: None,
    }
}

fn shorten(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(most).collect();
    out.push_str("...");
    out
}

fn read_piece(piece: &Piece, before: Option<&Before>) -> Vec<Card> {
    let source = piece.source();
    if piece.table {
        return vec![grown_up(&source, TABLE)];
    }
    let (on_paper, text) = take_paper_work(drop_label(&piece.text));
    let mut cards = Vec::new();
    let text = text.trim();
    if !on_paper.is_empty() && !text.chars().any(char::is_alphanumeric) {
        return vec![grown_up(&source, PAPER)];
    }
    if piece.options.is_empty() && !piece.bullets.is_empty() {
        cards.extend(read_bullets(piece, text, &source));
    } else {
        cards.extend(read_question(text, &piece.options, &source, before));
    }
    if !on_paper.is_empty() {
        let first = drop_label(&piece.text).starts_with(&on_paper);
        let at = if first { 0 } else { cards.len() };
        cards.insert(at, grown_up(&on_paper, PAPER));
    }
    cards
}

fn read_bullets(piece: &Piece, text: &str, source: &str) -> Vec<Card> {
    if let Some(groups) = groups_in(text) {
        return sort_cards(&piece.bullets, &groups, source);
    }
    let plain = piece.bullets.iter().all(|b| !asks(b) && sum(b).is_none());
    if plain {
        return read_question(text, &piece.bullets, source, None);
    }
    piece
        .bullets
        .iter()
        .flat_map(|b| {
            let whole = format!("{text}\n- {b}");
            let parts = split_after_blanks(b);
            parts
                .iter()
                .flat_map(|part| read_question(part, &[], part, None))
                .map(|mut card| {
                    // The bullet alone may say too little, so the grown-up gets the heading too.
                    if matches!(card.task, Task::GrownUp { .. }) {
                        whole.trim().clone_into(&mut card.source);
                    }
                    card
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Work for hands, sentence by sentence, and the rest.
fn take_paper_work(text: &str) -> (String, String) {
    let (mut hands, mut rest) = (String::new(), String::new());
    for sentence in sentences(text) {
        let w = words(&sentence);
        let first = w
            .iter()
            .find(|x| !matches!(x.as_str(), "then" | "and" | "now" | "please"));
        let spelling = matches!(&w[..], [a, b, c, ..] if a == "write"
            && (b == "your" && c == "name"
                || matches!(b.as_str(), "the" | "a") && matches!(c.as_str(), "word" | "letter" | "letters" | "words")));
        let to = if first.is_some_and(|f| HANDS.contains(&f.as_str())) || spelling {
            &mut hands
        } else {
            &mut rest
        };
        to.push_str(&sentence);
        to.push(' ');
    }
    (hands.trim().to_owned(), rest.trim().to_owned())
}

fn sentences(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = text.chars().peekable();
    let mut depth = 0i32;
    while let Some(c) = chars.next() {
        depth += i32::from(c == '(') - i32::from(c == ')');
        if let Some(last) = out.last_mut() {
            last.push(c);
        }
        if matches!(c, '.' | '?' | '!') && depth <= 0 && chars.peek().is_some_and(|n| *n == ' ') {
            out.push(String::new());
        }
    }
    out.iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Work that needs paper or a body, not a screen.
const HANDS: [&str; 16] = [
    "draw", "trace", "color", "colour", "cut", "glue", "paste", "match", "connect", "fold", "copy",
    "sing", "clap", "jump", "practice", "build",
];
const VERBS: [&str; 22] = [
    "circle",
    "choose",
    "pick",
    "find",
    "underline",
    "tick",
    "check",
    "mark",
    "tap",
    "point",
    "count",
    "add",
    "subtract",
    "sort",
    "put",
    "write",
    "tell",
    "say",
    "which",
    "how",
    "look",
    "read",
];
const PICKING: [&str; 10] = [
    "circle",
    "choose",
    "pick",
    "find",
    "underline",
    "tick",
    "check",
    "mark",
    "tap",
    "which",
];

fn starts_with_verb(text: &str) -> bool {
    words(text)
        .first()
        .is_some_and(|w| VERBS.contains(&w.as_str()))
}

fn is_task(text: &str) -> bool {
    starts_with_verb(text)
        || words(text)
            .first()
            .is_some_and(|w| HANDS.contains(&w.as_str()))
}

/// Takes a short heading such as `Counting Apples:` off the front.
fn drop_label(text: &str) -> &str {
    let Some((label, rest)) = text.split_once(':') else {
        return text;
    };
    let count = words(label).len();
    let heading = (1..=7).contains(&count)
        && !asks(label)
        && !matches!(label.to_lowercase().trim(), "true or false" | "yes or no")
        && !label.contains(['(', '`', '"'])
        && !label.trim().starts_with(|c: char| c.is_ascii_digit())
        && (!starts_with_verb(label)
            // "Sort the Animals: Put each one into ..." has its own verb after the colon.
            || starts_with_verb(rest) && rest.split_whitespace().count() > 2);
    if heading && rest.chars().any(char::is_alphanumeric) {
        rest.trim()
    } else {
        text
    }
}

/// The question without blanks, lists and marks.
fn for_screen(text: &str, list: Option<&str>) -> String {
    let mut out = list.map_or_else(|| text.to_owned(), |l| text.replacen(l, " ", 1));
    for (from, to) in [
        ("___", " "),
        ("->", " "),
        ("=>", " "),
        ("( )", " "),
        ("()", " "),
        ("``", " "),
        ("\"\"", " "),
        ("`", ""),
        ("(circle one)", " "),
        ("(Circle one)", " "),
        ("(yes/no)", " "),
        ("(yes or no)", " "),
        ("(Yes or No)", " "),
        (" and write the number", " "),
        (" and write how many", " "),
        ("Write the number", " "),
    ] {
        out = out.replace(from, to);
    }
    // "the /m/ sound" is read out as slash m slash.
    let out: Vec<String> = out
        .split_whitespace()
        .map(|w| {
            let core = w.trim_matches(['.', ',', ':', '?']);
            match core.strip_prefix('/').and_then(|c| c.strip_suffix('/')) {
                Some(sound) if !sound.is_empty() => w.replace(core, &format!("\"{sound}\"")),
                _ => w.to_owned(),
            }
        })
        .collect();
    let mut out = out.join(" ");
    for start in ["Then ", "Now "] {
        if let Some(rest) = out.strip_prefix(start) {
            out = capital(rest);
        }
    }
    for (word, tap) in [
        ("Circle", "Tap"),
        ("Underline", "Tap"),
        ("Tick", "Tap"),
        ("Check", "Tap"),
        ("Mark", "Tap"),
    ] {
        if let Some(rest) = out.strip_prefix(word)
            && rest.starts_with(' ')
        {
            out = format!("{tap}{rest}");
        }
    }
    for (from, to) in [
        (" .", "."),
        (" ?", "?"),
        (" ,", ","),
        (" :", ":"),
        ("..", "."),
    ] {
        out = out.replace(from, to);
    }
    let mut out = out
        .trim()
        .trim_end_matches([':', ',', '-', ' ', '='])
        .to_owned();
    if !out.is_empty() && !out.ends_with(['.', '?', '!', '"']) {
        out.push('.');
    }
    shorten(&out, MAX_SHOW)
}

fn card(source: &str, show: String, say: String, task: Task) -> Card {
    Card {
        id: String::new(),
        source: source.trim().to_owned(),
        show,
        say,
        story: None,
        task,
        picture: None,
        answer: None,
    }
}

fn number_card(source: &str, show: String, answer: Option<u32>, picture: Option<Picture>) -> Card {
    let highest = match answer {
        Some(n) if n > HIGHEST_NUMBER => return grown_up(source, TOO_BIG),
        Some(n) if n > 20 => HIGHEST_NUMBER,
        Some(n) if n <= 10 => 10,
        _ => 20,
    };
    Card {
        picture,
        answer,
        ..card(source, show.clone(), show, Task::Number { highest })
    }
}

fn choice_card(source: &str, show: String, options: &[String], many: bool) -> Card {
    let options: Vec<String> = options
        .iter()
        .map(|o| tidy_option(o))
        .filter(|o| !o.is_empty())
        .collect();
    if options.len() > MAX_OPTIONS || options.iter().any(|o| o.chars().count() > MAX_OPTION) {
        return grown_up(source, TOO_MANY);
    }
    let mut seen: Vec<String> = options.iter().map(|o| o.to_lowercase()).collect();
    seen.sort();
    seen.dedup();
    if options.len() < 2 || seen.len() < options.len() {
        return grown_up(source, UNKNOWN);
    }
    let say = match &options[..] {
        [a, b] if !many => format!("{show} {a}, or {b}?"),
        _ => format!("{show} {}.", options.join(". ")),
    };
    card(source, show, say, Task::Choose { options, many })
}

fn tidy_option(text: &str) -> String {
    text.replace("___", " ")
        .replace(['`', '"'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches([' ', ':', ',', ';', '-', '>', '.'])
        .to_owned()
}

fn read_question(
    text: &str,
    options: &[String],
    source: &str,
    before: Option<&Before>,
) -> Vec<Card> {
    let w = words(text);
    let has = |x: &str| w.iter().any(|y| y == x);
    if !options.is_empty() {
        let show = for_screen(text, None);
        // Choices under a heading that asks nothing say too little.
        if !asks(text) && !w.iter().any(|x| PICKING.contains(&x.as_str())) && w.len() < 3 {
            return vec![grown_up(source, UNKNOWN)];
        }
        return vec![choice_card(source, show, options, wants_many(&w, text))];
    }
    if let Some(groups) = groups_in(text)
        && let Some((items, _)) = list_after_colon(text)
    {
        return sort_cards(&items, &groups, source);
    }
    if let Some(cards) = sum_cards(text, source) {
        return cards;
    }
    let how_many = has("many") && has("how") || has("count");
    if how_many {
        return vec![how_many_card(text, source, &w, before)];
    }
    if let Some(card) = true_or_yes_card(text, source, &w) {
        return vec![card];
    }
    let picking = w.iter().any(|x| PICKING.contains(&x.as_str()));
    if (picking || text.contains(['/', '(']))
        && let Some((items, list)) = listed(text)
    {
        let mut show = for_screen(text, Some(&list));
        if !asks(text) && !picking {
            // "The sky is (blue / loud)" is finished by the choice.
            show = format!("{} ...", show.trim_end_matches('.'));
        }
        return vec![choice_card(source, show, &items, wants_many(&w, text))];
    }
    if let Some(items) = this_or_that(text) {
        return vec![choice_card(source, for_screen(text, None), &items, false)];
    }
    if w.iter().any(|x| {
        matches!(
            x.as_str(),
            "picture" | "pictures" | "image" | "above" | "below"
        )
    }) || w
        .first()
        .is_some_and(|x| PICKING.contains(&x.as_str()) && x != "which")
    {
        return vec![grown_up(source, PICTURE)];
    }
    if wants_words(text, &w) {
        let show = for_screen(text, None);
        return vec![card(source, show.clone(), show, Task::Say)];
    }
    vec![grown_up(source, UNKNOWN)]
}

fn wants_words(text: &str, w: &[String]) -> bool {
    const ASKING: [&str; 7] = ["what", "who", "where", "when", "why", "how", "which"];
    const LONG: [&str; 6] = [
        "essay",
        "paragraph",
        "paragraphs",
        "report",
        "sources",
        "page",
    ];
    if w.iter().any(|x| LONG.contains(&x.as_str())) {
        return false;
    }
    let asking = w.iter().any(|x| ASKING.contains(&x.as_str()));
    text.contains('?') && asking
        || matches!(
            w.first().map(String::as_str),
            Some("tell" | "say" | "describe" | "explain")
        )
        || w.first().is_some_and(|f| f == "write")
            && (asking || w.iter().any(|x| x == "sentence" || x == "about"))
}

/// Whether more than one choice may be right, from the wording.
fn wants_many(w: &[String], text: &str) -> bool {
    if text.to_lowercase().contains("circle one") || w.iter().any(|x| x == "one") {
        return false;
    }
    if w.iter().any(|x| x == "all") {
        return true;
    }
    let Some(at) = w.iter().position(|x| PICKING.contains(&x.as_str())) else {
        return false;
    };
    w[at + 1..]
        .iter()
        .find(|x| {
            !matches!(
                x.as_str(),
                "the" | "every" | "each" | "two" | "three" | "which"
            )
        })
        .is_some_and(|x| x.len() > 2 && x.ends_with('s') && !x.ends_with("ss") && x != "is")
}

// Lists

fn split_items(raw: &str) -> Vec<String> {
    let raw = raw.replace("___", " ").replace("->", " ");
    let raw = raw.trim().trim_end_matches(['.', '?']);
    let sep = [',', ';', '/', '|'];
    let items: Vec<String> = if raw.contains(sep) {
        raw.split(sep)
            .flat_map(|s| {
                let s = s.trim();
                let s = ["or ", "and "]
                    .iter()
                    .find_map(|p| s.strip_prefix(p))
                    .unwrap_or(s);
                s.split(" or ").map(tidy_option).collect::<Vec<_>>()
            })
            .collect()
    } else if raw.contains(" or ") {
        raw.split(" or ").map(tidy_option).collect()
    } else {
        raw.split_whitespace().map(tidy_option).collect()
    };
    items.into_iter().filter(|i| !i.is_empty()).collect()
}

/// A list in brackets, or after the last colon, with the text it was found in.
fn listed(text: &str) -> Option<(Vec<String>, String)> {
    if let Some(open) = text.find('(')
        && let Some(len) = text[open..].find(')')
    {
        let inner = &text[open + 1..open + len];
        let items = split_items(inner);
        if items.len() > 1 && (inner.contains([',', '/', ';']) || inner.contains(" or ")) {
            return Some((items, text[open..=open + len].to_owned()));
        }
    }
    list_after_colon(text)
}

fn list_after_colon(text: &str) -> Option<(Vec<String>, String)> {
    const PROSE: [&str; 14] = [
        "the", "is", "a", "an", "are", "and", "to", "of", "in", "was", "it", "he", "she", "they",
    ];
    let raw = text.rsplit_once(':')?.1;
    let items = split_items(raw);
    let separated = raw.contains([',', ';', '/', '|']) || raw.contains(" or ");
    // "Which is right: the sun is hot" is a sentence, not a list.
    let sentence = !separated
        && items
            .iter()
            .any(|i| PROSE.contains(&i.to_lowercase().as_str()));
    (items.len() > 1 && !sentence).then(|| (items, raw.to_owned()))
}

/// `Is an ant big or small?` gives big and small.
fn this_or_that(text: &str) -> Option<Vec<String>> {
    let question = sentences(text).into_iter().rfind(|s| s.ends_with('?'))?;
    let (left, right) = question.trim_end_matches('?').rsplit_once(" or ")?;
    let right: Vec<&str> = right.split_whitespace().collect();
    let left: Vec<&str> = left.split_whitespace().collect();
    let article = |w: &&str| matches!(*w, "a" | "an" | "the");
    let strip = |w: &[&str]| -> Option<String> {
        match w {
            [one] => Some((*one).to_owned()),
            [first, one] if article(first) => Some((*one).to_owned()),
            _ => None,
        }
    };
    let second = strip(&right)?;
    let first = left.last()?.trim_end_matches(',');
    // "cats, dogs or birds" has a third choice.
    if left.len() > 1 && left[left.len() - 2].ends_with(',') && !text.contains("Which") {
        return None;
    }
    let first = tidy_option(first);
    (!first.is_empty()).then(|| vec![first, tidy_option(&second)])
}

// Sorting

/// Group names, as in "Sort each item into `Living` or `Non-Living`".
fn groups_in(text: &str) -> Option<Vec<String>> {
    let w = words(text);
    let sorting = w.iter().any(|x| {
        matches!(
            x.as_str(),
            "sort" | "into" | "label" | "group" | "groups" | "write" | "put" | "tell"
        )
    });
    if !sorting {
        return None;
    }
    let names: Vec<String> = text
        .split('`')
        .skip(1)
        .step_by(2)
        .map(tidy_option)
        .collect();
    let names = if names.len() > 1 {
        names
    } else {
        let lower = text.to_lowercase();
        let after = [
            "into groups:",
            "into two groups:",
            " into ",
            "write ",
            " as ",
        ]
        .iter()
        .find_map(|p| lower.find(p).map(|at| at + p.len()))?;
        let rest = text.get(after..)?;
        let end = rest.find([':', '.', '(']).unwrap_or(rest.len());
        let rest = rest[..end].replace(" and ", ",").replace(" or ", ",");
        rest.split(',').map(tidy_option).collect()
    };
    let good = (2..=4).contains(&names.len())
        && names
            .iter()
            .all(|n| !n.is_empty() && words(n).len() <= 3 && n.chars().count() <= 24);
    good.then_some(names)
}

fn sort_cards(items: &[String], groups: &[String], source: &str) -> Vec<Card> {
    items
        .iter()
        .map(|raw| {
            let item = tidy_option(raw);
            if item.is_empty() || item.chars().count() > MAX_OPTION || raw.contains('?') {
                return grown_up(source, UNKNOWN);
            }
            let show = format!("{}. Where does it go?", capital(&item));
            choice_card(
                &format!("{item}: {}?", groups.join(" or ")),
                show,
                groups,
                false,
            )
        })
        .collect()
}

// Yes, no, true and false

fn true_or_yes_card(text: &str, source: &str, w: &[String]) -> Option<Card> {
    const AUX: [&str; 14] = [
        "is", "are", "do", "does", "did", "can", "could", "was", "were", "has", "have", "will",
        "should", "would",
    ];
    let lower = text.to_lowercase();
    let pair = |a: &str, b: &str| {
        [
            format!("{a} or {b}"),
            format!("{a}/{b}"),
            format!("{a} / {b}"),
            format!("{a}, {b}"),
        ]
        .into_iter()
        .find_map(|p| lower.find(&p).map(|at| (at, at + p.len())))
    };
    let show_without = |(from, to): (usize, usize)| {
        let mut out = text.to_owned();
        if out.is_char_boundary(from) && out.is_char_boundary(to) && lower.len() == text.len() {
            out.replace_range(from..to, "");
        }
        let out = for_screen(out.trim().trim_start_matches([':', '.', '?', ' ']), None);
        (words(&out).len() > 1).then_some(out)
    };
    for (a, b) in [("true", "false"), ("yes", "no")] {
        if let Some(at) = pair(a, b) {
            let options = [capital(a), capital(b)];
            return Some(show_without(at).map_or_else(
                || grown_up(source, UNKNOWN),
                |show| choice_card(source, show, &options, false),
            ));
        }
    }
    let question = sentences(text).into_iter().rfind(|s| s.ends_with('?'))?;
    let q = words(&question);
    let plain = q.first().is_some_and(|f| AUX.contains(&f.as_str()))
        && !q.iter().any(|x| {
            matches!(
                x.as_str(),
                "or" | "what" | "who" | "where" | "why" | "how" | "which" | "when"
            )
        });
    (plain && !w.iter().any(|x| x == "explain")).then(|| {
        choice_card(
            source,
            for_screen(text, None),
            &["Yes".into(), "No".into()],
            false,
        )
    })
}

fn capital(word: &str) -> String {
    let mut c = word.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

// Numbers

/// `3 + 4 =`, `5 + ___ = 8` or `___ + 2 = 6`.
struct Sum {
    at: usize,
    end: usize,
    plus: bool,
    a: Option<u32>,
    b: Option<u32>,
    c: Option<u32>,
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
        if !small {
            return None;
        }
        Some(if self.plus {
            Picture {
                shape: "circle",
                groups: vec![a, b],
                taken: 0,
                frame: true,
            }
        } else {
            Picture {
                shape: "circle",
                groups: vec![a],
                taken: b,
                frame: false,
            }
        })
    }
}

/// The first sum in `text` with one number missing.
fn sum(text: &str) -> Option<Sum> {
    let b = text.as_bytes();
    // A term: digits or a blank. Gives the value and where it ends.
    let term = |mut i: usize| -> Option<(Option<u32>, usize)> {
        while matches!(b.get(i), Some(b' ' | b'`')) {
            i += 1;
        }
        let digits = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 {
            let value = text[i..i + digits].parse().ok().filter(|n| *n <= 10_000)?;
            return Some((Some(value), i + digits));
        }
        let blank = b[i..].iter().take_while(|c| **c == b'_').count();
        if blank > 0 {
            return Some((None, i + blank));
        }
        text[i..].starts_with("[ ]").then_some((None, i + 3))
    };
    let skip = |mut i: usize| {
        while matches!(b.get(i), Some(b' ' | b'`')) {
            i += 1;
        }
        i
    };
    for at in 0..b.len() {
        let starts = (b[at].is_ascii_digit() || b[at] == b'_' || b[at] == b'[')
            && (at == 0
                || !(b[at - 1].is_ascii_alphanumeric() || matches!(b[at - 1], b'_' | b'.' | b'/')));
        if !starts {
            continue;
        }
        let Some((a, i)) = term(at) else { continue };
        let i = skip(i);
        let plus = match b.get(i) {
            Some(b'+') => true,
            Some(b'-') => false,
            _ => continue,
        };
        let Some((second, i)) = term(i + 1) else {
            continue;
        };
        let i = skip(i);
        if b.get(i) != Some(&b'=') {
            continue;
        }
        // "= 1/2" or a second sign after the equals sign is another kind of problem.
        let (c, end) = match term(i + 1) {
            Some((Some(c), end)) => (Some(c), end),
            Some((None, end)) => (None, end),
            None => (None, i + 1),
        };
        if matches!(b.get(skip(end)), Some(b'+' | b'/' | b'.' | b'*')) && c.is_some() {
            continue;
        }
        let missing = [a, second, c].iter().filter(|n| n.is_none()).count();
        // A longer sum such as 1 + 2 + 3 starts earlier than the part found here.
        let before = text[..at].trim_end();
        if missing == 1 && !before.ends_with(['+', '-', '*', 'x', '\u{d7}', '/']) {
            return Some(Sum {
                at,
                end,
                plus,
                a,
                b: second,
                c,
            });
        }
    }
    None
}

fn sum_cards(text: &str, source: &str) -> Option<Vec<Card>> {
    let first = sum(text)?;
    let mut cards = Vec::new();
    let mut left = String::new();
    let mut rest = text;
    let mut next = Some(first);
    while let Some(found) = next {
        left.push_str(&rest[..found.at]);
        let lead = words(&left);
        // "There were 14 turtles and 12 came. How many now? (14 + 12 = ___)" has its own words.
        let story = lead.len() > 4 && left.contains('?');
        let show = if story {
            for_screen(&left, None)
        } else {
            found.written()
        };
        let say = if story { show.clone() } else { found.words() };
        // Only a row of several sums needs to be taken apart for the grown-up.
        let alone = cards.is_empty() && sum(&rest[found.end..]).is_none();
        let here = if story || alone {
            source
        } else {
            &found.written()
        };
        let mut card = found.answer().map_or_else(
            || grown_up(here, UNKNOWN),
            |n| number_card(here, show, Some(n), found.picture()),
        );
        if !matches!(card.task, Task::GrownUp { .. }) {
            card.say = say;
        }
        cards.push(card);
        left.clear();
        rest = &rest[found.end..];
        next = sum(rest);
    }
    // Something else is asked after the sums.
    let tail = tidy_option(rest);
    if words(&tail).len() > 2 {
        cards.push(grown_up(&tail, UNKNOWN));
    }
    Some(cards)
}

fn shape_for(noun: &str) -> (&'static str, bool) {
    let noun = noun.strip_suffix('s').unwrap_or(noun);
    match noun {
        "apple" | "\u{1f34e}" | "\u{1f34f}" => ("apple", true),
        "star" | "*" | "\u{2605}" | "\u{2b50}" | "\u{2606}" => ("star", true),
        "heart" | "\u{2665}" | "\u{2764}" | "\u{2661}" => ("heart", true),
        "flower" | "\u{1f338}" | "\u{1f33c}" | "\u{1f33b}" => ("flower", true),
        "square" | "block" | "box" | "\u{25a0}" | "\u{25a1}" => ("square", true),
        "triangle" | "\u{25b2}" | "\u{25b3}" => ("triangle", true),
        "circle" | "dot" | "ball" | "counter" | "o" | "\u{25cf}" | "\u{25cb}" => ("circle", true),
        _ => ("circle", false),
    }
}

/// A row of the same sign, such as `* * * *`, and how many there are.
fn row_of_signs(text: &str) -> Result<Option<(String, u32, String)>, ()> {
    let mut rows: Vec<(char, u32, usize, usize)> = Vec::new();
    let mut previous_end = 0;
    for (at, c) in text.char_indices() {
        if c == ' ' {
            continue;
        }
        let end = at + c.len_utf8();
        let alone = |i: usize| {
            text[..i].chars().next_back().is_none_or(|p| p == ' ')
                && text[end..].chars().next().is_none_or(|n| n == ' ')
        };
        let sign = (!c.is_ascii() && !c.is_alphanumeric())
            || c == '*'
            || matches!(c, 'o' | 'O' | 'X' | 'x') && alone(at);
        if sign {
            match rows.last_mut() {
                Some((last, n, _, stop)) if *last == c && *stop == previous_end => {
                    *n += 1;
                    *stop = end;
                }
                _ => rows.push((c, 1, at, end)),
            }
        }
        previous_end = end;
    }
    rows.retain(|r| r.1 > 1 || !r.0.is_ascii());
    match rows[..] {
        [] => Ok(None),
        [(c, n, from, to)] => Ok(Some((
            c.to_lowercase().collect(),
            n,
            text[from..to].to_owned(),
        ))),
        // Two kinds of things: which ones to count is a guess.
        _ => Err(()),
    }
}

fn how_many_card(text: &str, source: &str, w: &[String], before: Option<&Before>) -> Card {
    // A row of things written out in the question.
    match row_of_signs(text) {
        Err(()) => return grown_up(source, UNKNOWN),
        Ok(Some((sign, n, row))) if w.iter().any(|x| x == "count" || x == "many") => {
            return counting_card(text, source, &sign, n, &row);
        }
        Ok(_) => {}
    }
    if let Some((items, list)) = listed(text).or_else(|| quoted_list(text)) {
        let first = items[0].to_lowercase();
        let same = items
            .iter()
            .all(|i| i.to_lowercase().trim_end_matches('s') == first.trim_end_matches('s'));
        let n = u32::try_from(items.len()).unwrap_or(u32::MAX);
        if same && number_value(&first).is_none() {
            return counting_card(text, source, &first, n, &list);
        }
        // Several kinds of things, or "how many letters are in cat, dog, sun".
        return grown_up(source, UNKNOWN);
    }
    let show = for_screen(text, None);
    if let Some(before) = before
        && let Some(card) = follow_up_card(text, source, w, before)
    {
        return card;
    }
    if let Some((a, b, plus)) = story_sum(text) {
        let answer = if plus { a + b } else { a - b };
        let picture = (answer <= 20 && a <= 20).then(|| Picture {
            shape: "circle",
            groups: if plus { vec![a, b] } else { vec![a] },
            taken: if plus { 0 } else { b },
            frame: false,
        });
        return number_card(source, show, Some(answer), picture);
    }
    if !w.iter().any(|x| x == "many") && !text.contains('?') && !text.contains("___") {
        // "Count to 20 out loud." has nothing to tap.
        return grown_up(source, UNKNOWN);
    }
    let on_paper = w.iter().any(|x| {
        matches!(
            x.as_str(),
            "picture" | "pictures" | "above" | "below" | "count"
        )
    });
    let mut card = number_card(source, show, None, None);
    if on_paper {
        card.say = format!("Look at your paper. {}", card.show);
        card.show.clone_from(&card.say);
    }
    card
}

/// A list between backticks.
fn quoted_list(text: &str) -> Option<(Vec<String>, String)> {
    let inner = text.split('`').nth(1)?;
    let items = split_items(inner);
    (items.len() > 1 && inner.contains(',')).then(|| (items, format!("`{inner}`")))
}

fn counting_card(text: &str, source: &str, thing: &str, n: u32, list: &str) -> Card {
    let (shape, drawn) = shape_for(thing);
    let mut show = for_screen(text, Some(list));
    if n > 50 {
        return grown_up(source, TOO_BIG);
    }
    if !drawn && thing.chars().all(char::is_alphabetic) {
        show = format!("{show} Each dot is one {}.", thing.trim_end_matches('s'));
    }
    let picture = Picture {
        shape,
        groups: vec![n],
        taken: 0,
        frame: false,
    };
    number_card(source, show, Some(n), Some(picture))
}

const AWAY: [&str; 17] = [
    "away", "eat", "eats", "ate", "eaten", "gave", "gives", "give", "lost", "loses", "popped",
    "pop", "left", "leave", "leaves", "take", "takes",
];
/// Words that make a story about more than joining or taking away.
const OTHER: [&str; 22] = [
    "than", "each", "every", "half", "twice", "double", "share", "shares", "old", "years", "dozen",
    "pair", "pairs", "some", "fewer", "less", "first", "another", "floor", "day", "days",
    "minutes",
];

/// `If we add 3 more apples, how many are there?` after a question with a known count.
fn follow_up_card(text: &str, source: &str, w: &[String], before: &Before) -> Option<Card> {
    let numbers: Vec<(usize, u32)> = w
        .iter()
        .enumerate()
        .filter_map(|(i, x)| Some((i, number_value(x)?)))
        .collect();
    let [(at, n)] = numbers[..] else { return None };
    if w.iter().any(|x| OTHER.contains(&x.as_str())) || n > HIGHEST_NUMBER {
        return None;
    }
    let after = w.get(at + 1).map(String::as_str);
    let away = w.iter().any(|x| AWAY.contains(&x.as_str()));
    let (answer, groups, taken) = if after == Some("more") && !away {
        (before.count + n, vec![before.count, n], 0)
    } else if away && !w.iter().any(|x| x == "more") {
        (before.count.checked_sub(n)?, vec![before.count], n)
    } else {
        return None;
    };
    let picture = (before.count <= 20 && answer <= 20).then_some(Picture {
        shape: before.shape,
        groups,
        taken,
        frame: false,
    });
    Some(number_card(
        source,
        for_screen(text, None),
        Some(answer),
        picture,
    ))
}

/// Two numbers of the same thing that are joined or taken apart. Very strict, because a wrong
/// number here would mislead a child.
fn story_sum(text: &str) -> Option<(u32, u32, bool)> {
    let w = words(text);
    let all = sentences(text);
    let question = all.iter().rfind(|s| words(s).iter().any(|x| x == "many"))?;
    let q = words(question);
    let noun = q
        .iter()
        .position(|x| x == "many")
        .and_then(|i| q.get(i + 1))?;
    if noun == "more" || w.iter().any(|x| OTHER.contains(&x.as_str())) {
        return None;
    }
    let same = |x: &str| x.trim_end_matches('s') == noun.trim_end_matches('s');
    let mut found: Vec<(u32, bool, bool)> = Vec::new();
    for (i, x) in w.iter().enumerate() {
        if let Some(n) = number_value(x) {
            let next = &w[(i + 1).min(w.len())..(i + 3).min(w.len())];
            found.push((
                n,
                next.iter().any(|x| same(x)),
                next.first().is_some_and(|x| x == "more"),
            ));
        }
    }
    let [(a, true, false), (b, second_same, more)] = found[..] else {
        return None;
    };
    if a > HIGHEST_NUMBER || b > HIGHEST_NUMBER {
        return None;
    }
    let away = w.iter().any(|x| AWAY.contains(&x.as_str()) && x != "left");
    let asks_left = q.iter().any(|x| x == "left" || x == "still");
    let asks_all = question.to_lowercase().contains("in all")
        || q.iter()
            .any(|x| matches!(x.as_str(), "altogether" | "total" | "together"));
    if away || asks_left {
        return (away && asks_left && !more && a >= b).then_some((a, b, false));
    }
    let asks_now = q.iter().any(|x| x == "now");
    (second_same && asks_all || more && (asks_all || asks_now)).then_some((a, b, true))
}
