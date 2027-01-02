//! Finds the questions of a worksheet and keeps the label printed on each one.
//!
//! Text comes from pasted notes, Markdown and the text layer of PDF files, so a question may
//! share its line with the next one, stand below its number, or carry no number at all. Numbered
//! lists that are not questions, such as directions, the steps in a reading, a rubric or an
//! answer key, are left out only when the sheet has other questions, so a list is never lost.
//!
//! Essays and reports keep the plain reading in [`listed_requirements`].

pub(crate) mod marks;
mod missed;
mod tables;
mod unnumbered;

use std::collections::{BTreeMap, BTreeSet};

use crate::helpers::{detect_output_mode, fold_latin_diacritics};
use crate::schema::{OutputMode, RequirementTask, SlotStatus, TaskLabel};
use marks::{Kind, Mark, part_heading, short_part_heading};

/// Longest description of one question, in bytes.
const MAX_TEXT: usize = 2_400;
/// Most numbered lines that are read. No sheet has more, and the time stays bounded.
const MAX_ITEMS: usize = 1_000;
/// Longest stem repeated under each part of a question, in characters.
const MAX_STEM: usize = 300;
/// Longest name of a section in a label.
const MAX_NAME: usize = 80;
/// Longest line that can name a section.
const MAX_HEADING: usize = 60;

/// The questions of an assignment, in order.
pub(crate) struct Sheet {
    pub tasks: Vec<RequirementTask>,
    /// The text shows more numbered questions or blanks than were found.
    pub has_more: bool,
}

/// Finds the questions or requirements of an assignment, in order.
pub(crate) fn find(text: &str) -> Sheet {
    if is_writing(text) {
        return Sheet {
            tasks: listed_requirements(text),
            has_more: false,
        };
    }
    let lines = tables::spread(text);
    let mut reader = Reader::new(&lines);
    reader.read();
    let mut groups = reader.groups;
    let mut seen = missed::Seen::new(&groups, &reader.passed);
    drop_what_is_not_asked(&mut groups);
    name_sections(&mut groups);
    let mut found: Vec<Found> = groups.iter().flat_map(Group::questions).collect();

    let only_a_list = !groups.is_empty() && groups.iter().all(Group::looks_like_no_questions);
    let empty = found.iter().all(|q| q.text.is_empty());
    if found.is_empty() || only_a_list || empty {
        let fill = matches!(
            detect_output_mode(text),
            Some(OutputMode::Fill | OutputMode::Both)
        );
        let lines = unnumbered::find(text);
        if lines.len() >= 2 || (lines.len() == 1 && fill && found.is_empty()) {
            // Numbers that lost their text, one for each sentence.
            let lost: Vec<Option<TaskLabel>> = if empty && found.len() == lines.len() {
                found.into_iter().map(|q| q.label).collect()
            } else {
                vec![None; lines.len()]
            };
            found = lines
                .into_iter()
                .zip(lost)
                .map(|(q, label)| Found {
                    label: q.label.or(label),
                    text: q.text,
                })
                .collect();
        }
    }
    seen.add(&found);
    Sheet {
        has_more: missed::any(&lines, &seen),
        tasks: found
            .into_iter()
            .enumerate()
            .map(|(at, q)| task(at, q))
            .collect(),
    }
}

/// Essays and reports, whose numbered lines are requirements and not questions.
fn is_writing(text: &str) -> bool {
    /// Words that also stand on sheets full of exercises.
    const SHEETS: &[&str] = &[
        "problem set",
        "aufgabenblatt",
        "devoir de",
        "tarea de",
        "\u{6f14}\u{7fd2}\u{8ab2}\u{984c}",
        "\u{8a3c}\u{660e}\u{554f}\u{984c}",
        "\u{c99d}\u{ba85} \u{bb38}\u{c81c}",
    ];
    if detect_output_mode(text) != Some(OutputMode::Compose) {
        return false;
    }
    let mut rest = text.to_lowercase();
    for words in SHEETS {
        rest = rest.replace(words, " ");
    }
    detect_output_mode(&rest) == Some(OutputMode::Compose)
}

fn task(at: usize, question: Found) -> RequirementTask {
    let number = at as u64 + 1;
    let lower = question.text.to_ascii_lowercase();
    let optional = lower.starts_with("(optional)") || lower.starts_with("optional:");
    let description = if question.text.is_empty() {
        "(No text was found for this question.)".to_owned()
    } else {
        question.text
    };
    RequirementTask {
        id: format!("T{number}"),
        number,
        label: question.label,
        description,
        required: !optional,
        status: SlotStatus::Quoted,
    }
}

/// A question that was found, with its printed label.
#[derive(Clone, Debug)]
struct Found {
    label: Option<TaskLabel>,
    text: String,
}

/// A numbered question with the lines below it.
#[derive(Clone, Debug, Default)]
struct Item {
    number: Option<String>,
    sub: Option<char>,
    text: String,
    /// Lettered lines below it: parts of the question, or options to choose from.
    letters: Vec<(char, String)>,
    /// The parts are printed as `i`, `ii`, `iii`.
    roman: bool,
    /// Lines that belong to it and stay as they are.
    below: Vec<String>,
}

impl Item {
    fn value(&self) -> Option<u32> {
        self.number.as_deref()?.parse().ok()
    }

    fn len(&self) -> usize {
        self.text.len()
            + self.below.iter().map(String::len).sum::<usize>()
            + self.letters.iter().map(|(_, t)| t.len()).sum::<usize>()
    }

    fn is_asked(&self) -> bool {
        asks(&self.text)
            || self.letters.iter().any(|(_, t)| asks(t))
            || self.below.iter().any(|t| asks(t))
    }

    fn is_blank(&self) -> bool {
        self.letters.is_empty()
            && self.below.is_empty()
            && !self.text.contains(char::is_alphanumeric)
    }
}

/// Numbered questions that stand together under one heading.
#[derive(Clone, Debug, Default)]
struct Group {
    /// Printed part, such as `Part B`.
    part: Option<String>,
    /// Another heading just above, used when numbers come back.
    heading: Option<String>,
    /// The line of text above the first question.
    intro: String,
    answers: bool,
    /// Headings of parts that stood together above it: two columns, read one line at a time.
    columns: Vec<String>,
    items: Vec<Item>,
}

impl Group {
    fn questions(&self) -> Vec<Found> {
        self.items
            .iter()
            .flat_map(|item| item_questions(item, self.part.as_deref()))
            .collect()
    }

    fn has(&self, number: Option<&str>, sub: Option<char>) -> bool {
        self.items
            .iter()
            .any(|i| i.number.as_deref() == number && i.sub == sub)
    }

    fn asked(&self) -> usize {
        self.items.iter().filter(|i| i.is_asked()).count()
    }

