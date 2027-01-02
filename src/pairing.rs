//! Pairs the answers in a draft with the questions of a worksheet by their printed labels.
//!
//! The answers go into `answers.json` and from there into forms, so a wrong pair is worse than no
//! pair. An answer counts only when one place in the draft carries the label of the question and
//! nothing speaks against it. Everything else stays empty and is reported to the reader.

use std::collections::{BTreeMap, BTreeSet};

use crate::questions::marks::{self, Kind, PartKey, part_key, plain_text};
use crate::schema::{OutputMode, RequirementTask, Requirements, TaskLabel};

/// The label a model should write in front of its answer to each question, in order.
///
/// Questions of a sheet without any numbers are counted. When only some have none, those get
/// `X1`, `X2` and so on.
pub(crate) fn expected_labels(tasks: &[RequirementTask]) -> Vec<TaskLabel> {
    let labelled = has_labels(tasks);
    let mut extra = 0;
    tasks
        .iter()
        .map(|task| {
            task.label.clone().unwrap_or_else(|| {
                extra += 1;
                TaskLabel {
                    number: Some(if labelled {
                        format!("X{extra}")
                    } else {
                        task.number.to_string()
                    }),
                    ..TaskLabel::default()
                }
            })
        })
        .collect()
}

/// Whether the sheet printed a label on any question.
pub(crate) fn has_labels(tasks: &[RequirementTask]) -> bool {
    tasks.iter().any(|t| t.label.is_some())
}

/// Whether the same number and letter is printed more than once, so that answers need their part.
pub(crate) fn needs_parts(labels: &[TaskLabel]) -> bool {
    let mut seen = BTreeSet::new();
    labels.iter().any(|l| !seen.insert(l.short()))
}

/// The labels in the form an answer should have, one on each line, with the part above its
/// questions when numbers come back.
pub(crate) fn answer_form(tasks: &[RequirementTask]) -> String {
    let labels = expected_labels(tasks);
    let parts = needs_parts(&labels);
    let mut out = String::new();
    let mut part: Option<&str> = None;
    for label in &labels {
        if parts && label.part.as_deref() != part {
            part = label.part.as_deref();
            if let Some(part) = part {
                out.push_str("## ");
                out.push_str(part);
                out.push('\n');
            }
        }
        out.push_str(&label.short());
        out.push_str(".\n");
    }
    out
}

/// Instruction for a writer that answers the whole sheet, with every label it has to use.
///
/// When the sheet holds more questions than were found, a list of labels would leave the others
/// out of the draft, so the writer takes the labels from the sheet.
pub(crate) fn label_rule(reqs: &Requirements) -> String {
    if reqs.has_more_questions {
        return "\nAnswer labels. Answer every question on the sheet, also those that are not listed above, with its printed number. Start each answer on a new line with the number and letter printed in front of its question. Do not renumber and do not skip a question. Where the numbers start again, write the heading of the part as a `##` line above its answers. Start no other line with a number: write steps and lists with `-`.\n".to_owned();
    }
    let tasks = &reqs.tasks;
    let parts = if needs_parts(&expected_labels(tasks)) {
        " Numbers come back on this sheet, so keep the `##` line of each part above its answers."
    } else {
        ""
    };
    format!(
        "\nAnswer labels. Start each answer on a new line with the label of its question, exactly as listed here. Do not renumber and do not skip a label. Start no other line with a number: write steps and lists with `-`.{parts}\n{}",
        answer_form(tasks)
    )
}

/// Last line of a list of questions that may not be complete.
pub(crate) const OTHER_QUESTIONS: &str = "- This list is not complete. Answer every other question on the sheet too, with its printed number.\n";

/// The questions for a prompt, one on each line with its label. An essay keeps the identifiers of
/// its requirements. Showing both would invite answers under the wrong number.
pub(crate) fn prompt_lines(reqs: &Requirements) -> String {
    use std::fmt::Write as _;
    let by_label = is_answered_by_label(reqs);
    let mut out = String::new();
    for (task, label) in reqs.tasks.iter().zip(expected_labels(&reqs.tasks)) {
        let _ = if by_label {
            writeln!(out, "- {label}. {}", task.description)
        } else {
            writeln!(out, "- [{}] {}", task.id, task.description)
        };
    }
    if reqs.has_more_questions {
        out.push_str(OTHER_QUESTIONS);
    }
    out
}

