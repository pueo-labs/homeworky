//! Measures a draft before and after an edit, so that revising never makes it worse.
//!
//! Small local models revise in three harmful ways. They send a whole section to a tool that
//! replaces one paragraph, they meet a word limit by deleting a required part, and they cannot act
//! on "too long" unless they are told how many words to cut and where. This module refuses a
//! revision that loses required material or inflates the draft ([`Guard::refusal`]), and describes
//! each open problem with a number and an action ([`text_problems`]).
//!
//! Similar is not the same: an edit changes only the paragraph or section that it names. Text that
//! looks like other text is kept next to it and pointed out ([`alike_note`]).

use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;
use std::fs;

use crate::edits::{DocBlock, EditOp, IndexedDocument};
use crate::harness::extract_rubric_match_tokens;
use crate::helpers::{count_words, fold_latin_diacritics};
use crate::paths::JobLayout;
use crate::schema::{OutputMode, Requirements};
use crate::sources::SourceRecord;

mod figures;
use figures::{Figure, all_figures, corrected_figures, digits_in, dropped_figures};

type Shingles = HashSet<[String; 3]>;

/// A paragraph shorter than this is too small to look like another one.
const MIN_MATCH_WORDS: usize = 12;
/// Repeats are reported from this size. Short worked steps often look alike.
const MIN_REPEAT_WORDS: usize = 25;
/// Words an edit may move the draft away from its word range before it is refused.
const LENGTH_SLACK: usize = 15;
/// Bytes read from each source when looking for copied quotations.
const MAX_SOURCE_BYTES: usize = 64 * 1024;

/// One open problem: what was measured, and what the writer should do about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Problem {
    pub(crate) what: String,
    pub(crate) fix: String,
}

impl Problem {
    pub(crate) fn line(&self) -> String {
        format!("{}: {}", self.what, self.fix)
    }
}

