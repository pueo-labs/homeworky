//! What a line that is no question does to the questions around it.
//!
//! A line is a direction from [`direction`], a title, or not understood. A title is only shown to
//! the grown-up. A line that is not understood keeps the questions under it from the child until
//! the grown-up has looked.

use super::forms::{Tok, counted_noun, fits, is_task, tokens, without_answer_space};
use super::read::sentences;
use super::{Card, Task};

/// A direction that is fully understood, and so which questions may stand under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    /// "Answer the questions."
    Any,
    /// "Read the story." The story must be there.
    Read,
    /// "Solve."
    Solve,
    Add,
    Subtract,
    /// "Find the missing number."
    Missing,
    Count,
    /// Exactly one choice is right.
    One,
    /// Several choices may be right.
    All,
    YesNo,
    TrueFalse,
}

/// What a line between the questions is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Known(Vec<Direction>),
    Title,
    Unknown,
}

const DIRECTIONS: &[(&str, &[Direction])] = &[
    (
        "then~ answer the|these|each|all {n}~ question|questions below~",
        &[Direction::Any],
    ),
    (
        "complete each|the|this|all short~ activity|activities|worksheet|page ( on the|this worksheet|page )~",
        &[Direction::Any],
    ),
    (
        "keep your|the~ answers|answer simple|short ( and friendly )~ ( for a {n} - year-old learner|child )~",
        &[Direction::Any],
    ),
    ("do your best", &[Direction::Any]),
    ("show your work", &[Direction::Any]),
    (
        "read|listen to~ the|this short~ story|passage|poem below~ ( and|then answer the {n}~ question|questions below~ )~",
        &[Direction::Read],
    ),
    ("solve ( it|them )~", &[Direction::Solve]),
    (
        "solve each|the|these|all math|story|word|number~ problem|problems|sum|sums below~ ( and write the answer|total|sum|number )~",
        &[Direction::Solve],
    ),
    (
        "solve each|the|these|all addition problem|problems",
        &[Direction::Add],
    ),
    (
        "solve each|the|these|all subtraction problem|problems",
        &[Direction::Subtract],
    ),
    ("write|find the answer|answers|total", &[Direction::Solve]),
    ("write|find the sum|sums", &[Direction::Add]),
    (
        "write|find the difference|differences",
        &[Direction::Subtract],
    ),
    ("add ( the numbers )~", &[Direction::Add]),
    ("subtract ( the numbers )~", &[Direction::Subtract]),
    (
        "add or|and subtract ( the numbers )~",
        &[Direction::Add, Direction::Subtract],
    ),
    (
        "write|find|fill in~ the missing number|numbers",
        &[Direction::Missing],
    ),
    (
        "count ( them|these )~ ( and write how many )~",
        &[Direction::Count],
    ),
    (
        "count the objects|things|shapes|pictures ( and|then write the number|answer )~",
        &[Direction::Count],
    ),
    (
        "count the objects|things|shapes|pictures and write how many ( there are )~",
        &[Direction::Count],
    ),
    ("count and write the number|answer", &[Direction::Count]),
    ("write the number", &[Direction::Solve, Direction::Count]),
    ("write how many ( there are )~", &[Direction::Count]),
    (
        "circle|choose|pick|mark|tick|check the|one best|right|correct answer|word|one",
        &[Direction::One],
    ),
    (
        "circle|choose|pick|mark|tick|check the|one answer",
        &[Direction::One],
    ),
    (
        "circle|choose|pick|mark|tick|check all the~ right|correct answers",
        &[Direction::All],
    ),
    (
        "circle|choose|pick|mark|tick|check all that apply",
        &[Direction::All],
    ),
    (
        "circle|choose|write|say|answer|tick|mark yes or|and no ( for each question )~",
        &[Direction::YesNo],
    ),
    (
        "circle|choose|write|say|answer|tick|mark true or|and false ( for each sentence )~",
        &[Direction::TrueFalse],
    ),
    ("yes or no ?~", &[Direction::YesNo]),
    ("true or false ?~", &[Direction::TrueFalse]),
    (
        "write|circle t for true or|and f for false",
        &[Direction::TrueFalse],
    ),
];

/// What a whole line tells the child to do. `None` when any part of it is not understood.
pub(super) fn direction(line: &str) -> Option<Vec<Direction>> {
    let mut out = Vec::new();
    for sentence in sentences(line) {
        let mut toks = tokens(&sentence);
        without_answer_space(&mut toks);
        if toks.is_empty() {
            continue;
        }
        let (_, found) = DIRECTIONS.iter().find(|d| fits(d.0, &toks).is_some())?;
        out.extend_from_slice(found);
    }
    (!out.is_empty()).then_some(out)
}