/// What the draft answers.
pub(crate) struct Pairing {
    /// The answer to each question, in order, or `None`.
    pub answers: Vec<Option<String>>,
    /// Labels in the draft that no question on the sheet has.
    pub unknown: Vec<String>,
    /// Some numbers in the draft can belong to a list inside an answer.
    pub unclear: bool,
    /// The last label the draft uses and the last one on the sheet, when the answers run from the
    /// first question without a gap and stop early. A draft that left a question out and counted
    /// on looks the same.
    pub stops_early: Option<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    /// No heading of a part stands above it.
    Open,
    /// A part of the sheet, by its position in the list of parts.
    Part(usize),
    /// A part that the sheet does not have.
    Other,
    /// A plan, a summary or something else beside the answers.
    Aside,
}

/// A label in the draft with the lines that follow it.
struct Entry {
    place: Place,
    number: String,
    sub: Option<String>,
    line: usize,
    /// Text on the line of the label.
    rest: String,
    /// Number of `#` signs in front of it.
    hashes: usize,
    /// It may belong to a list inside an answer, or its answer may go on after one.
    unclear: bool,
}

/// What is known about the sheet while the draft is read.
struct Sheet {
    parts: Vec<PartKey>,
    /// The printed words of each part.
    names: Vec<String>,
    /// Numbers, and the letters each one has.
    numbers: BTreeMap<String, BTreeSet<Option<String>>>,
    dotted: bool,
    /// Parts are printed as `i`, `ii`, `iii`.
    roman: bool,
}

impl Sheet {
    fn new(labels: &[TaskLabel]) -> Self {
        let (mut parts, mut names) = (Vec::new(), Vec::new());
        let mut numbers: BTreeMap<String, BTreeSet<Option<String>>> = BTreeMap::new();
        for label in labels {
            if let Some(part) = label.part.as_deref()
                && !parts.contains(&part_key(part))
            {
                parts.push(part_key(part));
                names.push(part.to_owned());
            }
            numbers
                .entry(label.number.clone().unwrap_or_default())
                .or_default()
                .insert(label.sub.clone());
        }
        let dotted = numbers.keys().any(|n| n.contains('.'));
        let roman = numbers.values().flatten().flatten().any(|s| s.len() > 1);
        Self {
            parts,
            names,
            numbers,
            dotted,
            roman,
        }
    }

    /// Reads the mark of a part: `b)`, or `ii)` on a sheet that prints those.
    fn sub(&self, text: &str) -> Option<(String, usize)> {
        if self.roman
            && let Some((at, len)) = marks::roman(text)
        {
            return Some((marks::roman_numeral(at)?.to_owned(), len));
        }
        marks::letter(text).map(|(letter, len)| (letter.to_string(), len))
    }

    /// The questions of this number are its lettered parts.
    fn has_subs(&self, number: &str) -> bool {
        self.numbers
            .get(number)
            .is_some_and(|subs| !subs.contains(&None))
    }

    fn part(&self, text: &str) -> Option<usize> {
        let key = match marks::part_id(text.trim_end_matches('.'))
            .map_or_else(|| part_key(text), PartKey::Id)
        {
            PartKey::Id(id) => PartKey::Id(id),
            PartKey::Name(name) => {
                let wanted = |k: &PartKey| match k {
                    PartKey::Name(n) => *n == name,
                    PartKey::Id(_) => false,
                };
                return self.parts.iter().position(wanted);
            }
        };
        self.parts.iter().position(|p| *p == key)
    }
}

/// Finds the answer to every question of a sheet that has labels.
pub(crate) fn pair(tasks: &[RequirementTask], draft: &str) -> Pairing {
    pair_with(tasks, draft, true)
}

/// Finds the questions the draft has a label for. An answer to a question that was not found on
/// the sheet does not make the others missing.
pub(crate) fn has_answers(tasks: &[RequirementTask], draft: &str) -> Vec<bool> {
    let paired = pair_with(tasks, draft, false);
    paired.answers.iter().map(Option::is_some).collect()
}

