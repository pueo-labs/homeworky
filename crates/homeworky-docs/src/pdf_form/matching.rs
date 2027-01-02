//! Decides which answer belongs to which question, field or choice.
//!
//! Everything here prefers "not sure" over a guess: an answer in the wrong place is worse than
//! one on an answer page.

/// Lowercase text without spaces or blank lines, for comparing a question with its copy.
pub(super) fn compact(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '_' | '\u{2026}'))
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            c => c,
        })
        .collect()
}

/// Whether two compacted question texts are the same question, allowing one to be cut short.
pub(super) fn same_question(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short == long || (short.chars().count() >= 4 && long.starts_with(short))
}

/// A question number at the start of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Label {
    pub(super) number: u32,
    /// The letter in `2a.`
    pub(super) part: Option<char>,
    /// Byte offset of the question text.
    pub(super) at: usize,
}

/// Reads a question number at the start of a line: `3.`, `3)`, `(3)`, `2a.`, `Question 3:`, `Q3`.
pub(super) fn question_label(line: &str) -> Option<Label> {
    let lower = line.to_ascii_lowercase();
    let mut at = lower.len() - lower.trim_start().len();
    let mut worded = false;
    for word in ["question", "problem", "exercise", "task", "no.", "q", "#"] {
        if lower[at..].starts_with(word) {
            at += word.len();
            at += lower[at..].len() - lower[at..].trim_start().len();
            worded = true;
            break;
        }
    }
    let open = lower[at..].starts_with('(');
    at += usize::from(open);
    let digits = lower[at..].bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 3 {
        return None;
    }
    let number = lower[at..at + digits].parse().ok()?;
    at += digits;
    let mut part = None;
    let mut chars = lower[at..].chars();
    if let (Some(letter @ 'a'..='h'), Some(')' | '.' | ':')) = (chars.next(), chars.next()) {
        part = Some(letter);
        at += 1;
    }
    let rest = &lower[at..];
    match rest.chars().next() {
        Some(')') => at += 1,
        Some('.' | ':') if !open && !rest[1..].starts_with(|c: char| c.is_ascii_digit()) => at += 1,
        None if worded && !open => {}
        Some(c) if worded && !open && c.is_whitespace() => {}
        _ => return None,
    }
    at += line[at..].len() - line[at..].trim_start().len();
    Some(Label { number, part, at })
}

/// Splits a field name into lowercase words and numbers: `studentName_2` is `student name 2`.
fn tokens(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut last: Option<char> = None;
    for ch in name.chars() {
        let joined = last.is_some_and(|l| {
            (l.is_numeric() && ch.is_numeric())
                || (l.is_alphabetic()
                    && ch.is_alphabetic()
                    && !(l.is_lowercase() && ch.is_uppercase()))
        });
        if ch.is_alphanumeric() {
            if let Some(word) = out.last_mut().filter(|_| joined) {
                word.extend(ch.to_lowercase());
            } else {
                out.push(ch.to_lowercase().collect());
            }
        }
        last = Some(ch);
    }
    out
}

/// The parts of a full field name, without the `[0]` counters some programs add.
fn name_segments(name: &str) -> Vec<Vec<String>> {
    let mut plain = name.to_owned();
    while let Some(open) = plain.find('[') {
        let Some(len) = plain[open..].find(']') else {
            break;
        };
        plain.replace_range(open..=open + len, "");
    }
    plain
        .split('.')
        .map(tokens)
        .filter(|t| !t.is_empty())
        .collect()
}

