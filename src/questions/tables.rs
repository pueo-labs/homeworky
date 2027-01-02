//! Questions that stand in the cells of a table, several in a row.

use super::{asks, digits_of, has_question_sign, is_date, is_plain_word, line_mark, marks};
use crate::helpers::fold_latin_diacritics;
use marks::Kind;

/// Words in the first row of a table that grades the work.
const GRADING: &[&str] = &[
    "rubric", "criteri", "weight", "points", "score", "punkte", "bareme",
];

/// The cells of a table row, or `None` for any other line.
pub(super) fn cells(line: &str) -> Option<Vec<&str>> {
    let line = line.trim();
    line.starts_with('|')
        .then(|| line.trim_matches('|').split('|').map(str::trim).collect())
}

/// Whether the first row of a table says that it grades the work.
pub(super) fn is_grading(header: &str) -> bool {
    let header = fold_latin_diacritics(header);
    GRADING.iter().any(|word| header.contains(word))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cell {
    Empty,
    /// `3.` alone, whose question stands in the next cell.
    Number,
    /// `3. What is it?`
    Question,
    /// `b) 4 + 5`
    Letter,
    Other,
}

fn cell_kind(cell: &str) -> Cell {
    if !cell.contains(char::is_alphanumeric) {
        return Cell::Empty;
    }
    if let Some((mark, rest)) = line_mark(cell) {
        let numbers = match mark.kind {
            Kind::List | Kind::Tight | Kind::Paren => !is_date(&rest),
            Kind::Word => is_plain_word(&mark.word),
            Kind::Dotted | Kind::Colon => false,
        };
        if numbers {
            return if rest.contains(char::is_alphanumeric) {
                Cell::Question
            } else {
                Cell::Number
            };
        }
    }
    if marks::letter(cell).is_some() {
        return Cell::Letter;
    }
    Cell::Other
}

/// The lines of a sheet, where each question in a table cell gets a line of its own.
///
/// Rows such as `| 3 | Name a noble gas. | |` stay as they are and are read later.
pub(super) fn spread(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::with_capacity(lines.len());
    let mut at = 0;
    while at < lines.len() {
        let start = at;
        while at < lines.len() && cells(lines[at]).is_some() {
            at += 1;
        }
        if at == start {
            out.push(lines[at].to_owned());
            at += 1;
            continue;
        }
        let block = &lines[start..at];
        if is_grading(block[0]) {
            out.extend(block.iter().map(|line| (*line).to_owned()));
            continue;
        }
        let rows: Vec<Vec<(Cell, &str)>> = block.iter().map(|line| row(line)).collect();
        let all = || rows.iter().flatten().map(|(kind, _)| *kind);
        let asked = all()
            .filter(|kind| matches!(kind, Cell::Question | Cell::Number))
            .count();
        let other = all().filter(|kind| *kind == Cell::Other).count();
        let signs = rows
            .iter()
            .flatten()
            .any(|(kind, cell)| *kind == Cell::Question && has_question_sign(cell));
        // A few numbers in a large table are data.
        let of_questions = asked > 1 && (signs || asked * 2 >= other);
        for (row, line) in rows.iter().zip(block) {
            let letters = row.iter().filter(|(kind, _)| *kind == Cell::Letter).count();
            let numbers = row
                .iter()
                .any(|(kind, _)| matches!(kind, Cell::Question | Cell::Number));
            if numbers && of_questions || letters > 1 {
                spread_row(row, &mut out);
            } else {
                out.push((*line).to_owned());
            }
        }
    }
    out
}

/// The cells of one row. Plain digits in front of questions are numbers when a row has several.
fn row(line: &str) -> Vec<(Cell, &str)> {
    let cells = cells(line).unwrap_or_default();
    let counted: Vec<usize> = (0..cells.len())
        .filter(|at| {
            digits_of(cells[*at]).is_some() && cells.get(at + 1).is_some_and(|next| asks(next))
        })
        .collect();
    cells
        .iter()
        .enumerate()
        .map(|(at, cell)| {
            let kind = if counted.len() > 1 && counted.contains(&at) {
                Cell::Number
            } else {
                cell_kind(cell)
            };
            (kind, *cell)
        })
        .collect()
}

fn spread_row(row: &[(Cell, &str)], out: &mut Vec<String>) {
    let mut number: Option<String> = None;
    let mut started = false;
    for (kind, cell) in row {
        match kind {
            Cell::Empty => {}
            Cell::Number => {
                out.extend(number.take());
                let point = if digits_of(cell).is_some() { "." } else { "" };
                number = Some(format!("{cell}{point}"));
                started = true;
            }
            Cell::Question => {
                out.extend(number.take());
                out.push((*cell).to_owned());
                started = true;
            }
            Cell::Letter | Cell::Other => match number.take() {
                Some(number) => out.push(format!("{number} {cell}")),
                // What stands beside a question belongs to it: options, or room for the answer.
                None if started || *kind == Cell::Letter => out.push(format!("   {cell}")),
                None => {}
            },
        }
    }
    out.extend(number);
}