fn pair_with(tasks: &[RequirementTask], draft: &str, strict: bool) -> Pairing {
    let labels = expected_labels(tasks);
    let sheet = Sheet::new(&labels);
    let lines: Vec<&str> = draft.lines().collect();
    let (mut entries, breaks) = read_entries(&sheet, &lines);
    drop_title(&mut entries, &lines);
    mark_unclear(&sheet, &mut entries);

    let place = |label: &TaskLabel| label.part.as_deref().and_then(|p| sheet.part(p));
    let same = |entry: &Entry, label: &TaskLabel| {
        Some(&entry.number) == label.number.as_ref().or(Some(&String::new()))
            && entry.sub == label.sub
    };
    // A draft that answers a question the sheet does not have may count for itself: 1, 2, 3, 4 for
    // the questions 1, 3, 5 and 7. Its 3 is then not question 3.
    let counts_itself = |here: &Place| {
        let inside = |l: &&TaskLabel| match here {
            Place::Part(p) => place(l) == Some(*p),
            Place::Open | Place::Other | Place::Aside => true,
        };
        let printed = labels.iter().filter(inside);
        let printed: Vec<(u32, u32)> = printed
            .filter_map(|l| value(l.number.as_deref()?))
            .collect();
        let used = entries.iter().filter(|e| e.place == *here && !e.unclear);
        let used: Vec<(u32, u32)> = used.filter_map(|e| value(&e.number)).collect();
        used.iter().any(|n| !printed.contains(n))
            && (strict || used.iter().max() < printed.iter().max())
    };
    // The same labels in the same order leave no doubt, even without the headings of the parts.
    let in_step = entries.len() == labels.len()
        && entries.iter().zip(&labels).all(|(e, l)| {
            same(e, l)
                && match &e.place {
                    Place::Open => true,
                    Place::Part(p) => Some(*p) == place(l),
                    Place::Other | Place::Aside => false,
                }
        });
    let plan = is_plan_above_parts(&sheet, &labels, &entries);
    let questions: Vec<String> = tasks
        .iter()
        .map(|t| plain_text(t.description.lines().next().unwrap_or_default()))
        .collect();

    let mut answers = Vec::with_capacity(tasks.len());
    for (at, label) in labels.iter().enumerate() {
        let chosen = if in_step {
            Some(at)
        } else {
            let twins = labels
                .iter()
                .filter(|l| l.number == label.number && l.sub == label.sub)
                .count();
            let mut fitting = entries.iter().enumerate().filter(|(_, e)| {
                same(e, label)
                    && match &e.place {
                        Place::Open => !plan,
                        Place::Part(p) => Some(*p) == place(label),
                        // Headings mean nothing on a sheet without parts.
                        Place::Other => sheet.parts.is_empty(),
                        Place::Aside => false,
                    }
            });
            match (fitting.next(), fitting.next()) {
                (Some((k, e)), None)
                    if !e.unclear
                        && !counts_itself(&e.place)
                        && (twins == 1 || matches!(e.place, Place::Part(_))) =>
                {
                    Some(k)
                }
                _ => None,
            }
        };
        answers.push(
            chosen
                .filter(|k| !repeats_another(&entries[*k].rest, at, &questions))
                .and_then(|k| answer_text(&entries, k, &lines, &breaks)),
        );
    }
    if entries.is_empty() {
        answers = by_question(tasks, &lines);
    }
    let unknown = entries
        .iter()
        .filter(|e| !e.unclear && e.place != Place::Aside)
        .filter(|e| !sheet.numbers.contains_key(&e.number))
        .map(|e| format!("{}{}", e.number, e.sub.as_deref().unwrap_or_default()))
        .collect();
    Pairing {
        answers,
        unknown,
        unclear: entries.iter().any(|e| e.unclear),
        stops_early: stops_early(&sheet, &labels, &entries),
    }
}

/// Whether a list above the first part uses the numbers of the parts. Then it is a plan and not
/// their answers.
fn is_plan_above_parts(sheet: &Sheet, labels: &[TaskLabel], entries: &[Entry]) -> bool {
    entries.iter().any(|e| {
        let same = |other: &&Entry| {
            matches!(other.place, Place::Part(_))
                && (&other.number, &other.sub) == (&e.number, &e.sub)
        };
        let printed = labels
            .iter()
            .filter(|l| l.number.as_ref() == Some(&e.number) && l.sub == e.sub);
        e.place == Place::Open
            && sheet.numbers.contains_key(&e.number)
            && entries.iter().any(|other| same(&other))
            && printed.count() == 1
    })
}

/// See [`Pairing::stops_early`]. Each part is looked at on its own.
fn stops_early(sheet: &Sheet, labels: &[TaskLabel], entries: &[Entry]) -> Option<(String, String)> {
    let mut places: Vec<&Place> = Vec::new();
    for entry in entries.iter().filter(|e| !e.unclear) {
        if !matches!(entry.place, Place::Aside | Place::Other) && !places.contains(&&entry.place) {
            places.push(&entry.place);
        }
    }
    places.into_iter().find_map(|place| {
        let printed: Vec<&TaskLabel> = labels
            .iter()
            .filter(|l| match place {
                Place::Part(p) => l.part.as_deref().and_then(|name| sheet.part(name)) == Some(*p),
                _ => true,
            })
            .collect();
        let used: Vec<&Entry> = entries
            .iter()
            .filter(|e| !e.unclear && e.place == *place)
            .collect();
        let from_the_top = used.iter().zip(&printed).all(|(e, l)| {
            Some(&e.number) == l.number.as_ref().or(Some(&String::new())) && e.sub == l.sub
        });
        (used.len() < printed.len() && from_the_top)
            .then(|| (used.last(), printed.last()))
            .and_then(|(used, printed)| {
                let used = used?;
                let sub = used.sub.as_deref().unwrap_or_default();
                Some((format!("{}{sub}", used.number), printed?.short()))
            })
    })
}