fn words_of(text: &str) -> Vec<String> {
    fold_latin_diacritics(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn shingles(text: &str) -> Shingles {
    words_of(text)
        .windows(3)
        .map(|w| [w[0].clone(), w[1].clone(), w[2].clone()])
        .collect()
}

#[allow(clippy::cast_precision_loss)]
fn share(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64
    }
}

/// How much of the smaller text also appears in the larger one (`0.0..=1.0`).
fn containment(a: &Shingles, b: &Shingles) -> f64 {
    share(a.intersection(b).count(), a.len().min(b.len()))
}

/// Text the assignment and its sources supply. Repeating it is quotation, not duplication.
pub(crate) struct Supplied {
    assignment: String,
    assignment_shingles: Shingles,
    all_shingles: Shingles,
}

impl Supplied {
    pub(crate) fn load(layout: &JobLayout, sources: &[SourceRecord]) -> Self {
        let assignment = crate::intake::read_assignment_text(layout);
        let assignment_shingles = shingles(&assignment);
        let mut all_shingles = assignment_shingles.clone();
        for src in sources
            .iter()
            .filter(|s| s.route != "assignment-brief")
            .take(8)
        {
            let text = fs::read_to_string(layout.work_dir().join(&src.stored_path))
                .unwrap_or_else(|_| src.excerpt.clone());
            let mut end = text.len().min(MAX_SOURCE_BYTES);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            all_shingles.extend(shingles(&text[..end]));
        }
        Self {
            assignment,
            assignment_shingles,
            all_shingles,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Measuring
// ---------------------------------------------------------------------------------------------

/// Distance from the stated word range.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Length {
    /// Every word in the draft, title and headings included.
    pub(crate) total: usize,
    /// Words of prose, without title, headings and citation tags.
    pub(crate) body: usize,
    pub(crate) over: usize,
    pub(crate) under: usize,
}

impl Length {
    /// Counts the maximum strictly (everything) and the minimum strictly (prose only), so a draft
    /// that passes stays inside the range however the reader counts.
    pub(crate) fn measure(draft: &str, reqs: &Requirements) -> Self {
        let total = count_words(draft);
        let prose: String = draft
            .lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n");
        let body = count_words(&without_citation_tags(&prose));
        let limit = |v: Option<u64>| v.and_then(|n| usize::try_from(n).ok());
        let over = limit(reqs.format_rules.word_count_max).map_or(0, |m| total.saturating_sub(m));
        let under = limit(reqs.format_rules.word_count_min).map_or(0, |m| m.saturating_sub(body));
        // A very narrow range can be missed on both counts at once. Neither is then a real miss.
        let both = over > 0 && under > 0;
        Self {
            total,
            body,
            over: if both { 0 } else { over },
            under: if both { 0 } else { under },
        }
    }

    pub(crate) const fn gap(self) -> usize {
        self.over + self.under
    }

    /// States the measured distance and one concrete step toward the range.
    pub(crate) fn problem(self, draft: &str, reqs: &Requirements) -> Option<Problem> {
        let doc = IndexedDocument::parse(draft);
        let mut sections = section_words(&doc);
        if self.over > 0 {
            let max = reqs.format_rules.word_count_max.unwrap_or(0);
            sections.sort_by_key(|(_, words)| std::cmp::Reverse(*words));
            let mut fix = format!("cut at least {} words", self.over);
            if let Some((name, words)) = sections.first() {
                // A few words of margin, but never so short that the section must lose its content.
                let floor = words.saturating_mul(3).div_ceil(5);
                let wanted = words.saturating_sub(self.over + 5);
                let _ = write!(
                    fix,
                    ". Longest section is '{name}' ({words} words): call write_section for '{name}' again with at most {} words, dropping wordy or repeated sentences and keeping every figure and both sides of any comparison",
                    wanted.max(floor)
                );
                if wanted < floor
                    && let Some((next, next_words)) = sections.get(1)
                {
                    let _ = write!(fix, ". Then shorten '{next}' ({next_words} words)");
                }
            }
            return Some(Problem {
                what: format!("draft is {} words, limit {max}", self.total),
                fix,
            });
        }
        if self.under > 0 {
            let min = reqs.format_rules.word_count_min.unwrap_or(0);
            sections.sort_by_key(|(_, words)| *words);
            // Ask for some margin. Told to add one word, a model adds one and has to try again.
            let mut fix = format!("add about {} words of reasoning", self.under + 25);
            if self.under > self.body {
                // Less than half is there, so parts are missing and no section is too short.
                fix = format!(
                    "write the parts that are still missing, about {} more words in all",
                    self.under
                );
            } else if let Some((name, words)) = sections.first() {
                let _ = write!(
                    fix,
                    ". Shortest section is '{name}' ({words} words): explain one of its points further"
                );
            }
            return Some(Problem {
                what: format!(
                    "draft has {} words of text without headings and citation tags, minimum {min}",
                    self.body
                ),
                fix,
            });
        }
        None
    }
}

fn without_citation_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("[S") {
        let tail = &rest[start + 2..];
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        out.push_str(&rest[..start]);
        if digits > 0 && tail[digits..].starts_with(']') {
            rest = &tail[digits + 1..];
        } else {
            out.push_str("[S");
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

fn section_words(doc: &IndexedDocument) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for (_, section, text) in paragraphs(doc) {
        let words = count_words(text);
        match out.last_mut() {
            Some((name, total)) if name == section => *total += words,
            _ => out.push((section.to_owned(), words)),
        }
    }
    out
}

fn paragraphs(doc: &IndexedDocument) -> Vec<(&str, &str, &str)> {
    doc.blocks
        .iter()
        .filter_map(|b| match b {
            DocBlock::Paragraph {
                id,
                section_heading,
                text,
            } => Some((
                id.as_str(),
                section_heading.as_deref().unwrap_or("Opening"),
                text.as_str(),
            )),
            DocBlock::Heading { .. } => None,
        })
        .collect()
}

/// One line naming each paragraph, so the writer never has to guess which ID is which.
pub(crate) fn paragraph_map(draft: &str) -> String {
    let doc = IndexedDocument::parse(draft);
    let mut out = String::from("Paragraph IDs:");
    let mut last = "";
    for (id, section, text) in paragraphs(&doc).into_iter().take(24) {
        if section != last {
            let _ = write!(
                out,
                " {}:",
                crate::passages::bounded_unicode_excerpt(section, 32)
            );
            last = section;
        }
        let _ = write!(out, " [{id}] {}w", count_words(text));
    }
    out
}

/// `true` for running prose. Tables, lists, code and verse repeat themselves for good reasons.
fn is_prose(text: &str) -> bool {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let Some(first) = lines.first() else {
        return false;
    };
    let structural = ["|", "```", "~~~", "- ", "* ", "+ ", ">", "!["]
        .iter()
        .any(|p| first.starts_with(p));
    !structural && !is_verse(text)
}

/// Short lines with line breaks that matter. A refrain is meant to come back.
fn is_verse(text: &str) -> bool {
    let lines = text.lines().filter(|l| !l.trim().is_empty()).count();
    lines >= 2 && count_words(text) / lines < 9
}

/// Paragraphs of running text that repeat an earlier one word for word, later one first.
fn repeats(doc: &IndexedDocument, supplied: &Supplied) -> Vec<(String, String, String)> {
    let list: Vec<(&str, &str, Vec<String>)> = paragraphs(doc)
        .into_iter()
        .filter(|(_, _, text)| {
            count_words(text) >= MIN_REPEAT_WORDS
                && is_prose(text)
                && own_wording(text, supplied).len() >= 10
        })
        .map(|(id, section, text)| (id, section, words_of(text)))
        .collect();
    let mut out = Vec::new();
    for (i, (id_a, section, a)) in list.iter().enumerate() {
        for (id_b, _, b) in &list[i + 1..] {
            if a == b {
                out.push((
                    (*id_b).to_owned(),
                    (*id_a).to_owned(),
                    (*section).to_owned(),
                ));
            }
        }
    }
    out
}

/// `draft` without paragraphs that repeat an earlier one of the same section word for word.
/// `None` when there are none. Nothing is lost by it. A repeat in another section stays, because
/// nobody can tell which of the two belongs there.
pub(crate) fn without_repeats(draft: &str, supplied: &Supplied) -> Option<String> {
    let mut doc = IndexedDocument::parse(draft);
    let gone: HashSet<String> = repeats(&doc, supplied)
        .into_iter()
        .filter(|(later, earlier, section)| {
            paragraph(&doc, later).is_some_and(|(s, _)| s == section)
                && paragraph(&doc, earlier).is_some()
        })
        .map(|(later, _, _)| later)
        .collect();
    if gone.is_empty() {
        return None;
    }
    doc.blocks
        .retain(|b| !matches!(b, DocBlock::Paragraph { id, .. } if gone.contains(id)));
    Some(doc.render_markdown())
}

/// Paragraphs of `from` that `draft` does not have.
pub(crate) fn missing_paragraphs(from: &str, draft: &str) -> Vec<String> {
    let doc = IndexedDocument::parse(draft);
    let kept: HashSet<Vec<String>> = paragraphs(&doc)
        .into_iter()
        .map(|(_, _, text)| words_of(text))
        .collect();
    paragraphs(&IndexedDocument::parse(from))
        .into_iter()
        .filter(|(_, _, text)| !kept.contains(&words_of(text)))
        .map(|(_, _, text)| text.to_owned())
        .collect()
}

/// Wording that the assignment does not have.
fn own_wording(text: &str, supplied: &Supplied) -> Shingles {
    shingles(text)
        .difference(&supplied.assignment_shingles)
        .cloned()
        .collect()
}

/// Whether two texts share most of their wording. They can still say different things, so this
/// may only ever lead to a hint, never to a change of the draft.
fn looks_alike(a: &str, b: &str, supplied: &Supplied) -> bool {
    if count_words(a).min(count_words(b)) < MIN_MATCH_WORDS || is_verse(a) || is_verse(b) {
        return false;
    }
    let (a, b) = (own_wording(a, supplied), own_wording(b, supplied));
    a.len().min(b.len()) >= 8 && containment(&a, &b) >= 0.5
}

/// Names the paragraphs of `draft` that look like a paragraph of `text`, for the tool reply.
/// `new` holds the places of `text` itself among the paragraphs.
pub(crate) fn alike_note(
    draft: &str,
    text: &str,
    new: &std::ops::Range<usize>,
    supplied: &Supplied,
) -> Option<String> {
    let doc = IndexedDocument::parse(draft);
    let sent = IndexedDocument::parse(text);
    let sent = paragraphs(&sent);
    let close: Vec<String> = paragraphs(&doc)
        .into_iter()
        .enumerate()
        .filter(|(at, (_, _, body))| {
            !new.contains(at) && sent.iter().any(|(_, _, t)| looks_alike(body, t, supplied))
        })
        .map(|(_, (id, section, _))| format!("[{id}] in '{section}'"))
        .take(4)
        .collect();
    (!close.is_empty()).then(|| {
        format!(
            "Your text is worded like {}. Both are kept. If they say the same thing, delete the one you do not want with edit_paragraph",
            close.join(", ")
        )
    })
}

/// Paragraphs that look alike, in words for the handoff.
pub(crate) fn alike_in_draft(draft: &str, supplied: &Supplied) -> Vec<String> {
    let doc = IndexedDocument::parse(draft);
    let list: Vec<(&str, &str)> = paragraphs(&doc)
        .into_iter()
        .filter(|(_, _, text)| count_words(text) >= MIN_REPEAT_WORDS && is_prose(text))
        .map(|(_, section, text)| (section, text))
        .collect();
    let start = |text: &str| crate::passages::bounded_unicode_excerpt(text, 60);
    let mut out = Vec::new();
    for (i, (section_a, a)) in list.iter().enumerate() {
        for (section_b, b) in &list[i + 1..] {
            if words_of(a) != words_of(b) && looks_alike(a, b, supplied) {
                out.push(format!(
                    "Two paragraphs are worded alike: \"{}\" in '{section_a}' and \"{}\" in '{section_b}'. If they say the same thing, delete one.",
                    start(a),
                    start(b)
                ));
            }
        }
    }
    out.truncate(3);
    out
}

/// The draft that the last retune started from.
fn archived_draft(layout: &JobLayout) -> Option<String> {
    let newest = fs::read_dir(layout.versions_dir())
        .ok()?
        .flatten()
        .filter_map(|e| {
            let number: usize = e
                .file_name()
                .to_str()?
                .strip_prefix("retune-")?
                .parse()
                .ok()?;
            Some((number, e.path()))
        })
        .max_by_key(|(number, _)| *number)?
        .1;
    fs::read_to_string(newest.join("full-draft.md")).ok()
}

/// Most bytes of earlier text kept to compare figures with.
const MAX_EARLIER_BYTES: usize = 256 * 1024;

fn earlier_text_path(layout: &JobLayout) -> std::path::PathBuf {
    layout.notes_dir().join("earlier-text.md")
}

/// Figures that an earlier draft states and the present draft does not, in words for the handoff:
/// the newest archived draft after a retune, and otherwise everything the agent run wrote.
pub(crate) fn figures_gone(layout: &JobLayout) -> Option<String> {
    const SHOWN: usize = 12;
    let (before, name) = archived_draft(layout)
        .map(|text| (text, "the previous version"))
        .or_else(|| {
            let text = fs::read_to_string(earlier_text_path(layout)).ok()?;
            Some((text, "an earlier draft"))
        })?;
    let after = fs::read_to_string(layout.draft_dir().join("full-draft.md")).ok()?;
    let gone = dropped_figures(&before, &after);
    if gone.is_empty() {
        return None;
    }
    let more = gone.len().saturating_sub(SHOWN);
    let mut line = format!(
        "These figures were in {name} and are not in this one: {}",
        gone[..gone.len() - more].join("; ")
    );
    if more > 0 {
        let _ = write!(line, "; and {more} more");
    }
    line.push('.');
    Some(line)
}

/// Words inside quotation marks that are copied from the supplied text.
fn copied_quote_words(text: &str, supplied: &Supplied) -> usize {
    copied_quotes(text, supplied, 5)
        .iter()
        .map(|q| words_of(q).len())
        .sum()
}

/// Quotations of at least `min_words` words that are copied from the supplied text.
fn copied_quotes(text: &str, supplied: &Supplied, min_words: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut open: Option<(char, String)> = None;
    for c in text.chars() {
        if let Some((close, mut span)) = open.take() {
            if c == close {
                if words_of(&span).len() >= min_words && mostly_in(&span, &supplied.all_shingles) {
                    out.push(span);
                }
            } else {
                span.push(c);
                open = Some((close, span));
            }
        } else {
            let close = match c {
                '"' => '"',
                '\u{201c}' | '\u{201e}' => '\u{201d}',
                '\u{ab}' => '\u{bb}',
                _ => continue,
            };
            open = Some((close, String::new()));
        }
    }
    out
}

fn mostly_in(quote: &str, known: &Shingles) -> bool {
    let parts = shingles(quote);
    share(parts.intersection(known).count(), parts.len()) >= 0.6
}

/// Problems in the wording itself: paragraphs that appear twice (these must block a finish), and
/// sections that are mostly quotation.
pub(crate) fn text_problems(
    draft: &str,
    reqs: &Requirements,
    supplied: &Supplied,
) -> (Vec<Problem>, Vec<Problem>) {
    let doc = IndexedDocument::parse(draft);
    let repeated = repeats(&doc, supplied)
        .into_iter()
        .take(4)
        .map(|(later, earlier, section)| Problem {
            what: format!("duplicate text, [{later}] repeats [{earlier}] in '{section}'"),
            fix:
                "rewrite one of them about its own section's point, or delete it if nothing is lost"
                    .into(),
        })
        .collect();
    let mut quoted: Vec<Problem> = Vec::new();
    if matches!(reqs.output_mode, Some(OutputMode::Compose) | None) {
        let mut sections: Vec<(&str, String)> = Vec::new();
        for (_, section, text) in paragraphs(&doc) {
            match sections.last_mut() {
                Some((name, body)) if *name == section => {
                    body.push('\n');
                    body.push_str(text);
                }
                _ => sections.push((section, text.to_owned())),
            }
        }
        for (name, body) in sections {
            let words = words_of(&without_citation_tags(&body)).len();
            let copied = copied_quote_words(&body, supplied);
            if copied >= 40 && copied * 5 >= words * 2 {
                quoted.push(Problem {
                    what: format!(
                        "section '{name}' is mostly quotation ({copied} of {words} words are copied from the assignment or its sources)"
                    ),
                    fix: "keep one short quotation from each text and explain in your own words what it shows"
                        .into(),
                });
            }
        }
    }
    (repeated, quoted)
}

// ---------------------------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------------------------

/// A draft after an edit, before it has been accepted.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PlannedEdit {
    pub(crate) markdown: String,
    /// The text that goes in, without copied markers. Empty for a deletion.
    pub(crate) text: String,
    /// Places of that text among the paragraphs of `markdown`.
    pub(crate) new: std::ops::Range<usize>,
    /// The text belongs to other paragraphs than the one it would replace.
    pub(crate) unclear: Option<String>,
}

/// Applies `op` to paragraph `id` and to no other.
pub(crate) fn plan_edit(
    doc: &IndexedDocument,
    id: &str,
    op: EditOp,
    text: &str,
    supplied: &Supplied,
) -> Result<PlannedEdit, String> {
    let all = paragraphs(doc);
    let Some(at) = position(doc, id) else {
        return Err(format!("there is no paragraph '{id}'"));
    };
    let (id, _, target) = all[at];
    if op == EditOp::Delete {
        return Ok(PlannedEdit {
            markdown: splice(doc, id, None),
            text: String::new(),
            new: at..at,
            unclear: None,
        });
    }
    let text = strip_edit_wrapping(text, doc, supplied)?;
    let added = paragraphs(&IndexedDocument::parse(&text)).len();
    if op == EditOp::InsertAfter {
        return Ok(PlannedEdit {
            markdown: splice_after(doc, id, &text),
            new: at + 1..at + 1 + added,
            text,
            unclear: None,
        });
    }
    // Small models use `P3` for "section 3". Nothing is changed until they confirm it.
    let others: Vec<String> = all
        .iter()
        .filter(|(pid, _, body)| *pid != id && looks_alike(body, &text, supplied))
        .map(|(pid, _, _)| format!("[{pid}]"))
        .collect();
    let unrelated = count_words(target) >= MIN_MATCH_WORDS
        && containment(&shingles(target), &shingles(&text)) < 0.1
        && !others.is_empty();
    let unclear = unrelated.then(|| {
        format!(
            "your text is worded like {}, and [{id}] is about something else. To redo a whole section call write_section with its heading, and to add new text use insert_after",
            others.join(", ")
        )
    });
    Ok(PlannedEdit {
        markdown: splice(doc, id, Some(&text)),
        new: at..at + added,
        text,
        unclear,
    })
}

/// Place of paragraph `id`. Replies show IDs as `[P2]`, and models copy them with the brackets.
fn position(doc: &IndexedDocument, id: &str) -> Option<usize> {
    let id = id.trim_matches(|c: char| !c.is_alphanumeric());
    paragraphs(doc)
        .iter()
        .position(|(pid, _, _)| pid.eq_ignore_ascii_case(id))
}

/// Section and text of paragraph `id`.
pub(crate) fn paragraph<'a>(doc: &'a IndexedDocument, id: &str) -> Option<(&'a str, &'a str)> {
    let (_, section, text) = paragraphs(doc)[position(doc, id)?];
    Some((section, text))
}

/// Drops `[P3]` markers and a repeated section heading that the model copied into its text.
fn strip_edit_wrapping(
    text: &str,
    doc: &IndexedDocument,
    supplied: &Supplied,
) -> Result<String, String> {
    let sent = IndexedDocument::parse(text);
    let headings = sent.section_headings();
    let known = doc.section_headings();
    if headings.len() > 1
        || headings
            .iter()
            .any(|h| !known.iter().any(|k| k.eq_ignore_ascii_case(h)))
    {
        return Err(
            "the text contains '##' headings. Use write_section, one call for each section, also to rename one".into(),
        );
    }
    let cleaned: Vec<String> = sent
        .blocks
        .iter()
        .filter_map(|b| match b {
            DocBlock::Paragraph { text, .. } => {
                Some(strip_paragraph_marker(text, &supplied.assignment).to_owned())
            }
            // `# of trials: 3` is text. Only a copied title or section name is left out.
            DocBlock::Heading { level: 1, line } => {
                let name = line.trim_start_matches('#').trim();
                let copied = known.iter().any(|k| k.eq_ignore_ascii_case(name))
                    || doc.blocks.iter().any(|b| {
                        matches!(b, DocBlock::Heading { level: 1, line: title }
                            if title.trim_start_matches('#').trim().eq_ignore_ascii_case(name))
                    });
                (!copied).then(|| format!("\\{line}"))
            }
            DocBlock::Heading { .. } => None,
        })
        .filter(|t| !t.trim().is_empty())
        .collect();
    if cleaned.is_empty() {
        return Err("the text is empty".into());
    }
    Ok(cleaned.join("\n\n"))
}

/// Removes a leading `[P12]` marker. In `[P4] = 0.20 mol/L` the brackets mean a concentration, so
/// the marker goes only when a sentence starts behind it.
fn strip_paragraph_marker<'a>(text: &'a str, assignment: &str) -> &'a str {
    let Some(rest) = text.trim_start().strip_prefix("[P") else {
        return text;
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let Some(after) = rest[digits..].strip_prefix(']').filter(|_| digits > 0) else {
        return text;
    };
    let after = after.trim_start();
    let starts_sentence = after.chars().next().is_some_and(|c| {
        (c.is_alphabetic() && !c.is_lowercase())
            || matches!(c, '*' | '"' | '\u{201c}' | '\u{ab}' | '\u{bf}' | '\u{a1}')
    });
    if starts_sentence && !assignment.contains(&format!("[P{}]", &rest[..digits])) {
        after
    } else {
        text
    }
}

fn splice(doc: &IndexedDocument, replaced: &str, text: Option<&str>) -> String {
    let blocks = doc
        .blocks
        .iter()
        .filter_map(|block| match block {
            DocBlock::Paragraph {
                id,
                section_heading,
                ..
            } if id == replaced => text.map(|t| DocBlock::Paragraph {
                id: id.clone(),
                section_heading: section_heading.clone(),
                text: t.to_owned(),
            }),
            other => Some(other.clone()),
        })
        .collect();
    IndexedDocument { blocks }.render_markdown()
}

fn splice_after(doc: &IndexedDocument, after: &str, text: &str) -> String {
    let mut blocks = Vec::with_capacity(doc.blocks.len() + 1);
    for block in &doc.blocks {
        blocks.push(block.clone());
        if let DocBlock::Paragraph {
            id,
            section_heading,
            ..
        } = block
            && id == after
        {
            blocks.push(DocBlock::Paragraph {
                id: String::new(),
                section_heading: section_heading.clone(),
                text: text.to_owned(),
            });
        }
    }
    IndexedDocument { blocks }.render_markdown()
}

/// Whether the student's `feedback` asks to call the section `old` by the name `new`: the writer
/// sent the same text under the new name, and the feedback has both names.
pub(crate) fn asks_to_rename(
    feedback: &str,
    (old, old_body): (&str, &str),
    (new, new_body): (&str, &str),
) -> bool {
    let feedback = feedback.to_lowercase();
    words_of(old_body) == words_of(new_body)
        && [old, new]
            .iter()
            .all(|name| feedback.contains(&name.to_lowercase()))
}

// ---------------------------------------------------------------------------------------------
// Guarding
// ---------------------------------------------------------------------------------------------

/// Required material found in a draft.
#[derive(Clone, Debug, Default)]
struct Covered {
    /// Figures the assignment gives.
    figures: BTreeSet<String>,
    /// Named documents, tables and similar, such as `document B`.
    labels: BTreeSet<(String, String)>,
    /// Cited attached readings.
    cited: BTreeSet<String>,
    /// Texts quoted word for word: a named document, or `a source` for any other.
    quoted: BTreeSet<String>,
    /// For each task, the task words that the best single section has.
    tasks: Vec<BTreeSet<String>>,
}

/// Sentences looked at when one is suggested for removal.
const MAX_SPARE_SENTENCES: usize = 80;

/// Who asked for the revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LedBy {
    /// Nobody: the writer repairs its own draft.
    Writer,
    /// The reviewer model. Its findings may need a removal.
    Reviewer,
    /// The student. What they ask for wins over every rule here.
    Student,
}