    /// Directions, or the steps of a process in a reading.
    fn looks_like_no_questions(&self) -> bool {
        if self.part.is_some() {
            return false;
        }
        // Worked out already, and the numbers start again below it.
        let worked = |i: &Item| i.text.contains(['=', ':']) && !has_question_sign(&i.text);
        if is_example(self.heading.as_deref().unwrap_or_default()) && self.items.iter().all(worked)
        {
            return true;
        }
        let marked = self
            .items
            .iter()
            .filter(|i| has_question_sign(&i.text) || i.letters.len() > 1)
            .count();
        if marked * 2 >= self.items.len().max(1) {
            return false;
        }
        let heading = self.heading.as_deref().unwrap_or_default();
        is_directions(heading)
            || is_directions(&self.intro)
            || self.items.iter().all(|i| is_direction_line(&i.text))
            || (marked == 0 && is_prose(&self.intro))
    }
}

/// Turns one numbered item into its questions: itself, or one for each lettered part.
fn item_questions(item: &Item, part: Option<&str>) -> Vec<Found> {
    let printed = |letter: char| {
        item.roman
            .then(|| marks::roman_numeral((u32::from(letter) - u32::from('a')) as usize))
            .flatten()
            .map_or_else(|| letter.to_string(), str::to_owned)
    };
    let label = |sub: Option<char>| {
        let label = TaskLabel {
            part: part.map(str::to_owned),
            number: item.number.clone(),
            sub: sub.map(printed),
        };
        (label.number.is_some() || label.sub.is_some()).then_some(label)
    };
    if item.sub.is_none() {
        let inline = split_letters(&item.text);
        let (stem, parts) = match &inline {
            Some((stem, parts)) if item.letters.is_empty() => (*stem, parts.as_slice()),
            _ => (item.text.as_str(), item.letters.as_slice()),
        };
        if are_parts(stem, parts) {
            let stem: String = stem.trim().chars().take(MAX_STEM).collect();
            return parts
                .iter()
                .map(|(letter, text)| Found {
                    label: label(Some(*letter)),
                    text: if stem.is_empty() {
                        text.clone()
                    } else {
                        format!("{text}\n(This is part {} of: {stem})", printed(*letter))
                    },
                })
                .collect();
        }
    }
    let mut text = item.text.clone();
    // One letter alone belongs to a column to match, not to this question.
    let options = item
        .letters
        .iter()
        .map(|(_, t)| t)
        .filter(|_| item.letters.len() > 1);
    for line in options.chain(&item.below) {
        text.push('\n');
        text.push_str(line);
    }
    vec![Found {
        label: label(item.sub),
        text: text.trim().to_owned(),
    }]
}

/// Splits `Find both. a) 3 + 4 b) 6 + 7` into the stem and the lettered pieces.
fn split_letters(text: &str) -> Option<(&str, Vec<(char, String)>)> {
    let (stem, pieces) = split_from(text, 'a')?;
    let bare = pieces
        .into_iter()
        .map(|(letter, piece)| {
            let len = marks::letter(&piece).map_or(0, |(_, len)| len);
            (letter, piece[len..].trim().to_owned())
        })
        .collect();
    Some((stem, bare))
}

/// Cuts a text at its letters, from `first` on in order. The pieces keep their letter.
fn split_from(text: &str, first: char) -> Option<(&str, Vec<(char, String)>)> {
    let mut starts: Vec<(char, usize)> = Vec::new();
    let mut wanted = Some(first);
    for (at, _) in text.char_indices() {
        if (at == 0 || text[..at].ends_with(char::is_whitespace))
            && let Some((letter, _)) = marks::letter(&text[at..])
            && Some(letter) == wanted
        {
            starts.push((letter, at));
            wanted = char::from_u32(u32::from(letter) + 1);
        }
    }
    let stem = &text[..starts.first()?.1];
    let pieces = starts
        .iter()
        .enumerate()
        .map(|(k, (letter, at))| {
            let end = starts.get(k + 1).map_or(text.len(), |(_, next)| *next);
            (*letter, text[*at..end].trim().to_owned())
        })
        .collect();
    Some((stem, pieces))
}

/// Whether lettered lines are questions of their own. When it is not clear they are kept together
/// with the question above, whose answer then covers all of them.
fn are_parts(stem: &str, parts: &[(char, String)]) -> bool {
    const CHOICE: &[&str] = &[
        "multiple choice",
        "circle",
        "choose",
        "which of",
        "select",
        "qcm",
        "choix multiple",
        "opcion multiple",
        "multiple-choice",
        "elige",
        "elija",
        "choisis",
        "kreuze",
        "wahle",
        "\u{9078}",
        "\u{9009}",
        "\u{ac1d}\u{ad00}\u{c2dd}",
        "\u{ace0}\u{b974}",
    ];
    /// Requests that need something to work on.
    const WORK: &[&str] = &[
        "solve",
        "calculate",
        "compute",
        "simplify",
        "evaluate",
        "factor",
        "expand",
        "resuelve",
        "calcula",
        "simplifica",
        "resous",
        "resolvez",
        "calculez",
        "calcule",
        "berechne",
        "lose",
        "vereinfache",
    ];
    if parts.len() < 2 || parts.iter().any(|(_, t)| t.is_empty()) {
        return false;
    }
    let count = |test: &dyn Fn(&str) -> bool| parts.iter().filter(|(_, t)| test(t)).count();
    let stem = fold_latin_diacritics(stem.trim());
    if count(&has_question_sign) * 2 >= parts.len() {
        return true;
    }
    if CHOICE.iter().any(|c| stem.contains(c)) {
        return false;
    }
    if stem.is_empty() {
        return true;
    }
    // `Solve for x.` names nothing to solve, so the lettered lines are what to solve.
    let first = stem
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or_default();
    let works_on = |t: &str| {
        t.contains(char::is_numeric)
            && (t.contains(['+', '-', '=', '*', '/', '\u{d7}', '\u{f7}', '\u{2212}', '^'])
                || t.contains(" x "))
    };
    if WORK.contains(&first) && !stem.contains(char::is_numeric) && count(&works_on) == parts.len()
    {
        return true;
    }
    // `Insert brackets to make each statement true.`
    if stem.contains("each") && !stem.ends_with('?') && count(&works_on) == parts.len() {
        return true;
    }
    let asks_first = starts_with_request(&stem);
    !stem.ends_with(['?', '\u{ff1f}'])
        && (count(&|t| starts_with_request(t) && t.contains(' ')) == parts.len()
            || asks_first
                && (stem.ends_with(':') || stem.contains("each") || stem.contains("following")))
}