pub(super) fn kind(line: &str) -> Kind {
    let bare = without_label(line);
    if let Some(known) = direction(bare) {
        return Kind::Known(known);
    }
    // "Count the stars. Write the number."
    if counted_noun(bare).is_ok() {
        return Kind::Known(vec![Direction::Count]);
    }
    if bare.is_empty() || is_title(bare) {
        Kind::Title
    } else {
        Kind::Unknown
    }
}

/// `Part 2: Add.` and `Directions: Add.` give `Add.`
pub(super) fn without_label(line: &str) -> &str {
    let Some((label, rest)) = line.split_once(':') else {
        return line;
    };
    let first = tokens(label);
    let named = matches!(first.first(), Some(Tok::Word(w))
        if matches!(w.as_str(), "part" | "section" | "directions" | "direction" | "instructions"));
    if named && first.len() <= 2 {
        rest.trim()
    } else {
        line
    }
}

/// A short line that tells nobody to do anything: three words at most, or every word with a
/// capital letter and no full stop. Two titles may stand beside each other.
pub(super) fn is_title(line: &str) -> bool {
    const SMALL: [&str; 14] = [
        "of", "the", "a", "an", "and", "in", "to", "is", "for", "with", "by", "on", "at", "from",
    ];
    let title = |part: &str| {
        let words: Vec<&str> = part.split_whitespace().collect();
        let capital = words.iter().all(|w| {
            let w = w.trim_start_matches(['(', '"']);
            SMALL.contains(&w) || !w.starts_with(char::is_lowercase)
        });
        let sentence = part.ends_with(['.', ':']) || part.contains(". ");
        !is_task(part)
            && (words.len() <= 3 && (!part.ends_with('.') || part.ends_with(".."))
                || words.len() <= 14 && capital && !sentence)
    };
    !line.contains(['_', '=']) && segments(line).all(title)
}

/// Whether `card` is the kind of question that the directions above it ask for.
pub(super) fn fits_under(directions: &[Direction], card: &Card) -> bool {
    let (choice, many) = match &card.task {
        Task::Choose { many, .. } => (true, *many),
        _ => (false, false),
    };
    let one_of =
        |yes: &str| matches!(&card.task, Task::Choose { options, .. } if options[0] == yes);
    let sum = card.answer.is_some() && card.show.contains('=');
    let plus = card.show.contains('+');
    let mut asking = directions
        .iter()
        .filter(|d| !matches!(d, Direction::Any | Direction::Read))
        .peekable();
    // "Circle the correct answer. Circle all that apply."
    if [Direction::One, Direction::All]
        .iter()
        .all(|d| directions.contains(d))
    {
        return false;
    }
    asking.peek().is_none()
        || asking.any(|d| match d {
            Direction::Any | Direction::Read => true,
            Direction::Solve | Direction::Missing => matches!(card.task, Task::Number { .. }),
            Direction::Add => sum && plus,
            Direction::Subtract => sum && !plus,
            Direction::Count => card.answer.is_some(),
            Direction::One => choice && !many,
            Direction::All => choice,
            Direction::YesNo => one_of("Yes"),
            Direction::TrueFalse => one_of("True"),
        })
}

/// Parts of a line with two spaces or more between them.
pub(super) fn segments(line: &str) -> impl Iterator<Item = &str> {
    line.split("  ").map(str::trim).filter(|s| !s.is_empty())
}

/// What is left after places for a name, a date or a score at the start of `line`.
///
/// `Name: ____  Date: ____` leaves nothing. `Name ___ three animals` is a question, so it stays.
pub(super) fn without_fields(line: &str) -> &str {
    const FIELDS: [&str; 13] = [
        "parent signature",
        "my name",
        "name",
        "date",
        "class",
        "teacher",
        "grade",
        "score",
        "period",
        "number",
        "nombre",
        "fecha",
        "room",
    ];
    let mut rest = line.trim();
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(field) = FIELDS.iter().find(|f| lower.starts_with(**f)) else {
            break;
        };
        let after = rest[field.len()..].trim_start_matches([' ', '/']);
        let value = after.strip_prefix(':').unwrap_or(after).trim_start();
        let blank = value.trim_start_matches('_');
        // "Names of animals" and "Number 3" are no places to fill in.
        if value.len() == after.len() && blank.len() == value.len() {
            let more = after.to_ascii_lowercase();
            if after.len() < rest[field.len()..].len() && FIELDS.iter().any(|f| more.starts_with(f))
            {
                rest = after;
                continue;
            }
            break;
        }
        rest = blank
            .trim_start_matches([' ', '/'])
            .trim_start_matches(|c: char| *field == "score" && c.is_ascii_digit())
            .trim_start();
    }
    if rest.starts_with(char::is_lowercase) {
        return line.trim();
    }
    rest
}