fn number_word(word: &str) -> Option<u32> {
    const WORDS: [&str; 10] = [
        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    if word.len() <= 3
        && let Ok(number) = word.parse()
    {
        return Some(number);
    }
    let at = WORDS.iter().position(|w| *w == word)?;
    u32::try_from(at + 1).ok()
}

/// The question number, and part letter, in a field name such as `q3`, `Answer_3`, `q1.a` or
/// `3`. Names like `Text3` say nothing about the question, so they give `None`.
pub(super) fn number_in_name(name: &str) -> Option<(u32, Option<char>)> {
    const QUESTION: [&str; 16] = [
        "q",
        "question",
        "a",
        "ans",
        "answer",
        "problem",
        "prob",
        "item",
        "task",
        "t",
        "no",
        "num",
        "number",
        "response",
        "questions",
        "answers",
    ];
    const FILLER: [&str; 8] = [
        "box", "field", "text", "blank", "line", "input", "value", "entry",
    ];
    let letter = |word: &String| {
        let mut chars = word.chars();
        match (chars.next(), chars.next()) {
            (Some(c @ 'a'..='h'), None) => Some(c),
            _ => None,
        }
    };
    let segments = name_segments(name);
    let mut child = None;
    for (index, words) in segments.iter().enumerate().rev() {
        if let [only] = words.as_slice()
            && index > 0
            && let Some(part) = letter(only)
        {
            child = Some(part);
            continue;
        }
        let asked = index > 0
            && segments[index - 1]
                .last()
                .is_some_and(|w| QUESTION.contains(&w.as_str()));
        if (segments.len() == 1 || asked)
            && let Some(number) = number_word(&words[0])
            && words.len() <= 2
        {
            return Some((number, words.get(1).and_then(letter).or(child)));
        }
        for (at, word) in words.iter().enumerate() {
            if !QUESTION.contains(&word.as_str()) {
                continue;
            }
            let mut next = words[at + 1..]
                .iter()
                .skip_while(|w| FILLER.contains(&w.as_str()));
            if let Some(number) = next.next().and_then(|w| number_word(w)) {
                return Some((number, next.next().and_then(letter).or(child)));
            }
            // `3_answer`
            if let Some(number) = at.checked_sub(1).and_then(|i| number_word(&words[i])) {
                return Some((number, child));
            }
        }
        child = None;
    }
    None
}

const OTHER_PEOPLE: [&str; 15] = [
    "teacher",
    "teachers",
    "parent",
    "parents",
    "guardian",
    "guardians",
    "tutor",
    "partner",
    "witness",
    "doctor",
    "emergency",
    "contact",
    "office",
    "friend",
    "instructor",
];
const NOT_ANSWERS: [&str; 28] = [
    "correct",
    "earned",
    "punkte",
    "punkt",
    "pkt",
    "pkte",
    "score",
    "points",
    "point",
    "pts",
    "pt",
    "marks",
    "mark",
    "grade",
    "graded",
    "comments",
    "comment",
    "feedback",
    "initials",
    "initial",
    "signature",
    "signed",
    "due",
    "corrected",
    "checked",
    "remarks",
    "received",
    "late",
];

/// Whether a text speaks of someone other than the student.
pub(super) fn is_other_person(text: &str) -> bool {
    tokens(text)
        .iter()
        .any(|w| OTHER_PEOPLE.contains(&w.as_str()))
}

/// Whether a short printed label marks a place that is not for an answer, such as a score.
pub(super) fn is_foreign(text: &str) -> bool {
    let words = tokens(text);
    let known =
        |w: &String| OTHER_PEOPLE.contains(&w.as_str()) || NOT_ANSWERS.contains(&w.as_str());
    (words.len() <= 6 && words.iter().any(known)) || words.last().is_some_and(known)
}

/// Whether the text after a blank says that a score goes there: `out of 4`, `of 2 correct`.
pub(super) fn is_score_note(text: &str) -> bool {
    let words = tokens(text);
    let word = |at: usize| words.get(at).map(String::as_str);
    let number = |at: usize| word(at).is_some_and(|w| w.parse::<u32>().is_ok());
    (word(0) == Some("out") && word(1) == Some("of"))
        || (matches!(word(0), Some("of" | "von" | "sur" | "de")) && number(1))
}

/// Whether a question asks for something to be drawn or marked and not written.
pub(super) fn asks_for_drawing(question: &str) -> bool {
    const VERBS: [&str; 18] = [
        "mark",
        "place",
        "draw",
        "sketch",
        "shade",
        "color",
        "colour",
        "trace",
        "plot",
        "graph",
        "label",
        "circle",
        "underline",
        "illustrate",
        "connect",
        "highlight",
        "cross",
        "cut",
    ];
    question
        .split(['.', '?', '!', ':', ')', '\n'])
        .filter_map(|sentence| {
            tokens(sentence)
                .into_iter()
                .find(|w| number_word(w).is_none())
        })
        .any(|first| VERBS.contains(&first.as_str()))
}

/// Whether a question is about a figure, so that an empty outline near it could be that figure.
pub(super) fn is_about_a_figure(question: &str) -> bool {
    const FIGURES: [&str; 42] = [
        "line",
        "lines",
        "timeline",
        "ruler",
        "measure",
        "long",
        "length",
        "segment",
        "area",
        "perimeter",
        "angle",
        "arrow",
        "axis",
        "scale",
        "wide",
        "width",
        "rectangle",
        "rectangles",
        "square",
        "squares",
        "triangle",
        "circle",
        "diagram",
        "figure",
        "figures",
        "picture",
        "image",
        "shape",
        "shapes",
        "bar",
        "bars",
        "graph",
        "grid",
        "chart",
        "map",
        "polygon",
        "cube",
        "rectangular",
        "quadrilateral",
        "drawing",
        "rechteck",
        "quadrat",
    ];
    tokens(question)
        .iter()
        .any(|w| FIGURES.contains(&w.as_str()))
}

/// Whether a field's name says that it is not for an answer.
pub(super) fn is_foreign_name(name: &str) -> bool {
    let segments = name_segments(name);
    let Some((last, parents)) = segments.split_last() else {
        return false;
    };
    let known = |w: &String| {
        OTHER_PEOPLE.contains(&w.as_str())
            || NOT_ANSWERS.contains(&w.as_str())
            || matches!(w.as_str(), "total" | "bonus")
    };
    last.iter().any(known)
        || parents
            .iter()
            .flatten()
            .any(|w| OTHER_PEOPLE.contains(&w.as_str()))
}

/// Whether a printed label only says that the answer goes here.
pub(super) fn is_answer_word(text: &str) -> bool {
    matches!(
        compact(text).trim_end_matches([':', '=']),
        "answer"
            | "answers"
            | "youranswer"
            | "ans"
            | "a"
            | "response"
            | "explain"
            | "explanation"
            | "explainyouranswer"
            | "why"
            | "because"
            | "reason"
            | "work"
            | "showyourwork"
            | "solution"
            | "writeyouranswer"
            | "writeyouranswerhere"
            | "respuesta"
            | "respuestas"
            | "r\u{e9}ponse"
            | "antwort"
    )
}

/// A header line every worksheet has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Header {
    Name,
    Date,
}