/// Removes lists that ask nothing, when the sheet also has questions.
fn drop_what_is_not_asked(groups: &mut Vec<Group>) {
    groups.retain(|g| !g.items.is_empty());
    // The same sheet printed twice on one page.
    let mut seen = Vec::new();
    groups.retain(|g| {
        let key = (
            g.part.clone(),
            g.items
                .iter()
                .map(|i| (i.number.clone(), i.text.clone()))
                .collect::<Vec<_>>(),
        );
        let again = g.asked() > 0 && seen.contains(&key);
        if seen.len() < 50 {
            seen.push(key);
        }
        !again
    });
    let good: Vec<bool> = groups
        .iter()
        .map(|g| !g.answers && !g.looks_like_no_questions())
        .collect();
    let mut keep = Vec::new();
    for (at, group) in groups.iter().enumerate() {
        let elsewhere = |test: &dyn Fn(&Group) -> bool| {
            groups
                .iter()
                .enumerate()
                .any(|(k, g)| k != at && good[k] && test(g))
        };
        let covered = |g: &Group| {
            group
                .items
                .iter()
                .all(|i| g.has(i.number.as_deref(), i.sub))
        };
        let no_question = !good[at] && !group.answers && good[at + 1..].contains(&true);
        // `1. ____ 2. ____` above or below the questions is where their answers go.
        let answer_lines = group.items.iter().all(Item::is_blank)
            && elsewhere(&|g| !g.items.iter().all(Item::is_blank) && covered(g));
        let key = group.answers && elsewhere(&|_| true);
        // A date or a wrapped line of a reading that starts with a number.
        let stray = group.items.len() == 1
            && group.part.is_none()
            && !group.items[0].is_asked()
            && group.items[0].value().is_some_and(|n| n > 1)
            && elsewhere(&|g| g.items.len() > 1)
            && !groups[..at]
                .iter()
                .flat_map(|g| &g.items)
                .any(|i| i.value().map(|n| n + 1) == group.items[0].value());
        keep.push(!(no_question || answer_lines || key || stray));
    }
    let mut keep = keep.into_iter();
    groups.retain(|_| keep.next().unwrap_or(true));
    for group in groups {
        // A stray number in front of the list.
        if group.items.len() > 2
            && let (Some(a), Some(b)) = (group.items[0].value(), group.items[1].value())
            && a > b
            && b == 1
            && !group.items[0].is_asked()
        {
            group.items.remove(0);
        }
        // `1. Motion` is the heading of `1.1` and `1.2`.
        let majors: BTreeSet<String> = group
            .items
            .iter()
            .filter_map(|i| i.number.as_deref()?.split_once('.'))
            .map(|(major, _)| major.to_owned())
            .collect();
        group
            .items
            .retain(|i| i.is_asked() || i.number.as_ref().is_none_or(|n| !majors.contains(n)));
        // Columns are read row by row: 1, 6, 2, 7.
        if group.items.iter().all(|i| i.value().is_some()) {
            group.items.sort_by_key(Item::value);
        }
    }
}

/// Gives sections a name where the same number is printed more than once.
fn name_sections(groups: &mut [Group]) {
    let mut count = BTreeMap::new();
    for group in groups.iter() {
        for item in &group.items {
            *count
                .entry((group.part.clone(), item.number.clone(), item.sub))
                .or_insert(0_usize) += 1;
        }
    }
    let mut named: BTreeSet<Option<String>> = BTreeSet::new();
    for group in groups.iter_mut() {
        // A section with a name can follow the last part: `II. Verbs`, then `Daily life`.
        let again = !named.insert(group.part.clone()) && group.heading.is_some();
        let repeated = group
            .items
            .iter()
            .any(|i| count[&(group.part.clone(), i.number.clone(), i.sub)] > 1);
        if repeated && (group.part.is_none() || again) {
            // The line just above says best which list it is: `Use each word in a sentence.`
            let name = Some(group.intro.as_str())
                .filter(|i| (3..=MAX_NAME).contains(&i.chars().count()))
                .or(group.heading.as_deref());
            group.part = name.map(|h| h.trim_end_matches([':', '.', ' ']).to_owned());
        }
    }
}

/// One line of the sheet, or the piece of a line that holds one question.
struct Line {
    text: String,
    indent: usize,
    /// Blank lines above it.
    after_blank: bool,
    hashes: usize,
    /// A question read from a table row, a number alone on its line, or a `- [ ]` item.
    row: Option<(Option<String>, String)>,
}

struct Reader {
    lines: Vec<Line>,
    groups: Vec<Group>,
    dotted: BTreeSet<String>,
    /// How often numbers of the less usual kinds are printed.
    unusual: usize,
    /// Indent of the outermost numbers.
    outer: usize,
    /// Lines that were read and are no questions, such as the criteria of a rubric.
    passed: Vec<String>,
}

impl Reader {
    fn new(lines: &[String]) -> Self {
        let mut reader = Self {
            lines: Vec::new(),
            groups: Vec::new(),
            dotted: BTreeSet::new(),
            unusual: 0,
            outer: 0,
            passed: Vec::new(),
        };
        let raw: Vec<&str> = lines.iter().map(String::as_str).collect();
        let rows = table_rows(&raw);
        let bare = bare_numbers(&raw);
        let pieces = split_rows(&raw);
        let mut after_blank = true;
        for (at, line) in raw.iter().enumerate() {
            if line.trim().is_empty() {
                after_blank = true;
                continue;
            }
            for piece in &pieces[at] {
                let trimmed = piece.trim();
                let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
                let hashes = if trimmed[hashes..].starts_with([' ', '\t']) {
                    hashes
                } else {
                    0
                };
                let tabs = piece.len() - piece.trim_start_matches(['\t', ' ']).len();
                let row = rows
                    .get(&at)
                    .cloned()
                    .or_else(|| {
                        bare.contains(&at)
                            .then(|| (digits_of(trimmed), String::new()))
                    })
                    .or_else(|| {
                        let item = trimmed.strip_prefix("- [ ] ").filter(|_| tabs < 2)?;
                        Some((None, item.trim().to_owned()))
                    });
                reader.lines.push(Line {
                    text: trimmed[hashes..].trim().to_owned(),
                    indent: if piece.starts_with('\t') { 2 } else { tabs },
                    after_blank,
                    hashes,
                    row,
                });
                after_blank = false;
            }
        }
        reader.survey();
        reader
    }

    /// Looks over all marks first, because some are only marks when there are several.
    fn survey(&mut self) {
        let mut by_major: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        let mut outer = usize::MAX;
        for line in &self.lines {
            let Some((mark, _)) = line_mark(&line.text) else {
                continue;
            };
            match mark.kind {
                Kind::Dotted => {
                    if let Some((major, minor)) = mark.number.split_once('.') {
                        let minor = minor.parse().unwrap_or(0);
                        by_major.entry(major.to_owned()).or_default().push(minor);
                    }
                    continue;
                }
                Kind::Tight | Kind::Paren | Kind::Colon => self.unusual += 1,
                Kind::Word => {
                    if !is_plain_word(&mark.word) {
                        self.unusual += 1;
                    }
                }
                Kind::List => {}
            }
            outer = outer.min(line.indent);
        }
        self.outer = if outer == usize::MAX { 0 } else { outer };
        for (major, minors) in by_major {
            if minors.windows(2).any(|w| w[1] == w[0] + 1) {
                self.dotted.insert(major);
            }
        }
    }

    /// The mark of a line, if it can number a question here.
    fn mark(&self, line: &Line) -> Option<(Mark, String)> {
        let (mark, rest) = line_mark(&line.text)?;
        let counts = match mark.kind {
            Kind::List => !is_date(&rest),
            Kind::Dotted => mark
                .number
                .split_once('.')
                .is_some_and(|(major, _)| self.dotted.contains(major)),
            Kind::Word if is_plain_word(&mark.word) => true,
            Kind::Tight | Kind::Paren | Kind::Colon | Kind::Word => self.unusual > 1,
        };
        counts.then_some((mark, rest))
    }

