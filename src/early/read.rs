//! Worksheet text to single questions, with fixed rules.
//!
//! The text is split into numbered blocks, and each block into pieces that ask one thing. Each
//! piece is then matched against the forms in `forms.rs`. Everything on the page ends up in a
//! card, in a story or in a note: nothing is dropped without a word.

use super::check::{Checked, LineIs};
use super::forms::{
    Around, NO_STORY, PICTURE, UNKNOWN, counted, counted_noun, grown_up, is_task, picks, read_piece,
};
use super::hear::words;
use super::lines::{Direction, direction, is_heading, is_part, only_fields, segments, under};
use super::{Card, Task, Worksheet};
use crate::language::{Detected, Lang, detect};

const MAX_TEXT: usize = 64 * 1024;
const MAX_CARDS: usize = 60;
const MAX_LINES: usize = 2_000;
/// Longest name of a part, such as "Section three".
const MAX_PART: usize = 16;
/// Longer lines are no worksheet lines and are not tidied.
const MAX_TIDY: usize = 4 * 1024;

const LOOK_FIRST: &str =
    "A line on the page may change this one, and I do not understand that line. Please look.";
const OTHER_LANGUAGE: &str =
    "I can only ask questions in English for now. Please ask this one yourself.";
const NO_NUMBER: &str =
    "This has no number on the page, so it may be a title or a question. Please look.";
const NOT_TOGETHER: &str =
    "The directions above it and this question do not fit together. Please look.";

/// Turns worksheet text into questions.
#[must_use]
pub fn read_worksheet(text: &str) -> Worksheet {
    read_lines(text, &Checked::default())
}