/// Recognizes a printed label that asks for the student's name or the date.
pub(super) fn header_label(text: &str) -> Option<Header> {
    if text.chars().any(char::is_numeric) {
        return None;
    }
    let plain: String = text
        .chars()
        .filter(|c| c.is_alphabetic())
        .flat_map(char::to_lowercase)
        .collect();
    match plain.as_str() {
        "name" | "studentname" | "yourname" | "enteryourname" | "myname" | "fullname"
        | "student" | "studentsname" | "nameofstudent" | "nombre" | "nom" => Some(Header::Name),
        "date" | "todaysdate" | "fecha" | "datum" | "enterdate" | "enterthedate" => {
            Some(Header::Date)
        }
        _ => None,
    }
}

/// Whether a printed label is one that page headers have, such as `Class:` or `Score: / 20`.
pub(super) fn is_header_word(text: &str) -> bool {
    const WORDS: [&str; 52] = [
        "name",
        "names",
        "nombre",
        "nom",
        "vorname",
        "nachname",
        "nome",
        "date",
        "datum",
        "fecha",
        "data",
        "class",
        "klasse",
        "clase",
        "classe",
        "period",
        "hour",
        "block",
        "section",
        "grade",
        "grado",
        "level",
        "score",
        "points",
        "marks",
        "note",
        "nota",
        "punkte",
        "puntos",
        "teacher",
        "maestro",
        "profesor",
        "lehrer",
        "professeur",
        "school",
        "escuela",
        "schule",
        "subject",
        "course",
        "room",
        "student",
        "group",
        "team",
        "table",
        "seat",
        "id",
        "number",
        "no",
        "due",
        "parent",
        "signature",
        "initials",
    ];
    let words = tokens(text);
    words.len() <= 6
        && (words.iter().all(|w| w.chars().all(char::is_numeric))
            || words.iter().any(|w| WORDS.contains(&w.as_str()))
            || is_score_note(text)
            || header_label(text).is_some())
}

/// Whether a field name is that of a name or date line, also a second one such as `Name_2`.
pub(super) fn looks_like_header(name: &str) -> bool {
    header_in_name(name).is_some()
}

fn header_in_name(name: &str) -> Option<(Header, bool)> {
    let segments = name_segments(name);
    let words = segments.last()?;
    let text: Vec<&str> = words
        .iter()
        .filter(|w| number_word(w).is_none())
        .map(String::as_str)
        .collect();
    let counted = words
        .iter()
        .filter_map(|w| number_word(w))
        .any(|number| number > 1);
    header_label(&text.concat()).map(|header| (header, counted))
}

/// Whether nothing in a field's name speaks against a printed name or date label.
pub(super) fn name_allows_header(name: &str, tooltip: &str, header: Header) -> bool {
    let named = match header_in_name(name) {
        Some((found, counted)) => found == header && !counted,
        None => number_in_name(name).is_none(),
    };
    named
        && !is_foreign_name(name)
        && !is_foreign(tooltip)
        && question_label(tooltip).is_none()
        && header_label(tooltip).is_none_or(|found| found == header)
}

/// The number of a printed question, with the letter in `2a.`
pub(super) type Number = (u32, Option<char>);

/// Turns drafted answers into what a person would write on the sheet. Only the number of the
/// printed question, bold marks around whole words and a repeated question are left out. What
/// the answer says is never changed. `listed` says that the draft is a numbered list.
pub(super) fn clean_answers(
    answers: &[(&str, &str)],
    numbers: &[Option<Number>],
    listed: bool,
) -> Vec<String> {
    let printed = |index: usize| numbers.get(index).copied().flatten();
    let label = |index: usize| {
        let own = u32::try_from(index + 1).ok();
        let number = printed(index).or(own.map(|n| (n, None)))?;
        without_number(answers[index].0, number)
    };
    let filled = || {
        (0..answers.len()).filter(|i| {
            let (answer, _) = answers[*i];
            // "a) 4" has the letter of its part, and says nothing about the number.
            let lettered = strip_letter(answer).0 == Some('a') && answer.contains("\nb) ");
            !answer.trim().is_empty() && !lettered && other_number(answer, printed(*i)).is_none()
        })
    };
    // One numbered answer alone could be a date such as "1. April".
    let enough = filled().count() > 1 || (listed && answers.len() > 1);
    let numbered = enough && filled().all(|i| label(i).is_some());
    answers
        .iter()
        .enumerate()
        .map(|(index, (answer, prompt))| {
            let own = label(index).filter(|_| numbered);
            let text = own.unwrap_or(answer);
            clean_answer(text, prompt)
        })
        .collect()
}

/// The question number an answer starts with, if the question it was matched with is printed
/// with another one.
pub(super) fn other_number(answer: &str, printed: Option<Number>) -> Option<u32> {
    let (number, part) = printed?;
    let answer = answer.trim_start().trim_start_matches('*');
    let own = question_label(answer)?;
    // "(5) (3) = 15" is a product.
    let product = answer.starts_with('(') && answer[own.at..].starts_with('(');
    let same = own.number == number && (own.part.is_none() || part.is_none() || own.part == part);
    (!same && !product).then_some(own.number)
}