    /// Whether the line names a part whose questions are numbered on their own.
    fn leads_a_part(&self, at: usize) -> bool {
        for line in self.lines[at + 1..].iter().take(60) {
            if let Some((number, _)) = &line.row {
                return number.as_deref() == Some("1");
            }
            if let Some((mark, _)) = self.mark(line) {
                return mark.kind != Kind::Word && mark.number == "1" && mark.sub.is_none();
            }
            if marks::letter(&line.text).is_some() {
                return false;
            }
        }
        false
    }

    /// The next line that carries a mark is a number that starts a list.
    fn leads_numbers(&self, at: usize) -> bool {
        self.lines[at + 1..]
            .iter()
            .take(12)
            .find_map(|line| {
                // Headings of two columns, one below the other.
                if short_part_heading(strip_bold(&line.text)).is_some() {
                    return None;
                }
                if line.row.is_some() {
                    return Some(true);
                }
                if let Some((mark, _)) = self.mark(line) {
                    return Some(mark.number == "1" && mark.sub.is_none());
                }
                marks::letter(&line.text).map(|_| false)
            })
            .unwrap_or(false)
    }

    #[allow(clippy::too_many_lines)]
    fn read(&mut self) {
        let mut rubric = false;
        let mut answers = false;
        // Headings and text since the last question.
        let mut part: Option<String> = None;
        let mut columns: Vec<String> = Vec::new();
        let mut heading: Option<String> = None;
        let mut intro = String::new();
        let mut fresh = true;
        let mut open = false;

        for at in 0..self.lines.len() {
            if self.groups.iter().map(|g| g.items.len()).sum::<usize>() >= MAX_ITEMS {
                break;
            }
            let line = &self.lines[at];
            let text = line.text.as_str();
            let folded = fold_latin_diacritics(text);
            let name = folded.trim_matches(['*', ':', ' ', '_', '\u{ff1a}']);

            if is_rubric(name, line.hashes > 0) {
                (rubric, open) = (true, false);
                continue;
            }
            let marked = line
                .row
                .clone()
                .map(|(number, text)| {
                    let mark = number.map(|number| Mark {
                        number,
                        sub: None,
                        kind: Kind::List,
                        word: String::new(),
                        len: 0,
                    });
                    (mark, text)
                })
                .or_else(|| self.mark(line).map(|(m, rest)| (Some(m), rest)));
            let named_part = part_heading(strip_bold(text), marked.is_none())
                .or_else(|| {
                    marked
                        .as_ref()
                        .and_then(|(m, _)| m.as_ref())
                        .filter(|m| marks::may_be_part(&m.word) && self.leads_a_part(at))
                        .and_then(|_| part_heading(strip_bold(text), true))
                })
                .or_else(|| {
                    short_part_heading(strip_bold(text)).filter(|_| self.leads_numbers(at))
                });
            if let Some((shown, _)) = named_part {
                (rubric, answers, fresh, open) = (false, false, true, false);
                columns.push(shown.clone());
                part = Some(shown);
                heading = None;
                text.clone_into(&mut intro);
                continue;
            }
            if line.hashes > 0 && !marked.as_ref().is_some_and(|(_, rest)| heading_asks(rest)) {
                (rubric, fresh, open) = (false, true, false);
                answers = is_answer_key(name) && !self.groups.is_empty();
                // A heading ends a lettered part only when it is at the level of one.
                if line.hashes < 3 {
                    part = None;
                }
                heading = Some(text.to_owned());
                text.clone_into(&mut intro);
                continue;
            }
            if text.starts_with('|') && marked.is_none() {
                open = false;
                continue;
            }
            if rubric {
                if name.starts_with("tasks")
                    || name.starts_with("questions")
                    || name.starts_with("problems")
                {
                    rubric = false;
                } else {
                    self.passed.push(text.to_owned());
                    continue;
                }
            }
            if is_answer_key(name) && !self.groups.is_empty() {
                (answers, fresh, open) = (true, true, false);
                heading = Some(text.to_owned());
                continue;
            }

            // `1.1` below `1.` is a question of its own.
            let dotted = marked
                .as_ref()
                .and_then(|(mark, _)| mark.as_ref())
                .is_some_and(|mark| mark.kind == Kind::Dotted);
            let nested = line.indent >= self.outer + 2 && open && !dotted;
            if let Some((_, rest)) = &marked
                && is_bubbles(rest)
            {
                continue;
            }
            if let Some((mark, rest)) = marked
                && !nested
            {
                let (number, sub) = mark.map_or((None, None), |m| (Some(m.number), m.sub));
                let group = self.groups.last();
                let again = group.is_some_and(|g| {
                    g.has(number.as_deref(), sub) && (number.is_some() || sub.is_some())
                });
                let restarts = number.as_deref() == Some("1")
                    && sub.is_none_or(|s| s == 'a')
                    && heading.is_some()
                    && group.is_some_and(|g| !g.items.is_empty());
                if fresh || again || restarts || group.is_none() {
                    // `Part A`, `Part B`, `1.`, `2.`, `1.`, `2.`: two columns.
                    if again
                        && !fresh
                        && let Some(above) = self.groups.last_mut()
                        && above.columns.len() > 1
                    {
                        above.part = Some(above.columns.remove(0));
                        columns.clone_from(&above.columns);
                        part = columns.first().cloned();
                    }
                    self.groups.push(Group {
                        part: part.clone(),
                        heading: heading.take(),
                        intro: std::mem::take(&mut intro),
                        answers,
                        columns: std::mem::take(&mut columns),
                        items: Vec::new(),
                    });
                }
                fresh = false;
                open = true;
                heading = None;
                intro.clear();
                if let Some(group) = self.groups.last_mut() {
                    group.items.push(Item {
                        number,
                        sub,
                        text: rest,
                        ..Item::default()
                    });
                }
                continue;
            }

            if !fresh
                && let Some((place, _)) = marks::roman(text)
                && let Some(item) = self.groups.last_mut().and_then(|g| g.items.last_mut())
                && (open || line.indent > 0)
                && item.sub.is_none()
                && item.len() + text.len() < MAX_TEXT
                && takes_roman(item, place, text)
            {
                open = true;
                continue;
            }
            if let Some((letter, len)) = marks::letter(text) {
                // `a) mantle   b) crust   c) core` has three of them.
                let pieces = split_from(text, letter).map_or_else(Vec::new, |(_, pieces)| pieces);
                let follows = |item: &Item| {
                    let next = item.letters.last().map_or('a', |(l, _)| {
                        char::from_u32(u32::from(*l) + 1).unwrap_or('a')
                    });
                    letter == next
                };
                let body = text[len..].trim();
                let item = self.groups.last_mut().and_then(|g| g.items.last_mut());
                if let Some(item) = item
                    && !fresh
                    && (open || !item.letters.is_empty() || line.indent > 0)
                    && item.sub.is_none()
                    && item.len() + text.len() < MAX_TEXT
                {
                    if follows(item) {
                        // Parts are kept without their letter, options with it.
                        item.letters.extend(pieces);
                    }
                    open = true;
                    continue;
                }
                // Letters with no number above them.
                if letter == 'a' && !body.is_empty() && (fresh || self.groups.is_empty()) {
                    self.groups.push(Group {
                        part: part.clone(),
                        heading: heading.take(),
                        intro: std::mem::take(&mut intro),
                        answers,
                        columns: std::mem::take(&mut columns),
                        items: vec![Item {
                            letters: pieces,
                            ..Item::default()
                        }],
                    });
                    (fresh, open) = (false, true);
                    continue;
                }
            }

            let item = self.groups.last_mut().and_then(|g| g.items.last_mut());
            if open
                && !fresh
                && let Some(item) = item
                && item.len() + text.len() < MAX_TEXT
                && continues(item, line)
            {
                continue_item(item, line);
                continue;
            }
            if line.after_blank || is_heading_like(text) {
                open = false;
            }
            if is_heading_like(text) && !unnumbered::is_slot(text) {
                heading = Some(text.to_owned());
            }
            if !is_rule(text) {
                text.clone_into(&mut intro);
            }
        }
        for group in &mut self.groups {
            for item in &mut group.items {
                tidy_letters(item);
            }
            // Letters alone are questions only when they ask something.
            group.items.retain(|i| {
                i.number.is_some()
                    || i.letters.is_empty()
                    || are_parts("", &i.letters) && i.is_asked()
            });
        }
    }
}

