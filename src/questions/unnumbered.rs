//! Questions that are printed without a number in front: blanks to fill in, lines that ask
//! something, and blanks with their number beside them.

use super::{Found, asks, is_directions, is_heading_like, is_rubric, is_rule, starts_with_request};
use crate::helpers::fold_latin_diacritics;
use crate::schema::TaskLabel;

/// Most questions read from one sheet without numbers.
const MAX_LINES: usize = 200;

/// Fields at the top of a sheet that are no questions.
const SLOTS: &[&str] = &[
    "name",
    "student",
    "student name",
    "group name",
    "partner",
    "first name",
    "last name",
    "surname",
    "date",
    "due date",
    "class",
    "course",
    "period",
    "hour",
    "teacher",
    "instructor",
    "grade",
    "score",
    "total",
    "points",
    "section",
    "room",
    "nom",
    "prenom",
    "classe",
    "note",
    "nombre",
    "apellido",
    "fecha",
    "clase",
    "curso",
    "grado",
    "vorname",
    "datum",
    "klasse",
    "nome",
    "data",
    "turma",
    "checked by",
    "parent signature",
    "signature",
    "\u{540d}\u{524d}",
    "\u{6c0f}\u{540d}",
    "\u{65e5}\u{4ed8}",
    "\u{5e74}",
    "\u{7d44}",
    "\u{756a}",
    "\u{c774}\u{b984}",
    "\u{b0a0}\u{c9dc}",
    "\u{bc18}",
];

/// Finds the questions of a sheet that has no number in front of them.
pub(super) fn find(text: &str) -> Vec<Found> {
    let blanks = numbered_blanks(text);
    if blanks.len() > 1 {
        return blanks;
    }
    let found = lines_that_ask(text);
    // `Name a red fruit. ____ (1)`: the number stands at the end.
    let ends: Option<Vec<(String, u32)>> = found
        .iter()
        .map(|line| {
            let (text, number) = line.strip_suffix(')')?.rsplit_once('(')?;
            Some((text.trim_end().to_owned(), number.parse().ok()?))
        })
        .collect();
    match ends {
        Some(ends) if ends.len() > 1 && ends.windows(2).all(|w| w[1].1 == w[0].1 + 1) => ends
            .into_iter()
            .map(|(text, number)| labelled(number, text))
            .collect(),
        _ => found
            .into_iter()
            .map(|text| Found { label: None, text })
            .collect(),
    }
}

fn labelled(number: u32, text: String) -> Found {
    Found {
        label: Some(TaskLabel {
            number: Some(number.to_string()),
            ..TaskLabel::default()
        }),
        text,
    }
}

/// The blanks of a text with gaps: `The (1) ____ heats the ocean. It falls as (2) ____.`
fn numbered_blanks(text: &str) -> Vec<Found> {
    let joined = text
        .lines()
        .map(|l| without_slots(l).trim())
        .filter(|l| !is_heading_like(l))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ");
    let mut found: Vec<Found> = Vec::new();
    let mut from = 0;
    for (at, _) in joined.match_indices('(') {
        let next = u32::try_from(found.len())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        let Some(rest) = joined[at..].strip_prefix(&format!("({next})")) else {
            continue;
        };
        if !rest.trim_start().starts_with("__") || found.len() >= MAX_LINES {
            continue;
        }
        // A few words before and after the blank.
        let before: Vec<&str> = joined[from..at].split(' ').rev().take(10).collect();
        let before: Vec<&str> = before.into_iter().rev().collect();
        let after = rest.trim_start().trim_start_matches('_');
        let end = joined.len() - after.len();
        let after: Vec<&str> = after
            .split('(')
            .next()
            .unwrap_or_default()
            .split(' ')
            .take(10)
            .collect();
        let text = format!("{} ____{}", before.join(" ").trim(), after.join(" "));
        found.push(labelled(next, text.trim().to_owned()));
        from = end;
    }
    found
}