/// The number of a label for comparing. `X1` comes after all printed numbers.
fn value(number: &str) -> Option<(u32, u32)> {
    if let Some(extra) = number.strip_prefix('X') {
        return Some((extra.parse::<u32>().ok()?.saturating_add(1_000), 0));
    }
    match number.split_once('.') {
        Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)),
        None => Some((number.parse().ok()?, 0)),
    }
}

/// Whether the text after a label repeats the words of a different question.
fn repeats_another(rest: &str, own: usize, questions: &[String]) -> bool {
    let rest = plain_text(rest);
    let held = |q: &String| q.chars().count() >= 12 && rest.contains(q.as_str());
    !held(&questions[own])
        && questions
            .iter()
            .enumerate()
            .any(|(k, q)| k != own && *q != questions[own] && held(q))
}

/// Returns the labels in the draft, and the lines that are headings of parts.
fn read_entries(sheet: &Sheet, lines: &[&str]) -> (Vec<Entry>, BTreeSet<usize>) {
    let indent = |line: &str| line.len() - line.trim_start().len();
    let mut fenced = false;
    let mut usable = vec![false; lines.len()];
    for (at, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else {
            usable[at] = !fenced && !line.trim().is_empty();
        }
    }
    // Indented numbers are steps inside an answer.
    let outer = (0..lines.len())
        .filter(|at| usable[*at] && read_label(sheet, lines[*at]).is_some())
        .map(|at| indent(lines[at]))
        .min()
        .unwrap_or(0);

    let mut entries: Vec<Entry> = Vec::new();
    let mut breaks = BTreeSet::new();
    let mut place = Place::Open;
    // Number of `#` signs of the heading above a plan or a summary.
    let mut aside = 0;
    // The question whose lettered parts may follow.
    let mut current: Option<(String, Place)> = None;
    for at in (0..lines.len()).filter(|at| usable[*at]) {
        let line = lines[at];
        let hashes = line.trim_start().bytes().take_while(|b| *b == b'#').count();
        let label = if indent(line) <= outer {
            read_label(sheet, line)
        } else {
            None
        };
        if let Some((own, number, mut sub, mut rest)) = label {
            let known = sheet.numbers.get(&number);
            if sheet.has_subs(&number) {
                if sub.is_none()
                    && let Some((own, len)) = sheet.sub(rest.trim_start())
                {
                    sub = Some(own);
                    rest = rest.trim_start()[len..].to_owned();
                }
            } else if sub.is_some() && known.is_some() {
                // `3b.` where the sheet has only a question 3: part of its answer.
                let again = entries.last().is_some_and(|e| e.number == number);
                if again {
                    continue;
                }
                sub = None;
            }
            if place == Place::Aside && hashes > 0 && hashes <= aside {
                place = Place::Open;
            }
            // `**2**` right below `**1.**` is an answer in bold and not the next label.
            let bare_number = hashes == 0 && marks::read(bare(line)).is_none();
            if bare_number
                && rest.is_empty()
                && entries.last().is_some_and(|e| {
                    e.rest.is_empty()
                        && !is_bare_number(lines[e.line])
                        && !usable[e.line + 1..at].contains(&true)
                })
            {
                continue;
            }
            let place = own.unwrap_or_else(|| place.clone());
            current = Some((number.clone(), place.clone()));
            push_letters(sheet, &mut entries, place, number, sub, &rest, at, hashes);
            continue;
        }
        let text = bare(line);
        // `b) 6` below `2. a) 4`.
        let (number, here) = current
            .clone()
            .unwrap_or_else(|| (String::new(), place.clone()));
        if sheet.has_subs(&number)
            && let Some((own, len)) = sheet.sub(text)
        {
            let rest = text[len..].to_owned();
            let sub = Some(own);
            push_letters(sheet, &mut entries, here, number, sub, &rest, at, hashes);
            continue;
        }
        let before = place.clone();
        if (hashes > 0 || is_bold(line)) && is_aside(text) {
            place = Place::Aside;
            aside = if hashes > 0 { hashes } else { usize::MAX };
            breaks.insert(at);
        } else if let Some(part) = sheet.part(text.trim_end_matches([':', ' '])) {
            place = Place::Part(part);
            breaks.insert(at);
        } else if marks::part_heading(text, false).is_some() && (hashes > 0 || is_bold(line)) {
            place = Place::Other;
            breaks.insert(at);
        } else if place == Place::Aside && (hashes > 0 || is_heading_in_bold(line)) {
            place = Place::Open;
            breaks.insert(at);
        } else if hashes > 0 && !sheet.parts.is_empty() {
            // Some other heading. What follows may be a part that goes by another name.
            place = Place::Open;
        }
        if place != before {
            current = None;
        }
    }
    (entries, breaks)
}