/// Adds `ii) What is its area?` to the question above, as its second part or as a line of its last
/// lettered part. Returns whether it fits there.
fn takes_roman(item: &mut Item, place: usize, text: &str) -> bool {
    let next = u32::try_from(place)
        .ok()
        .and_then(|place| char::from_u32(u32::from('a') + place))
        .unwrap_or('z');
    if item.roman || item.letters.is_empty() {
        let fits = place == item.letters.len();
        if fits {
            item.roman = true;
            item.letters.push((next, text.to_owned()));
        }
        return fits;
    }
    // `i)` after `h)` is a letter.
    let last = item.letters.last_mut().filter(|(l, _)| *l != 'h');
    if let Some((_, above)) = last {
        above.push('\n');
        above.push_str(text);
        return true;
    }
    false
}

/// `A B C D` beside a number: circles to fill in, which belong to the question above.
fn is_bubbles(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.len() > 2
        && words.iter().zip('A'..).all(|(w, letter)| {
            let mut chars = w.chars();
            chars.next() == Some(letter) && chars.next().is_none()
        })
}

/// Parts lose the letter in front of them. Options keep it, because it is part of the answer.
fn tidy_letters(item: &mut Item) {
    if item.roman && item.letters.len() == 1 {
        // `i.` alone is no list.
        item.roman = false;
        let alone = item.letters.drain(..).map(|(_, text)| text);
        item.below.splice(0..0, alone);
    }
    let bare: Vec<(char, String)> = item
        .letters
        .iter()
        .map(|(l, t)| {
            let mark = if item.roman {
                marks::roman(t)
            } else {
                marks::letter(t).map(|(_, len)| (0, len))
            };
            (*l, t[mark.map_or(0, |(_, len)| len)..].trim().to_owned())
        })
        .collect();
    if are_parts(&item.text, &bare) {
        item.letters = bare;
    }
}

/// Whether a line below a question still belongs to it.
fn continues(item: &Item, line: &Line) -> bool {
    let text = line.text.as_str();
    if line.indent >= 2
        || item
            .letters
            .last()
            .is_some_and(|(_, t)| is_only_a_letter(t))
    {
        return true;
    }
    if is_rule(text) || is_answer_line(text) {
        return false;
    }
    let all: &str = item
        .below
        .last()
        .or_else(|| item.letters.last().map(|(_, t)| t))
        .unwrap_or(&item.text);
    if item.text.is_empty() {
        return !line.after_blank || item.letters.is_empty();
    }
    if line.after_blank || !item.letters.is_empty() {
        return false;
    }
    let ended = all.ends_with(['.', '?', '!', ':', '_', '=', '\u{3002}', '\u{ff1f}', ')']);
    let asked = item.text.contains(['?', '\u{ff1f}']);
    let small = text.starts_with(|c: char| c.is_lowercase() || c == '_' || c.is_ascii_digit());
    if ended {
        return !asked && text.ends_with('?');
    }
    small || !is_heading_like(text) && !asked
}

/// `b.` with its question on the next line, as in the text of some PDF files.
fn is_only_a_letter(text: &str) -> bool {
    marks::letter(text).is_some_and(|(_, len)| text[len..].trim().is_empty())
}

fn continue_item(item: &mut Item, line: &Line) {
    if let Some((_, last)) = item.letters.last_mut()
        && !is_rule(&line.text)
    {
        // A line below a part belongs to that part.
        last.push(if is_only_a_letter(last) { ' ' } else { '\n' });
        last.push_str(&line.text);
        return;
    }
    if line.indent >= 2 {
        item.below.push(line.text.clone());
        return;
    }
    if !item.text.is_empty() {
        item.text.push(' ');
    }
    item.text.push_str(&line.text);
}

/// Questions in tables, by line: `| 3 | Name a noble gas. | |`.
fn table_rows(lines: &[&str]) -> BTreeMap<usize, (Option<String>, String)> {
    let mut found = BTreeMap::new();
    let mut at = 0;
    while at < lines.len() {
        if !lines[at].trim_start().starts_with('|') {
            at += 1;
            continue;
        }
        let start = at;
        while at < lines.len() && lines[at].trim_start().starts_with('|') {
            at += 1;
        }
        if tables::is_grading(lines[start]) {
            continue;
        }
        let rows: Vec<(usize, String, String, bool)> = (start..at)
            .filter_map(|row| {
                let cells: Vec<&str> = lines[row]
                    .trim()
                    .trim_matches('|')
                    .split('|')
                    .map(str::trim)
                    .collect();
                let (number, used) = cells.first().and_then(|c| {
                    let digits = digits_of(c.trim_end_matches(['.', ')']))?;
                    Some((digits, 1))
                })?;
                let text = (*cells.get(used)?).to_owned();
                let room = cells[used + 1..]
                    .iter()
                    .any(|c| !c.contains(char::is_alphanumeric));
                (!text.is_empty()).then_some((row, number, text, room))
            })
            .collect();
        let asked = rows.iter().filter(|(_, _, t, _)| asks(t)).count();
        let room = rows.iter().filter(|(_, _, _, room)| *room).count();
        if !rows.is_empty()
            && asked * 2 >= rows.len()
            && (room * 2 >= rows.len() || asked == rows.len())
        {
            for (row, number, text, _) in rows {
                found.insert(row, (Some(number), text));
            }
        }
    }
    found
}