/// The rest of an answer that starts with this question number, with or without its letter.
fn without_number(answer: &str, (number, part): Number) -> Option<&str> {
    let answer = answer.trim();
    let lettered = part.map(|letter| format!("{number}{letter}"));
    let names = [Some(number.to_string()), lettered];
    names.iter().flatten().find_map(|name| {
        ["**N.**", "**N)**", "N.", "N)"].iter().find_map(|form| {
            answer
                .strip_prefix(form.replace('N', name).as_str())
                .filter(|rest| rest.starts_with(char::is_whitespace))
                .map(str::trim)
                .filter(|rest| !rest.is_empty())
        })
    })
}

fn clean_answer(answer: &str, prompt: &str) -> String {
    let mut lines: Vec<String> = answer
        .trim()
        .lines()
        .map(|l| without_bold(l.trim_end()))
        .collect();
    let Some(first) = lines.first_mut() else {
        return String::new();
    };
    for label in ["answer:", "ans:"] {
        if let Some((head, rest)) = first.split_at_checked(label.len())
            && head.eq_ignore_ascii_case(label)
            && !rest.trim().is_empty()
        {
            *first = without_bold(rest.trim());
            break;
        }
    }
    // "3 + 4 = 7" on the blank of "3 + 4 = ____" would repeat the question.
    let question = prompt.lines().next().unwrap_or_default();
    let question = question_label(question).map_or(question, |l| &question[l.at..]);
    if let Some((stem, after)) = question.split_once("__")
        && !after.trim_start_matches('_').contains("__")
        && let Some(rest) = after_repeated(first, stem)
    {
        *first = rest;
    }
    lines.join("\n")
}

/// Removes one pair of bold marks around words. Marks that could be a power stay.
fn without_bold(line: &str) -> String {
    let parts: Vec<&str> = line.split("**").collect();
    let [before, inside, after] = parts.as_slice() else {
        return line.to_owned();
    };
    let edge = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace());
    let whole = before.is_empty() && after.is_empty();
    let words = inside.chars().filter(|c| c.is_alphabetic()).count() >= 3
        && before.chars().next_back().is_none_or(char::is_whitespace)
        && after
            .chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || matches!(c, '.' | ',' | ';' | ':' | '!' | '?'));
    if edge(inside.chars().next()) && edge(inside.chars().next_back()) && (whole || words) {
        [*before, *inside, *after].concat()
    } else {
        line.to_owned()
    }
}

/// The rest of `line` when it starts by repeating `question`, ignoring spacing and case.
fn after_repeated(line: &str, question: &str) -> Option<String> {
    let wanted = compact(question);
    if wanted.chars().count() < 4 {
        return None;
    }
    let mut left = wanted.as_str();
    for (at, ch) in line.char_indices() {
        if left.is_empty() {
            let rest = line[at..].trim();
            let whole_word = !(ch.is_alphanumeric() && wanted.ends_with(char::is_alphanumeric));
            return (whole_word && !rest.is_empty()).then(|| rest.to_owned());
        }
        left = left.strip_prefix(compact(&ch.to_string()).as_str())?;
    }
    None
}

/// Splits an answer over places that each have a label, such as `a` and `b` or `x` and `y`.
/// Every part has to carry exactly one of the labels, and every label has to be used.
pub(super) fn split_labeled(answer: &str, keys: &[String]) -> Option<Vec<String>> {
    if keys.iter().enumerate().any(|(i, k)| keys[..i].contains(k)) {
        return None;
    }
    ["\n", " | ", ";", ","].iter().find_map(|sep| {
        let parts: Vec<(String, &str)> = answer
            .split(sep)
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(labeled)
            .collect::<Option<_>>()?;
        if parts.len() != keys.len() {
            return None;
        }
        keys.iter()
            .map(|key| {
                let (_, value) = parts.iter().find(|(k, _)| k == key)?;
                Some((*value).to_owned())
            })
            .collect()
    })
}

/// Reads `a) 4`, `x = 4` or `Color: red` as a label and its value.
fn labeled(part: &str) -> Option<(String, &str)> {
    if let (Some(letter), rest) = strip_letter(part)
        && !rest.is_empty()
    {
        return Some((letter.to_string(), rest));
    }
    let (key, value) = part.split_once(['=', ':'])?;
    let (key, value) = (compact(key), value.trim());
    (!key.is_empty() && !value.is_empty()).then_some((key, value))
}

/// What to write in a place that has the label `key` printed in front of it. After `x = ` only a
/// value can follow.
pub(super) fn value_for(answer: &str, key: &str) -> Option<String> {
    let value = match labeled(answer) {
        Some((label, value)) if label == key => value,
        _ => answer,
    };
    (!is_variable(key) || !value.contains('=')).then(|| value.to_owned())
}

pub(super) fn is_variable(key: &str) -> bool {
    (1..=3).contains(&key.chars().count()) && key.chars().all(char::is_alphabetic)
}

