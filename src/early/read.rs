//! Worksheet text to single questions, with fixed rules.
//!
//! The text is split into numbered blocks, and each block into pieces that ask one thing. Each
//! piece is then matched against the forms in `forms.rs`. Everything on the page ends up in a
//! card, in a story or in a note: nothing is dropped without a word.

use super::forms::{Around, PICTURE, UNKNOWN, counted, grown_up, is_task, read_piece};
use super::hear::words;
use super::{Card, Task, Worksheet};
use crate::language::{Detected, Lang, detect};

const MAX_TEXT: usize = 64 * 1024;
const MAX_CARDS: usize = 60;
const MAX_LINES: usize = 2_000;
const MAX_STORY: usize = 1_500;
/// Longer lines are no worksheet lines and are not tidied.
const MAX_TIDY: usize = 4 * 1024;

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
        has_end,
        other,
        stories,
    } = split_blocks(&lines);
    if !other.is_empty() {
        sheet
            .notes
            .push(format!("The page also says: {}", other.join(" ")));
    }
    if has_end {
        sheet
            .notes
            .push("I left out the part after the questions (rubric or answer key).".into());
    }
    let asked: String = blocks
        .iter()
        .flat_map(|b| &b.lines)
        .flat_map(|l| [l.as_str(), "\n"])
        .collect();
    let english = is_english(&asked);
    let mut told = stories;
    for block in &blocks {
        let cards = if english {
            read_block(block, &mut told)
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
    // A story that no question carries is still on the page.
    for story in told {
        if !sheet.cards.iter().any(|c| c.story.as_ref() == Some(&story)) {
            sheet.notes.push(format!("The page has a story: {story}"));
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
    let raw = raw.replace(['\t', '\u{2003}'], "   ");
    let mut line: String = raw
        .chars()
        .map(|c| match c {
            '\u{a0}' => ' ',
            '\u{2212}' | '\u{2013}' | '\u{2014}' => '-',
            '\u{201c}' | '\u{201d}' => '"',
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{ff1a}' => ':',
            other => other,
        })
        .filter(|c| !c.is_control() && !matches!(c, '\u{fe0f}' | '\u{200b}' | '\u{feff}'))
        .collect();
    if line.chars().any(char::is_alphabetic) {
        if line.len() <= MAX_TIDY {
            line = without_emphasis(&line);
        }
        line = line.replace("__", "\u{1}");
        while line.contains("\u{1}_") || line.contains("\u{1}\u{1}") {
            line = line
                .replace("\u{1}_", "\u{1}")
                .replace("\u{1}\u{1}", "\u{1}");
        }
        line = line.replace('\u{1}', "___");
    }
    line.trim().trim_start_matches(['#', '>']).trim().to_owned()
}

/// `**Count**`, `*big*` and `_ant_` without their marks. A row of stars, a blank and a missing
/// letter stay.
fn without_emphasis(line: &str) -> String {
    let mut line = line.to_owned();
    for mark in ["**", "*", "_"] {
        let mut out = String::new();
        let mut rest = line.as_str();
        while let Some(at) = rest.find(mark) {
            let (before, after) = (&rest[..at], &rest[at + mark.len()..]);
            let opens = !before.ends_with(|c: char| c.is_alphanumeric() || mark.contains(c))
                && after.starts_with(|c: char| c.is_alphanumeric() || c == '"');
            let inside = after.find(mark).map(|end| &after[..end]).filter(|inside| {
                let next = &after[inside.len() + mark.len()..];
                inside.ends_with(|c: char| !c.is_whitespace())
                    && !next.starts_with(|c: char| c.is_alphanumeric() || mark.contains(c))
                    // "_a_" and "_at ca_" miss letters.
                    && (mark != "_" || inside.len() > 2 && inside.chars().all(char::is_alphabetic))
            });
            out.push_str(before);
            if let Some(inside) = inside.filter(|_| opens) {
                out.push_str(inside);
                rest = &after[inside.len() + mark.len()..];
            } else {
                out.push_str(mark);
                rest = after;
            }
        }
        out.push_str(rest);
        line = out;
    }
    line
}

struct Block {
    number: String,
    lines: Vec<String>,
    around: Around,
}

/// `3.`, `3)`, `(3)`, `3a)`, `Q3:`, `Question 3.` and the text after it.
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
    let part = rest[digits..].starts_with(|c: char| c.is_ascii_lowercase());
    let digits = digits + usize::from(part);
    let after = &rest[digits..];
    let tail = after.strip_prefix(['.', ')', ':'])?;
    // 3.5 is a number and 10:30 is a time.
    if tail.starts_with(|c: char| c.is_ascii_digit()) && !after.starts_with(')') {
        return None;
    }
    Some((rest[..digits].to_owned(), tail.trim_start()))
}

/// Splits `1. 3 + 4 = ___    6. 5 + 2 = ___` into its two questions.
fn columns(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    if numbered(line).is_some() {
        for (at, _) in line.match_indices(' ') {
            let before = &line[from..at];
            let gap = before.ends_with(' ') || before.ends_with("___");
            let next = &line[at + 1..];
            if gap
                && !before.trim().is_empty()
                && next.starts_with(|c: char| c.is_ascii_digit() || c == '(')
                && numbered(next).is_some_and(|(_, rest)| !rest.is_empty())
            {
                out.push(before.trim().to_owned());
                from = at + 1;
            }
        }
    }
    out.push(line[from..].trim().to_owned());
    out
}

/// The line without places for a name or a date, such as `Name: ____  Date: ____`.
fn without_name_fields(line: &str) -> String {
    const FIELDS: [&str; 10] = [
        "name",
        "date",
        "class",
        "teacher",
        "grade",
        "score",
        "my name",
        "period",
        "number",
        "parent signature",
    ];
    let mut line = line.to_owned();
    loop {
        if line.len() > MAX_TIDY {
            return line;
        }
        let lower = line.to_ascii_lowercase();
        let found = FIELDS.iter().find_map(|field| {
            lower.match_indices(field).find_map(|(at, _)| {
                let before = &lower[..at];
                let starts = before.is_empty() || before.ends_with("  ") || {
                    let b = before.trim_end();
                    b.ends_with("___") || b.ends_with('|')
                };
                let after = lower[at + field.len()..].trim_start_matches([' ', ':']);
                let rest = after.strip_prefix("___").filter(|_| starts)?;
                let mut end = line.len() - rest.len();
                // "Score: ___ / 10"
                if *field == "score"
                    && let Some(most) = rest.trim_start().strip_prefix('/')
                {
                    let most = most
                        .trim_start()
                        .trim_start_matches(|c: char| c.is_ascii_digit());
                    end = line.len() - most.len();
                }
                Some(at..end)
            })
        });
        let Some(range) = found else {
            return line.trim().to_owned();
        };
        line.replace_range(range, "");
    }
}

/// `Title: Counting`, before the first question.
fn is_header(line: &str) -> bool {
    const LABELS: [&str; 13] = [
        "title", "course", "name", "date", "level", "grade", "teacher", "class", "due", "due date",
        "school", "subject", "time",
    ];
    let label = line
        .split_once(':')
        .map(|(label, _)| label.trim().to_ascii_lowercase());
    // "Name:            Week 12" has something else beside the name.
    label.is_some_and(|l| LABELS.contains(&l.as_str())) && !asks(line) && !line.contains("   ")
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
    line.contains('?')
        || line.contains("___")
        || line.contains('=') && line.contains(|c: char| c.is_ascii_digit())
}

/// The top of a sum that is written downwards.
fn only_numbers(line: &str) -> bool {
    line.contains(|c: char| c.is_ascii_digit()) && !line.contains(char::is_alphabetic)
}

/// An instruction on a line of its own.
fn instructs(line: &str) -> bool {
    !asks(line)
        && bullet(line).is_none()
        && option_line(line).is_none()
        && !line.starts_with('|')
        && line.chars().all(|c| c.is_ascii() && c != '*')
        && (is_task(line) || line.ends_with(['.', ':']))
        && story_start(line).is_none()
}

#[derive(Default)]
struct Page {
    /// Parts that may ask something.
    blocks: Vec<Block>,
    /// Stories that stand between the questions.
    stories: Vec<String>,
    /// Whether a rubric or answer key was cut off.
    has_end: bool,
    /// Lines that ask nothing, such as general instructions.
    other: Vec<String>,
}

/// Where the reader is on the page.
#[derive(Default)]
struct Place {
    story: Option<String>,
    /// Instructions since the last question, and whether a question came after them.
    above: Vec<String>,
    used: bool,
    in_story: bool,
    open: bool,
}

impl Place {
    fn instruction(&mut self, line: &str, page: &mut Page) {
        if std::mem::take(&mut self.used) {
            self.above.clear();
        }
        self.above.push(line.to_owned());
        page.other.push(line.to_owned());
        self.open = false;
    }

    fn end_story(&mut self, page: &mut Page) {
        if std::mem::take(&mut self.in_story)
            && let Some(story) = &mut self.story
        {
            *story = tidy_story(story);
            page.stories.push(story.clone());
        }
    }

    fn question(&mut self, number: String, line: &str, page: &mut Page) {
        self.end_story(page);
        self.open = true;
        self.used = true;
        page.blocks.push(Block {
            number,
            lines: if line.is_empty() {
                Vec::new()
            } else {
                vec![line.to_owned()]
            },
            around: Around {
                story: self.story.clone().filter(|s| !s.is_empty()),
                heading: self.above.last().cloned().unwrap_or_default(),
                above: self.above.join(" "),
                before: None,
            },
        });
    }
}

fn split_blocks(raw: &[String]) -> Page {
    // A rubric or answer key ends the page only when nothing is asked after it.
    let last_asked = raw.iter().rposition(|l| asks(l)).map_or(0, |at| at + 1);
    let end = (last_asked..raw.len()).find(|at| is_end(&raw[*at]));
    let lines: Vec<String> = raw[..end.unwrap_or(raw.len())]
        .iter()
        .flat_map(|line| columns(line))
        .collect();
    let has_numbers = lines.iter().any(|l| numbered(l).is_some());
    let mut page = Page {
        has_end: end.is_some(),
        ..Page::default()
    };
    let mut place = Place::default();
    let mut after_gap = false;
    for line in &lines {
        if line.is_empty() {
            // Without numbers, an empty line ends a question.
            place.open &= has_numbers;
            after_gap = true;
            continue;
        }
        let gap = std::mem::take(&mut after_gap);
        let line = without_name_fields(line);
        if line.is_empty() || page.blocks.is_empty() && is_header(&line) {
            continue;
        }
        if let Some((number, rest)) = numbered(&line) {
            place.question(number, rest, &mut page);
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let heading = ["part ", "section "].iter().any(|p| lower.starts_with(p));
        if heading && !asks(&line) {
            place.end_story(&mut page);
            if place.used {
                // The next part is no longer about the story.
                place.story = None;
            }
            place.instruction(&line, &mut page);
            place.in_story = tells_to_read(line.split_once(':').map_or("", |(_, r)| r));
            continue;
        }
        if place.open
            && let Some(block) = page.blocks.last_mut()
        {
            let complete = block.lines.iter().any(|l| asks(l));
            if gap && complete && instructs(&line) {
                place.instruction(&line, &mut page);
            } else {
                block.lines.push(line);
            }
            continue;
        }
        if let Some(rest) = story_start(&line) {
            place.end_story(&mut page);
            place.story = Some(rest.to_owned());
            place.in_story = true;
        } else if tells_to_read(&line) && !asks(&line) {
            place.end_story(&mut page);
            place.instruction(&line, &mut page);
            place.story = None;
            place.in_story = true;
        } else if place.in_story && !asks(&line) {
            add_to_story(&mut place.story, &line, &mut page.other);
        } else if asks(&line) || !has_numbers && is_task(&line) || only_numbers(&line) {
            let number = (page.blocks.len() + 1).to_string();
            place.question(number, &line, &mut page);
        } else {
            place.instruction(&line, &mut page);
        }
    }
    place.end_story(&mut page);
    page.stories.retain(|s| !s.is_empty());
    page
}

/// Adds a line to the story, or to `other` when the story is already very long.
fn add_to_story(story: &mut Option<String>, line: &str, other: &mut Vec<String>) {
    let text = story.get_or_insert_default();
    if text.len() + line.len() < MAX_STORY {
        text.push(' ');
        text.push_str(line);
    } else {
        other.push(line.to_owned());
    }
}

fn tidy_story(text: &str) -> String {
    text.trim().trim_matches('"').trim().to_owned()
}

// Pieces

#[derive(Default)]
pub(super) struct Piece {
    pub text: String,
    /// Choices with a letter or a box.
    pub options: Vec<String>,
    pub bullets: Vec<String>,
    pub table: bool,
}

impl Piece {
    pub fn source(&self) -> String {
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
            text.push(' ');
            text.push_str(line);
        } else {
            in_story = false;
            let done = !piece.options.is_empty() || !piece.bullets.is_empty();
            if done || piece.text.ends_with("___") || piece.text.ends_with('?') {
                pieces.push(Piece {
                    text: line.to_owned(),
                    ..Piece::default()
                });
            } else if !piece.text.is_empty() {
                piece.text.push('\n');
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
        // "A. 8 + 5 = ___" has choices and no text.
        let parts = if piece.table || piece.text.trim().is_empty() {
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
    const SPACE: [char; 3] = ['.', ' ', '\n'];
    let mut parts = Vec::new();
    let mut from = 0;
    for (at, blank) in text.match_indices("___") {
        let end = at + blank.len();
        let rest = text[end..].trim_start_matches(SPACE);
        // "O O O ___ How many?" is one question: the row before the blank asks nothing.
        let complete = || {
            words(&text[from..end])
                .iter()
                .any(|w| w.chars().count() > 1)
        };
        if rest.starts_with(|c: char| c.is_uppercase()) && complete() {
            parts.push(text[from..end].trim().to_owned());
            from = end;
        }
    }
    parts.push(text[from..].trim_start_matches(SPACE).trim().to_owned());
    parts.retain(|p| !p.is_empty());
    parts
}

/// The cards of one numbered question. `told` collects the stories of the page.
fn read_block(block: &Block, told: &mut Vec<String>) -> Vec<Card> {
    let (pieces, own_story) = split_pieces(block);
    let mut around = block.around.clone();
    if let Some(story) = own_story {
        told.push(story.clone());
        around.story = Some(story);
    }
    let mut cards: Vec<Card> = Vec::new();
    for piece in &pieces {
        let made = read_piece(piece, &around);
        // The parts of one question belong together. When one of them is not understood, the
        // grown-up gets them all.
        if let Some(Task::GrownUp { why }) = made.first().map(|c| &c.task)
            && made.len() == 1
            && pieces.len() > 1
        {
            cards = vec![grown_up(&block.lines.join("\n"), why)];
            break;
        }
        around.before = match &made[..] {
            [card] => counted(card),
            _ => None,
        };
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
    for card in &mut cards {
        // Sums need no story.
        if !matches!(card.task, Task::GrownUp { .. }) && card.answer.is_none() {
            card.story.clone_from(&around.story);
        }
    }
    cards
}

/// Sentences. A new line alone does not end one.
pub(super) fn sentences(text: &str) -> Vec<String> {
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