fn digits_of(text: &str) -> Option<String> {
    let number = text.trim_start_matches('0');
    (!number.is_empty() && text.len() <= 3 && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| number.to_owned())
}

/// Lines that hold only a number, as in the number column of a printed table.
fn bare_numbers(lines: &[&str]) -> BTreeSet<usize> {
    let numbers: Vec<(usize, u32)> = lines
        .iter()
        .enumerate()
        .filter_map(|(at, l)| Some((at, digits_of(l.trim())?.parse().ok()?)))
        .collect();
    let mut found = BTreeSet::new();
    let mut at = 0;
    while at < numbers.len() {
        let mut end = at + 1;
        while end < numbers.len() && numbers[end].1 == numbers[end - 1].1 + 1 {
            end += 1;
        }
        let run = &numbers[at..end];
        let asked = run
            .iter()
            .filter(|(line, _)| {
                lines[line + 1..]
                    .iter()
                    .map(|l| l.trim())
                    .find(|l| !l.is_empty())
                    .is_some_and(asks)
            })
            .count();
        if run.len() > 1 && asked * 2 > run.len() {
            found.extend(run.iter().map(|(line, _)| *line));
        }
        at = end;
    }
    found
}

/// Splits lines that hold several questions, such as `1. 3 + 4 = ___  2. 5 + 1 = ___`.
fn split_rows<'a>(lines: &[&'a str]) -> Vec<Vec<&'a str>> {
    let lead = |line: &str| -> Option<u32> {
        let (mark, _) = line_mark(line.trim())?;
        (!matches!(mark.kind, Kind::Dotted | Kind::Word | Kind::Colon) && mark.sub.is_none())
            .then(|| mark.value())?
    };
    let leads: Vec<Option<u32>> = lines.iter().map(|l| lead(l)).collect();
    let mut next: Vec<Option<u32>> = vec![None; lines.len()];
    for at in (1..lines.len()).rev() {
        next[at - 1] = leads[at].or(next[at]);
    }
    let mut known: BTreeSet<u32> = leads.iter().flatten().copied().collect();
    let all: Vec<Vec<Inline>> = lines.iter().map(|l| inline_marks(l)).collect();
    known.extend(all.iter().flatten().filter(|c| c.strong).map(|c| c.number));
    let printed: BTreeSet<u32> = leads.iter().flatten().copied().collect();

    let mut last = 0;
    let mut out = Vec::with_capacity(lines.len());
    for (at, line) in lines.iter().enumerate() {
        let mut cuts = Vec::new();
        let mut before = leads[at];
        last = before.unwrap_or(last);
        for (k, mark) in all[at].iter().enumerate() {
            let n = mark.number;
            let more = all[at][k + 1..].iter().any(|c| c.number == n + 1);
            let goes_on = more || next[at] == Some(n + 1);
            let fits = match before {
                Some(p) if n == p + 1 => {
                    next[at] != Some(n) && !mark.glued && (mark.strong || goes_on)
                }
                // Columns that are numbered downwards: 1, 4, 7.
                Some(p) => {
                    n > p
                        && mark.strong
                        && !mark.glued
                        && !printed.contains(&n)
                        && (known.contains(&(n - 1))
                            // Odd problems only: a blank to write on, then a higher number.
                            || mark.after_blank && next[at].is_none_or(|lead| lead > n))
                }
                None => (n == 1 || n == last + 1) && goes_on,
            };
            if fits {
                cuts.push(mark.at);
                before = Some(n);
                last = n;
            }
        }
        let mut pieces = Vec::with_capacity(cuts.len() + 1);
        let mut from = 0;
        for cut in cuts {
            pieces.push(&line[from..cut]);
            from = cut;
        }
        pieces.push(&line[from..]);
        pieces.retain(|p| !p.trim().is_empty());
        out.push(pieces);
    }
    out
}

/// A number inside a line that may start the next question.
struct Inline {
    at: usize,
    number: u32,
    /// The text before it has come to an end.
    strong: bool,
    /// A blank to write on stands in front of it.
    after_blank: bool,
    /// It follows a word without a space, as in `Count and write1. How many`.
    glued: bool,
}

fn inline_marks(line: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut before = None;
    let mut depth = 0_u32;
    for (at, c) in line.char_indices() {
        match before {
            Some('(') => depth += 1,
            Some(')') => depth = depth.saturating_sub(1),
            _ => {}
        }
        let previous: Option<char> = before.replace(c);
        let Some(previous) = previous else { continue };
        let digit = c.is_ascii_digit() || ('\u{ff10}'..='\u{ff19}').contains(&c);
        if !(digit || c == '(' || c == '\u{ff08}') {
            continue;
        }
        let glued = previous.is_alphabetic() && digit;
        if !(glued || previous.is_whitespace() || previous == '_') {
            continue;
        }
        let Some(mark) = marks::read(&line[at..]) else {
            continue;
        };
        // The `3)` of `(x + 3)` closes a bracket.
        if digit && depth > 0 {
            continue;
        }
        let rest = &line[at + mark.len..];
        let usable = matches!(mark.kind, Kind::List | Kind::Tight | Kind::Paren)
            && mark.sub.is_none()
            && !(rest.trim().is_empty() && mark.kind == Kind::Paren)
            && !is_date(rest);
        let Some(number) = mark.value().filter(|_| usable) else {
            continue;
        };
        let text = &line[..at];
        let end = text.trim_end();
        // `Write two facts: 1. ____ 2. ____` has one question.
        if end.ends_with(':') && !end.contains("__") && number > 1 {
            continue;
        }
        let strong = end.ends_with([
            '_', '.', '?', '!', ')', '"', '\u{201d}', '\u{3002}', '\u{ff1f}',
        ]) || text.ends_with("   ")
            || text.ends_with('\t')
            || end.ends_with('=') && rest.contains('=');
        let strong = strong && (mark.kind != Kind::Paren || rest.contains(['_', '?', '=']));
        out.push(Inline {
            at,
            number,
            strong,
            after_blank: end.ends_with("__"),
            glued,
        });
        if out.len() >= 40 {
            break;
        }
    }
    out
}

/// Reads the mark of a line after a blank to write on, a box or bold signs. Returns it with the
/// text of the question. An item of a checklist has no mark here.
fn line_mark(line: &str) -> Option<(Mark, String)> {
    let mut rest = line.trim_start();
    for lead in ["T / F ", "T/F ", "T F "] {
        rest = rest.strip_prefix(lead).unwrap_or(rest).trim_start();
    }
    loop {
        let shorter = rest.trim_start_matches(['_', '\u{2610}', '\u{25a1}', '\u{ff3f}']);
        let shorter = ["[ ]", "[  ]", "( )", "(  )", "(   )"]
            .iter()
            .find_map(|b| shorter.strip_prefix(b))
            .unwrap_or(shorter)
            .trim_start();
        if shorter.len() == rest.len() {
            break;
        }
        rest = shorter;
    }
    if let Some(bold) = rest.strip_prefix("**") {
        let plain = bold.replacen("**", "", 1);
        let mark = marks::read(&plain)?;
        let text = plain[mark.len..].trim().to_owned();
        return Some((mark, text));
    }
    if let Some(mark) = marks::read(rest) {
        let text = rest[mark.len..].trim().to_owned();
        return Some((mark, text));
    }
    // A list that prints its numbers without a point: `1`, a tab and the question.
    let (number, text) = rest.split_once('\t')?;
    let text = text.trim();
    let words = text.starts_with(char::is_alphabetic) || has_question_sign(text);
    let number = digits_of(number).filter(|_| words)?;
    let mark = Mark {
        number,
        sub: None,
        kind: Kind::Tight,
        word: String::new(),
        len: 0,
    };
    Some((mark, text.to_owned()))
}

