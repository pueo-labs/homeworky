//! Worksheet text to single questions, with fixed rules.
//!
//! The text is split into questions and into the lines between them, and each question is matched
//! against the forms in `forms.rs`. Everything on the page ends up in a question, above one, in
//! its story or in a note: nothing is dropped without a word.

use super::forms::{
    Around, NO_STORY, NO_WORDS, PAPER, UNKNOWN, aloud, counted, is_picking, is_task, leans,
    on_paper, read_piece, sign_row,
};
use super::hear::words;
use super::lines::{
    Direction, Kind, direction, fits_under, for_one_row, in_front, is_about_the_sheet, is_fact,
    is_own_task, is_title, kind, only_asks, segments, without_fields, without_label,
};
use super::{Card, Stand, Task, Worksheet};
use crate::language::{Detected, Lang, detect};

const MAX_TEXT: usize = 64 * 1024;
const MAX_CARDS: usize = 60;
const MAX_LINES: usize = 2_000;
/// Longer lines are no worksheet lines and are not tidied.
const MAX_TIDY: usize = 4 * 1024;
/// How far the two halves of a page with two columns may be out of line.
const MAX_SHIFT: usize = 8;
/// A longer reason than this is no help.
const MAX_QUOTE: usize = 160;

const NO_NUMBER: &str =
    "It has no number on the page, so it may be a title or belong to another question.";
const NOT_TOGETHER: &str = "The direction above and the question do not fit together.";
const PART: &str = "One part of this question is for paper, so its parts stay together.";
const OTHER_LANGUAGE: &str = "The voice reads only English for now. Please ask these yourself.";
const COLUMNS: &str = "I cannot tell which choices belong to which question.";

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
    let (page, rest) = Page::split(&lines);
    page.notes(&rest, &mut sheet.notes);
    for block in &page.blocks {
        let cards = page.read(block);
        let single = cards.len() == 1;
        for (i, mut card) in cards.into_iter().enumerate() {
            let taken = |id: &str| sheet.cards.iter().any(|c| c.id == id);
            card.id = unique_id(taken, &block.number, (!single).then_some(i));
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
    // "4. Go back and change every plus to a minus." stands among the sums that it changes.
    let order = sheet
        .cards
        .iter()
        .find(|c| is_order(c))
        .map(|c| not_understood(&c.source));
    let foreign = is_foreign(text);
    for card in &mut sheet.cards {
        if foreign {
            card.stand = Stand::Kept(OTHER_LANGUAGE.into());
            card.answer = None;
        } else if let Some(why) = order.as_ref().filter(|_| {
            card.stand == Stand::Check && card.answer.is_some() && card.show.contains('=')
        }) {
            card.stand = Stand::Kept(why.clone());
            card.answer = None;
        }
    }
    // Only a page of nothing but sums and rows to count says for certain what it asks.
    let plain = sheet.notes.is_empty()
        && page.sections.iter().all(Section::is_plain)
        && sheet.cards.iter().all(carries_all);
    for card in &mut sheet.cards {
        if plain {
            card.stand = Stand::Ready;
        }
    }
    sheet.sign();
    sheet
}

/// Something with a number that asks nothing and that no form fits.
fn is_order(card: &Card) -> bool {
    card.stand == Stand::Kept(UNKNOWN.into()) && !asks(&card.source) && !card.source.contains('\n')
}

/// The voice reads English. One plain English word is enough, since the detection can be wrong
/// about a few words.
fn is_foreign(text: &str) -> bool {
    const PLAIN: [&str; 17] = [
        "the", "is", "are", "what", "how", "many", "which", "does", "with", "your", "you", "do",
        "there", "write", "can", "has", "yes",
    ];
    !words(text).iter().any(|w| PLAIN.contains(&w.as_str()))
        && !matches!(detect(text), Detected::Known(Lang::En) | Detected::Unclear)
}

/// A sum with its numbers, or a row that is shown in full.
fn carries_all(card: &Card) -> bool {
    let sum = card.show.contains('=');
    // Rows under each other may be several groups.
    let lines = card.source.lines().filter(|l| sign_row(l).is_some());
    let row = card.show == "Count." && card.picture.is_some() && lines.count() == 1;
    card.stand == Stand::Check && card.answer.is_some() && (sum || row)
}

/// `1`, `1b`, and `1-2` when a worksheet starts its numbers again.
pub(super) fn unique_id(taken: impl Fn(&str) -> bool, number: &str, part: Option<usize>) -> String {
    let letter = part.map_or_else(String::new, |i| {
        u8::try_from(i)
            .ok()
            .filter(|i| *i < 26)
            .map_or_else(|| format!(".{i}"), |i| char::from(b'a' + i).to_string())
    });
    let plain = format!("{number}{letter}");
    std::iter::once(plain.clone())
        .chain((2..=MAX_CARDS + 1).map(|n| format!("{plain}-{n}")))
        .find(|id| !taken(id))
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

/// The questions in `1. 3 + 4 = ___    6. 5 + 2 = ___`, and where each starts.
fn columns(line: &str) -> Vec<(usize, &str)> {
    let mut starts = vec![0];
    if numbered(line).is_some() {
        for (at, _) in line.match_indices(' ') {
            let before = &line[starts[starts.len() - 1]..at];
            let gap = before.ends_with(' ') || before.ends_with("___") || before.ends_with('=');
            let next = &line[at + 1..];
            if gap
                && before.contains(char::is_alphanumeric)
                && next.starts_with(|c: char| c.is_ascii_digit() || c == '(')
                && numbered(next).is_some_and(|(_, rest)| !rest.is_empty())
            {
                starts.push(at + 1);
            }
        }
    }
    let ends = starts.iter().skip(1).copied().chain([line.len()]);
    let parts = starts.iter().zip(ends);
    parts.map(|(a, b)| (*a, line[*a..b].trim())).collect()
}

/// `line` cut where the columns above it start. `None` when it does not say where.
fn cut<'a>(line: &'a str, starts: &[usize]) -> Option<Vec<&'a str>> {
    let mut cuts = vec![0];
    for start in &starts[1..] {
        let found = (2..line.len())
            .filter(|at| line.is_char_boundary(*at) && line[..*at].ends_with("  "))
            .filter(|at| !line[*at..].starts_with(' ') && at.abs_diff(*start) <= MAX_SHIFT)
            .min_by_key(|at| at.abs_diff(*start))?;
        cuts.push(found);
    }
    let ends = cuts.iter().skip(1).copied().chain([line.len()]);
    cuts.iter()
        .zip(ends)
        .map(|(a, b)| line.get(*a..b).map(str::trim))
        .collect()
}

