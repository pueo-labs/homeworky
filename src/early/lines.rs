//! What a line that is no question does to the questions around it.
//!
//! A line may sit on a page for the child only when it is understood: a direction from
//! [`direction`], or a heading from [`is_heading`] that changes nothing. There is no list of
//! dangerous words here. A line that fits nothing below is unknown, and the questions near it
//! wait for the grown-up.

use super::forms::{Tok, fits, fits_any, listed, tokens, without_answer_space};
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
    (
        "( you may|can )~ use a|the|your number line|chart ( if you need help|to help you )~",
        &[Direction::Any],
    ),
    (
        "read|listen to~ the|this short~ story|passage|poem ( and|then answer the {n}~ question|questions below~ )~",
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
    ("count ( them|these )~", &[Direction::Count]),
    (
        "count the objects|things|shapes|pictures ( and|then write the number|answer )~",
        &[Direction::Count],
    ),
    (
        "count ( the objects|things|shapes|pictures )~ and write how many ( there are )~",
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
        "circle|choose|pick|mark|tick|check the answer",
        &[Direction::One],
    ),
    (
        "circle|choose|pick|mark|tick|check one answer|word~ ( for each question )~",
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
    ("yes or no ?~", &[Direction::YesNo]),
    (
        "circle|choose|write|say|answer|tick|mark true or|and false ( for each sentence )~",
        &[Direction::TrueFalse],
    ),
    ("true or false ?~", &[Direction::TrueFalse]),
    (
        "write|circle t for true or|and f for false",
        &[Direction::TrueFalse],
    ),
    (
        "write|circle t if it is true or|and f if it is false",
        &[Direction::TrueFalse],
    ),
];

/// What a whole line tells the child to do. `None` when any part of it is not understood.
pub(super) fn direction(line: &str) -> Option<Vec<Direction>> {
    let mut out = Vec::new();
    for part in segments(line) {
        for sentence in sentences(part) {
            let mut toks = tokens(&sentence);
            without_answer_space(&mut toks);
            if toks.is_empty() {
                continue;
            }
            let (_, found) = DIRECTIONS.iter().find(|d| fits(d.0, &toks).is_some())?;
            out.extend_from_slice(found);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// `card` as the directions above it want it, or `None` when they do not belong together.
pub(super) fn under(directions: &[Direction], card: &Card) -> Option<Card> {
    let one_of = |yes: &str| {
        matches!(&card.task, Task::Choose { options, .. }
            if options.len() == 2 && options[0] == yes)
    };
    let yes_no = one_of("Yes");
    let true_false = one_of("True");
    let choice = matches!(card.task, Task::Choose { .. }) && !yes_no && !true_false;
    let many = matches!(card.task, Task::Choose { many: true, .. });
    let sum = card.answer.is_some() && card.show.contains('=');
    let plus = card.show.contains('+');
    let number = matches!(card.task, Task::Number { .. });
    // "Do your best." asks for nothing that another direction could not forbid.
    let mut asking = directions
        .iter()
        .filter(|d| !matches!(d, Direction::Any | Direction::Read))
        .peekable();
    let fine = asking.peek().is_none()
        || asking.any(|d| match d {
            Direction::Any | Direction::Read => true,
            Direction::Solve => number,
            Direction::Add => sum && plus,
            Direction::Subtract => sum && !plus,
            Direction::Missing => sum && !card.show.ends_with('?'),
            Direction::Count => card.answer.is_some(),
            Direction::One => !many && (choice || yes_no || true_false),
            Direction::All => choice,
            Direction::YesNo => yes_no,
            Direction::TrueFalse => true_false,
        });
    let (one, all) = (
        directions.contains(&Direction::One),
        directions.contains(&Direction::All),
    );
    if !fine || one && (many || all) {
        return None;
    }
    let mut card = card.clone();
    if let Task::Choose { many, .. } = &mut card.task
        && all
        && choice
        && !*many
    {
        *many = true;
        card.show.push_str(" Tap all the right ones.");
        card.say.push_str(" Tap all the right ones.");
    }
    Some(card)
}

/// Parts of a line with two spaces or more between them.
pub(super) fn segments(line: &str) -> impl Iterator<Item = &str> {
    line.split("  ").map(str::trim).filter(|s| !s.is_empty())
}

/// A title, the name of a part, a date or another line that changes no question.
pub(super) fn is_heading(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty()
        && (heading(line) || {
            let mut parts = segments(line).peekable();
            parts.peek().is_some_and(|first| *first != line) && parts.all(heading)
        })
}

fn heading(text: &str) -> bool {
    const LABELS: [&str; 11] = [
        "title", "course", "subject", "level", "grade", "class", "teacher", "school", "due",
        "due date", "date",
    ];
    let rest = without_fields(text);
    if rest.is_empty() || is_title(rest) || is_person(rest) || is_date(rest) || is_footer(rest) {
        return true;
    }
    if let Some((label, value)) = rest.split_once(':') {
        let label = label.trim().to_lowercase();
        let value = value.trim();
        return (LABELS.contains(&label.as_str()) || is_part(&label) || is_title(&label))
            && (value.is_empty() || heading(value));
    }
    is_part(rest)
}

/// `Part 2`, `Section B`.
pub(super) fn is_part(text: &str) -> bool {
    let toks = tokens(text);
    match &toks[..] {
        [Tok::Word(w), rest @ ..] if matches!(w.as_str(), "part" | "section") => match rest {
            [Tok::Num(_)] | [Tok::Num(_), Tok::Mark('.')] => true,
            [Tok::Word(letter)] | [Tok::Word(letter), Tok::Mark('.')] => {
                letter.chars().count() == 1
                    || matches!(
                        letter.as_str(),
                        "one" | "two" | "three" | "four" | "ii" | "iii"
                    )
            }
            _ => false,
        },
        _ => false,
    }
}

/// What is left after places for a name, a date or a score at the start of `text`.
///
/// `Name: ____  Date: ____` leaves nothing. `Name ___ three animals` is a question, so it is
/// returned whole.
pub(super) fn without_fields(text: &str) -> &str {
    const FIELDS: [&str; 15] = [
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
        "time",
        "title",
        "room",
    ];
    let mut rest = text.trim();
    let mut any = false;
    for _ in 0..12 {
        let lower = rest.to_ascii_lowercase();
        let Some(field) = FIELDS.iter().find(|f| lower.starts_with(**f)) else {
            break;
        };
        let after = &rest[field.len()..];
        // "Names of animals" starts with no label.
        if after.starts_with(char::is_alphanumeric) {
            break;
        }
        let value = after.trim_start_matches([' ', '/']);
        // "Name / Nombre: ____"
        if value.len() < after.len() && FIELDS.iter().any(|f| value.to_lowercase().starts_with(f)) {
            rest = value;
            any = true;
            continue;
        }
        let (colon, value) = match value.strip_prefix(':') {
            Some(value) => (true, value.trim_start()),
            None => (false, value),
        };
        let blank = value.trim_start_matches('_');
        let mut left = blank.trim_start();
        if blank.len() == value.len() {
            let next = left.to_ascii_lowercase();
            // "Name: Date: First Grade Math"
            let another = left.is_empty() || FIELDS.iter().any(|f| next.starts_with(f));
            if !colon || !another && !is_title(left) {
                break;
            }
        } else if *field == "score"
            && let Some(most) = left.strip_prefix('/')
        {
            left = most
                .trim_start()
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start();
        }
        any = true;
        rest = left;
    }
    if any && !rest.is_empty() && !is_title(rest) && !is_date(rest) && !is_person(rest) {
        return text.trim();
    }
    rest
}

/// Whether `text` is nothing but places for a name, a date and so on.
pub(super) fn only_fields(text: &str) -> bool {
    !text.trim().is_empty() && without_fields(text).is_empty()
}

/// Subjects and topics. None of them tells what to do.
const TOPICS: &str = "\
    math maths mathematics reading comprehension writing science language arts art social \
    studies phonics spelling grammar homework worksheet worksheets practice review quiz test \
    page class classwork morning work warm-up daily weekly mixed fun time money my our first \
    second grade kindergarten addition subtraction adding subtracting counting sorting \
    comparing measurement measuring numbers number facts sums sentences story stories \
    problems problem word words sight letter letters shapes colors animals animal pets \
    plants plant weather seasons farm ocean space food foods healthy body community helpers \
    living nonliving non-living things bees trees insects readiness questions question \
    activities skills place value two-digit one-digit watchers math-facts center foundations \
    winter spring summer fall autumn exit ticket slip fruit fruits vegetables safety station";

/// Small words in a title.
const GLUE: &str = "\
    and the a of in for with at all about";

/// Words with a number after them, such as "Week 3".
const BEFORE_NUMBER: &str = "\
    within grade week unit lesson page day chapter level room set to part";

/// Days of the week.
const DAYS: &str = "\
    monday tuesday wednesday thursday friday saturday sunday";

/// A title made of the names of subjects and topics only. Words that tell what to do, such as
/// "opposites" or "add 10", are not among them.
pub(super) fn is_title(text: &str) -> bool {
    let toks = tokens(text);
    let mut topics = 0;
    for (i, tok) in toks.iter().enumerate() {
        let fine = match tok {
            Tok::Word(w) => {
                let topic = listed(TOPICS, w.as_str()) || listed(DAYS, w.as_str());
                topics += usize::from(topic);
                // "Letter Mm"
                let letter = i > 0
                    && toks[i - 1] == Tok::Word("letter".into())
                    && w.len() <= 2
                    && w.bytes().all(|b| b == w.as_bytes()[0]);
                let leads = listed(BEFORE_NUMBER, w.as_str())
                    && matches!(toks.get(i + 1), Some(Tok::Num(_)));
                topics += usize::from(leads);
                topic || letter || leads || listed(GLUE, w.as_str())
            }
            Tok::Num(_) => {
                i > 0 && matches!(&toks[i - 1], Tok::Word(w) if listed(BEFORE_NUMBER, w.as_str()))
            }
            Tok::Mark(mark) => matches!(mark, ',' | '.' | '-' | '&' | '(' | ')' | '!'),
            Tok::Blank => false,
        };
        if !fine {
            return false;
        }
    }
    topics > 0 && toks.len() <= 14
}

fn is_person(text: &str) -> bool {
    let toks = tokens(text);
    matches!(&toks[..], [Tok::Word(title), rest @ ..]
        if matches!(title.as_str(), "mr" | "mrs" | "ms" | "miss")
            && matches!(rest, [Tok::Word(_)] | [Tok::Mark('.'), Tok::Word(_)]))
}

/// Words in a date.
const PARTS: &str = "\
    due on by monday tuesday wednesday thursday friday saturday sunday january february \
    march april may june july august september october november december today tomorrow";

fn is_date(text: &str) -> bool {
    let toks = tokens(text);
    let mut words = 0;
    toks.iter().all(|t| match t {
        Tok::Word(w) => {
            words += 1;
            listed(PARTS, w.as_str())
        }
        Tok::Num(_) | Tok::Mark(',' | '.') => true,
        _ => false,
    }) && words > 0
}

/// `Page 1 of 2`, or a line about who made the page.
fn is_footer(text: &str) -> bool {
    let toks = tokens(text);
    fits_any(&["page {n} ( of {m} )~", "{n} of {m}"], &toks).is_some()
        || fits(
            "\u{a9} {n}~ {x}~ {x}~ {x}~ press|publishing|inc|worksheets",
            &toks,
        )
        .is_some()
}