/// Whether `text` is one value, such as `5`, `-3/4`, `60 mph` or `$30`.
fn is_value(text: &str) -> bool {
    let text = text.trim();
    let signs = [
        '=', '+', '*', '\u{d7}', '\u{f7}', '\u{b7}', ',', ';', '?', '\u{b1}',
    ];
    let words: Vec<&str> = text.split_whitespace().collect();
    let inner = text.trim_start_matches(['-', '\u{2212}']);
    !text.is_empty()
        && text.chars().count() <= 30
        && words.len() <= 4
        && !inner.contains(signs)
        && !inner.contains(" - ")
        && !inner.contains(" \u{2212} ")
        && !inner.contains(" / ")
        && !words.iter().any(|w| matches!(*w, "or" | "and" | "x"))
}

/// The last result of an answer that shows its steps. `key` is the label printed in front of the
/// place. `None` when there is more than one result, or when the end is not a plain value.
pub(super) fn final_answer(answer: &str, key: Option<&str>) -> Option<String> {
    let mut text = answer.trim().to_owned();
    for turn in [
        ", so ",
        "; so ",
        ". So ",
        ", therefore ",
        " \u{2192} ",
        " -> ",
        "; ",
    ] {
        text = text.replace(turn, "\n");
    }
    let steps: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let (last, earlier) = steps.split_last()?;
    let last = last.strip_suffix('.').unwrap_or(last);
    let sides: Vec<&str> = last.split('=').map(str::trim).collect();
    let (value, name) = match sides.as_slice() {
        [only] => {
            let lower = only.to_ascii_lowercase();
            let said = ["final answer:", "answer:", "the answer is "];
            let said = said.iter().find(|s| lower.starts_with(**s))?;
            (only[said.len()..].trim(), None)
        }
        [name, .., value] => (*value, Some(compact(name))),
        [] => return None,
    };
    // Without any steps the answer is all there is.
    if !is_value(value) || (earlier.is_empty() && sides.len() < 3) {
        return None;
    }
    let result = |line: &str| -> Option<(String, String)> {
        let (name, value) = line.split_once('=')?;
        let plain =
            !name.trim().is_empty() && name.chars().all(|c| c.is_alphabetic() || c.is_whitespace());
        (plain && is_value(value)).then(|| (compact(name), compact(value)))
    };
    // "x = 2" and "x = -2", or a check after the result: no single end.
    let mut others = earlier.iter().filter_map(|l| result(l));
    if others.any(|(n, v)| Some(&n) != name.as_ref() || v != compact(value)) {
        return None;
    }
    let named = name.as_deref().filter(|n| is_variable(n));
    match (key.filter(|k| is_variable(k)), named) {
        (Some(key), _) if name.as_deref() == Some(key) => Some(value.to_owned()),
        (Some(_), _) if name.is_some() => None,
        (None, Some(_)) => Some(format!("{} = {value}", sides[0])),
        _ => Some(value.to_owned()),
    }
}

/// Whether a question asks for the reason of its answer.
pub(super) fn asks_why(question: &str) -> bool {
    const WORDS: [&str; 12] = [
        "explain",
        "why",
        "reason",
        "reasons",
        "reasoning",
        "justify",
        "because",
        "describe",
        "defend",
        "evidence",
        "prove",
        "support",
    ];
    tokens(question).iter().any(|w| WORDS.contains(&w.as_str()))
}

/// Whether an instruction or question says that one letter is the whole answer.
pub(super) fn asks_for_a_letter(text: &str) -> bool {
    let words = tokens(text);
    let has = |word: &str| words.iter().any(|w| w == word);
    has("letter") || (has("t") && has("f")) || (has("true") && has("false"))
}

/// The letter of an answer such as `C. a dog` or `T. Sound is a wave.`, as it was written.
pub(super) fn leading_letter(answer: &str) -> Option<String> {
    let (letter, rest) = strip_letter(answer);
    let letter = letter.filter(|_| !rest.is_empty() && is_short_reason(answer))?;
    let mut all = answer.chars();
    all.find(|c| c.to_ascii_lowercase() == letter)
        .map(String::from)
}

/// Whether an instruction asks for words on the sheet to be marked or connected.
pub(super) fn asks_for_marks(instruction: &str) -> bool {
    const WORDS: [&str; 9] = [
        "underline",
        "circle",
        "highlight",
        "draw",
        "connect",
        "shade",
        "match",
        "cross",
        "trace",
    ];
    instruction
        .split(['.', '?', '!', ':', ';'])
        .any(|sentence| {
            let words = tokens(sentence);
            // "Circle your answer" comes after writing it.
            words.iter().any(|w| WORDS.contains(&w.as_str()))
                && !words
                    .iter()
                    .any(|w| matches!(w.as_str(), "answer" | "answers"))
        })
}

/// Whether a printed label asks for details of a person's life.
pub(super) fn is_about_a_life(text: &str) -> bool {
    tokens(text).iter().any(|w| {
        matches!(
            w.as_str(),
            "birth"
                | "birthday"
                | "birthdate"
                | "birthplace"
                | "born"
                | "died"
                | "death"
                | "age"
                | "occupation"
                | "nationality"
                | "famous"
        )
    })
}