/// What a call changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target<'a> {
    /// The section with this title.
    Section(&'a str),
    /// The section with the first title, which gets the second one.
    Rename(&'a str, &'a str),
    /// The paragraph with this text.
    Paragraph(EditOp, &'a str),
}

impl<'a> Target<'a> {
    /// The section `old`, which has the title `new` afterwards.
    pub(crate) fn section(old: &'a str, new: &'a str) -> Self {
        if old.eq_ignore_ascii_case(new) {
            Self::Section(old)
        } else {
            Self::Rename(old, new)
        }
    }
}

/// A call that was refused and not made in another way since.
struct Pending {
    signature: String,
    wanted: Wanted,
    /// What to tell the student.
    report: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Wanted {
    Section(String),
    /// The text of the paragraph identifies it, because IDs move with every edit.
    Paragraph(EditOp, String),
    /// The call named a paragraph that does not exist.
    Unknown(EditOp),
    /// The present and the new name of a section, which could not be renamed.
    Rename(String, String),
}

impl Wanted {
    fn of(target: Target<'_>) -> Self {
        match target {
            Target::Section(title) | Target::Rename(title, _) => {
                Self::Section(title.to_lowercase())
            }
            Target::Paragraph(op, text) => Self::Paragraph(op, text.to_owned()),
        }
    }
}

/// A proposed change of the whole draft.
pub(crate) struct Revision<'a> {
    pub(crate) before: &'a str,
    pub(crate) after: &'a str,
    /// Identifies the call, so that the same call sent again counts as a confirmation.
    pub(crate) signature: &'a str,
    /// The section that changes.
    pub(crate) section: &'a str,
    pub(crate) target: Target<'a>,
    /// The new text. Empty for a deletion.
    pub(crate) text: &'a str,
    /// The call rewrites a section that was cut short, so its length may change.
    pub(crate) completes: bool,
    /// An objection from another check.
    pub(crate) objection: Option<String>,
    /// The call may not mean what it says. Anyone may confirm it.
    pub(crate) unclear: Option<String>,
}

/// Remembers what the draft has covered and refuses revisions that lose it.
pub(crate) struct Guard {
    supplied: Supplied,
    readings: Vec<String>,
    /// Wording of each named document that the assignment prints.
    documents: Vec<(String, Shingles)>,
    figures: Vec<Figure>,
    labels: BTreeSet<(String, String)>,
    tasks: Vec<(String, Vec<String>)>,
    expected_sections: usize,
    high: Covered,
    led_by: LedBy,
    /// Refused calls. Sending one again confirms it.
    pending: Vec<Pending>,
    confirmed: bool,
    /// Checks that the current draft fails.
    open_failures: String,
    /// Every paragraph that an accepted draft had.
    earlier: String,
}

impl Guard {
    pub(crate) fn new(
        layout: &JobLayout,
        reqs: &Requirements,
        sources: &[SourceRecord],
        led_by: LedBy,
    ) -> Self {
        let supplied = Supplied::load(layout, sources);
        let limits = [
            reqs.format_rules.word_count_min,
            reqs.format_rules.word_count_max,
        ]
        .map(|n| n.map_or_else(String::new, |n| n.to_string()));
        let mut figures = digits_in(&supplied.assignment, 2);
        figures.retain(|f| !limits.contains(&f.written));
        Self {
            labels: labels_in(&supplied.assignment),
            documents: supplied
                .assignment
                .lines()
                .filter_map(|line| {
                    let (stem, id) = labels_in(line).into_iter().next()?;
                    Some((format!("{stem} {id}"), shingles(line)))
                })
                .collect(),
            figures,
            readings: sources
                .iter()
                .filter(|s| s.route != "assignment-brief")
                .map(|s| format!("[{}]", s.id))
                .collect(),
            tasks: reqs
                .tasks
                .iter()
                .map(|t| (t.id.clone(), extract_rubric_match_tokens(&t.description)))
                .collect(),
            expected_sections: reqs
                .tasks
                .len()
                .max(reqs.format_rules.required_headings.len())
                .max(1),
            supplied,
            high: Covered::default(),
            led_by,
            pending: Vec::new(),
            confirmed: false,
            open_failures: String::new(),
            earlier: String::new(),
        }
    }

    pub(crate) const fn supplied(&self) -> &Supplied {
        &self.supplied
    }

    /// `true` once the draft has a section for each required part, so being short is a problem
    /// and not just work in progress. With fewer than two known parts nobody can tell.
    pub(crate) const fn is_drafted(&self, sections: usize) -> bool {
        self.expected_sections >= 2 && sections >= self.expected_sections
    }

    pub(crate) fn is_student_led(&self) -> bool {
        self.led_by == LedBy::Student
    }

    /// Changes that were refused, could have been confirmed, and were not.
    pub(crate) fn not_applied(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if self.led_by != LedBy::Writer {
            for p in &self.pending {
                if !out.contains(&p.report) {
                    out.push(p.report.clone());
                }
            }
        }
        out
    }

    /// Remembers an edit for the student that named a paragraph which does not exist.
    pub(crate) fn unknown_paragraph(&mut self, signature: &str, op: EditOp, id: &str) {
        if self.is_student_led() && !self.is_confirmation(signature) {
            self.pending.push(Pending {
                signature: signature.to_owned(),
                wanted: Wanted::Unknown(op),
                report: format!(
                    "a change was tried but not made, because it named a paragraph '{}' that does not exist",
                    crate::passages::bounded_unicode_excerpt(id, 20)
                ),
            });
        }
    }

    /// Keeps the text of this run for [`figures_gone`].
    pub(crate) fn save_earlier_text(&self, layout: &JobLayout) {
        let _ = crate::paths::write_atomic(&earlier_text_path(layout), self.earlier.as_bytes());
    }

    /// Remembers that the student's wish to rename a section was refused.
    pub(crate) fn refused_rename(
        &mut self,
        signature: &str,
        args: &crate::json::JsonValue,
        reason: &str,
    ) {
        let name = |key| args.get_str(key).unwrap_or_default().trim();
        let (old, new) = (name("rename_from"), name("heading"));
        if self.is_student_led() && !self.is_confirmation(signature) {
            let short = |name| crate::passages::bounded_unicode_excerpt(name, 80);
            self.pending.push(Pending {
                signature: signature.to_owned(),
                wanted: Wanted::Rename(old.to_lowercase(), new.to_lowercase()),
                report: format!(
                    "renaming '{}' to '{}' was tried but not made, because {reason}",
                    short(old),
                    short(new)
                ),
            });
        }
    }

    /// Settles refused calls that the accepted `change` makes in another way.
    fn settle(&mut self, change: &Revision<'_>) {
        let after = IndexedDocument::parse(change.after);
        let still_there = |text: &str| paragraphs(&after).iter().any(|(_, _, t)| *t == text);
        let mut unknown_settled = false;
        // The newest call is the likeliest one to have been corrected.
        for at in (0..self.pending.len()).rev() {
            let pending = &mut self.pending[at];
            let done = match (&mut pending.wanted, change.target) {
                _ if pending.signature == change.signature => true,
                (Wanted::Section(old), Target::Section(now) | Target::Rename(now, _)) => {
                    *old == now.to_lowercase()
                }
                // A second try corrects one of the two names.
                (Wanted::Rename(old, new), Target::Rename(from, to)) => {
                    *old == from.to_lowercase() || *new == to.to_lowercase()
                }
                (Wanted::Unknown(op), Target::Paragraph(now, _)) if *op == now => {
                    !std::mem::replace(&mut unknown_settled, true)
                }
                (Wanted::Paragraph(op, text), Target::Paragraph(now, target)) if text == target => {
                    if *op == now || (*op, now) == (EditOp::Replace, EditOp::Delete) {
                        true
                    } else {
                        // A shorter paragraph is still there, so a deletion is still open.
                        if now == EditOp::Replace {
                            change.text.clone_into(text);
                        }
                        false
                    }
                }
                (Wanted::Paragraph(_, text), Target::Section(_) | Target::Rename(..)) => {
                    !still_there(text)
                }
                _ => false,
            };
            if done {
                self.pending.remove(at);
            }
        }
    }

    fn covered(&self, draft: &str) -> Covered {
        let doc = IndexedDocument::parse(draft);
        let present = all_figures(draft);
        let mut sections: Vec<(&str, String)> = Vec::new();
        for (_, section, text) in paragraphs(&doc) {
            let folded = fold_latin_diacritics(text);
            match sections.last_mut() {
                Some((name, body)) if *name == section => {
                    body.push(' ');
                    body.push_str(&folded);
                }
                _ => sections.push((section, folded)),
            }
        }
        Covered {
            figures: self
                .figures
                .iter()
                .filter(|f| f.is_in(&present))
                .map(|f| f.written.clone())
                .collect(),
            labels: self
                .labels
                .iter()
                .filter(|l| has_label(draft, l))
                .cloned()
                .collect(),
            cited: self
                .readings
                .iter()
                .filter(|tag| draft.contains(tag.as_str()))
                .cloned()
                .collect(),
            quoted: self.quoted(draft, 5),
            tasks: self
                .tasks
                .iter()
                .map(|(_, keys)| {
                    sections
                        .iter()
                        .map(|(_, body)| {
                            keys.iter()
                                .filter(|k| body.contains(k.as_str()))
                                .cloned()
                                .collect::<BTreeSet<String>>()
                        })
                        .max_by_key(BTreeSet::len)
                        .unwrap_or_default()
                })
                .collect(),
        }
    }

    /// Names the texts that `draft` quotes with at least `min_words` words.
    fn quoted(&self, draft: &str, min_words: usize) -> BTreeSet<String> {
        copied_quotes(draft, &self.supplied, min_words)
            .iter()
            .map(|quote| {
                self.documents
                    .iter()
                    .find(|(_, wording)| mostly_in(quote, wording))
                    .map_or_else(|| "a source".to_owned(), |(name, _)| name.clone())
            })
            .collect()
    }

    /// Records an accepted draft. What it covers must stay covered from now on.
    pub(crate) fn accept(&mut self, draft: &str, open_failures: &str) {
        open_failures.clone_into(&mut self.open_failures);
        for (_, _, text) in paragraphs(&IndexedDocument::parse(draft)) {
            if self.earlier.len() + text.len() < MAX_EARLIER_BYTES && !self.earlier.contains(text) {
                self.earlier.push_str(text);
                self.earlier.push_str("\n\n");
            }
        }
        let now = self.covered(draft);
        self.high.figures.extend(now.figures);
        self.high.labels.extend(now.labels);
        self.high.cited.extend(now.cited);
        self.high.quoted.extend(now.quoted);
        self.high.tasks.resize_with(now.tasks.len(), BTreeSet::new);
        for (high, new) in self.high.tasks.iter_mut().zip(now.tasks) {
            if new.len() > high.len() {
                *high = new;
            }
        }
    }

    /// Names required material that was covered earlier and is missing from `draft`. Anything
    /// named in an open failure may go: removing it can be the repair.
    fn losses(&self, draft: &str, corrected: &[Figure]) -> Vec<String> {
        let open_failures = self.open_failures.as_str();
        let now = self.covered(draft);
        let failing = digits_in(open_failures, 1);
        let may_go = |written: &String| {
            failing
                .iter()
                .chain(corrected)
                .any(|f| f.written == *written)
        };
        let mut out = Vec::new();
        let figures: Vec<&str> = self
            .high
            .figures
            .difference(&now.figures)
            .filter(|f| !may_go(f))
            .map(String::as_str)
            .collect();
        if !figures.is_empty() {
            out.push(format!("assignment figure(s) {}", figures.join(", ")));
        }
        out.extend(
            self.high
                .labels
                .difference(&now.labels)
                .map(|(stem, id)| format!("{stem} {id}")),
        );
        out.extend(
            self.high
                .cited
                .difference(&now.cited)
                .filter(|tag| !open_failures.contains(tag.trim_matches(['[', ']'])))
                .map(|tag| format!("the reading {tag}")),
        );
        // A shorter quotation from the same text is enough.
        out.extend(
            self.high
                .quoted
                .difference(&self.quoted(draft, 3))
                .map(|name| format!("the only quotation from {name}")),
        );
        for (((task, _), before), after) in self.tasks.iter().zip(&self.high.tasks).zip(&now.tasks)
        {
            if before.len() >= 4 && after.len() + 1 < before.len() {
                let gone: Vec<&str> = before
                    .difference(after)
                    .take(5)
                    .map(String::as_str)
                    .collect();
                out.push(format!("part of {task} ({})", gone.join(", ")));
            }
        }
        out
    }

    /// Reply to text that changes nothing. A small model that is asked for a shorter version often
    /// sends the same words again, so this names a sentence that can go.
    fn unchanged(&self, draft: &str, reqs: &Requirements) -> String {
        let over = Length::measure(draft, reqs).over;
        let same = "your text is the same as the text already there";
        if over == 0 {
            return same.into();
        }
        let doc = IndexedDocument::parse(draft);
        let spare = paragraphs(&doc)
            .into_iter()
            .filter(|(_, _, text)| is_prose(text))
            // The first sentence of a paragraph usually carries its point.
            .flat_map(|(_, _, text)| text.split_inclusive(". ").skip(1))
            .map(str::trim)
            .filter(|s| s.ends_with('.') && count_words(s) >= 6)
            .take(MAX_SPARE_SENTENCES)
            .filter(|s| self.losses(&draft.replacen(s, "", 1), &[]).is_empty())
            .min_by_key(|s| {
                let words = count_words(s);
                (words < over, words.abs_diff(over))
            });
        spare.map_or_else(
            || format!("{same}. Leave out at least {over} words"),
            |s| {
                format!(
                    "{same}. Leave out at least {over} words. This sentence could go, if the rest still makes sense without it: \"{s}\""
                )
            },
        )
    }

    /// Says why the revision must not be made, or `None` when it may.
    ///
    /// When someone asked for the change, the same call sent again confirms that a loss is wanted.
    pub(crate) fn refusal(&mut self, change: &Revision<'_>, reqs: &Requirements) -> Option<String> {
        let &Revision { before, after, .. } = change;
        if before.split_whitespace().eq(after.split_whitespace()) {
            return Some(self.unchanged(before, reqs));
        }
        let corrected = corrected_figures(before, after, |f| f.is_in(&self.figures));
        let wanted = Wanted::of(change.target);
        let sent_before = self
            .pending
            .iter()
            .any(|p| p.signature == change.signature && p.wanted == wanted);
        let objection = self.objection(change, &corrected, reqs);
        let unclear = change.unclear.clone().filter(|_| !sent_before);
        let may_confirm = self.led_by != LedBy::Writer || objection.is_none();
        let Some(reason) = objection.clone().or(unclear) else {
            for figure in &corrected {
                self.high.figures.remove(&figure.written);
            }
            self.settle(change);
            // An earlier snapshot would bring the removed section back.
            self.confirmed |= emptied_section(
                &IndexedDocument::parse(before),
                &IndexedDocument::parse(after),
            )
            .is_some();
            return None;
        };
        if !may_confirm || paragraphs(&IndexedDocument::parse(after)).is_empty() {
            return Some(reason);
        }
        // After other edits the same ID can name another paragraph.
        if sent_before {
            self.settle(change);
            self.high = Covered::default();
            self.confirmed = true;
            return None;
        }
        self.pending
            .retain(|p| p.wanted != wanted && p.signature != change.signature);
        self.pending.push(Pending {
            signature: change.signature.to_owned(),
            wanted,
            report: format!(
                "a change to '{}' was tried but not made, because {reason}",
                change.section
            ),
        });
        Some(if objection.is_none() {
            format!("{reason}. If you do mean this paragraph, send the same call again")
        } else {
            format!(
                "{reason}. If the student's feedback asks for exactly this, send the same call again"
            )
        })
    }

    fn objection(
        &self,
        change: &Revision<'_>,
        corrected: &[Figure],
        reqs: &Requirements,
    ) -> Option<String> {
        let &Revision { before, after, .. } = change;
        // Of two paragraphs that look alike, either may go.
        let said_elsewhere = self.is_said_elsewhere(change);
        if change.objection.is_some()
            && !(said_elsewhere && crate::figures::keeps_figures(before, after))
        {
            return change.objection.clone();
        }
        let old = IndexedDocument::parse(before);
        let new = IndexedDocument::parse(after);
        if let Some(name) = emptied_section(&old, &new)
            && !said_elsewhere
        {
            return Some(format!(
                "it would leave section '{name}' without text. Rewrite the section with write_section instead"
            ));
        }
        let lost = self.losses(after, corrected);
        if !lost.is_empty() {
            return Some(format!(
                "it would lose {} and nothing else in the draft covers that. Keep it and cut wording instead",
                lost.join("; ")
            ));
        }
        // The student decides about the length. It is reported, not refused.
        if change.completes || said_elsewhere || self.is_student_led() {
            return None;
        }
        let (was, now) = (Length::measure(before, reqs), Length::measure(after, reqs));
        if now.over > was.over + LENGTH_SLACK {
            Some(format!(
                "the draft would grow from {} to {} words, limit {}. Send a shorter version",
                was.total,
                now.total,
                reqs.format_rules.word_count_max.unwrap_or(0)
            ))
        } else if now.under > was.under + LENGTH_SLACK
            && (was.under == 0 || self.is_drafted(new.section_headings().len()))
        {
            Some(format!(
                "the draft would shrink from {} to {} words of text, minimum {}. Keep the detail",
                was.body,
                now.body,
                reqs.format_rules.word_count_min.unwrap_or(0)
            ))
        } else {
            None
        }
    }

    /// Whether a deletion removes one of two paragraphs that look alike.
    fn is_said_elsewhere(&self, change: &Revision<'_>) -> bool {
        let Target::Paragraph(EditOp::Delete, gone) = change.target else {
            return false;
        };
        paragraphs(&IndexedDocument::parse(change.after))
            .iter()
            .any(|(_, _, text)| looks_alike(text, gone, &self.supplied))
    }

    /// Whether a removal was confirmed since the last call.
    pub(crate) const fn take_confirmed(&mut self) -> bool {
        std::mem::replace(&mut self.confirmed, false)
    }

    /// `true` when `signature` repeats a refused call that only needs confirming.
    pub(crate) fn is_confirmation(&self, signature: &str) -> bool {
        self.pending.iter().any(|p| p.signature == signature)
    }
}

/// Leaves out the heading of a section whose only paragraph `after` no longer has.
pub(crate) fn without_emptied_section(before: &str, after: &str) -> String {
    let mut doc = IndexedDocument::parse(after);
    let Some(name) = emptied_section(&IndexedDocument::parse(before), &doc) else {
        return after.to_owned();
    };
    doc.blocks.retain(|b| {
        !matches!(b, DocBlock::Heading { level: 2, line }
            if line.trim_start_matches('#').trim() == name)
    });
    doc.render_markdown()
}

fn emptied_section(old: &IndexedDocument, new: &IndexedDocument) -> Option<String> {
    let headings = new.section_headings();
    let filled: HashSet<&str> = paragraphs(new).into_iter().map(|(_, s, _)| s).collect();
    paragraphs(old)
        .into_iter()
        .map(|(_, s, _)| s)
        .find(|s| !filled.contains(s) && headings.iter().any(|h| h == s))
        .map(str::to_owned)
}

/// Words that name a supplied item when a letter or number follows, without a plural ending.
const LABEL_STEMS: &[&str] = &[
    "document",
    "documento",
    "dokument",
    "source",
    "fuente",
    "quelle",
    "figure",
    "figura",
    "table",
    "tabla",
    "tableau",
    "tabelle",
    "exhibit",
    "text",
    "texto",
    "texte",
    "passage",
    "excerpt",
    "extract",
    "case",
    "study",
    "experiment",
    "option",
    "poem",
    "article",
    "part",
];
const CJK_LABEL_STEMS: &[&str] = &["資料", "史料", "文書", "図", "表", "자료", "문서"];

fn label_words(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect()
}

fn label_stem(word: &str) -> Option<&'static str> {
    let lower = word.to_lowercase();
    LABEL_STEMS.iter().copied().find(|stem| {
        lower
            .strip_prefix(stem)
            .is_some_and(|rest| matches!(rest, "" | "s" | "e" | "x" | "n"))
    })
}