fn lines_that_ask(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut found = Vec::new();
    let mut rubric = false;
    for (at, raw) in lines.iter().enumerate() {
        let name = fold_latin_diacritics(raw);
        let name = name.trim_matches(['#', '*', ':', ' ']);
        if is_rubric(name, raw.starts_with('#')) {
            rubric = true;
            continue;
        }
        if raw.starts_with('#') {
            rubric = false;
            continue;
        }
        if rubric || raw.starts_with('|') || is_directions(raw.split(':').next().unwrap_or(raw)) {
            continue;
        }
        let line = without_slots(raw);
        if is_rule(line) || found.len() >= MAX_LINES {
            continue;
        }
        if has_blank(line) {
            found.extend(sentences_with_blanks(line));
            continue;
        }
        let next_is_room = lines
            .get(at + 1)
            .is_some_and(|l| has_blank(l) && is_rule(l));
        let asked = line.ends_with(['?', '\u{ff1f}']) || asks_twice(line);
        if (asked && stands_alone(&lines, at)) || (next_is_room && starts_with_request(line)) {
            found.push(
                line.trim_start_matches(['-', '*', '\u{2022}', ' '])
                    .to_owned(),
            );
        }
    }
    found
}

fn has_blank(text: &str) -> bool {
    text.contains("___") || text.contains("\u{ff3f}\u{ff3f}") || text.contains(".......")
}

/// `Would you read it again? Why or why not?`
fn asks_twice(line: &str) -> bool {
    line.split_once("? ")
        .is_some_and(|(_, rest)| rest.len() < 60 && asks(rest))
}

/// Whether the line is a field such as `Name:` or `Date`.
pub(super) fn is_slot(line: &str) -> bool {
    let name = line.trim().trim_end_matches([':', '\u{ff1a}', ' ']);
    SLOTS.contains(&fold_latin_diacritics(name).as_str())
}

/// Removes `Name: ____  Date: ____` from the start of a line.
pub(super) fn without_slots(line: &str) -> &str {
    let mut rest = line.trim();
    loop {
        let end = rest.find([':', '_', '\u{ff1a}']).unwrap_or(rest.len());
        let name = fold_latin_diacritics(rest[..end].trim());
        if !SLOTS.contains(&name.as_str()) {
            return rest;
        }
        let after = rest[end..].trim_start_matches([':', '\u{ff1a}', ' ']);
        let shorter = after
            .trim_start_matches(['_', '.', '/', '\u{ff3f}', '\u{2026}'])
            .trim_start();
        // `Date: 1914` has no blank, and what stands there is no question either.
        if shorter.len() == after.len() {
            return "";
        }
        rest = shorter;
    }
}

/// The sentences of a line that have a blank. Several questions may share the line.
fn sentences_with_blanks(line: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut from = 0;
    for (at, _) in line.match_indices(['.', '?', '!']) {
        let rest = &line[at + 1..];
        let ends = rest.starts_with(' ')
            && rest
                .trim_start()
                .starts_with(|c: char| c.is_uppercase() || c == '_' || c == '\u{bf}');
        if ends {
            pieces.push(&line[from..=at]);
            from = at + 1;
        }
    }
    pieces.push(&line[from..]);
    let asked = |p: &&&str| has_blank(p) && p.contains(char::is_alphabetic);
    if pieces.iter().filter(asked).count() < 2 {
        return vec![line.trim().to_owned()];
    }
    pieces
        .iter()
        .filter(asked)
        .map(|p| p.trim().to_owned())
        .collect()
}

/// Whether a line is not the end of a longer paragraph.
fn stands_alone(lines: &[&str], at: usize) -> bool {
    let line = lines[at];
    let begins = line
        .trim_start_matches(['-', '*', '\u{2022}', ' '])
        .starts_with(|c: char| !c.is_lowercase() && !matches!(c, '"' | '\u{201c}'));
    let before = at.checked_sub(1).map_or("", |k| lines[k]);
    let ended = before.is_empty()
        || is_rule(before)
        || before.starts_with('#')
        || before.ends_with(['?', '\u{ff1f}', ':'])
        || is_heading_like(before)
        || has_blank(before)
        || before.ends_with('.') && before.chars().count() < 70;
    begins && ended
}