/// Reads the page with what the grown-up said about single lines.
pub(super) fn read_lines(text: &str, checked: &Checked) -> Worksheet {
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
    let mut page = split_page(&lines, checked);
    if !page.other.is_empty() {
        sheet
            .notes
            .push(format!("The page also says: {}", page.other.join(" ")));
    }
    if !page.end.is_empty() {
        sheet.notes.push(format!(
            "I left out the part after the questions (rubric or answer key): {}",
            page.end.join("\n")
        ));
    }
    let read: Vec<Vec<Card>> = (0..page.blocks.len().min(MAX_CARDS + 1))
        .map(|at| page.read(at))
        .collect();
    page.spread();
    for (block, cards) in page.blocks.iter().zip(read) {
        let section = &page.sections[block.section];
        let single = cards.len() == 1;
        for (i, mut card) in cards.into_iter().enumerate() {
            card.above = section.directions.join("\n");
            card.id = unique_id(&sheet.cards, &block.number, (!single).then_some(i));
            if !section.unclear.is_empty() && !matches!(card.task, Task::GrownUp { .. }) {
                card = proposed(&card, LOOK_FIRST);
            }
            if let Some(proposal) = &mut card.proposal {
                proposal.source.clone_from(&card.source);
                (proposal.id, proposal.above) = (card.id.clone(), card.above.clone());
            }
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
    for line in page.sections.iter().flat_map(|s| &s.own) {
        if !sheet.unclear.contains(line) {
            sheet.unclear.push(line.clone());
        }
    }
    // A story that no question carries is still on the page.
    for story in page.stories {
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

/// `card` as something the grown-up has to agree to first.
pub(super) fn proposed(card: &Card, why: &str) -> Card {
    Card {
        id: card.id.clone(),
        above: card.above.clone(),
        story: card.story.clone(),
        proposal: Some(Box::new(card.clone())),
        ..grown_up(&card.source, why)
    }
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
    section: usize,
    /// Lines of it that may be no part of the question.
    loose: Vec<String>,
    /// A line without a number on a page with numbers.
    unnumbered: bool,
}

/// `3.`, `3)`, `(3)`, `3a)`, `Q3:`, `Question 3.` and the text after it.
fn numbered(line: &str) -> Option<(String, &str)> {
    // "____ 1. The sun is hot."
    let line = match line.strip_prefix("__") {
        Some(rest) => rest.trim_start_matches(['_', ' ']),
        None => line,
    };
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
                && before.contains(char::is_alphanumeric)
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

/// The line without places for a name or a date beside something else.
fn without_places(line: &str) -> String {
    if line.len() > MAX_TIDY || !line.contains("  ") && !line.contains('|') {
        return line.to_owned();
    }
    // "3. 3 + 4 = ___    Name: ____"
    let kept: Vec<&str> = line
        .split("   ")
        .filter(|part| !only_fields(part))
        .collect();
    kept.join("   ").trim().to_owned()
}

/// Where the rubric or the answer key starts, when nothing but that comes after it.
fn end_of_questions(lines: &[String]) -> Option<usize> {
    let starts = |line: &str| {
        let lower = line.to_ascii_lowercase();
        let named = [
            "rubric",
            "checklist rubric",
            "scoring rubric",
            "grading rubric",
            "answer key",
        ]
        .iter()
        .any(|p| lower.starts_with(p));
        let bare = ["answers", "grading", "scoring"]
            .iter()
            .any(|p| lower.trim_end_matches([':', ' ']) == *p);
        (named || bare) && !asks(line)
    };
    let small = |line: &String| {
        let text = numbered(line).map_or(line.as_str(), |(_, rest)| rest);
        line.starts_with('|')
            || !asks(line)
                && !is_task(text)
                && option_line(text).is_none()
                && words(text).len() <= 3
    };
    let at = lines.iter().position(|l| starts(l))?;
    lines[at + 1..].iter().all(small).then_some(at)
}

fn story_start(line: &str) -> Option<&str> {
    let (label, rest) = line.split_once(':')?;
    matches!(
        label.trim().to_ascii_lowercase().as_str(),
        "story" | "passage" | "text" | "the story" | "short story"
    )
    .then(|| rest.trim())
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

/// Questions under the same directions.
#[derive(Default)]
struct Section {
    /// Directions that are understood, and what they say.
    directions: Vec<String>,
    kinds: Vec<Direction>,
    /// Lines in this section that are not understood.
    own: Vec<String>,
    /// The ones that may reach its questions, also from the sections beside it.
    unclear: Vec<String>,
    story: Option<String>,
    /// Whether a question came already.
    used: bool,
}

#[derive(Default)]
struct Page {
    /// Parts that ask something.
    blocks: Vec<Block>,
    sections: Vec<Section>,
    stories: Vec<String>,
    /// Lines that are understood and ask nothing.
    other: Vec<String>,
    /// The rubric or answer key at the end.
    end: Vec<String>,
    /// Lines of questions that the grown-up said change nothing.
    settled: Vec<String>,
}

impl Page {
    fn section(&mut self) -> &mut Section {
        if self.sections.is_empty() {
            self.sections.push(Section::default());
        }
        self.sections.last_mut().expect("never empty")
    }

    /// The section for a line that is no question. After a question it is a new one.
    fn fresh(&mut self) -> &mut Section {
        if self.section().used {
            self.sections.push(Section::default());
        }
        self.section()
    }

    fn question(&mut self, number: String, line: &str) -> &mut Block {
        self.section().used = true;
        self.blocks.push(Block {
            number,
            lines: if line.is_empty() {
                Vec::new()
            } else {
                vec![line.to_owned()]
            },
            section: self.sections.len() - 1,
            loose: Vec::new(),
            unnumbered: false,
        });
        self.blocks.last_mut().expect("just added")
    }

    /// The number for a question that has none.
    fn next_number(&self) -> String {
        (self.blocks.len() + 1).to_string()
    }

    /// Lets every line that is not understood reach the questions it may be about: its own
    /// section, the one before it, and the whole page when it stands before the first question
    /// or after the last one.
    fn spread(&mut self) {
        // A direction after the last question is for the questions above.
        if let Some(last) = self.sections.last_mut().filter(|s| !s.used)
            && last.kinds.iter().any(|k| *k != Direction::Any)
        {
            last.own.append(&mut last.directions);
        }
        let all: Vec<Vec<String>> = self.sections.iter().map(|s| s.own.clone()).collect();
        let last_used = self.sections.iter().rposition(|s| s.used).unwrap_or(0);
        for (at, section) in self.sections.iter_mut().enumerate() {
            section.unclear = all
                .iter()
                .enumerate()
                .filter(|(from, _)| {
                    *from == 0 || *from == at || *from == at + 1 || *from > last_used
                })
                .flat_map(|(_, lines)| lines.iter().cloned())
                .collect();
        }
    }
}

/// `Part 2: Add.` gives `Add.`
fn after_part(line: &str) -> Option<&str> {
    if is_part(line) {
        return Some("");
    }
    line.match_indices([':', '.', '-'])
        .take_while(|(at, _)| *at <= MAX_PART)
        .map(|(at, sign)| (&line[..at], &line[at + sign.len()..]))
        .find(|(part, _)| is_part(part))
        .map(|(_, rest)| rest.trim())
}

/// What a line alone tells the child to do, when all of it is understood.
fn directs(line: &str) -> Option<Vec<Direction>> {
    direction(line).or_else(|| {
        let counts = line.chars().all(|c| c.is_ascii() && c != '*') && counted_noun(line).is_ok();
        counts.then(|| vec![Direction::Count])
    })
}

fn is_example(line: &str) -> bool {
    let w = words(line);
    let first = w.first().map_or("", String::as_str);
    matches!(first, "example" | "examples" | "ex")
        || w.starts_with(&["for".into(), "example".into()])
}

/// Only room for an answer, or a part of a list of choices.
fn belongs_to_question(line: &str) -> bool {
    line.starts_with('|')
        || line.starts_with("___")
        // "dog    rock    tree"
        || segments(line).count() > 1 && segments(line).all(|s| words(s).len() <= 2 && !is_task(s))
        || bullet(line).is_some()
        || option_line(line).is_some()
        || !line.contains(char::is_alphanumeric)
}

/// Every word of a title starts with a capital letter.
fn looks_like_title(line: &str) -> bool {
    let all: Vec<&str> = line.split_whitespace().collect();
    all.len() > 2
        && all.iter().all(|w| {
            w.starts_with(|c: char| !c.is_lowercase())
                || matches!(
                    *w,
                    "of" | "the" | "a" | "an" | "and" | "in" | "to" | "is" | "for"
                )
        })
}

fn split_page(raw: &[String], checked: &Checked) -> Page {
    let end = end_of_questions(raw).unwrap_or(raw.len());
    let lines: Vec<String> = raw[..end].iter().flat_map(|line| columns(line)).collect();
    let mut walk = Walk {
        has_numbers: lines.iter().any(|l| numbered(l).is_some()),
        lines: &lines,
        checked,
        page: Page {
            end: raw[end..]
                .iter()
                .filter(|l| !l.is_empty())
                .cloned()
                .collect(),
            settled: checked.harmless(),
            ..Page::default()
        },
        at: 0,
        open: false,
        in_story: false,
    };
    let mut gap = false;
    while let Some(line) = lines.get(walk.at) {
        walk.at += 1;
        if line.is_empty() {
            // Without numbers, an empty line ends a question.
            walk.open &= walk.has_numbers;
            gap = true;
            continue;
        }
        let line = without_places(line);
        if !line.is_empty() && !only_fields(&line) {
            walk.line(&line, std::mem::take(&mut gap));
        }
    }
    walk.end_story();
    let mut page = walk.page;
    page.section();
    page.stories.retain(|s| !s.is_empty());
    page
}

/// Goes down the page line by line. Each line ends up in a question, in a story, among the
/// directions, or in the list for the grown-up.
struct Walk<'a> {
    lines: &'a [String],
    checked: &'a Checked,
    has_numbers: bool,
    page: Page,
    /// The next line.
    at: usize,
    /// Whether the next line may still belong to the last question.
    open: bool,
    in_story: bool,
}

impl Walk<'_> {
    fn line(&mut self, line: &str, gap: bool) {
        if let Some((number, rest)) = numbered(line) {
            self.end_story();
            self.page.question(number, rest);
            self.open = true;
            return;
        }
        if is_example(line) {
            return self.unclear(line);
        }
        let mut text = line;
        if let Some(rest) = after_part(line) {
            self.end_story();
            self.open = false;
            self.page.fresh();
            text = rest;
            if rest.is_empty() {
                return self.page.other.push(line.to_owned());
            }
        }
        if self.open && self.continues(text, gap) {
            return;
        }
        self.open = false;
        if self.in_story && !self.ends_story(text, gap) {
            return self.add_to_story(text);
        }
        if let Some(story) = story_start(text) {
            self.end_story();
            self.page.fresh().story = Some(story.to_owned());
            self.in_story = true;
        } else if let Some(kinds) = directs(text) {
            self.end_story();
            self.in_story = kinds.contains(&Direction::Read);
            let section = self.page.fresh();
            section.kinds.extend(kinds);
            section.directions.push(line.to_owned());
            self.page.other.push(line.to_owned());
        } else if is_heading(text) {
            self.end_story();
            self.page.fresh();
            self.page.other.push(line.to_owned());
        } else {
            self.question_or_unclear(line, text);
        }
    }

    /// Whether `line` is a part of the question above it, which it is added to then.
    fn continues(&mut self, line: &str, gap: bool) -> bool {
        let next_is_numbered = self
            .lines
            .get(self.at..)
            .unwrap_or_default()
            .iter()
            .find(|l| !l.is_empty())
            .is_some_and(|l| numbered(l).is_some());
        let Some(block) = self.page.blocks.last_mut() else {
            return false;
        };
        let complete = block
            .lines
            .iter()
            .any(|l| asks(l) || option_line(l).is_some() || bullet(l).is_some());
        let own = belongs_to_question(line);
        let for_sums = |k: &Direction| {
            matches!(
                k,
                Direction::Solve | Direction::Add | Direction::Subtract | Direction::Missing
            )
        };
        // "Subtract." right under the last sum is for the sums below it.
        if complete
            && !own
            && next_is_numbered
            && directs(line).is_some_and(|kinds| kinds.iter().all(for_sums))
        {
            return false;
        }
        // "Page 1 of 2" right under a question.
        if complete && !own && is_heading(line) {
            return false;
        }
        // Without numbers each line asks its own question.
        if !self.has_numbers && complete && !own && asks(line) {
            return false;
        }
        if gap && !own && !block.lines.is_empty() && (complete || !asks(line)) {
            return false;
        }
        let ended = block
            .lines
            .last()
            .is_some_and(|l| l.ends_with(['.', '!', '?', ':', '_']));
        if !own && (complete && !asks(line) || ended) {
            block.loose.push(line.to_owned());
        }
        block.lines.push(line.to_owned());
        true
    }

    fn ends_story(&self, line: &str, gap: bool) -> bool {
        let started = self.page.sections.last().is_some_and(|s| s.story.is_some());
        story_start(line).is_some()
            || line.contains("___")
            || !self.has_numbers && line.ends_with('?')
            || line.starts_with(char::is_alphabetic) && (is_task(line) || directs(line).is_some())
            || started && gap && is_heading(line)
    }

    fn add_to_story(&mut self, line: &str) {
        let story = self.page.section().story.get_or_insert_default();
        if !story.is_empty() {
            story.push('\n');
        }
        story.push_str(line);
    }

    fn end_story(&mut self) {
        if std::mem::take(&mut self.in_story)
            && let Some(story) = &mut self.page.section().story
        {
            *story = tidy_story(story);
            let story = story.clone();
            self.page.stories.push(story);
        }
    }

    fn question_or_unclear(&mut self, line: &str, text: &str) {
        let number = self.page.next_number();
        let sum_or_gap = only_numbers(text) || asks(text) && !text.contains('?');
        if sum_or_gap || text.contains("___") {
            self.end_story();
            self.page.question(number, line);
            self.open = true;
        } else if text.contains('?') {
            self.end_story();
            let first = self.page.blocks.is_empty();
            if first && (self.has_numbers || looks_like_title(text)) {
                self.unclear(line);
            } else {
                if self.has_numbers {
                    self.unclear(line);
                }
                self.page.question(number, line).unnumbered = self.has_numbers;
                self.open = !self.has_numbers;
            }
        } else if !self.has_numbers && is_task(text) {
            self.end_story();
            // It may also be a direction for what follows.
            self.page.question(number, line).loose = vec![line.to_owned()];
            self.open = true;
        } else {
            self.unclear(line);
        }
    }

    /// A line that is not understood, with the lines right under it. The grown-up may have said
    /// what it is.
    fn unclear(&mut self, line: &str) {
        let mut all = line.to_owned();
        let example = is_example(line);
        while let Some(next) = self.lines.get(self.at) {
            let other = next.is_empty()
                || numbered(next).is_some()
                || !example
                    && (asks(next)
                        || after_part(next).is_some()
                        || directs(next).is_some()
                        || story_start(next).is_some()
                        || is_task(next));
            if other {
                break;
            }
            all.push('\n');
            all.push_str(next);
            self.at += 1;
        }
        self.end_story();
        self.open = false;
        let section = self.page.fresh();
        match self.checked.line(&all) {
            Some(LineIs::Nothing) => self.page.other.push(all),
            Some(LineIs::Story) => {
                section.story = Some(all.clone());
                self.page.stories.push(all);
            }
            None => section.own.push(all),
        }
    }
}

/// Whether a question has a word that is not in its own story but in another one on the page:
/// "Who has a red hat?" after the second story, when only the first one tells of red things.
fn fits_another_story(question: &str, own: &str, stories: &[String]) -> bool {
    const SMALL: [&str; 44] = [
        "a", "an", "the", "is", "are", "was", "were", "am", "be", "has", "have", "had", "do",
        "does", "did", "can", "will", "in", "on", "at", "of", "to", "for", "from", "with", "by",
        "and", "or", "not", "he", "she", "it", "they", "his", "her", "their", "its", "who", "what",
        "where", "when", "why", "how", "story",
    ];
    let words = |t: &str| -> Vec<String> {
        t.to_lowercase()
            .replace("'s", "")
            .replace("\u{2019}s", "")
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty() && !SMALL.contains(w))
            .map(str::to_owned)
            .collect()
    };
    let own_words = words(own);
    let mut missing = words(question);
    missing.retain(|w| !own_words.contains(w));
    !missing.is_empty()
        && stories
            .iter()
            .filter(|s| s.as_str() != own)
            .any(|s| words(s).iter().any(|w| missing.contains(w)))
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

/// Language detection can be wrong about a few words, so one plain English word is enough.
fn has_english(text: &str) -> bool {
    const PLAIN: [&str; 14] = [
        "the", "is", "are", "what", "how", "many", "which", "does", "with", "your", "you", "do",
        "there", "write",
    ];
    words(text).iter().any(|w| PLAIN.contains(&w.as_str()))
}

fn for_grown_up(card: &Card) -> bool {
    matches!(card.task, Task::GrownUp { .. })
}

/// `2. For questions 3 to 6, write one less.` has a number and asks nothing itself.
fn is_about_others(text: &str) -> bool {
    const OTHERS: [&str; 10] = [
        "question",
        "questions",
        "problem",
        "problems",
        "answer",
        "answers",
        "rest",
        "below",
        "above",
        "following",
    ];
    let lower = text.to_lowercase();
    let range = ["number ", "numbers "].iter().any(|word| {
        lower
            .match_indices(word)
            .any(|(at, _)| lower[at + word.len()..].starts_with(|c: char| c.is_ascii_digit()))
    });
    !asks(text) && (range || words(text).iter().any(|w| OTHERS.contains(&w.as_str())))
}

/// `What do bees make?` with `honey` and `milk` on lines of their own, as a proposal.
fn unmarked_choices(block: &Block, around: &Around) -> Option<Card> {
    let (first, rest) = block.lines.split_first()?;
    let options: Vec<String> = match rest {
        [] => return None,
        [one] => segments(one).map(str::to_owned).collect(),
        more => more.to_vec(),
    };
    let short =
        |o: &String| words(o).len() <= 4 && !is_task(o) && !o.contains(['?', '_', '=', '|']);
    if options.len() < 2 || !options.iter().all(short) {
        return None;
    }
    let piece = Piece {
        text: first.clone(),
        options,
        ..Piece::default()
    };
    let looser = Around {
        proposal: true,
        ..around.clone()
    };
    match &read_piece(&piece, &looser)[..] {
        [card] if !for_grown_up(card) => Some(card.clone()),
        _ => None,
    }
}

impl Page {
    /// The cards of one question. When a line of it may be something else, and the question is
    /// not understood, that line is added to the unclear ones.
    fn read(&mut self, at: usize) -> Vec<Card> {
        let block = &self.blocks[at];
        let (pieces, own_story) = split_pieces(block);
        let section = &self.sections[block.section];
        let text = block.lines.join("\n");
        let story = own_story.clone().or_else(|| section.story.clone());
        let mut around = Around {
            story: story.clone().filter(|s| !s.is_empty()),
            heading: section.directions.last().cloned().unwrap_or_default(),
            ..Around::default()
        };
        let mut cards: Vec<Card> = Vec::new();
        for piece in &pieces {
            let made = self.read_one(piece, &around, block);
            around.before = match &made[..] {
                [card] => counted(card),
                _ => None,
            };
            cards.extend(made);
        }
        // The parts of one question belong together. When one of them cannot be asked, the
        // grown-up gets them all.
        if pieces.len() > 1 && cards.iter().any(for_grown_up) {
            if cards
                .iter()
                .all(|c| !for_grown_up(c) || c.proposal.is_some())
            {
                cards = cards
                    .into_iter()
                    .map(|c| {
                        if for_grown_up(&c) {
                            c
                        } else {
                            proposed(&c, UNKNOWN)
                        }
                    })
                    .collect();
            } else {
                let why = cards
                    .iter()
                    .find_map(|c| match &c.task {
                        Task::GrownUp { why } if c.proposal.is_none() => Some(why.clone()),
                        _ => None,
                    })
                    .unwrap_or_default();
                cards = vec![grown_up(&text, &why)];
            }
        }
        if cards.is_empty() {
            // A number with no text is often a picture that was not read.
            cards.push(if text.is_empty() {
                grown_up(&format!("Question {}", block.number), PICTURE)
            } else {
                grown_up(&text, UNKNOWN)
            });
        }
        for card in &mut cards {
            // Sums need no story.
            if card.answer.is_none() {
                card.story.clone_from(&around.story);
            }
            if let Some(offer) = &mut card.proposal
                && offer.answer.is_none()
                && offer.story.is_none()
            {
                offer.story.clone_from(&around.story);
            }
            if block.unnumbered && !for_grown_up(card) {
                *card = proposed(card, NO_NUMBER);
            }
        }
        let mut loose = block.loose.join("\n");
        if let [only] = &mut cards[..]
            && for_grown_up(only)
            && only.proposal.is_none()
            && let Some(found) = unmarked_choices(block, &around)
        {
            let source = only.source.clone();
            *only = proposed(
                &Card {
                    source,
                    story: only.story.clone(),
                    ..found
                },
                UNKNOWN,
            );
            // Each line under it is one of the choices.
            loose.clear();
        }
        if loose.is_empty() && is_about_others(&text) {
            loose.clone_from(&text);
        }
        let section = block.section;
        if cards.iter().any(for_grown_up) && !loose.is_empty() && !self.settled.contains(&loose) {
            self.sections[section].own.push(loose);
        }
        if let Some(story) = own_story {
            self.stories.push(story);
        }
        cards
    }

    /// One piece, read with all rules. What they refuse may still be proposed to the grown-up.
    fn read_one(&self, piece: &Piece, around: &Around, block: &Block) -> Vec<Card> {
        let section = &self.sections[block.section];
        let source = piece.source();
        let statement = Piece {
            text: format!("{} True or False", piece.text.trim_end_matches(['_', ' '])),
            ..Piece::default()
        };
        let judged = section.kinds.contains(&Direction::TrueFalse)
            && piece.options.is_empty()
            && !piece.text.to_lowercase().contains("true");
        let made = read_piece(if judged { &statement } else { piece }, around);
        let mut out = Vec::new();
        for mut card in made {
            if judged {
                card.source.clone_from(&source);
            }
            if for_grown_up(&card) {
                out.extend(self.propose(piece, card, around, block));
                continue;
            }
            let no_story = section.kinds.contains(&Direction::Read)
                && around.story.is_none()
                && card.answer.is_none();
            let other_story = around
                .story
                .as_deref()
                .is_some_and(|own| fits_another_story(&card.show, own, &self.stories));
            out.push(if no_story || other_story {
                proposed(&card, NO_STORY)
            } else {
                under(&section.kinds, &card).unwrap_or_else(|| proposed(&card, NOT_TOGETHER))
            });
        }
        out
    }

    /// A question that no rule allows, with the nearest one a child could be asked.
    fn propose(&self, piece: &Piece, refused: Card, around: &Around, block: &Block) -> Vec<Card> {
        let Task::GrownUp { why } = &refused.task else {
            return vec![refused];
        };
        let sections = &self.sections[..=block.section];
        let story = around
            .story
            .clone()
            .or_else(|| sections.iter().rev().find_map(|s| s.story.clone()));
        let looser = Around {
            story: story.clone(),
            proposal: true,
            ..around.clone()
        };
        let mut found = read_piece(piece, &looser);
        if found.iter().any(for_grown_up) {
            // "1. 56   65" under "Circle the greater number."
            let told = sections
                .last()
                .and_then(|s| s.own.last().or(s.directions.last()));
            let choices: Vec<String> = segments(&piece.text).map(str::to_owned).collect();
            if let Some(told) = told.filter(|t| picks(t) && choices.len() > 1) {
                let picked = Piece {
                    text: told.clone(),
                    options: choices,
                    ..Piece::default()
                };
                found = read_piece(&picked, &looser);
            }
        }
        if found.iter().any(for_grown_up) {
            let other = !has_english(&piece.text)
                && !matches!(
                    detect(&piece.text),
                    Detected::Known(Lang::En) | Detected::Unclear
                );
            return vec![if other && why == UNKNOWN {
                grown_up(&refused.source, OTHER_LANGUAGE)
            } else {
                refused
            }];
        }
        let alone = found.len() == 1;
        found
            .into_iter()
            .map(|card| {
                let source = if alone {
                    refused.source.clone()
                } else {
                    card.source.clone()
                };
                proposed(
                    &Card {
                        source,
                        story: story.clone().filter(|_| card.answer.is_none()),
                        ..card
                    },
                    why,
                )
            })
            .collect()
    }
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