fn is_label_id(word: &str) -> bool {
    let mut chars = word.chars();
    (word.len() == 1 && chars.next().is_some_and(|c| c.is_ascii_uppercase()))
        || (word.len() <= 2 && word.chars().all(|c| c.is_ascii_digit()))
}

fn labels_in(text: &str) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    for pair in label_words(text).windows(2) {
        if let Some(stem) = label_stem(pair[0])
            && pair[0].chars().next().is_some_and(char::is_uppercase)
            && is_label_id(pair[1])
        {
            out.insert((stem.to_owned(), pair[1].to_owned()));
        }
    }
    for stem in CJK_LABEL_STEMS {
        for (at, _) in text.match_indices(stem) {
            let rest = text[at + stem.len()..].trim_start();
            if let Some(id) = rest.chars().next().filter(char::is_ascii_alphanumeric) {
                out.insert(((*stem).to_owned(), id.to_string()));
            }
        }
    }
    out
}

fn has_label(draft: &str, (stem, id): &(String, String)) -> bool {
    if CJK_LABEL_STEMS.contains(&stem.as_str()) {
        return draft.match_indices(stem.as_str()).any(|(at, _)| {
            draft[at + stem.len()..]
                .trim_start()
                .starts_with(id.as_str())
        });
    }
    let words = label_words(draft);
    // "Documents A and B" names document B three words later.
    words.iter().enumerate().any(|(i, w)| {
        label_stem(w) == Some(stem.as_str()) && words[i + 1..].iter().take(4).any(|next| next == id)
    })
}