/// Adds an entry, and one more for each further letter on the line: `a) 4 b) 6`.
#[allow(clippy::too_many_arguments)]
fn push_letters(
    sheet: &Sheet,
    entries: &mut Vec<Entry>,
    place: Place,
    number: String,
    sub: Option<String>,
    rest: &str,
    line: usize,
    hashes: usize,
) {
    let mut sub = sub;
    let mut rest = rest;
    while let Some(letter) = sub.as_deref().and_then(|s| s.chars().next()) {
        let next = char::from_u32(u32::from(letter) + 1).unwrap_or('z');
        let wanted = Some(next.to_string());
        let expected = sheet
            .numbers
            .get(&number)
            .is_some_and(|subs| subs.contains(&wanted));
        let found = [format!(" {next}) "), format!(" ({next}) ")]
            .iter()
            .filter_map(|m| rest.find(m.as_str()).map(|at| (at, m.len())))
            .min();
        let Some((at, len)) = found.filter(|_| expected) else {
            break;
        };
        entries.push(Entry {
            place: place.clone(),
            number: number.clone(),
            sub,
            line,
            rest: rest[..at].trim_end_matches([' ', ',', ';']).to_owned(),
            hashes,
            unclear: false,
        });
        sub = wanted;
        rest = &rest[at + len..];
    }
    entries.push(Entry {
        place,
        number,
        sub,
        line,
        rest: rest.trim().to_owned(),
        hashes,
        unclear: false,
    });
}

fn is_bold(line: &str) -> bool {
    line.trim().starts_with("**")
}

fn is_heading_in_bold(line: &str) -> bool {
    let text = line.trim().trim_end_matches(':');
    text.len() > 4 && text.starts_with("**") && text.ends_with("**")
}

/// `**2**`, `## 2` or `2` without a sign that makes it a label.
fn is_bare_number(line: &str) -> bool {
    bare(line).chars().all(|c| c.is_ascii_digit())
}

/// Whether a heading names something that stands beside the answers. Lists below it count for
/// themselves.
fn is_aside(heading: &str) -> bool {
    const NAMES: &[&str] = &[
        "plan",
        "myplan",
        "theplan",
        "outline",
        "overview",
        "approach",
        "strategy",
        "steps",
        "summary",
        "quicksummary",
        "insummary",
        "recap",
        "keypoints",
        "keyideas",
        "keyconcepts",
        "keytakeaways",
        "takeaways",
        "mainpoints",
        "notes",
        "tips",
        "studytips",
        "remember",
        "thingstoremember",
        "nextsteps",
        "check",
        "howtocheck",
        "checklist",
        "conclusion",
        "reflection",
        "sources",
        "references",
        "resumen",
        "puntosclave",
        "notas",
        "conclusiones",
        "resume",
        "pointscles",
        "remarques",
        "zusammenfassung",
        "uberblick",
        "notizen",
        "quellen",
        "fazit",
    ];
    NAMES.contains(&plain_text(heading).as_str())
}

/// A line without the signs Markdown puts around it.
fn bare(line: &str) -> &str {
    line.trim()
        .trim_start_matches(['#', '>', ' '])
        .trim_start_matches("- ")
        .trim_start_matches("* ")
        .trim_matches(['*', '_', ' '])
}

type Label = (Option<Place>, String, Option<String>, String);