fn strip_bold(text: &str) -> &str {
    text.strip_prefix("**")
        .and_then(|t| t.strip_suffix("**"))
        .unwrap_or(text)
}

/// Question words that were always read, even when there is only one.
fn is_plain_word(word: &str) -> bool {
    matches!(word, "problem" | "question" | "task" | "q")
}

/// `3. Oktober 1990` is a date, and so is `12. May 1914`.
fn is_date(text: &str) -> bool {
    const MONTHS: &[&str] = &[
        "januar",
        "februar",
        "marz",
        "april",
        "mai",
        "juni",
        "juli",
        "august",
        "september",
        "oktober",
        "november",
        "dezember",
        "january",
        "february",
        "march",
        "may",
        "june",
        "july",
        "october",
        "december",
    ];
    let folded = fold_latin_diacritics(text.trim());
    let mut words = folded.split_whitespace();
    let month = words.next().unwrap_or_default();
    let year = words.next().unwrap_or_default();
    MONTHS.contains(&month.trim_end_matches(','))
        && year.chars().take_while(char::is_ascii_digit).count() == 4
}

/// A blank, a question mark or an equals sign with nothing after it.
fn has_question_sign(text: &str) -> bool {
    text.contains(['?', '\u{ff1f}'])
        || text.contains("___")
        || text.contains("\u{ff3f}\u{ff3f}")
        || text.contains(".....")
        || text.trim_end().ends_with(['=', '\u{ff1d}', '\u{2192}'])
}

fn asks(text: &str) -> bool {
    has_question_sign(text) || starts_with_request(text)
}

/// First words of a question or a request.
const ASKING: &[&str] = &[
    "what",
    "which",
    "who",
    "whom",
    "whose",
    "when",
    "where",
    "why",
    "how",
    "is",
    "are",
    "was",
    "were",
    "do",
    "does",
    "did",
    "can",
    "could",
    "should",
    "would",
    "will",
    "name",
    "list",
    "define",
    "describe",
    "explain",
    "write",
    "find",
    "solve",
    "calculate",
    "compute",
    "evaluate",
    "simplify",
    "factor",
    "expand",
    "draw",
    "label",
    "state",
    "give",
    "identify",
    "compare",
    "convert",
    "round",
    "estimate",
    "prove",
    "graph",
    "plot",
    "complete",
    "fill",
    "circle",
    "underline",
    "match",
    "choose",
    "select",
    "use",
    "make",
    "count",
    "add",
    "subtract",
    "multiply",
    "divide",
    "determine",
    "balance",
    "translate",
    "conjugate",
    "order",
    "sort",
    "classify",
    "predict",
    "summarize",
    "tell",
    "color",
    "trace",
    "spell",
    "show",
    "que",
    "cual",
    "cuales",
    "cuanto",
    "cuanta",
    "cuantos",
    "cuantas",
    "quien",
    "donde",
    "cuando",
    "por",
    "como",
    "calcula",
    "calcule",
    "resuelve",
    "resuelva",
    "escribe",
    "escriba",
    "nombra",
    "nombre",
    "define",
    "explica",
    "explique",
    "halla",
    "completa",
    "conjuga",
    "encuentra",
    "indica",
    "quel",
    "quelle",
    "quels",
    "quelles",
    "qui",
    "ou",
    "quand",
    "comment",
    "pourquoi",
    "combien",
    "calculez",
    "resous",
    "resolvez",
    "ecris",
    "ecrivez",
    "nomme",
    "nommez",
    "definis",
    "definissez",
    "expliquez",
    "trouve",
    "trouvez",
    "complete",
    "completez",
    "donne",
    "donnez",
    "decris",
    "decrivez",
    "conjuguez",
    "was",
    "wer",
    "wie",
    "wo",
    "wann",
    "warum",
    "welche",
    "welcher",
    "welches",
    "nenne",
    "berechne",
    "erklare",
    "beschreibe",
    "lose",
    "schreibe",
    "bestimme",
    "gib",
    "zeichne",
    "erganze",
];

/// Whether the first word is a question word or asks for something.
fn starts_with_request(text: &str) -> bool {
    const ENDINGS: &[&str] = &[
        "\u{304b}",
        "\u{306a}\u{3055}\u{3044}",
        "\u{304f}\u{3060}\u{3055}\u{3044}",
        "\u{305b}\u{3088}",
        "\u{7b54}\u{3048}\u{3088}",
        "\u{c138}\u{c694}",
        "\u{c2dc}\u{c624}",
        "\u{b294}\u{ac00}",
    ];
    let folded = fold_latin_diacritics(text.trim());
    let first = folded
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or_default();
    let end = folded.trim_end_matches(['.', '\u{3002}']);
    ASKING.contains(&first) || ENDINGS.iter().any(|e| end.ends_with(e))
}

/// Whether the text of a Markdown heading after its number is a question. `## 1. Introduction`
/// is a section.
fn heading_asks(rest: &str) -> bool {
    rest.is_empty() || has_question_sign(rest)
}

fn is_rubric(name: &str, heading: bool) -> bool {
    name == "rubric"
        || name.starts_with("rubric ")
        || name.starts_with("checklist rubric")
        || name.starts_with("grading criteria")
        || name.starts_with("scoring guide")
        || heading && name.contains("rubric")
}

/// `Example:` above a problem that shows how it is done.
fn is_example(heading: &str) -> bool {
    const NAMES: &[&str] = &[
        "example",
        "examples",
        "worked example",
        "sample",
        "sample problem",
        "ejemplo",
        "ejemplos",
        "exemple",
        "exemples",
        "beispiel",
        "beispiele",
        "esempio",
        "exemplo",
        "\u{4f8b}",
        "\u{4f8b}\u{984c}",
        "\u{c608}\u{c2dc}",
    ];
    let folded = fold_latin_diacritics(heading);
    NAMES.contains(&folded.trim_matches(['*', ':', '#', ' ', '\u{ff1a}']))
}

fn is_answer_key(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "answers",
        "key",
        "solutions",
        "losungen",
        "losung",
        "corrige",
        "corriges",
        "correction",
        "respuestas",
        "soluciones",
        "soluzioni",
        "respostas",
        "\u{89e3}\u{7b54}",
        "\u{7b54}\u{3048}",
        "\u{c815}\u{b2f5}",
    ];
    NAMES.contains(&name)
        || name.starts_with("answer key")
        || name.starts_with("solution key")
        || name.starts_with("teacher key")
}