// ---------------------------------------------------------------------------------------------
// Markers
// ---------------------------------------------------------------------------------------------

/// The text to deliver, without working markers, and the claims whose citation was never verified.
pub(crate) fn deliverable_text(layout: &JobLayout, text: &str) -> (String, Vec<String>) {
    strip_working_markers(text, &crate::intake::read_assignment_text(layout))
}

/// Removes working markers from text that is about to be delivered. Returns the clean text and the
/// sentences that carried an unverified citation, so the handoff can name them.
fn strip_working_markers(text: &str, assignment: &str) -> (String, Vec<String>) {
    const UNVERIFIED: &[&str] = &["[citation-unverified]", "[unsourced]"];
    if !text.contains("[P") && !UNVERIFIED.iter().any(|m| text.contains(m)) {
        return (text.to_owned(), Vec::new());
    }
    let clean = |s: &str| {
        let mut s = s.to_owned();
        for marker in UNVERIFIED {
            s = s.replace(&format!(" {marker}"), "").replace(marker, "");
        }
        s
    };
    let mut flagged = Vec::new();
    let mut lines = Vec::new();
    for line in text.lines() {
        let line = strip_paragraph_marker(line, assignment);
        for marker in UNVERIFIED {
            for (at, _) in line.match_indices(marker) {
                let before = clean(&line[..at]);
                let before = before.trim_end().trim_end_matches(['.', '!', '?']);
                let start = before.rfind(['.', '!', '?']).map_or(0, |p| p + 1);
                let sentence = before[start..].trim();
                let words = sentence.split_whitespace().count();
                let sentence = if words < 4 { before.trim() } else { sentence };
                flagged.push(crate::passages::bounded_unicode_excerpt(sentence, 160));
            }
        }
        lines.push(clean(line));
    }
    (lines.join("\n"), flagged)
}

#[cfg(test)]
mod tests;
