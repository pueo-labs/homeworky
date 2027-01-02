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

mod relation;
use relation::{Figure, Relation, all_figures, corrected_figures, digits_in, relation};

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
    /// Names such as `S1` that the assignment or a source uses for something of its own.
    own_names: HashSet<String>,
}

/// Words that look like a source ID.
fn id_like_words(text: &str) -> impl Iterator<Item = String> + '_ {
    label_words(text)
        .into_iter()
        .filter(|w| w.len() <= 4 && w.starts_with('S'))
        .map(str::to_owned)
}

impl Supplied {
    pub(crate) fn load(layout: &JobLayout, sources: &[SourceRecord]) -> Self {
        let assignment = crate::intake::read_assignment_text(layout);
        let assignment_shingles = shingles(&assignment);
        let mut all_shingles = assignment_shingles.clone();
        let mut own_names: HashSet<String> = id_like_words(&assignment).collect();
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
            own_names.extend(id_like_words(&text[..end]));
        }
        Self {
            assignment,
            assignment_shingles,
            all_shingles,
            own_names,
        }
    }

    /// See [`normalize_citation_form`].
    pub(crate) fn normalize_citations<'a>(
        &self,
        text: &str,
        source_ids: impl Iterator<Item = &'a str>,
    ) -> String {
        normalize_citation_form(text, source_ids, &self.own_names)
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

/// Pairs of paragraphs that say the same thing in nearly the same words, later one first.
fn repeats(doc: &IndexedDocument, supplied: &Supplied) -> Vec<(String, String, String)> {
    alike(doc, supplied, Relation::Rewrite)
}

/// Pairs of paragraphs worded alike that stand in this `relation`, later one first.
fn alike(
    doc: &IndexedDocument,
    supplied: &Supplied,
    wanted: Relation,
) -> Vec<(String, String, String)> {
    let list: Vec<(&str, &str, &str, Shingles)> = paragraphs(doc)
        .into_iter()
        .filter(|(_, _, text)| count_words(text) >= MIN_REPEAT_WORDS && is_prose(text))
        .map(|(id, section, text)| {
            let own = shingles(text)
                .difference(&supplied.assignment_shingles)
                .cloned()
                .collect();
            (id, section, text, own)
        })
        .collect();
    let mut out = Vec::new();
    for (i, (id_a, section_a, text_a, a)) in list.iter().enumerate() {
        for (id_b, _, text_b, b) in &list[i + 1..] {
            if a.len().min(b.len()) >= 10
                && containment(a, b) >= 0.5
                && relation(text_a, text_b) == wanted
            {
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

/// Problems in the wording itself: repeated paragraphs (these must block a finish), and then
/// paragraphs that may be repeats and sections that are mostly quotation.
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
    let mut quoted: Vec<Problem> = alike(&doc, supplied, Relation::Unsure)
        .into_iter()
        .take(2)
        .map(|(later, earlier, section)| Problem {
            what: format!(
                "[{later}] is worded like [{earlier}] in '{section}' and may say the same thing"
            ),
            fix: "keep both if they are about different things, or delete one".into(),
        })
        .collect();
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
    /// Paragraphs that are worded alike but say something else, so they were kept.
    pub(crate) kept: Vec<String>,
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
            kept: Vec::new(),
        });
    }

    let text = strip_edit_wrapping(text, doc, supplied)?;
    let same_words = |body: &str| words_of(body) == words_of(&text);
    let refrain = is_verse(&text)
        || (count_words(&text) < MIN_REPEAT_WORDS && all.iter().any(|(_, _, b)| same_words(b)));
    if op == EditOp::InsertAfter && refrain {
        return Ok(PlannedEdit {
            markdown: splice_after(doc, id, &text),
            replaced: Vec::new(),
            redirected: false,
            kept: Vec::new(),
        });
    }
    let sent: Shingles = shingles(&text);
    let target_shingles = shingles(target);
    let hits_target = containment(&sent, &target_shingles) >= 0.35
        || (count_words(target) < MIN_MATCH_WORDS && !target_shingles.is_disjoint(&sent));

    let (matched, mut kept) = close_paragraphs(&all, id, &text, supplied);

    let mut replaced: Vec<String> = Vec::new();
    if matched.is_empty() {
        // Text inserted after a paragraph that it repeats is a longer version of that paragraph.
        let repeats_target = count_words(target) >= MIN_MATCH_WORDS
            && share(
                target_shingles.intersection(&sent).count(),
                target_shingles.len(),
            ) >= 0.5;
        if op == EditOp::Replace {
            if !hits_target && !kept.is_empty() && count_words(target) >= MIN_MATCH_WORDS {
                return Err(format!(
                    "your text is worded like [{}], and [{id}] is about something else. Name the paragraph you want to change, or add new text with insert_after",
                    kept.join("], [")
                ));
            }
            replaced.push(id.to_owned());
        } else if repeats_target {
            if relation(target, &text) == Relation::Rewrite {
                replaced.push(id.to_owned());
            } else {
                kept.push(id.to_owned());
            }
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
    let redirected = !replaced.is_empty()
        && (op == EditOp::InsertAfter || replaced.len() > 1 || replaced[0] != id);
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
        kept,
    })
}

/// Paragraphs other than `id` that `text` rewrites, each with its section, and paragraphs that are
/// only worded like it.
fn close_paragraphs<'a>(
    all: &[(&'a str, &'a str, &'a str)],
    id: &str,
    text: &str,
    supplied: &Supplied,
) -> (Vec<(&'a str, &'a str)>, Vec<String>) {
    let sent = shingles(text);
    let target = all
        .iter()
        .find(|(pid, _, _)| *pid == id)
        .map_or_else(Shingles::new, |(_, _, body)| shingles(body));
    let mut matched = Vec::new();
    let mut kept = Vec::new();
    for &(pid, section, body) in all {
        if pid == id || count_words(body) < MIN_MATCH_WORDS {
            continue;
        }
        // Only wording that neither the target nor the assignment has can show a match.
        let own: Shingles = shingles(body)
            .into_iter()
            .filter(|s| !target.contains(s) && !supplied.assignment_shingles.contains(s))
            .collect();
        if own.len() < 8 {
            continue;
        }
        let shared = own.intersection(&sent).count();
        let close =
            share(shared, own.len()) >= 0.35 || (share(shared, sent.len()) >= 0.35 && shared >= 8);
        if close && relation(body, text) == Relation::Rewrite {
            matched.push((pid, section));
        } else if close {
            kept.push(pid.to_owned());
        }
    }
    (matched, kept)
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
/// `sections` holds a title and a body for each.
pub(crate) fn renamed_section(
    sections: &[(&str, &str)],
    heading: &str,
    body: &str,
    supplied: &Supplied,
) -> Option<usize> {
    if is_verse(body) {
        return None;
    }
    let same = words_of(body);
    sections.iter().position(|(title, old)| {
        words_of(old) == same && !numbered_apart(title, heading)
            || much_alike(old, body, supplied)
                && !numbered_apart(title, heading)
                && relation(old, body) == Relation::Rewrite
    })
}

/// Title of a section that is worded like `body` but says something else.
pub(crate) fn section_alike<'a>(
    sections: &[(&'a str, &str)],
    heading: &str,
    body: &str,
    supplied: &Supplied,
) -> Option<&'a str> {
    sections
        .iter()
        .find(|(title, old)| *title != heading && much_alike(old, body, supplied))
        .map(|(title, _)| *title)
}

fn much_alike(old: &str, new: &str, supplied: &Supplied) -> bool {
    let own = |t: &str| -> Shingles {
        shingles(t)
            .difference(&supplied.assignment_shingles)
            .cloned()
            .collect()
    };
    let (old, new) = (own(old), own(new));
    old.len().min(new.len()) >= 20
        && share(old.intersection(&new).count(), old.len().max(new.len())) >= 0.5
}

/// `Trial 1` and `Trial 2`, or `Plant A` and `Plant B`, are two things.
fn numbered_apart(a: &str, b: &str) -> bool {
    let marks = |title: &str| -> Vec<String> {
        label_words(title)
            .into_iter()
            .filter(|w| is_label_id(w))
            .map(str::to_owned)
            .collect()
    };
    let (a, b) = (marks(a), marks(b));
    !a.is_empty() && !b.is_empty() && a != b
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

struct Pending {
    signature: String,
    section: String,
    reason: String,
}

/// A proposed change of the whole draft.
pub(crate) struct Revision<'a> {
    pub(crate) before: &'a str,
    pub(crate) after: &'a str,
    /// Identifies the call, so that the same call sent again counts as a confirmation.
    pub(crate) signature: &'a str,
    /// The section that changes.
    pub(crate) section: &'a str,
    /// The call rewrites a section that was cut short, so its length may change.
    pub(crate) completes: bool,
    /// An objection from another check.
    pub(crate) objection: Option<String>,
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
    /// A refused call that only needs to be sent again.
    awaiting_confirmation: Option<Pending>,
    confirmed: bool,
    /// Checks that the current draft fails.
    open_failures: String,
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
            awaiting_confirmation: None,
            confirmed: false,
            open_failures: String::new(),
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

    /// A change that was refused, could have been confirmed, and was not.
    pub(crate) fn not_applied(&self) -> Option<String> {
        self.awaiting_confirmation.as_ref().map(|p| {
            format!(
                "a requested change to '{}' was not made, because {}",
                p.section, p.reason
            )
        })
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
        let Some(reason) = self.objection(change, &corrected, reqs) else {
            for figure in &corrected {
                self.high.figures.remove(&figure.written);
            }
            if self
                .awaiting_confirmation
                .as_ref()
                .is_some_and(|p| p.section == change.section)
            {
                self.awaiting_confirmation = None;
            }
            return None;
        };
        if self.led_by == LedBy::Writer || paragraphs(&IndexedDocument::parse(after)).is_empty() {
            return Some(reason);
        }
        if self.is_confirmation(change.signature) {
            self.awaiting_confirmation = None;
            self.high = Covered::default();
            self.confirmed = true;
            return None;
        }
        self.awaiting_confirmation = Some(Pending {
            signature: change.signature.to_owned(),
            section: change.section.to_owned(),
            reason: reason.clone(),
        });
        Some(format!(
            "{reason}. If the student's feedback asks for exactly this, send the same call again"
        ))
    }

    fn objection(
        &self,
        change: &Revision<'_>,
        corrected: &[Figure],
        reqs: &Requirements,
    ) -> Option<String> {
        let &Revision { before, after, .. } = change;
        if change.objection.is_some() {
            return change.objection.clone();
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
        let lost = self.losses(after, corrected);
        if !lost.is_empty() {
            return Some(format!(
                "it would lose {} and nothing else in the draft covers that. Keep it and cut wording instead",
                lost.join("; ")
            ));
        }
        // The student decides about the length. It is reported, not refused.
        if change.completes || self.is_student_led() {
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

    /// Whether the student confirmed a removal since the last call.
    pub(crate) const fn take_confirmed(&mut self) -> bool {
        std::mem::replace(&mut self.confirmed, false)
    }

    /// `true` when `signature` repeats a refused call that only needs confirming.
    pub(crate) fn is_confirmation(&self, signature: &str) -> bool {
        self.awaiting_confirmation
            .as_ref()
            .is_some_and(|p| p.signature == signature)
    }
}

/// Section of paragraph `id`.
pub(crate) fn section_of<'a>(doc: &'a IndexedDocument, id: &str) -> &'a str {
    let id = id.trim_matches(|c: char| !c.is_alphanumeric());
    paragraphs(doc)
        .into_iter()
        .find(|(pid, _, _)| pid.eq_ignore_ascii_case(id))
        .map_or("the draft", |(_, section, _)| section)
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

/// Turns `(S1)` into the citation form `[S1]` for sources that exist.
///
/// `S1` is also a heart sound, a spin state and a switch, so this needs certainty: every `(S1)`
/// ends a clause, `S1` never stands alone in the text, neither the assignment nor a source uses
/// the name, and no word just before it can be what the `S` stands for.
fn normalize_citation_form<'a>(
    text: &str,
    source_ids: impl Iterator<Item = &'a str>,
    own_names: &HashSet<String>,
) -> String {
    let mut out = text.to_owned();
    for id in source_ids.filter(|id| !own_names.contains(*id)) {
        let tag = format!("({id})");
        let cited = format!("[{id}]");
        let named = label_words(&out).iter().filter(|w| *w == &id).count()
            > out.matches(&tag).count() + out.matches(&cited).count();
        let certain = !named
            && out.match_indices(&tag).all(|(at, _)| {
                let ends_clause = out[at + tag.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| matches!(c, '.' | ',' | ';' | '!' | '?' | '\n' | '\u{3002}'));
                let clause = &out[..at];
                let may_abbreviate = words_of(&clause[clause.rfind('\n').map_or(0, |n| n + 1)..])
                    .iter()
                    .rev()
                    .take(4)
                    .any(|w| w.len() >= 4 && w.starts_with('s'));
                ends_clause && !may_abbreviate
            });
        if certain {
            out = out.replace(&tag, &cited);
        }
    }
    out
}

/// The text to deliver, without working markers, and the claims whose citation was never verified.
pub(crate) fn deliverable_text(
    layout: &JobLayout,
    text: &str,
    sources: &[SourceRecord],
) -> (String, Vec<String>) {
    let supplied = Supplied::load(layout, sources);
    let text = supplied.normalize_citations(text, sources.iter().map(|s| s.id.as_str()));
    strip_working_markers(&text, &supplied.assignment)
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