/// Reads `3.`, `**2a)**`, `### Question 4`, `B1.`, `Part B, 1:` or `X2.` at the start of a line.
fn read_label(sheet: &Sheet, line: &str) -> Option<Label> {
    let heading = line.trim_start().starts_with('#');
    let bold = is_bold(line) || line.trim_start().starts_with("- **");
    let text = line
        .trim()
        .trim_start_matches(['#', '>', ' '])
        .trim_start_matches("- ")
        .replacen("**", "", if bold { 2 } else { 0 });
    let text = text.trim_start();
    let plain = |text: &str| -> Option<(String, Option<String>, String)> {
        for word in ["Answer ", "answer ", "ANSWER "] {
            if let Some(rest) = text.strip_prefix(word)
                && rest.starts_with(|c: char| c.is_ascii_digit())
            {
                return numbered(sheet, rest, true);
            }
        }
        numbered(sheet, text, heading || bold)
    };
    if let Some((number, sub, rest)) = plain(text) {
        return Some((None, number, sub, rest));
    }
    if let Some(rest) = text.strip_prefix(['X', 'x']) {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let after = &rest[digits..];
        let number = format!("X{}", &rest[..digits]);
        if sheet.numbers.contains_key(&number) && after.starts_with(['.', ')', ':']) {
            return Some((None, number, None, after[1..].trim().to_owned()));
        }
    }
    if sheet.parts.is_empty() {
        return None;
    }
    for (at, name) in sheet.names.iter().enumerate() {
        if let Some(after) = text.strip_prefix(name.as_str())
            && let Some((number, sub, rest)) = plain(after.trim_start_matches([',', ':', ' ']))
        {
            return Some((Some(Place::Part(at)), number, sub, rest));
        }
    }
    // `Part B, 1. 20`
    if let Some((shown, key)) = marks::part_heading(text, true) {
        let after = text[shown.len()..].trim_start_matches([',', ':', '-', '.', ' ', ')']);
        let (number, sub, rest) = plain(after)?;
        let place = sheet.parts.iter().position(|p| *p == key);
        return Some((
            Some(place.map_or(Place::Other, Place::Part)),
            number,
            sub,
            rest,
        ));
    }
    // `B1. 20` or `B.1 20`
    let letter = text.chars().next().filter(char::is_ascii_uppercase)?;
    let after = text[1..].trim_start_matches(['.', '-', ' ']);
    if !after.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let part = sheet
        .parts
        .iter()
        .position(|p| *p == PartKey::Id(letter.to_string()))?;
    let (number, sub, rest) = numbered(sheet, after, true)?;
    Some((Some(Place::Part(part)), number, sub, rest))
}

/// Reads a number and maybe a letter. `loose` allows `4 -` and a number alone on its line, which
/// are labels only in a heading.
fn numbered(sheet: &Sheet, text: &str, loose: bool) -> Option<(String, Option<String>, String)> {
    // `2ii)`, `2(ii)` and `Question 2ii:`
    if sheet.roman {
        let text = marks::after_question_word(text);
        let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let number = text[..digits].trim_start_matches('0');
        let after = text[digits..].trim_start_matches(['.', ')', ' ']);
        if (1..=3).contains(&digits)
            && sheet.has_subs(number)
            && let Some((sub, len)) = sheet.sub(after)
        {
            return Some((number.to_owned(), Some(sub), after[len..].trim().to_owned()));
        }
    }
    if let Some(mark) = marks::read(text) {
        let fits = match mark.kind {
            Kind::Dotted => sheet.dotted,
            Kind::Word => !sheet.parts.iter().any(|p| {
                // `Exercise 2` is a part here.
                marks::may_be_part(&mark.word)
                    && *p == PartKey::Id(mark.number.clone())
                    && text[mark.len..].trim().is_empty()
            }),
            // `(3)` can also be a value, and `3:` a ratio.
            Kind::Paren | Kind::Colon | Kind::List | Kind::Tight => true,
        };
        return fits.then(|| {
            (
                mark.number,
                mark.sub.map(String::from),
                text[mark.len..].trim().to_owned(),
            )
        });
    }
    if !loose {
        return None;
    }
    let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let rest = text[digits..].trim_start();
    let number = text[..digits].trim_start_matches('0');
    let ends = rest.is_empty() || rest.starts_with(['-', '\u{2013}', '\u{2014}']);
    (!number.is_empty() && digits <= 3 && ends).then(|| {
        (
            number.to_owned(),
            None,
            rest.trim_start_matches(['-', '\u{2013}', '\u{2014}', ' '])
                .to_owned(),
        )
    })
}

/// Forgets a title that repeats the first question, as in `# 1. 42 + 7 = ____` above the answers.
/// A sheet without a title is named after its first question.
fn drop_title(entries: &mut Vec<Entry>, lines: &[&str]) {
    let [title, first, ..] = entries.as_slice() else {
        return;
    };
    let nothing = |lines: &[&str]| lines.iter().all(|l| l.trim().is_empty());
    if title.hashes == 1
        && (&title.number, &title.sub) == (&first.number, &first.sub)
        && title.line < first.line
        && nothing(&lines[..title.line])
        && nothing(&lines[title.line + 1..first.line])
    {
        entries.remove(0);
    }
}

