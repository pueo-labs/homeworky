//! What a line that is no question does to the questions around it.
//!
//! A line is a direction from [`direction`], a title, or not understood. A title is only shown to
//! the grown-up. A line that is not understood keeps the questions under it from the child until
//! the grown-up has looked.

use super::forms::{
    Tok, counted_noun, fits, is_for_hands, is_plural, is_task, shows_more, sign_row, tokens,
    without_answer_space,
};
use super::hear::{number_value, words};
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
    (
        "you~ may|can~ use your|a|the~ counters|fingers|cubes|blocks|number~ line~ if|when you need help|it|them|to",
        &[Direction::Any],
    ),
    (
        "explain|tell|show ( to )~ someone|a|your friend|partner|family~ ( at home )~ how you found|got|solved your|the|each answer|answers|problem|problems",
        &[Direction::Any],
    ),
    (
        "show your work|thinking ( with|using pictures|numbers|words|drawings ,~ or|and|numbers~ pictures|numbers|words|drawings~ )~ ( on the back )~",
        &[Direction::Any],
    ),
    (
        "check your work ( with a|your friend|partner|teacher )~",
        &[Direction::Any],
    ),
    (
        "read each|every|the sentence|question|problem|word|words ( carefully )~",
        &[Direction::Any],
    ),
    ("turn the page over~ ( for more )~", &[Direction::Any]),
    (
        "then~ answer the|these|each|all questions|question about the|this story|passage|poem",
        &[Direction::Read],
    ),
    (
        "then~ answer the|these|each|all questions|question in complete|full sentences",
        &[Direction::Any],
    ),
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
    ("write|find the answer|answers", &[Direction::Any]),
    ("write|find the total", &[Direction::Solve]),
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
        "write|find|fill in~ the missing number|numbers|part|parts|addend|addends",
        &[Direction::Missing],
    ),
    (
        "count|skip by|count ( by )~ ones|twos|threes|fours|fives|tens",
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
        "circle|choose|pick|mark|tick|check|write the best|right|correct word to|that complete|completes|finish|finishes|fits each|every|the sentence|blank",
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
    (
        "write|circle t if the|it sentence|statement~ is true",
        &[Direction::TrueFalse],
    ),
    (
        "write|circle f if the|it sentence|statement~ is false",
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

/// "Circle the two words that rhyme in each row." says of one row: "... that rhyme."
pub(super) fn for_one_row(line: &str) -> String {
    let bare = line.trim_end_matches('.');
    match bare
        .strip_suffix(" in each row")
        .or_else(|| bare.strip_suffix(" in each line"))
    {
        Some(rest) => format!("{rest}."),
        None => line.to_owned(),
    }
}

/// A short line that tells nobody to do anything: three words at most, or every word with a
/// capital letter and no full stop. Two titles may stand beside each other.
pub(super) fn is_title(line: &str) -> bool {
    const SMALL: [&str; 14] = [
        "of", "the", "a", "an", "and", "in", "to", "is", "for", "with", "by", "on", "at", "from",
    ];
    // "Mrs. Lee" is a name, and "Do Only Even Numbers" is an order.
    const ORDERS: [&str; 4] = ["only", "not", "dont", "instead"];
    if line.contains(['_', '=']) || sign_row(line).is_some() {
        return false;
    }
    let all = words(line);
    let order = match &all[..] {
        [first, second, ..] if first == "skip" => !second.starts_with("count"),
        [first, ..] if first == "do" => true,
        _ => all.iter().any(|w| ORDERS.contains(&w.as_str())),
    };
    if order && !line.ends_with('?') {
        return false;
    }
    let mut line = line.to_owned();
    for name in ["Mr.", "Mrs.", "Ms.", "Dr."] {
        line = line.replace(name, name.trim_end_matches('.'));
    }
    let title = |part: &str| {
        let words: Vec<&str> = part.split_whitespace().collect();
        let capital = words.iter().all(|w| {
            let w = w.trim_start_matches(['(', '"']);
            SMALL.contains(&w) || !w.starts_with(char::is_lowercase)
        });
        let sentence = part.ends_with(['.', ':']) || part.contains(". ");
        (!is_task(part) || fits("color words", &tokens(part)).is_some())
            && (words.len() <= 3 && (!part.ends_with('.') || part.ends_with(".."))
                || words.len() <= 14 && capital && !sentence)
    };
    segments(&line).all(title)
}

/// A last line that gives something to draw of its own, such as "Draw a picture to show 3 + 5."
pub(super) fn is_own_task(line: &str) -> bool {
    // "Draw a line under the biggest answer" and "Color each sum" are about the questions.
    const BACK: [&str; 18] = [
        "answer",
        "answers",
        "question",
        "questions",
        "problem",
        "problems",
        "number",
        "numbers",
        "sum",
        "sums",
        "each",
        "every",
        "all",
        "them",
        "it",
        "line",
        "circle",
        "ring",
    ];
    let all = words(line);
    let start = tokens(&all[..all.len().min(3)].join(" "));
    sentences(line).len() == 1
        && (fits("draw a|an|your {x}", &start).is_some()
            || fits("draw|color the {x}", &start).is_some() && line.contains("on the back"))
        && !all.iter().any(|w| BACK.contains(&w.as_str()))
}

const ASKS: [&str; 15] = [
    "find", "solve", "work", "answer", "complete", "write", "read", "use", "show", "fill",
    "figure", "finish", "look", "add", "subtract",
];

/// Whether every sentence tells to answer, and none needs the paper, a pencil or more writing.
fn is_answered(line: &str) -> bool {
    let all = words(line);
    let calm = |w: &String| {
        number_value(w).is_none()
            && !is_for_hands(w)
            && !shows_more(w)
            && !matches!(w.as_str(), "only" | "skip" | "story" | "order")
    };
    let longer = all.iter().any(|w| w.starts_with("sentence"));
    (!longer || line.contains("number sentence"))
        && all.iter().all(calm)
        && sentences(line).iter().all(|s| {
            let first = words(s).into_iter().next().unwrap_or_default();
            ASKS.contains(&first.as_str())
        })
}

/// What a child hears in front of a clue with choices: "Write the name of the helper." with
/// "I put out fires."
pub(super) fn in_front(line: &str) -> Option<String> {
    is_answered(line).then(|| line.replace("Write ", "Tap "))
}

/// Whether a direction that is not understood only asks for the answer in other words, such as
/// "Find each sum." or "Solve. Use the space to show how you got it." The grown-up sees it with
/// the question. Anything that could ask for another answer is not one of these.
pub(super) fn only_asks(line: &str, question: &str) -> bool {
    const CHANGES: [&str; 45] = [
        "more",
        "less",
        "fewer",
        "than",
        "bigger",
        "smaller",
        "greater",
        "larger",
        "plus",
        "minus",
        "times",
        "double",
        "half",
        "twice",
        "opposite",
        "backward",
        "backwards",
        "reverse",
        "even",
        "odd",
        "not",
        "dont",
        "doesnt",
        "isnt",
        "except",
        "instead",
        "other",
        "last",
        "first",
        "next",
        "before",
        "after",
        "if",
        "unless",
        "until",
        "into",
        "without",
        "wrong",
        "round",
        "nearest",
        "digit",
        "digits",
        "means",
        "fact",
        "facts",
    ];
    let all = words(line);
    let has = |w: &str| all.iter().any(|a| a == w);
    let calm = |w: &String| !CHANGES.contains(&w.as_str()) && !w.ends_with("est");
    // "Find each sum." above "5 - 2"
    let (sum, rest) = (
        has("sum") || has("sums") || has("add"),
        has("difference") || has("subtract"),
    );
    let agrees =
        sum == rest || !(sum && question.contains(" - ") || rest && question.contains(" + "));
    agrees && is_answered(line) && all.iter().all(calm)
}

/// Whether `text` has words about the sheet itself, and not about the world.
pub(super) fn is_about_the_sheet(text: &str) -> bool {
    const SHEET: [&str; 40] = [
        "answer",
        "answers",
        "question",
        "questions",
        "problem",
        "problems",
        "number",
        "numbers",
        "sum",
        "sums",
        "sign",
        "plus",
        "minus",
        "word",
        "words",
        "sentence",
        "sentences",
        "picture",
        "pictures",
        "page",
        "each",
        "every",
        "only",
        "not",
        "dont",
        "instead",
        "opposite",
        "you",
        "your",
        "one",
        "ones",
        "wrong",
        "right",
        "correct",
        "true",
        "false",
        "means",
        "yes",
        "no",
        "today",
    ];
    words(text).iter().any(|w| SHEET.contains(&w.as_str()))
}

/// Whether a line that is not understood only tells a fact, such as "A noun is a person, place
/// or thing." It is no proof, so the grown-up sees it beside the questions.
pub(super) fn is_fact(line: &str) -> bool {
    const START: [&str; 9] = [
        "a", "an", "the", "some", "all", "most", "we", "they", "people",
    ];
    sentences(line).iter().all(|s| {
        let all = words(s);
        let [first, second, _, ..] = &all[..] else {
            return false;
        };
        let is = |list: &[&str], w: &String| list.contains(&w.as_str());
        s.ends_with('.')
            && !is_task(s)
            && !s.contains(['=', '_', ':'])
            && !s.contains(|c: char| c.is_ascii_digit())
            && !is_about_the_sheet(s)
            && (is(&START, first)
                || is_plural(first)
                || first.ends_with("ing") && is_plural(second))
    })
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
