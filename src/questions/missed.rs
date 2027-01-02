//! Notices when a sheet shows more questions than were found.
//!
//! A question that is not found must not be left out of the draft. This check reads the sheet a
//! second time in a simpler way and looks for numbers and blanks that no question accounts for.

use std::collections::BTreeSet;

use super::marks::{self, Kind, plain_text};
use super::{
    Found, Group, asks, has_question_sign, inline_marks, is_answer_line, is_directions,
    is_heading_like, is_plain_word, is_rubric, line_mark, tables, unnumbered,
};
use crate::helpers::fold_latin_diacritics;

/// Letters and digits at the start of a question that are compared.
const COMPARED: usize = 24;
/// Blanks without a question that are still no reason for doubt, such as `Total: ____`.
const STRAY_BLANKS: usize = 1;

/// What the finder read, whether it is a question or not.
pub(super) struct Seen {
    /// The words of every line that was read, one text for each.
    words: String,
    numbers: BTreeSet<String>,
}

impl Seen {
    pub fn new(groups: &[Group], passed: &[String]) -> Self {
        let mut seen = Self {
            words: String::new(),
            numbers: BTreeSet::new(),
        };
        for item in groups.iter().flat_map(|g| &g.items) {
            seen.numbers.extend(item.number.clone());
            let letters = item.letters.iter().map(|(_, text)| text);
            seen.note(&item.text);
            for text in letters.chain(&item.below) {
                seen.note(text);
            }
        }
        for line in passed {
            if let Some((mark, _)) = line_mark(line) {
                seen.numbers.insert(mark.number);
            }
            seen.note(line);
        }
        seen
    }

    pub fn add(&mut self, found: &[Found]) {
        for question in found {
            let number = question.label.as_ref().and_then(|l| l.number.clone());
            self.numbers.extend(number);
            self.note(&question.text);
        }
    }

    fn note(&mut self, text: &str) {
        self.words.push_str(&plain_text(text));
        self.words.push('\n');
    }

    fn next_to(&self, number: u32) -> bool {
        let has = |n: u32| self.numbers.contains(&n.to_string());
        has(number + 1) || number > 1 && has(number - 1)
    }
}

/// Whether the lines show a question that is not in `seen`.
pub(super) fn any(lines: &[String], seen: &Seen) -> bool {
    let mut stray = 0;
    let mut grading = false;
    let mut in_table = false;
    // The words of the sheet are searched once for each question, so their number is bounded.
    let mut looked = 0;
    for line in lines {
        let name = fold_latin_diacritics(line);
        let name = name.trim().trim_matches(['#', '*', ':', ' ']);
        let pieces = tables::cells(line);
        if pieces.is_none() {
            in_table = false;
            if is_rubric(name, line.trim_start().starts_with('#')) {
                grading = true;
            } else if grading && is_heading_like(line.trim()) {
                grading = false;
            }
        } else if !in_table {
            in_table = true;
            grading = tables::is_grading(line);
        }
        if grading || is_directions(name) {
            continue;
        }
        for piece in pieces.unwrap_or_else(|| vec![line.trim()]) {
            if piece.is_empty() {
                continue;
            }
            looked += 1;
            if looked > super::MAX_ITEMS * 2 {
                return true;
            }
            match question(piece, in_table, seen) {
                Missed::Question => return true,
                Missed::Blank => stray += 1,
                Missed::Nothing => {}
            }
            if stray > STRAY_BLANKS {
                return true;
            }
        }
    }
    false
}

enum Missed {
    Nothing,
    /// A blank that no question holds.
    Blank,
    Question,
}

fn question(text: &str, in_table: bool, seen: &Seen) -> Missed {
    let words = |text: &str| -> String { plain_text(text).chars().take(COMPARED).collect() };
    // `1. Add. 2. Subtract.` read as one question.
    let hidden = inline_marks(text).iter().any(|mark| {
        mark.strong && !seen.numbers.contains(&mark.number.to_string()) && seen.next_to(mark.number)
    });
    if hidden {
        return Missed::Question;
    }
    if let Some((mark, rest)) = line_mark(text) {
        let numbers = match mark.kind {
            Kind::List | Kind::Tight | Kind::Paren => true,
            Kind::Word => is_plain_word(&mark.word),
            Kind::Dotted | Kind::Colon => false,
        };
        let asked = has_question_sign(&rest) || in_table && asks(&rest);
        if numbers && asked {
            let own = words(&rest);
            let known = if own.is_empty() {
                seen.numbers.contains(&mark.number)
            } else {
                seen.words.contains(&own)
            };
            return if known {
                Missed::Nothing
            } else {
                Missed::Question
            };
        }
    }
    let rest = marks::letter(text).map_or(text, |(_, len)| &text[len..]);
    let rest = unnumbered::without_slots(rest);
    let own = words(rest.split("__").next().unwrap_or_default());
    let blank = rest.contains("___") && own.chars().count() > 5;
    if blank && !is_answer_line(rest) && !unnumbered::is_slot(rest) && !seen.words.contains(&own) {
        Missed::Blank
    } else {
        Missed::Nothing
    }
}