/// Marks entries whose numbers go backwards, and those that count on from there. They can be a
/// list inside an answer.
fn mark_unclear(sheet: &Sheet, entries: &mut [Entry]) {
    let order = |e: &Entry| -> Option<(u32, u32, Option<String>)> {
        let (major, minor) = value(&e.number)?;
        Some((major, minor, e.sub.clone()))
    };
    let mut highest: Option<(u32, u32, Option<String>)> = None;
    // First entry since the numbers last went back.
    let mut run = 0;
    // Last number of a list that started over.
    let mut list: Option<u32> = None;
    for at in 0..entries.len() {
        let here = order(&entries[at]);
        let new_part = at == 0 || entries[at - 1].place != entries[at].place;
        if new_part {
            (highest, list, run) = (here, None, at);
            continue;
        }
        let number = here.as_ref().map(|h| h.0);
        if here.is_some() && here <= highest {
            // The earlier numbers may be a plan and the later ones the answers, or the other way
            // around.
            for entry in &mut entries[run..=at] {
                entry.unclear = true;
            }
            list = number;
            run = at;
        } else if list.is_some() && (number == list || number == list.map(|n| n + 1)) {
            entries[at].unclear = true;
            list = number;
        } else {
            list = None;
            highest = here.or(highest);
        }
    }
    // A question with parts that is answered as a whole.
    for entry in entries {
        if entry.sub.is_none() && sheet.has_subs(&entry.number) {
            entry.unclear = true;
        }
    }
}

/// The whole answer of an entry: everything up to the next label or heading.
fn answer_text(
    entries: &[Entry],
    at: usize,
    lines: &[&str],
    breaks: &BTreeSet<usize>,
) -> Option<String> {
    let entry = &entries[at];
    let next = entries.get(at + 1).map_or(lines.len(), |e| e.line);
    let shares_line = entries.get(at + 1).is_some_and(|e| e.line == entry.line)
        || at > 0 && entries[at - 1].line == entry.line;
    let end = lines
        .iter()
        .enumerate()
        .take(next)
        .skip(entry.line + 1)
        .find(|(k, l)| {
            let hashes = l.trim_start().bytes().take_while(|b| *b == b'#').count();
            breaks.contains(k) || hashes > 0 && (entry.hashes == 0 || hashes <= entry.hashes)
        })
        .map_or(next, |(k, _)| k)
        .max(entry.line + 1);
    let below: Vec<&str> = lines[(entry.line + 1).min(lines.len())..end.min(lines.len())]
        .iter()
        .map(|l| l.trim())
        .filter(|l| !is_rule(l))
        .collect();
    let says = |text: &str| !is_rule(text) || text.contains(['<', '>', '=', '+']);
    if !says(&entry.rest) && below.is_empty() || is_admission(&entry.rest) && below.is_empty() {
        return None;
    }
    let first = if entry.hashes > 0 && !below.is_empty() {
        // The heading repeats the question.
        String::new()
    } else if entry.hashes > 0 || shares_line {
        entry.rest.clone()
    } else {
        lines[entry.line].trim().to_owned()
    };
    let joined = std::iter::once(first.as_str())
        .chain(below)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" | ");
    (!joined.is_empty()).then_some(joined)
}

fn is_rule(text: &str) -> bool {
    !text.contains(|c: char| c.is_alphanumeric() || matches!(c, '<' | '>' | '=' | '+' | '\u{2713}'))
}

/// Words a model writes in place of an answer.
fn is_admission(text: &str) -> bool {
    const WORDS: &[&str] = &[
        "noanswer",
        "noanswerfound",
        "notanswered",
        "unanswered",
        "leftblank",
        "blank",
        "todo",
        "tbd",
        "idontknow",
        "idonotknow",
        "skipped",
        "cannotanswer",
        "sinrespuesta",
        "sansreponse",
        "keineantwort",
    ];
    WORDS.contains(&plain_text(text).as_str())
}

/// Pairs answers in a draft without any labels: the text below a line that repeats a question or
/// its title, as in `## Linear Equations`.
fn by_question(tasks: &[RequirementTask], lines: &[&str]) -> Vec<Option<String>> {
    let names: Vec<[String; 2]> = tasks
        .iter()
        .map(|t| {
            let line = t.description.lines().next().unwrap_or_default();
            let title = line.split_once(':').map_or("", |(title, _)| title);
            [plain_text(line), plain_text(title)]
        })
        .collect();
    let repeated: Vec<Option<usize>> = lines
        .iter()
        .map(|line| {
            let text = plain_text(line);
            let mut same = names
                .iter()
                .enumerate()
                .filter(|(_, n)| text.chars().count() >= 8 && n.contains(&text));
            match (same.next(), same.next()) {
                (Some((at, _)), None) => Some(at),
                _ => None,
            }
        })
        .collect();
    (0..tasks.len())
        .map(|at| {
            let mut places = repeated.iter().enumerate().filter(|(_, q)| **q == Some(at));
            let start = match (places.next(), places.next()) {
                (Some((line, _)), None) => line + 1,
                _ => return None,
            };
            let answer = (start..lines.len())
                .take_while(|k| repeated[*k].is_none() && !lines[*k].trim_start().starts_with('#'))
                .map(|k| lines[k].trim())
                .filter(|l| !is_rule(l))
                .collect::<Vec<_>>()
                .join(" | ");
            (!answer.is_empty()).then_some(answer)
        })
        .collect()
}