/// The line without places for a name or a date, also beside something else.
fn without_places(line: &str) -> String {
    if line.len() > MAX_TIDY {
        return line.to_owned();
    }
    let line = without_fields(line);
    // "3. 3 + 4 = ___    Name: ____"
    let empty = |part: &&str| part.trim().is_empty() || !without_fields(part).is_empty();
    if line.split("   ").all(|part| empty(&part)) {
        return line.to_owned();
    }
    let kept: Vec<&str> = line.split("   ").filter(empty).collect();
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
fn asks(line: &str) -> bool {
    line.contains('?')
        || line.contains("___")
        || line.contains('=') && line.contains(|c: char| c.is_ascii_digit())
}

/// The top of a sum that is written downwards.
fn only_numbers(line: &str) -> bool {
    line.contains(|c: char| c.is_ascii_digit()) && !line.contains(char::is_alphabetic)
}

fn is_example(line: &str) -> bool {
    let w = words(line);
    matches!(
        w.first().map_or("", String::as_str),
        "example" | "examples" | "ex"
    ) || w.starts_with(&["for".into(), "example".into()])
}

/// Short words next to each other: "dog    rock    tree".
fn is_row(line: &str) -> bool {
    !line.contains('|')
        && segments(line).count() > 1
        && segments(line).all(|s| words(s).len() <= 3 && !is_task(s) && !asks(s))
}

/// "___ dog", with the place for the answer first.
fn item_after_gap(line: &str) -> bool {
    let item = line.trim_start_matches('_');
    item.len() < line.len()
        && !item.contains(['_', '=', '?'])
        && (1..=3).contains(&words(item).len())
        && !only_numbers(item)
}

/// Only room for an answer, or a part of a list of choices.
fn belongs_to_question(line: &str) -> bool {
    line.starts_with('|')
        || line.starts_with("___")
        || bullet(line).is_some()
        || option_line(line).is_some()
        || !line.contains(char::is_alphanumeric)
}

/// Whether lines tell a story: a few sentences, or the lines of a poem, and no orders.
fn is_story(lines: &[String]) -> bool {
    let text = lines.join(" ");
    let all = sentences(&text);
    let count = words(&text).len();
    let told = all.len() >= 3 && count >= 9 || all.len() == 2 && count >= 15;
    let poem = lines.len() >= 4 && count >= 4 * lines.len() && !lines.iter().any(|l| is_row(l));
    (told || poem) && !all.iter().any(|s| is_task(s)) && !text.contains(['_', '=', '|'])
}

/// Two sentences are enough after "Read the story.", when they only tell something.
fn is_short_story(lines: &[String]) -> bool {
    let text = lines.join(" ");
    let all = sentences(&text);
    all.len() >= 2
        && words(&text).len() >= 6
        && all.iter().all(|s| s.ends_with('.') && !is_task(s))
        && !text.contains(['_', '=', '|', '!'])
}

/// "Rosa had 12 balloons. 5 balloons popped." needs no label to be a story.
fn tells_of_someone(lines: &[String]) -> bool {
    // "3 friends could not come." is not about the sheet.
    let text = lines.join(" ").replace(" not ", " ");
    text.starts_with(char::is_uppercase) && !is_about_the_sheet(&text) && !text.contains(['+', '-'])
}

fn story_start(line: &str) -> Option<&str> {
    let (label, rest) = line.split_once(':')?;
    let label = label.trim().to_ascii_lowercase();
    matches!(
        label.as_str(),
        "story" | "passage" | "the story" | "short story"
    )
    .then(|| rest.trim())
}

/// One question with its lines.
struct Block {
    number: String,
    lines: Vec<String>,
    section: usize,
    /// Why the grown-up has to look, whatever the question is.
    doubt: Option<String>,
}

/// Questions under the same lines.
#[derive(Clone, Default)]
struct Section {
    /// Lines of its own, and what they are.
    lines: Vec<(String, Kind)>,
    story: Option<String>,
    /// Words to choose from, for all its questions.
    bank: Vec<String>,
    /// Whether a question came already.
    used: bool,
}

impl Section {
    /// Nothing but directions for sums and for counting.
    fn is_plain(&self) -> bool {
        use Direction::{Add, Count, Missing, Solve, Subtract};
        self.story.is_none()
            && self.lines.iter().all(|(_, kind)| {
                matches!(kind, Kind::Known(all) if all.iter().all(|d| matches!(d, Add | Count | Missing | Solve | Subtract)))
            })
    }

    /// Whether it has a title of its own, and not just "Part 2" or "Questions".
    fn starts_anew(&self) -> bool {
        self.lines.iter().any(|(line, kind)| {
            let goes_on = ["part", "section", "question", "questions", "page"];
            *kind == Kind::Title
                && !is_row(line)
                && !words(line).iter().any(|w| goes_on.contains(&w.as_str()))
        })
    }

    fn directs(&self) -> bool {
        self.lines.iter().any(|(_, kind)| *kind != Kind::Title)
    }

    fn directions(&self) -> impl Iterator<Item = &(String, Kind)> {
        self.lines.iter().filter(|(_, kind)| *kind != Kind::Title)
    }

    fn known(&self) -> Vec<Direction> {
        let known = self.lines.iter().filter_map(|(_, kind)| match kind {
            Kind::Known(all) => Some(all.clone()),
            _ => None,
        });
        known.flatten().collect()
    }
}

#[derive(Default)]
struct Page {
    blocks: Vec<Block>,
    sections: Vec<Section>,
}

/// Goes down the page line by line.
#[derive(Default)]
struct Walk {
    page: Page,
    has_numbers: bool,
    /// Whether the next line may still belong to the last question.
    open: bool,
    /// Lines between two empty lines that are in no question.
    paragraph: Vec<String>,
    /// Whether the paragraph starts right under a question.
    close: bool,
    /// The questions beside each other on the last numbered line, and where they start.
    row: Vec<(usize, usize)>,
}

impl Walk {
    fn section(&mut self) -> &mut Section {
        if self.page.sections.last().is_none_or(|s| s.used) {
            self.page.sections.push(Section::default());
        }
        self.page.sections.last_mut().expect("just added")
    }

    fn question(&mut self, number: String, line: &str) -> &mut Block {
        if self.page.sections.is_empty() {
            self.page.sections.push(Section::default());
        }
        let section = self.page.sections.len() - 1;
        self.page.sections[section].used = true;
        self.open = true;
        self.page.blocks.push(Block {
            number,
            lines: Some(line.to_owned())
                .into_iter()
                .filter(|l| !l.is_empty())
                .collect(),
            section,
            doubt: None,
        });
        self.page.blocks.last_mut().expect("just added")
    }

    fn line(&mut self, line: &str, gap: bool, next: &[String]) {
        let parts = columns(line);
        if numbered(line).is_some() {
            self.end_paragraph();
            self.row.clear();
            for (at, part) in parts {
                if let Some((number, rest)) = numbered(part) {
                    self.question(number, rest);
                    self.row.push((at, self.page.blocks.len() - 1));
                }
            }
            return;
        }
        if self.open && self.continues(line, gap, next) {
            return;
        }
        if self.paragraph.is_empty() {
            self.close = !gap && self.open;
        }
        self.open = false;
        let blank = line.contains("___") || only_numbers(line) || line.ends_with('=');
        let ends = line.ends_with('?');
        let new = self.paragraph.is_empty() || !self.has_numbers;
        let asked = blank
            || ends && new
            || !self.has_numbers && is_task(line) && kind(line) == Kind::Unknown;
        if !asked || is_example(line) || ends && is_title(line) && self.page.blocks.is_empty() {
            return self.paragraph.push(line.to_owned());
        }
        // "Circle the word that rhymes." may be about the rows under it.
        let leads = !self.has_numbers
            && !blank
            && next
                .iter()
                .find(|l| !l.is_empty())
                .is_some_and(|l| is_row(l) || item_after_gap(l));
        if leads {
            return self.paragraph.push(line.to_owned());
        }
        self.end_paragraph();
        let number = (self.page.blocks.len() + 1).to_string();
        let doubt = (self.has_numbers && ends).then(|| NO_NUMBER.to_owned());
        self.row.clear();
        self.question(number, line).doubt = doubt;
    }

    /// Whether `line` is a part of the question above it, which it is added to then.
    fn continues(&mut self, line: &str, gap: bool, next: &[String]) -> bool {
        let Some(block) = self.page.blocks.last_mut().filter(|_| !is_example(line)) else {
            return false;
        };
        let complete = block
            .lines
            .iter()
            .any(|l| asks(l) || option_line(l).is_some() || bullet(l).is_some());
        // "___ dog" and "___ rock" are two questions.
        let items = item_after_gap(line) && block.lines.first().is_some_and(|l| item_after_gap(l));
        if items && !self.has_numbers {
            return false;
        }
        let own = belongs_to_question(line) || is_row(line) && !gap;
        if self.row.len() > 1 && (own || !gap && !complete) {
            let starts: Vec<usize> = self.row.iter().map(|r| r.0).collect();
            let parts = cut(line, &starts);
            for (i, (_, at)) in self.row.iter().enumerate() {
                let block = &mut self.page.blocks[*at];
                match &parts {
                    Some(parts) if !parts[i].is_empty() => block.lines.push(parts[i].to_owned()),
                    None if line.contains(char::is_alphanumeric) => {
                        block.doubt = Some(COLUMNS.to_owned());
                        if i == 0 {
                            block.lines.push(line.to_owned());
                        }
                    }
                    _ => {}
                }
            }
            return true;
        }
        if own {
            block.lines.push(line.to_owned());
            return true;
        }
        let sum_next = next
            .iter()
            .find(|l| !l.is_empty())
            .is_some_and(|l| numbered(l).is_some() == self.has_numbers);
        // "Subtract." right under the last sum is for the sums below it.
        if gap && !block.lines.is_empty()
            || !self.has_numbers && complete && asks(line)
            || complete && sum_next && direction(line).is_some()
        {
            return false;
        }
        // "honey" and "milk" under "What do bees make?"
        let choice = words(line).len() <= 4 && !is_task(line) && !line.ends_with(['.', '!']);
        let asked = block.lines.iter().any(|l| l.contains('?'));
        if complete && !asks(line) && !(choice && asked) {
            return false;
        }
        block.lines.push(line.to_owned());
        true
    }

    /// Puts the lines since the last empty line where they belong.
    fn end_paragraph(&mut self) {
        let mut lines: Vec<String> = Vec::new();
        for line in std::mem::take(&mut self.paragraph) {
            // A sentence goes on in the next line.
            match lines.last_mut() {
                Some(last)
                    if line.starts_with(char::is_lowercase)
                        && !last.ends_with(['.', '?', '!'])
                        && !is_row(last) =>
                {
                    last.push(' ');
                    last.push_str(&line);
                }
                _ => lines.push(line),
            }
        }
        if lines.is_empty() {
            return;
        }
        // The last question, or all that stand beside it.
        let count = self.page.blocks.len();
        let close = if self.close {
            count - self.row.len().max(1)..count
        } else {
            0..0
        };
        self.close = false;
        let section = self.section();
        // "Read the story." may stand right above the story.
        let known = |l: &String| matches!(kind(l), Kind::Known(_));
        let start = lines.iter().take_while(|l| known(l)).count();
        let end = lines.len() - lines[start..].iter().rev().take_while(|l| known(l)).count();
        let mut story = lines[start..end].to_vec();
        let label = story
            .first()
            .and_then(|l| story_start(l))
            .map(str::to_owned);
        if let Some(rest) = &label {
            story[0].clone_from(rest);
        }
        let announced = section
            .lines
            .iter()
            .any(|(l, _)| kind(l) == Kind::Known(vec![Direction::Read]));
        let told = label.is_some()
            || is_story(&story)
            || is_short_story(&story) && (announced || tells_of_someone(&story));
        let mut asked = None;
        for (i, line) in lines.iter().enumerate() {
            if told && (start..end).contains(&i) {
                continue;
            }
            // "Word Box:  jump   milk   red"
            let named = |label: &str| words(label).len() <= 3;
            let row = match line.split_once(':') {
                Some((label, rest)) if named(label) && is_row(rest.trim()) => rest.trim(),
                _ => line,
            };
            let words: Vec<String> = segments(row).map(str::to_owned).collect();
            let bank = is_row(row) && words.len() > 2;
            // "Circle the things a plant needs." with the things right under it.
            if bank
                && let Some((told, Kind::Unknown)) = section.lines.last()
                && is_picking(told)
            {
                asked = Some(format!("{told}\n{line}"));
                section.lines.pop();
                continue;
            }
            let kind = if bank { Kind::Title } else { kind(line) };
            if bank {
                section.bank.extend(words);
            }
            section.lines.push((line.clone(), kind));
        }
        if told {
            let text = story.join("\n");
            let text = text.trim().trim_matches('"').trim();
            let all = section.story.get_or_insert_default();
            if !all.is_empty() {
                all.push_str("\n\n");
            }
            all.push_str(text);
        }
        let unknown = section
            .lines
            .iter()
            .find(|(_, kind)| *kind == Kind::Unknown)
            .map(|l| l.0.clone());
        if let Some(line) = unknown {
            for block in &mut self.page.blocks[close] {
                block.doubt = Some(not_understood(&line));
            }
        }
        if let Some(asked) = asked {
            let number = (self.page.blocks.len() + 1).to_string();
            self.question(number, &asked);
            self.open = false;
        }
    }
}

pub(super) fn not_understood(line: &str) -> String {
    let mut short: String = line.chars().take(MAX_QUOTE).collect();
    if short.len() < line.len() {
        short.push_str("...");
    }
    format!("I do not understand this line of the page, and it may change the answer: \"{short}\"")
}

impl Page {
    /// The page, and the rubric or answer key after it.
    fn split(raw: &[String]) -> (Self, Vec<String>) {
        let end = end_of_questions(raw).unwrap_or(raw.len());
        let lines: Vec<String> = raw[..end].iter().map(|l| without_places(l)).collect();
        let mut walk = Walk {
            has_numbers: lines.iter().any(|l| numbered(l).is_some()),
            ..Walk::default()
        };
        let mut gap = false;
        for (at, line) in lines.iter().enumerate() {
            if line.is_empty() {
                walk.end_paragraph();
                // Without numbers, an empty line ends a question. A place for a name does not.
                walk.open &= walk.has_numbers || !raw[at].is_empty();
                gap = gap || raw[at].is_empty();
            } else {
                walk.line(line, std::mem::take(&mut gap), &lines[at + 1..]);
            }
        }
        walk.end_paragraph();
        let mut page = walk.page;
        page.hand_down();
        let rest = raw[end..].iter().filter(|l| !l.is_empty()).cloned();
        (page, rest.collect())
    }

    /// Directions hold until there are new ones, and so does a story.
    fn hand_down(&mut self) {
        // The words to choose from may stand at the end.
        if let Some(last) = self.sections.last().filter(|s| !s.used) {
            let bank = last.bank.clone();
            for section in self.sections.iter_mut().filter(|s| s.bank.is_empty()) {
                section.bank.clone_from(&bank);
            }
        }
        // What stands at the top of the page, above the first direction, is for all its parts.
        let first = self.sections.first().map_or(&[][..], |s| &s.lines[..]);
        let end = first.iter().rposition(|(_, kind)| *kind != Kind::Title);
        let top: Vec<(String, Kind)> = first[..end.unwrap_or(0)]
            .iter()
            .filter(|(_, kind)| *kind == Kind::Unknown)
            .cloned()
            .collect();
        for at in 1..self.sections.len() {
            if self.sections[at].directs() {
                self.sections[at].lines.splice(0..0, top.iter().cloned());
            }
            let (before, here) = self.sections.split_at_mut(at);
            let (before, here) = (&before[at - 1], &mut here[0]);
            if here.story.is_none() && !here.starts_anew() {
                here.story.clone_from(&before.story);
            }
            if here.used && !here.directs() {
                let lines = before.directions().cloned();
                here.lines.splice(0..0, lines.collect::<Vec<_>>());
                if here.bank.is_empty() {
                    here.bank.clone_from(&before.bank);
                }
            }
        }
    }

    /// Everything that stands in no question and above none.
    fn notes(&self, rest: &[String], notes: &mut Vec<String>) {
        let mut other: Vec<&str> = Vec::new();
        for section in &self.sections {
            for (line, kind) in &section.lines {
                if *kind == Kind::Title || !section.used {
                    other.push(line);
                }
            }
            if let (false, Some(story)) = (section.used, &section.story)
                && !self
                    .sections
                    .iter()
                    .any(|s| s.used && s.story.as_ref() == Some(story))
            {
                other.push(story);
            }
        }
        if !other.is_empty() {
            notes.push(format!("Also on the page: {}", other.join(" / ")));
        }
        if !rest.is_empty() {
            notes.push(format!(
                "I left out the part after the questions (rubric or answer key): {}",
                rest.join("\n")
            ));
        }
    }

    /// The questions in one block, each with the reason why the grown-up should do it.
    fn read(&self, block: &Block) -> Vec<Card> {
        let section = &self.sections[block.section];
        let directions: Vec<&str> = section.directions().map(|(l, _)| l.as_str()).collect();
        let mut around = Around {
            told: for_one_row(without_label(
                directions.last().copied().unwrap_or_default(),
            )),
            bank: section.bank.clone(),
            before: None,
        };
        let pieces = split_pieces(&block.lines);
        let mut cards: Vec<Card> = Vec::new();
        for piece in &pieces {
            let made = read_piece(piece, &around);
            around.before = match &made[..] {
                [card] => counted(card),
                _ => None,
            };
            cards.extend(made);
        }
        if cards.is_empty() {
            cards.push(on_paper(&format!("Question {}", block.number), NO_WORDS));
        }
        let broken = pieces.len() > 1 && cards.iter().any(|c| c.task == Task::Paper);
        for card in &mut cards {
            card.above = directions.join("\n");
            card.story.clone_from(&section.story);
            say_direction(card, &directions);
            let open = [UNKNOWN, PAPER].map(|why| Stand::Kept(why.into()));
            if (card.stand == Stand::Check || open.contains(&card.stand))
                && let Some(why) = self.doubt(block, card, broken)
            {
                // Another line may change the number.
                card.answer = None;
                card.stand = Stand::Kept(why);
            }
            if let Task::Choose { many, options } = &mut card.task
                && !*many
                && section.known().contains(&Direction::All)
                && options.len() > 2
            {
                *many = true;
                card.show.push_str(" Tap all the right ones.");
                card.say.push_str(" Tap all the right ones.");
            }
        }
        cards
    }

    fn doubt(&self, block: &Block, card: &Card, broken: bool) -> Option<String> {
        let section = &self.sections[block.section];
        if block.doubt.is_some() {
            return block.doubt.clone();
        }
        // "Ann gives 2 extra. Ben takes 1 away." above a sum may be about the sum.
        if let Some(story) = &section.story
            && card.answer.is_some()
            && !is_story(std::slice::from_ref(story))
        {
            return Some(not_understood(story));
        }
        // A line after the last question is for the questions above it.
        let late = self.sections.last().filter(|s| !s.used);
        let late = late.into_iter().flat_map(Section::directions);
        let late = late.filter(|(line, kind)| match kind {
            Kind::Known(all) => *all != [Direction::Any],
            _ => !is_own_task(line),
        });
        let offered = match &card.task {
            Task::Choose { options, .. } => options.join(" "),
            _ => String::new(),
        };
        let heard = words(&format!("{} {} {offered}", card.show, card.source));
        let from_bank =
            matches!(&card.task, Task::Choose { options, .. } if *options == section.bank);
        // What nobody can tap or say has no other problems.
        let asked = card.task != Task::Paper;
        let signs = matches!(&card.task, Task::Choose { options, .. } if options[0] == "<");
        let unknown = section
            .directions()
            .filter(|(line, kind)| {
                // The question says it itself, or it only tells where the choices are.
                // Each sentence for itself: "Where does it live? Circle the answer."
                let bare = for_one_row(without_label(line));
                let said = sentences(&bare).iter().all(|s| {
                    words(s).iter().all(|w| {
                        heard.contains(w)
                            || is_task(w)
                            || matches!(w.as_str(), "the" | "that" | "or")
                    }) || direction(s)
                        .is_some_and(|d| !d.contains(&Direction::Read) && fits_under(&d, card))
                });
                let place = from_bank
                    && card.show.contains("___")
                    && words(line)
                        .iter()
                        .any(|w| matches!(w.as_str(), "word" | "words"));
                let place = place || signs && line.contains('<');
                *kind == Kind::Unknown && !said && !place
            })
            .chain(late)
            // A fact beside sums may be about the numbers.
            .find(|(line, _)| match &card.task {
                Task::Number { .. } => !only_asks(line, &card.show),
                Task::Choose { .. } => !is_fact(line) && !only_asks(line, ""),
                _ => !is_fact(line),
            });
        if let Some((line, _)) = unknown {
            return Some(not_understood(line));
        }
        let known = section.known();
        if known.contains(&Direction::Read) && card.story.is_none() && card.answer.is_none() {
            return Some(NO_STORY.into());
        }
        if !asked {
            return None;
        }
        if broken {
            return Some(PART.into());
        }
        if !fits_under(&known, card) {
            return Some(NOT_TOGETHER.into());
        }
        leans(card, from_bank).map(str::to_owned)
    }
}

// Pieces

#[derive(Default)]
pub(super) struct Piece {
    pub text: String,
    /// The choices.
    pub options: Vec<String>,
    pub table: bool,
    /// What the answer is counted in, when it stands after the place for the answer.
    pub unit: String,
    /// The lines of the page, when `text` is not written like them.
    pub on_page: Option<String>,
}

impl Piece {
    pub fn source(&self) -> String {
        if let Some(lines) = &self.on_page {
            return lines.clone();
        }
        let lines = std::iter::once(&self.text)
            .chain(&self.options)
            .chain(std::iter::once(&self.unit));
        let lines: Vec<&str> = lines
            .map(String::as_str)
            .filter(|l| !l.is_empty())
            .collect();
        lines.join("\n")
    }
}

fn bullet(line: &str) -> Option<&str> {
    // "o raincoat" has a round mark to fill in. "o o o" is a row to count.
    let round = line.strip_prefix("o ").map(str::trim);
    if let Some(item) = round.filter(|r| r.split(' ').all(|w| w.chars().count() > 1)) {
        return (!item.contains("  ")).then_some(item);
    }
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
    // "o sandals   o raincoat   o mittens"
    let round: Option<Vec<String>> = segments(line)
        .map(|s| bullet(s).filter(|_| s.starts_with("o ")).map(str::to_owned))
        .collect();
    if let Some(items) = round.filter(|items| items.len() > 1) {
        return Some(items);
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

/// Choices on lines of their own: with a mark, in a row, or a word or two on each line.
fn choices(line: &str) -> Option<Vec<String>> {
    bullet(line)
        .map(|item| vec![item.to_owned()])
        .or_else(|| option_line(line))
}

/// Puts a direction that only the page says in front of a clue with choices: "Write the name of
/// the helper. I put out fires."
fn say_direction(card: &mut Card, directions: &[&str]) {
    let Some(line) = directions.last().map(|l| without_label(l)) else {
        return;
    };
    let whole =
        card.show.contains(['?', '_']) || is_picking(&card.show) || card.show.contains(" Tap ");
    let chosen = matches!(&card.task, Task::Choose { options, .. } if options[0] != "True");
    if chosen
        && !whole
        && kind(line) == Kind::Unknown
        && let Some(line) = in_front(line)
    {
        card.show = format!("{line} {}", card.show);
        card.say = format!("{} {}", aloud(&line), card.say);
    }
}

/// Several sums that are written downwards beside each other, each as on the page.
fn side_by_side(lines: &[String]) -> Option<Vec<Piece>> {
    let [top, under, rest @ ..] = lines else {
        return None;
    };
    let tops: Vec<&str> = top.split_whitespace().collect();
    let words: Vec<&str> = under.split_whitespace().collect();
    // "+ 12" or "+12"
    let joined = words.join(" ").replace("+ ", "+").replace("- ", "-");
    let unders: Vec<&str> = joined.split_whitespace().collect();
    let line = |l: &String| {
        let parts = l.split_whitespace().count();
        (parts == 0 || parts == tops.len()) && l.chars().all(|c| matches!(c, '-' | '_' | '=' | ' '))
    };
    if tops.len() < 2
        || unders.len() != tops.len()
        || words.len() > 2 * tops.len()
        || !rest.iter().all(line)
    {
        return None;
    }
    tops.iter()
        .zip(unders)
        .map(|(top, under)| {
            let pair = [(*top).to_owned(), under.to_owned()];
            Some(Piece {
                text: downwards(&pair)?,
                on_page: Some(pair.join("\n")),
                ..Piece::default()
            })
        })
        .collect()
}

/// A sum that is written downwards, such as `9`, `- 4` and a line, as `9 - 4 = ___`.
fn downwards(lines: &[String]) -> Option<String> {
    let number = |text: &str| {
        let text = text.trim();
        let good = (1..=4).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
        good.then(|| text.to_owned())
    };
    let [top, under, rest @ ..] = lines else {
        return None;
    };
    let top = number(top)?;
    let sign = under.chars().next().filter(|c| matches!(c, '+' | '-'))?;
    let under = number(&under[1..])?;
    let line = |l: &String| !l.is_empty() && l.chars().all(|c| matches!(c, '-' | '_' | '=' | ' '));
    rest.iter()
        .all(line)
        .then(|| format!("{top} {sign} {under} = ___"))
}

fn split_pieces(lines: &[String]) -> Vec<Piece> {
    // The lines of a sum are no choices, also when this code cannot work it out.
    let numbers = |l: &String| {
        l.chars().any(|c| c.is_ascii_digit())
            && l.chars()
                .all(|c| c.is_ascii_digit() || "+-xX\u{d7}\u{f7} ".contains(c))
    };
    if let Some(sums) = side_by_side(lines) {
        return sums;
    }
    if let [top, under, ..] = lines
        && only_numbers(top)
        && !top.contains(['=', '_', '?', ','])
        && numbers(under)
        && under.starts_with(|c: char| !c.is_ascii_digit())
    {
        let all = lines.join("\n");
        return vec![Piece {
            text: downwards(lines).unwrap_or_else(|| all.clone()),
            on_page: Some(all),
            ..Piece::default()
        }];
    }
    let mut pieces: Vec<Piece> = vec![Piece::default()];
    for line in lines {
        let line = line.as_str();
        let piece = pieces.last_mut().expect("never empty");
        let asked = piece.text.contains('?');
        if line.starts_with('|') {
            piece.table = true;
            let all = format!("{}\n{line}", piece.text);
            all.trim().clone_into(&mut piece.text);
        } else if let Some(items) = choices(line) {
            piece.options.extend(items);
        } else if (asked || is_picking(&piece.text)) && is_row(line) {
            piece.options.extend(segments(line).map(str::to_owned));
        } else if asked
            && !asks(line)
            && words(line).len() <= 4
            && line.contains(char::is_alphanumeric)
        {
            piece.options.push(line.to_owned());
        } else if piece.text.is_empty() && piece.options.is_empty() {
            line.clone_into(&mut piece.text);
        } else if !piece.options.is_empty() || piece.text.ends_with("___") || asked {
            let bare = line.trim_matches(['_', ' ']);
            // "___ trucks" is the place for the answer to "How many trucks are left?"
            let unit = line.starts_with("___")
                && !bare.contains(['_', '?', '='])
                && words(bare).len() <= 2;
            if unit {
                piece.unit.push_str(bare);
                continue;
            }
            pieces.push(Piece {
                text: line.to_owned(),
                ..Piece::default()
            });
        } else {
            piece.text.push('\n');
            piece.text.push_str(line);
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
                piece.text.truncate(piece.text.trim_end().len());
            }
        }
        // "A. 8 + 5 = ___" has choices and no text.
        if piece.table || piece.text.trim().is_empty() {
            out.push(piece);
            continue;
        }
        let parts = split_after_blanks(&piece.text);
        let last = parts.len().saturating_sub(1);
        for (i, text) in parts.into_iter().enumerate() {
            out.push(Piece {
                text,
                table: false,
                on_page: None,
                unit: if i == last {
                    std::mem::take(&mut piece.unit)
                } else {
                    String::new()
                },
                options: if i == last {
                    std::mem::take(&mut piece.options)
                } else {
                    Vec::new()
                },
            });
        }
    }
    out.retain(|p| !p.source().is_empty());
    out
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
        // `"Let's play!" ___ Dad.` goes on after the gap.
        let goes_on = rest.len() < 40 && rest.ends_with('.') && words(rest).len() <= 2;
        if rest.starts_with(|c: char| c.is_uppercase()) && !goes_on && complete() {
            parts.push(text[from..end].trim().to_owned());
            from = end;
        }
    }
    parts.push(text[from..].trim_start_matches(SPACE).trim().to_owned());
    parts.retain(|p| !p.is_empty());
    parts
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
