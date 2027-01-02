//! Measures a draft before and after an edit, so that revising never makes it worse.
//!
//! Small local models revise in three harmful ways. They send a whole section to a tool that
//! replaces one paragraph, which leaves the old paragraphs next to the new ones. They meet a word
//! limit by deleting a required part. And they cannot act on "too long" unless they are told how
//! many words to cut and where. This module finds what an edit really rewrites ([`plan_edit`]),
//! refuses a revision that loses, repeats or inflates text ([`Guard::refusal`]), and describes each
//! open problem with a number and an action ([`text_problems`]).

use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;
use std::fs;

use crate::edits::{DocBlock, EditOp, IndexedDocument};
use crate::harness::extract_rubric_match_tokens;
use crate::helpers::{count_words, fold_latin_diacritics};
use crate::paths::JobLayout;
use crate::schema::{OutputMode, Requirements};
use crate::sources::SourceRecord;

type Shingles = HashSet<[String; 3]>;

/// A paragraph shorter than this is too small to judge as a rewrite or a repeat.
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

    /// See [`normalize_citation_form`].
    pub(crate) fn normalize_citations<'a>(
        &self,
        text: &str,
        source_ids: impl Iterator<Item = &'a str>,
    ) -> String {
        normalize_citation_form(text, source_ids, &self.assignment)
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
            if let Some((name, words)) = sections.first() {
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
    let verse = lines.len() >= 3 && count_words(text) / lines.len() < 9;
    !structural && !verse
}

/// Pairs of paragraphs that say the same thing in nearly the same words, later one first.
fn repeats(doc: &IndexedDocument, supplied: &Supplied) -> Vec<(String, String, String)> {
    let list: Vec<(&str, &str, Shingles)> = paragraphs(doc)
        .into_iter()
        .filter(|(_, _, text)| count_words(text) >= MIN_REPEAT_WORDS && is_prose(text))
        .map(|(id, section, text)| {
            let own = shingles(text)
                .difference(&supplied.assignment_shingles)
                .cloned()
                .collect();
            (id, section, own)
        })
        .collect();
    let mut out = Vec::new();
    for (i, (id_a, section_a, a)) in list.iter().enumerate() {
        for (id_b, _, b) in &list[i + 1..] {
            if a.len().min(b.len()) >= 10 && containment(a, b) >= 0.5 {
                out.push((
                    (*id_b).to_owned(),
                    (*id_a).to_owned(),
                    (*section_a).to_owned(),
                ));
            }
        }
    }
    out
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

/// Problems in the wording itself: repeated paragraphs (these must block a finish) and sections
/// that are mostly quotation.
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
    let mut quoted = Vec::new();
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

/// What an edit does once its text has been compared with the draft.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PlannedEdit {
    pub(crate) markdown: String,
    /// Paragraphs the text replaced (empty for an insertion).
    pub(crate) replaced: Vec<String>,
    /// `true` when those are not simply the paragraph that was asked for.
    pub(crate) redirected: bool,
}

/// Applies `op` to paragraph `id`, letting the text decide what it rewrites.
///
/// Small models use `P2` for "section 2" and send the whole section. Text that matches other
/// paragraphs replaces those paragraphs instead of landing beside them.
pub(crate) fn plan_edit(
    doc: &IndexedDocument,
    id: &str,
    op: EditOp,
    text: &str,
    supplied: &Supplied,
) -> Result<PlannedEdit, String> {
    // Replies show IDs as `[P2]`, and models copy them with the brackets.
    let id = id
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_uppercase();
    let id = id.as_str();
    let all = paragraphs(doc);
    let Some(&(_, home, target)) = all.iter().find(|(pid, _, _)| *pid == id) else {
        return Err(format!("there is no paragraph '{id}'"));
    };
    if op == EditOp::Delete {
        return Ok(PlannedEdit {
            markdown: splice(doc, &[id.to_owned()], None),
            replaced: vec![id.to_owned()],
            redirected: false,
        });
    }

    let text = strip_edit_wrapping(text, doc)?;
    let sent: Shingles = shingles(&text);
    let target_shingles = shingles(target);
    let hits_target = containment(&sent, &target_shingles) >= 0.35
        || (count_words(target) < MIN_MATCH_WORDS && !target_shingles.is_disjoint(&sent));

    // Match the other paragraphs only on wording that neither the target nor the assignment has.
    let mut matched: Vec<(&str, &str)> = Vec::new();
    for &(pid, section, body) in &all {
        if pid == id || count_words(body) < MIN_MATCH_WORDS {
            continue;
        }
        let own: Shingles = shingles(body)
            .into_iter()
            .filter(|s| !target_shingles.contains(s) && !supplied.assignment_shingles.contains(s))
            .collect();
        if own.len() < 8 {
            continue;
        }
        let shared: Shingles = own.intersection(&sent).cloned().collect();
        if share(shared.len(), own.len()) >= 0.35
            || (share(shared.len(), sent.len()) >= 0.35 && shared.len() >= 8)
        {
            matched.push((pid, section));
        }
    }

    let mut replaced: Vec<String> = Vec::new();
    if matched.is_empty() {
        // Text inserted after a paragraph that it repeats is a longer version of that paragraph.
        let repeats_target = count_words(target) >= MIN_MATCH_WORDS
            && share(
                target_shingles.intersection(&sent).count(),
                target_shingles.len(),
            ) >= 0.5;
        if op == EditOp::Replace || repeats_target {
            replaced.push(id.to_owned());
        }
    } else {
        let section = matched[0].1;
        if matched.iter().any(|(_, s)| *s != section) {
            return Err(
                "the text covers more than one section. Send each section with its own write_section call"
                    .into(),
            );
        }
        if section != home && hits_target && op == EditOp::Replace {
            // A real edit of the target that borrows from elsewhere. The repeat check judges it.
            replaced.push(id.to_owned());
        } else {
            replaced = matched.iter().map(|(pid, _)| (*pid).to_owned()).collect();
            // Text no longer than what it matched leaves no room for the target's content.
            let matched_words: usize = all
                .iter()
                .filter(|(pid, _, _)| replaced.iter().any(|r| r == pid))
                .map(|(_, _, body)| count_words(body))
                .sum();
            let only_neighbours = count_words(&text) * 5 <= matched_words * 6;
            let covers_target = hits_target || (op == EditOp::Replace && !only_neighbours);
            if section == home && covers_target {
                replaced.push(id.to_owned());
            }
        }
    }
    let redirected = !replaced.is_empty() && (replaced.len() > 1 || replaced[0] != id);
    let markdown = if replaced.is_empty() {
        splice_after(doc, id, &text)
    } else {
        splice(doc, &replaced, Some(&text))
    };
    // Report the IDs in document order.
    replaced = all
        .iter()
        .filter(|(pid, _, _)| replaced.iter().any(|r| r == pid))
        .map(|(pid, _, _)| (*pid).to_owned())
        .collect();
    Ok(PlannedEdit {
        markdown,
        replaced,
        redirected,
    })
}

/// Drops `[P3]` markers and a repeated section heading that the model copied into its text.
fn strip_edit_wrapping(text: &str, doc: &IndexedDocument) -> Result<String, String> {
    let sent = IndexedDocument::parse(text);
    let headings = sent.section_headings();
    let known = doc.section_headings();
    if headings.len() > 1
        || headings
            .iter()
            .any(|h| !known.iter().any(|k| k.eq_ignore_ascii_case(h)))
    {
        return Err(
            "the text contains '##' headings. Use write_section, one call for each section".into(),
        );
    }
    let cleaned: Vec<String> = sent
        .blocks
        .iter()
        .filter_map(|b| match b {
            DocBlock::Paragraph { text, .. } => Some(strip_paragraph_marker(text).to_owned()),
            DocBlock::Heading { .. } => None,
        })
        .filter(|t| !t.trim().is_empty())
        .collect();
    if cleaned.is_empty() {
        return Err("the text is empty".into());
    }
    Ok(cleaned.join("\n\n"))
}

/// Removes a leading `[P12]` marker. Lines without one are returned unchanged.
fn strip_paragraph_marker(text: &str) -> &str {
    let Some(rest) = text.trim_start().strip_prefix("[P") else {
        return text;
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    match rest[digits..].strip_prefix(']') {
        Some(after) if digits > 0 => after.trim_start(),
        _ => text,
    }
}

fn splice(doc: &IndexedDocument, replaced: &[String], text: Option<&str>) -> String {
    let mut text = text;
    let blocks = doc
        .blocks
        .iter()
        .filter_map(|block| match block {
            DocBlock::Paragraph {
                id,
                section_heading,
                ..
            } if replaced.contains(id) => text.take().map(|t| DocBlock::Paragraph {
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

/// Index of the section that `body` rewrites under another name, if it clearly is one.
pub(crate) fn renamed_section(bodies: &[&str], body: &str, supplied: &Supplied) -> Option<usize> {
    let own = |t: &str| -> Shingles {
        shingles(t)
            .difference(&supplied.assignment_shingles)
            .cloned()
            .collect()
    };
    let new = own(body);
    bodies.iter().position(|old| {
        let old = own(old);
        old.len().min(new.len()) >= 20
            && share(old.intersection(&new).count(), old.len().max(new.len())) >= 0.5
    })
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

/// Remembers what the draft has covered and refuses revisions that lose it.
pub(crate) struct Guard {
    supplied: Supplied,
    readings: Vec<String>,
    /// Wording of each named document that the assignment prints.
    documents: Vec<(String, Shingles)>,
    figures: BTreeSet<String>,
    labels: BTreeSet<(String, String)>,
    tasks: Vec<(String, Vec<String>)>,
    expected_sections: usize,
    high: Covered,
    /// Set when the student asked for a change. They may want something removed.
    student_led: bool,
    awaiting_confirmation: Option<String>,
    confirmed: bool,
    /// Checks that the current draft fails.
    open_failures: String,
}

impl Guard {
    pub(crate) fn new(
        layout: &JobLayout,
        reqs: &Requirements,
        sources: &[SourceRecord],
        student_led: bool,
    ) -> Self {
        let supplied = Supplied::load(layout, sources);
        let limits = [
            reqs.format_rules.word_count_min,
            reqs.format_rules.word_count_max,
        ]
        .map(|n| n.map_or_else(String::new, |n| n.to_string()));
        let mut figures = figures_in(&supplied.assignment, 2);
        figures.retain(|f| !limits.contains(f));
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
            student_led,
            awaiting_confirmation: None,
            confirmed: false,
            open_failures: String::new(),
        }
    }

    pub(crate) const fn supplied(&self) -> &Supplied {
        &self.supplied
    }

    /// `true` once the draft has a section for each required part, so being short is a problem
    /// and not just work in progress.
    pub(crate) const fn is_drafted(&self, sections: usize) -> bool {
        sections >= self.expected_sections
    }

    fn covered(&self, draft: &str) -> Covered {
        let doc = IndexedDocument::parse(draft);
        let present = figures_in(draft, 1);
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
            figures: self.figures.intersection(&present).cloned().collect(),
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
    fn losses(&self, draft: &str) -> Vec<String> {
        let open_failures = self.open_failures.as_str();
        let now = self.covered(draft);
        let failing = figures_in(open_failures, 1);
        let mut out = Vec::new();
        let figures: Vec<&str> = self
            .high
            .figures
            .difference(&now.figures)
            .filter(|f| !failing.contains(*f))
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
            .filter(|s| self.losses(&draft.replacen(s, "", 1)).is_empty())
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

    /// Says why `after` must not replace `before`, or `None` when it may.
    ///
    /// `signature` identifies the call. When the student asked for the change, the same call sent
    /// again confirms that a loss or a growth is wanted. With `completes`, the call rewrites a
    /// section that was cut short, so its length may change.
    pub(crate) fn refusal(
        &mut self,
        before: &str,
        after: &str,
        reqs: &Requirements,
        signature: &str,
        completes: bool,
    ) -> Option<String> {
        if before.split_whitespace().eq(after.split_whitespace()) {
            return Some(self.unchanged(before, reqs));
        }
        let old = IndexedDocument::parse(before);
        let new = IndexedDocument::parse(after);
        if let Some(name) = emptied_section(&old, &new) {
            return Some(format!(
                "it would leave section '{name}' without text. Rewrite the section with write_section instead"
            ));
        }
        let new_repeats = repeats(&new, &self.supplied);
        if new_repeats.len() > repeats(&old, &self.supplied).len() {
            let (_, _, section) = &new_repeats[new_repeats.len() - 1];
            return Some(format!(
                "its text already appears in '{section}', so the draft would say it twice. To change a whole section, call write_section with that heading"
            ));
        }
        let (was, now) = (Length::measure(before, reqs), Length::measure(after, reqs));
        let lost = self.losses(after);
        let reason = if !lost.is_empty() {
            format!(
                "it would lose {} and nothing else in the draft covers that. Keep it and cut wording instead",
                lost.join("; ")
            )
        } else if completes {
            return None;
        } else if now.over > was.over + LENGTH_SLACK {
            format!(
                "the draft would grow from {} to {} words, limit {}. Send a shorter version",
                was.total,
                now.total,
                reqs.format_rules.word_count_max.unwrap_or(0)
            )
        } else if now.under > was.under + LENGTH_SLACK
            && self.is_drafted(new.section_headings().len())
        {
            format!(
                "the draft would shrink from {} to {} words of text, minimum {}. Keep the detail",
                was.body,
                now.body,
                reqs.format_rules.word_count_min.unwrap_or(0)
            )
        } else {
            return None;
        };
        if self.student_led {
            if self.awaiting_confirmation.as_deref() == Some(signature) {
                self.awaiting_confirmation = None;
                self.high = Covered::default();
                self.confirmed = true;
                return None;
            }
            self.awaiting_confirmation = Some(signature.to_owned());
            return Some(format!(
                "{reason}. If the student's feedback asks for exactly this, send the same call again"
            ));
        }
        Some(reason)
    }

    /// Whether the student confirmed a removal since the last call.
    pub(crate) const fn take_confirmed(&mut self) -> bool {
        std::mem::replace(&mut self.confirmed, false)
    }

    /// `true` when `signature` repeats a refused call that only needs confirming.
    pub(crate) fn is_confirmation(&self, signature: &str) -> bool {
        self.awaiting_confirmation.as_deref() == Some(signature)
    }
}

fn emptied_section(old: &IndexedDocument, new: &IndexedDocument) -> Option<String> {
    let filled: HashSet<&str> = paragraphs(new).into_iter().map(|(_, s, _)| s).collect();
    paragraphs(old)
        .into_iter()
        .map(|(_, s, _)| s)
        .find(|s| !filled.contains(s))
        .map(str::to_owned)
}

/// Numbers in `text` with at least `min_digits` digits, written one way (`2.50`, `2,50` -> `2.5`).
fn figures_in(text: &str, min_digits: usize) -> BTreeSet<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = BTreeSet::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len()
            && (chars[i].is_ascii_digit()
                || (matches!(chars[i], '.' | ',')
                    && chars.get(i + 1).is_some_and(char::is_ascii_digit)))
        {
            i += 1;
        }
        // `H2` and `S1` are names, not figures.
        if start > 0 && chars[start - 1].is_alphabetic() && chars[start - 1].is_ascii() {
            continue;
        }
        let raw: String = chars[start..i].iter().collect();
        if raw.chars().filter(char::is_ascii_digit).count() >= min_digits {
            out.insert(canonical_figure(&raw));
        }
    }
    out
}

fn canonical_figure(raw: &str) -> String {
    let groups: Vec<&str> = raw.split(',').collect();
    let thousands = groups.len() > 1
        && groups[0].len() <= 3
        && groups[0] != "0"
        && groups[1..]
            .iter()
            .all(|g| g.split('.').next().is_some_and(|d| d.len() == 3));
    let plain = if thousands {
        groups.concat()
    } else {
        raw.replace(',', ".")
    };
    if plain.matches('.').count() == 1 {
        plain.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        plain
    }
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

/// Turns `(S1)` into the citation form `[S1]` for sources that exist, unless the assignment itself
/// uses the name `S1` for something.
fn normalize_citation_form<'a>(
    text: &str,
    source_ids: impl Iterator<Item = &'a str>,
    assignment: &str,
) -> String {
    let taken = label_words(assignment);
    let mut out = text.to_owned();
    for id in source_ids.filter(|id| !taken.contains(id)) {
        out = out.replace(&format!("({id})"), &format!("[{id}]"));
    }
    out
}

/// The text to deliver, without working markers, and the claims whose citation was never verified.
pub(crate) fn deliverable_text(
    layout: &JobLayout,
    text: &str,
    sources: &[SourceRecord],
) -> (String, Vec<String>) {
    let assignment = crate::intake::read_assignment_text(layout);
    let text = normalize_citation_form(text, sources.iter().map(|s| s.id.as_str()), &assignment);
    strip_working_markers(&text)
}

/// Removes working markers from text that is about to be delivered. Returns the clean text and the
/// sentences that carried an unverified citation, so the handoff can name them.
fn strip_working_markers(text: &str) -> (String, Vec<String>) {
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
        let line = strip_paragraph_marker(line);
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