/// Splits a choice label off `text`: `B) Paris` gives `b` and `Paris`.
pub(super) fn strip_letter(text: &str) -> (Option<char>, &str) {
    let text = text.trim();
    let inner = text.strip_prefix('(').unwrap_or(text);
    let mut chars = inner.chars();
    if let (Some(letter), Some(mark)) = (chars.next(), chars.next())
        && letter.is_ascii_alphabetic()
        && (mark == ')' || (inner.len() == text.len() && matches!(mark, '.' | ':')))
        && chars
            .as_str()
            .chars()
            .next()
            .is_none_or(char::is_whitespace)
    {
        return (Some(letter.to_ascii_lowercase()), chars.as_str().trim());
    }
    (None, text)
}

/// Text for comparing choices: case, spacing and a closing mark do not matter.
fn plain(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut text = joined.to_lowercase();
    for quote in ['"', '\''] {
        if text.len() > 2 && text.starts_with(quote) && text.ends_with(quote) {
            text = text[1..text.len() - 1].to_owned();
        }
    }
    let end = text.trim_end_matches(['.', ',', ';', ':']).len();
    text.truncate(end);
    // "5!" is not 5, but "Yes!" is yes.
    if text.trim_end_matches('!').ends_with(char::is_alphabetic) {
        text.truncate(text.trim_end_matches('!').len());
    }
    text
}

/// Words that start a reason after a choice.
const REASON: [&str; 16] = [
    "because", "since", "as", "so", "it", "they", "i", "we", "he", "she", "you", "the", "that",
    "this", "its", "my",
];

/// Whether `text` starts with the choice `option` and goes on to say more about it.
fn says_more(text: &str, option: &str) -> bool {
    !option.is_empty()
        && text.strip_prefix(option).is_some_and(|rest| {
            let mut chars = rest.chars();
            match chars.next() {
                Some('.') => chars.next().is_some_and(char::is_whitespace),
                // "Tree, Moss" is a list, but "Tree, because it grows" gives a reason.
                Some(',' | ';' | ':') => {
                    chars.next().is_some_and(char::is_whitespace)
                        && chars
                            .as_str()
                            .split(|c: char| !c.is_alphabetic())
                            .next()
                            .is_some_and(|w| REASON.contains(&w))
                }
                Some(' ') => {
                    let rest = chars.as_str();
                    rest.starts_with("because ")
                        || rest.starts_with("since ")
                        || rest.starts_with('(')
                        || rest.starts_with("- ")
                }
                _ => false,
            }
        })
}

/// A choice found for an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Match {
    pub(super) index: usize,
    /// The answer says more than the choice, such as a reason.
    pub(super) has_more: bool,
    /// The letter and the words of the answer both name this choice, and a short reason follows.
    pub(super) agrees: bool,
}

/// Whether what follows a choice is only a short reason for it.
fn is_short_reason(answer: &str) -> bool {
    const DOUBTS: [&str; 10] = [
        "or", "actually", "wait", "instead", "maybe", "unsure", "sure", "either", "both", "unless",
    ];
    let marked = |w: &str| {
        let w = w.trim_start_matches('(');
        let mut chars = w.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && matches!(chars.next(), Some(')' | '.'))
            && chars.next().is_none()
            && !w.starts_with(['I', 'i'])
    };
    answer.chars().count() <= 240
        && !answer.contains('\n')
        && !answer.split_whitespace().skip(1).any(marked)
        && !tokens(answer).iter().any(|w| DOUBTS.contains(&w.as_str()))
}

/// Finds the one option that `answer` names. Each option lists every text known for it.
pub(super) fn match_option(answer: &str, options: &[Vec<String>]) -> Option<Match> {
    let only = |test: &dyn Fn(&str) -> bool| -> Option<usize> {
        let mut hits = options
            .iter()
            .enumerate()
            .filter(|(_, texts)| texts.iter().any(|t| !t.trim().is_empty() && test(t)))
            .map(|(i, _)| i);
        let first = hits.next()?;
        hits.next().is_none().then_some(first)
    };
    let exact = |index| {
        Some(Match {
            index,
            has_more: false,
            agrees: false,
        })
    };
    let whole = plain(answer);
    if whole.is_empty() {
        return None;
    }
    let by_text = only(&|t| plain(t) == whole || plain(strip_letter(t).1) == whole);
    let (mut letter, mut rest) = strip_letter(answer);
    if letter.is_none() && whole.chars().count() == 1 {
        letter = whole.chars().next().filter(char::is_ascii_alphabetic);
        if letter.is_some() {
            rest = "";
        }
    }
    if let Some(index) = by_text {
        // "A" can be the letter of one choice and the text of another.
        let lettered = letter.and_then(|l| only(&|t| strip_letter(t).0 == Some(l)));
        return if lettered.is_none_or(|l| l == index) {
            exact(index)
        } else {
            None
        };
    }
    if let Some(letter) = letter {
        let by_letter = only(&|t| {
            strip_letter(t).0 == Some(letter) || plain(t).chars().eq(std::iter::once(letter))
        });
        let index = by_letter.or_else(|| {
            // T and F for True and False.
            only(&|t| {
                (letter == 't' && plain(t) == "true") || (letter == 'f' && plain(t) == "false")
            })
        })?;
        let rest = plain(rest);
        let own = |test: &dyn Fn(&str) -> bool| {
            options[index]
                .iter()
                .any(|t| test(&plain(strip_letter(t).1)))
        };
        if rest.is_empty() || own(&|t| t == rest) {
            return exact(index);
        }
        // The letter names one choice. If the words are not that choice, something is wrong.
        return own(&|t| says_more(&rest, t)).then_some(Match {
            index,
            has_more: true,
            agrees: is_short_reason(answer),
        });
    }
    only(&|t| says_more(&whole, &plain(strip_letter(t).1))).map(|index| Match {
        index,
        has_more: true,
        agrees: false,
    })
}