/// Number of printed questions, where the lettered parts of one question count once.
pub(crate) fn question_count(tasks: &[RequirementTask]) -> usize {
    let mut seen = BTreeSet::new();
    tasks
        .iter()
        .filter(|t| match &t.label {
            Some(l) if l.sub.is_some() && l.number.is_some() => {
                seen.insert((l.part.clone(), l.number.clone()))
            }
            _ => true,
        })
        .count()
}

/// Whether the draft is a filled sheet, where each answer needs its label. An essay with a stated
/// length is one text, even when its page also has blanks.
pub(crate) fn is_answered_by_label(reqs: &Requirements) -> bool {
    let rules = &reqs.format_rules;
    let whole = rules.word_count_min.is_some()
        || rules.word_count_max.is_some()
        || rules.page_count_min.is_some()
        || rules.page_count_max.is_some();
    !reqs.tasks.is_empty()
        && match reqs.output_mode {
            Some(OutputMode::Fill) => true,
            Some(OutputMode::Both) => !whole,
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Odd text must neither panic nor take long, whatever it holds.
    #[test]
    fn any_text_is_read_without_a_panic() {
        const PIECES: &[&str] = &[
            "1. ",
            "2) ",
            "(3) ",
            "a) ",
            "b) ",
            "B1. ",
            "X1. ",
            "Part A",
            "Part B: ",
            "I. ",
            "## ",
            "**",
            "|",
            "____",
            "\n",
            "\n\n",
            "  ",
            "\t",
            "3.1 ",
            "Question 2",
            "\u{554f}1 ",
            "\u{ff08}\u{ff12}\u{ff09}",
            "\u{e9}t\u{e9} ",
            "What is it? ",
            "Answer Key",
            "- [ ] ",
            "999. ",
            "0. ",
            ": ",
            "```\n",
            "\u{1f600}",
            "Directions",
            "Card 1\n",
            "= ",
            "\u{df}",
        ];
        let mut state = 7_u64;
        let mut text = |count: usize| {
            let mut out = String::new();
            for _ in 0..count {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                let at = usize::try_from(state >> 40).unwrap_or(0) % PIECES.len();
                out.push_str(PIECES[at]);
            }
            out
        };
        for round in 0..3_000 {
            let tasks = crate::questions::find(&text(round % 60)).tasks;
            let paired = pair(&tasks, &text(round % 50));
            assert_eq!(paired.answers.len(), tasks.len());
        }
    }

    #[test]
    fn an_incomplete_list_says_so_in_every_mode() {
        let raw = r#"{"schema_version": 1, "job_id": "quiz", "title": "Quiz", "output_mode": null,
            "tasks": [{"id": "T1", "number": 1, "description": "What is ice?", "required": true,
            "status": "quoted"}], "rubric": [], "format_rules": {"header_required": false,
            "name_slot": false, "date_slot": false, "required_headings": []}, "open_gaps": []}"#;
        let mut reqs = Requirements::from_json_str(raw).unwrap();
        for mode in [None, Some(OutputMode::Fill), Some(OutputMode::Both)] {
            reqs.output_mode = mode;
            reqs.has_more_questions = false;
            assert!(!prompt_lines(&reqs).contains(OTHER_QUESTIONS));
            reqs.has_more_questions = true;
            assert!(prompt_lines(&reqs).ends_with(OTHER_QUESTIONS), "{mode:?}");
        }
    }

    #[test]
    fn a_huge_sheet_is_read_in_bounded_time() {
        for line in [
            "1. a?\n",
            "a) b?\nb) c?\n",
            "Part A\n1. a?\n",
            "1. a ____ 2. b ____ ",
            "(1) ____ ",
            "| 1 | What? | |\n",
            "1\nWhat?\n",
            "What is it? ____\n",
        ] {
            let text = line.repeat(200_000 / line.len());
            let start = Instant::now();
            let tasks = crate::questions::find(&text).tasks;
            let paired = pair(&tasks, &text);
            assert_eq!(paired.answers.len(), tasks.len());
            assert!(start.elapsed() < Duration::from_secs(30), "{line:?}");
        }
    }
}