/// The name of a list of directions.
fn is_directions(text: &str) -> bool {
    const NAMES: &[&str] = &[
        "direction",
        "directions",
        "instruction",
        "instructions",
        "rules",
        "reminders",
        "tips",
        "how to",
        "before you begin",
        "before you start",
        "materials",
        "equipment",
        "supplies",
        "ingredients",
        "procedure",
        "steps",
        "objectives",
        "learning goals",
        "learning targets",
        "materiales",
        "procedimiento",
        "materiel",
        "materialien",
        "consigne",
        "consignes",
        "instrucciones",
        "anweisungen",
        "anleitung",
        "hinweise",
        "istruzioni",
        "\u{6ce8}\u{610f}",
        "\u{c8fc}\u{c758}",
    ];
    let folded = fold_latin_diacritics(text);
    let name = folded.trim_matches(|c: char| !c.is_alphanumeric());
    name.chars().count() <= 40
        && NAMES.iter().any(|n| {
            name.strip_prefix(n)
                .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
                || name.strip_suffix(n).is_some_and(|rest| rest.ends_with(' '))
        })
}

/// A line that tells how to work on the sheet and asks nothing.
fn is_direction_line(text: &str) -> bool {
    const STARTS: &[&str] = &[
        "read each",
        "read the",
        "read all",
        "read every",
        "write your answer",
        "write the answer",
        "write your name",
        "write neatly",
        "write clearly",
        "check your",
        "show your work",
        "show all",
        "use a pencil",
        "use pencil",
        "do not",
        "don't",
        "turn in",
        "hand in",
        "answer in complete",
        "answer all",
        "answer each",
        "answer every",
        "answer the questions",
        "circle the best",
        "circle the correct",
        "take your time",
        "you may",
        "raise your hand",
        "put your name",
        "work alone",
        "ask for help",
        "lee ",
        "lisez",
        "lis ",
        "lies ",
    ];
    let folded = fold_latin_diacritics(text);
    STARTS.iter().any(|s| folded.starts_with(s)) && !has_question_sign(text)
}

/// A sentence of a reading that leads into a list, as opposed to `Solve each equation:`.
fn is_prose(text: &str) -> bool {
    const REQUESTS: &[&str] = &[
        "answer",
        "question",
        "circle",
        "solve",
        "write",
        "choose",
        "match",
        "fill",
        "complete",
        "define",
        "problem",
        "true",
        "false",
        "mark",
        "sheet",
        "respond",
        "underline",
        "find",
        "decide",
        "statement",
        "sentence",
        "each",
        "below",
        "correct",
        "change",
        "rewrite",
        "translate",
        "label",
        "use",
        "word",
        "task",
        "must",
        "should",
        "your",
        "you",
    ];
    let folded = fold_latin_diacritics(text);
    let words: Vec<&str> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    words.len() >= 5
        && text.ends_with(':')
        && !starts_with_request(text)
        && !words
            .iter()
            .any(|w| REQUESTS.iter().any(|r| w.starts_with(r)))
}

fn is_rule(text: &str) -> bool {
    !text.contains(char::is_alphanumeric)
}

/// `Answer: ____` and the like below a question.
fn is_answer_line(text: &str) -> bool {
    const NAMES: &[&str] = &[
        "answer",
        "work",
        "answers",
        "ans",
        "respuesta",
        "reponse",
        "antwort",
        "points",
        "score",
        "teacher comments",
        "\u{7b54}\u{3048}",
        "\u{b2f5}",
    ];
    let name = text
        .split([':', '_', '\u{ff1a}'])
        .next()
        .unwrap_or_default()
        .trim();
    let after = &text[name.len().min(text.len())..];
    NAMES.contains(&fold_latin_diacritics(name).as_str()) && !after.contains(char::is_alphabetic)
}

/// A short line that can stand above questions as their heading.
fn is_heading_like(text: &str) -> bool {
    text.chars().count() <= MAX_HEADING
        && !text.contains("__")
        && !text.ends_with(['.', '?', '!', ',', ';', '=', '\u{3002}', '\u{ff1f}'])
        && text.chars().filter(|c| c.is_alphabetic()).count() >= 2
        && !text.starts_with(|c: char| c.is_lowercase())
        && !text.starts_with(['-', '"', '\u{201c}'])
}

/// Reads the numbered lines of an essay or report: one requirement for each, with the indented
/// lines and options below it.
fn listed_requirements(text: &str) -> Vec<RequirementTask> {
    let mut found: Vec<Found> = Vec::new();
    let mut part: Option<String> = None;
    let mut in_rubric = false;
    let mut open = false;
    for raw in text.lines() {
        let trimmed = raw.trim();
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.is_empty() {
            open = false;
            continue;
        }
        if trimmed.starts_with('#') {
            in_rubric = lower.contains("rubric");
            open = false;
            continue;
        }
        if is_rubric(&lower, false) || lower == "rubric:" {
            in_rubric = true;
            open = false;
            continue;
        }
        if trimmed.starts_with('|') {
            open = false;
            continue;
        }
        if in_rubric {
            if ["tasks", "questions", "problems"]
                .iter()
                .any(|w| lower.starts_with(w))
            {
                in_rubric = false;
            } else {
                continue;
            }
        }
        let indented = raw.starts_with("  ") || raw.starts_with('\t');
        if !indented {
            if let Some((shown, _)) = part_heading(trimmed, false) {
                part = Some(shown);
            }
            if let Some((number, rest)) = listed_mark(trimmed)
                && !rest.is_empty()
            {
                found.push(Found {
                    label: number.map(|number| TaskLabel {
                        part: part.clone(),
                        number: Some(number),
                        sub: None,
                    }),
                    text: rest.to_owned(),
                });
                open = true;
                continue;
            }
        }
        if open
            && (indented || is_upper_option(trimmed))
            && let Some(last) = found.last_mut()
            && last.text.len() + trimmed.len() < MAX_TEXT
        {
            last.text.push('\n');
            last.text.push_str(trimmed);
        } else {
            open = false;
        }
    }
    found
        .into_iter()
        .enumerate()
        .map(|(at, q)| task(at, q))
        .collect()
}

/// `3. `, `3) `, `Question 3: ` or `- [ ] `.
fn listed_mark(line: &str) -> Option<(Option<String>, &str)> {
    if let Some(rest) = line.strip_prefix("- [ ] ") {
        return Some((None, rest.trim()));
    }
    let mark = marks::read(line)?;
    let usual = mark.sub.is_none()
        && (mark.kind == Kind::List || mark.kind == Kind::Word && is_plain_word(&mark.word));
    usual.then(|| (Some(mark.number), line[mark.len..].trim()))
}

fn is_upper_option(line: &str) -> bool {
    let bytes = line.as_bytes();
    bytes.len() >= 3
        && matches!(bytes[0], b'A'..=b'E')
        && matches!(bytes[1], b')' | b'.')
        && bytes[2] == b' '
}