/// Reads a yes or no answer for a single checkbox.
pub(super) fn yes_or_no(answer: &str) -> Option<bool> {
    match plain(answer).as_str() {
        "yes" | "true" | "x" | "checked" | "check" | "\u{2713}" | "\u{2714}" | "\u{2611}" => {
            Some(true)
        }
        "no" | "false" | "unchecked" | "\u{2610}" => Some(false),
        _ => None,
    }
}

/// Finds every option named in a "check all that apply" answer. All parts must match.
pub(super) fn match_several(answer: &str, options: &[Vec<String>]) -> Option<Vec<usize>> {
    if let Some(found) = match_option(answer, options)
        && !found.has_more
    {
        return Some(vec![found.index]);
    }
    for separators in [&['\n'][..], &['\n', ';'], &['\n', ';', ',']] {
        if separators.contains(&',') && has_grouped_number(answer) {
            return None;
        }
        let parts: Vec<String> = answer
            .replace(" and ", ",")
            .split(separators)
            .map(|p| p.trim().trim_start_matches("- ").to_owned())
            .filter(|p| !p.is_empty())
            .collect();
        let found: Option<Vec<usize>> = parts
            .iter()
            .map(|part| {
                match_option(part, options)
                    .filter(|m| !m.has_more)
                    .map(|m| m.index)
            })
            .collect();
        if let Some(found) = found.filter(|f| !f.is_empty()) {
            return Some(found);
        }
    }
    None
}

/// Whether a comma sits between two digits, as in `1,000`.
fn has_grouped_number(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    chars
        .windows(3)
        .any(|w| w[1] == ',' && w[0].is_ascii_digit() && w[2].is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::{
        Header, Match, clean_answers, header_label, is_foreign, is_foreign_name, match_option,
        match_several, name_allows_header, number_in_name, question_label, split_labeled,
        yes_or_no,
    };

    fn label(line: &str) -> Option<(u32, Option<char>, usize)> {
        question_label(line).map(|l| (l.number, l.part, l.at))
    }

    fn options(labels: &[&str]) -> Vec<Vec<String>> {
        labels.iter().map(|l| vec![(*l).to_owned()]).collect()
    }

    #[test]
    fn question_labels() {
        assert_eq!(label("3. Add"), Some((3, None, 3)));
        assert_eq!(label("  (12) Add"), Some((12, None, 7)));
        assert_eq!(label("2a. Add"), Some((2, Some('a'), 4)));
        assert_eq!(label("Question 4: Why?"), Some((4, None, 12)));
        assert_eq!(label("Q7 Why?"), Some((7, None, 3)));
        assert_eq!(label("3.5 cm of rain"), None);
        assert_eq!(label("3d shapes"), None);
        assert_eq!(label("2026 was wet"), None);
        assert_eq!(label("7 + 3 = 10"), None);
        assert_eq!(label("\u{c9}lan 3."), None);
    }

    #[test]
    fn field_names() {
        for (name, number, part) in [
            ("q3", 3, None),
            ("form1[0].page1[0].Question_12[0]", 12, None),
            ("3", 3, None),
            ("T2", 2, None),
            ("answerBox5", 5, None),
            ("question_two", 2, None),
            ("q2b", 2, Some('b')),
            ("q1.a", 1, Some('a')),
            ("answers.4", 4, None),
        ] {
            assert_eq!(number_in_name(name), Some((number, part)), "{name}");
        }
        for name in ["Text3", "Text.0.1", "Check Box4", "capital"] {
            assert_eq!(number_in_name(name), None, "{name}");
        }
        assert!(is_foreign_name("Teacher.Name") && is_foreign_name("due_date"));
        assert!(is_foreign_name("q1Points") && !is_foreign_name("page1.q1"));
    }

    #[test]
    fn only_the_students_own_name_and_date_count() {
        assert_eq!(header_label("Student Name:"), Some(Header::Name));
        assert_eq!(header_label("Date:"), Some(Header::Date));
        for text in ["Teacher Name", "Due date:", "1. Name:", "Name of your pet"] {
            assert_eq!(header_label(text), None, "{text}");
        }
        let allowed = |name| name_allows_header(name, "", Header::Name);
        assert!(allowed("page1.Student_Name") && allowed("Text1") && allowed("Name_1"));
        for name in ["Name_2", "Teacher.Name", "Date", "q4", "parentName"] {
            assert!(!allowed(name), "{name}");
        }
        assert!(is_foreign("Points:") && is_foreign("Comments from your teacher"));
        assert!(!is_foreign(
            "How many points does a star with many arms have"
        ));
    }

    #[test]
    fn scores_and_drawings_are_recognized() {
        use super::{asks_for_drawing, is_about_a_figure, is_score_note};
        assert!(is_score_note("out of 4") && is_score_note("of 2 correct"));
        assert!(!is_score_note("of the cells") && !is_score_note("degrees"));
        assert!(asks_for_drawing("Draw the flag."));
        assert!(asks_for_drawing("Look at it. Shade one half."));
        assert!(!asks_for_drawing("What color is grass?"));
        assert!(is_about_a_figure("What is the area of the rectangle?"));
        assert!(!is_about_a_figure("What is 5 squared?"));
    }

    fn clean(answer: &str, prompt: &str) -> String {
        clean_answers(&[(answer, prompt)], &[None], false).remove(0)
    }

    #[test]
    fn what_an_answer_says_never_changes() {
        for answer in [
            "2**3**2",
            "P(A | B)",
            "(5) (3) = 15",
            "1. April",
            "1,000",
            "# of cats",
            "`date`",
            "def f():\n    return 2**n",
            "3 + 4 = 7",
        ] {
            assert_eq!(clean(answer, "Work it out."), answer);
        }
        let five = [("(5) (3) = 15", ""), ("2. b", "")];
        assert_eq!(
            clean_answers(&five, &[Some((5, None)), None], false),
            ["(5) (3) = 15", "2. b"]
        );
    }

    #[test]
    fn numbers_marks_and_a_repeated_question_are_left_out() {
        let two = [("1. **7**", "3 + 4 = ____"), ("2. 1. wash", "Steps")];
        assert_eq!(clean_answers(&two, &[None, None], false), ["7", "1. wash"]);
        assert_eq!(clean("3 + 4 = 7", "3 + 4 = ____"), "7");
        assert_eq!(clean("Answer: x = 4", "Solve"), "x = 4");
        assert_eq!(clean("It is **gravity**.", "Why?"), "It is gravity.");
    }

    #[test]
    fn choices_match_by_letter_or_text_but_never_by_guess() {
        let paris = options(&["A) Rome", "B) Paris", "C) Oslo"]);
        let hit = |index, has_more| {
            let agrees = false;
            Some(Match {
                index,
                has_more,
                agrees,
            })
        };
        assert_eq!(match_option("B", &paris), hit(1, false));
        assert_eq!(match_option("b) Paris", &paris), hit(1, false));
        assert_eq!(match_option("paris.", &paris), hit(1, false));
        assert_eq!(
            match_option("Paris, because of the tower", &paris),
            hit(1, true)
        );
        assert_eq!(match_option("Not Paris", &paris), None);
        assert_eq!(match_option("D", &paris), None);
        assert_eq!(
            match_option("T", &options(&["True", "False"])),
            hit(0, false)
        );
        assert_eq!(match_option("x", &options(&["x", "X"])), None);
        // "A" is the letter of the first choice and the text of the second.
        let blood = options(&["A) O", "B) A", "C) B", "D) AB"]);
        assert_eq!(match_option("A", &blood), None);
        assert_eq!(match_option("A) A", &blood), None);
        assert_eq!(match_option("A) O", &blood), hit(0, false));
        assert_eq!(match_option("B) A", &blood), hit(1, false));
        assert_eq!(match_option("AB", &blood), hit(3, false));
        // A letter and words that disagree, and numbers that only start the same.
        assert_eq!(match_option("a) Paris", &paris), None);
        let numbers = options(&["2", "3", "5", "1"]);
        for answer in ["3.5", "2.5", ".5", "5!", "1,000", "3-4", "-3"] {
            assert_eq!(match_option(answer, &numbers), None, "{answer}");
        }
        assert_eq!(match_option("3.", &numbers), hit(1, false));
    }

    #[test]
    fn several_choices_need_every_part() {
        let animals = options(&["Cat", "Rock", "Tree"]);
        assert_eq!(match_several("Cat and Tree", &animals), Some(vec![0, 2]));
        assert_eq!(match_several("Cat, Cloud", &animals), None);
        assert_eq!(yes_or_no("Yes"), Some(true));
        assert_eq!(yes_or_no("maybe"), None);
    }

    #[test]
    fn answers_are_split_only_by_matching_labels() {
        let split = |answer: &str, keys: &[&str]| {
            let keys: Vec<String> = keys.iter().map(|k| (*k).to_owned()).collect();
            split_labeled(answer, &keys)
        };
        let both = |a: &str, b: &str| Some(vec![a.to_owned(), b.to_owned()]);
        assert_eq!(split("a) 4; b) 5", &["a", "b"]), both("4", "5"));
        assert_eq!(split("x = 3, y = 5", &["y", "x"]), both("5", "3"));
        assert_eq!(split("a) 1,000; b) 2", &["a", "b"]), both("1,000", "2"));
        assert_eq!(split("a) 1,000, b) 2", &["a", "b"]), None);
        assert_eq!(split("6, 9", &["a", "b"]), None);
        assert_eq!(split("June 28, 1914", &["a", "points"]), None);
        assert_eq!(split("a) 1; b) 2; c) 3", &["a", "b"]), None);
        assert_eq!(split("x = 1, x = 2", &["x", "x"]), None);
    }
}
