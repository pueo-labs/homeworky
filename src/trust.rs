//! The "Check these first" list: what a reader of a draft should look at before anything else.
//!
//! The list names sources, quotations and figures that are in none of the student's materials, and
//! calculations that do not come out. The program looks nothing up, so it never says that a source
//! is invented. It says that the source is not in the materials and asks the reader to check.
//!
//! One report is written to `work/<job-id>/notes/trust-check.json`. The handoff, the command line,
//! the terminal app and the desktop app all show that same list.

mod references;

use std::fmt::Write as _;
use std::fs;
use std::io;

use crate::json::{self, JsonValue};
use crate::passages::{ClaimCheckRow, ClaimSupportStatus, bounded_unicode_excerpt};
use crate::paths::{JobLayout, write_atomic};
use crate::quality::{Trace, trace_draft};
use crate::sources::{SourceKind, SourceRecord, extract_cited_source_ids};

/// Schema label of the saved report.
pub const TRUST_SCHEMA: &str = "homeworky.trust-check.v1";
/// Most items shown. The saved report holds the rest.
pub const MAX_SHOWN: usize = 10;
const MAX_EXCERPT: usize = 240;
/// More figures than this become one item, so that a long calculation cannot bury a source.
const MAX_SINGLE_FIGURES: usize = 3;
const MAX_STATEMENTS: usize = 400;

/// Instruction for every prompt that writes or rewrites a draft. Kept short for small windows.
pub(crate) const SOURCE_RULE: &str = "Never invent a source, author, year, study or quotation: name only those in the assignment or the supplied sources. Add no reference list and no citations unless the assignment asks for them. Where a source is needed and none was supplied, write [add your source].";

/// What kind of problem an item is, most serious first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConcernKind {
    /// The draft stops early or answers were cut off.
    Unfinished,
    /// A source that is in none of the materials.
    Source,
    /// A quotation that is in none of the materials.
    Quotation,
    /// A figure that differs from the one in the assignment.
    Contradiction,
    /// A calculation whose two sides disagree.
    Calculation,
    /// A measured figure found nowhere and not worked out.
    Figure,
    /// A gap the student has to fill in.
    Placeholder,
}

impl ConcernKind {
    const ALL: [Self; 7] = [
        Self::Unfinished,
        Self::Source,
        Self::Quotation,
        Self::Contradiction,
        Self::Calculation,
        Self::Figure,
        Self::Placeholder,
    ];

    /// Stable lowercase name used in the saved report.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unfinished => "unfinished",
            Self::Source => "source",
            Self::Quotation => "quotation",
            Self::Contradiction => "contradiction",
            Self::Calculation => "calculation",
            Self::Figure => "figure",
            Self::Placeholder => "placeholder",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Unfinished => "Not finished",
            Self::Source => "Source",
            Self::Quotation => "Quotation",
            Self::Contradiction => "Different number",
            Self::Calculation => "Calculation",
            Self::Figure => "Number",
            Self::Placeholder => "To fill in",
        }
    }
}

/// One thing to check, with the exact words of the draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Concern {
    /// What kind of problem it is.
    pub kind: ConcernKind,
    /// Words of the draft. Empty when the item is about the draft as a whole.
    pub excerpt: String,
    /// What to do about it.
    pub advice: String,
}

impl Concern {
    fn new(kind: ConcernKind, excerpt: &str, advice: impl Into<String>) -> Self {
        Self {
            kind,
            excerpt: bounded_unicode_excerpt(excerpt, MAX_EXCERPT),
            advice: advice.into(),
        }
    }

    /// One plain line, the same on every surface.
    #[must_use]
    pub fn line(&self) -> String {
        if self.excerpt.is_empty() {
            return format!("{}: {}", self.kind.label(), self.advice);
        }
        format!(
            "{}: \"{}\" {}",
            self.kind.label(),
            self.excerpt,
            self.advice
        )
    }
}

/// Result of the trust check for one delivered draft.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrustReport {
    /// Things to check, most serious first.
    pub concerns: Vec<Concern>,
    /// Statements whose figures and quotations are all in the materials or were recalculated.
    pub matched: Vec<String>,
    /// Statements that hold no figure or quotation to compare.
    pub not_compared: Vec<String>,
    /// Whether the assignment text was there to compare with.
    pub compared: bool,
}

/// What the draft is compared with.
#[derive(Clone, Debug, Default)]
pub struct Materials {
    /// The assignment as supplied.
    pub assignment: String,
    /// Text of each supplied reading, with its title and address.
    pub readings: Vec<String>,
    /// Numbers of the readings, such as `S2`, which a reference list may use.
    pub reading_ids: Vec<String>,
    /// Every source number a draft may cite.
    pub known_ids: Vec<String>,
    /// Those of them that are notes a model wrote during the run.
    pub model_note_ids: Vec<String>,
}

impl Materials {
    /// Reads the assignment and the supplied readings of a job. Notes that a model wrote are left
    /// out: a source that only a model named is not something the student has.
    #[must_use]
    pub fn of_job(layout: &JobLayout, sources: &[SourceRecord]) -> Self {
        let mut out = Self {
            assignment: crate::intake::read_assignment_text(layout).replace("\r\n", "\n"),
            known_ids: sources.iter().map(|s| s.id.clone()).collect(),
            model_note_ids: sources
                .iter()
                .filter(|s| s.kind == SourceKind::ModelResearch)
                .map(|s| s.id.clone())
                .collect(),
            ..Self::default()
        };
        let readings = sources
            .iter()
            .filter(|s| s.kind != SourceKind::ModelResearch && s.route != "assignment-brief");
        for source in readings {
            let text = crate::passages::load_source_full_text(layout.work_dir(), source);
            out.readings.push(format!(
                "{}\n{}\n{}",
                source.title,
                source.url_or_citation,
                text.replace("\r\n", "\n")
            ));
            out.reading_ids.push(source.id.clone());
        }
        // What the student asked to change is also theirs.
        if let Ok(feedback) = fs::read_to_string(layout.notes_dir().join("retune-feedback.md")) {
            out.readings.push(feedback);
        }
        out
    }
}

/// Checks `draft` against `materials`. `unfinished` is the notice of a draft that stops early.
#[must_use]
pub fn check_draft(materials: &Materials, draft: &str, unfinished: Option<&str>) -> TrustReport {
    check_and_trace(materials, draft, unfinished).0
}

/// What [`TrustReport::settle_claims`] needs to know about the draft.
pub(crate) struct Traced {
    trace: Trace,
    entries: Vec<String>,
}

pub(crate) fn check_and_trace(
    materials: &Materials,
    draft: &str,
    unfinished: Option<&str>,
) -> (TrustReport, Traced) {
    let mut report = TrustReport {
        compared: !materials.assignment.trim().is_empty(),
        ..TrustReport::default()
    };
    if let Some(note) = unfinished {
        let note = note.trim_start_matches("> ").replace("**", "");
        report
            .concerns
            .push(Concern::new(ConcernKind::Unfinished, "", note));
    }
    let parts = references::split_references(draft);
    check_sources(materials, draft, &parts, &mut report);
    let trace = if report.compared {
        trace_draft(&materials.assignment, &materials.readings, &parts.text)
    } else {
        Trace::default()
    };
    check_trace(materials, draft, &trace, &mut report);
    let gaps = references::placeholders(draft);
    if !gaps.is_empty() {
        report.concerns.push(Concern::new(
            ConcernKind::Placeholder,
            &gaps.join(" "),
            "The draft leaves this for you to fill in.",
        ));
    }
    report.concerns.sort_by_key(|c| c.kind);
    let entries = parts.entries;
    (report, Traced { trace, entries })
}

fn check_sources(
    materials: &Materials,
    draft: &str,
    parts: &references::Parts,
    report: &mut TrustReport,
) {
    let cited = extract_cited_source_ids(draft);
    let mut list = |bad: &dyn Fn(&String) -> bool, advice: &str| {
        let tags: Vec<String> = cited
            .iter()
            .filter(|id| bad(id))
            .map(|id| format!("[{id}]"))
            .collect();
        if !tags.is_empty() {
            let tags = tags.join(" ");
            report
                .concerns
                .push(Concern::new(ConcernKind::Source, &tags, advice));
        }
    };
    list(
        &|id| !materials.known_ids.contains(id),
        "No source with this number was supplied. Find out where the statement comes from, or remove it.",
    );
    list(
        &|id| materials.model_note_ids.contains(id),
        "This number points to notes that the AI model wrote, not to a source. Find a real source for the statement, or remove the number.",
    );
    if !report.compared {
        return;
    }
    let texts = std::iter::once(materials.assignment.as_str())
        .chain(materials.readings.iter().map(String::as_str));
    let known = references::Known::new(texts, materials.reading_ids.iter().cloned());
    for source in references::unknown_sources(&known, parts) {
        report.concerns.push(Concern::new(
            ConcernKind::Source,
            &source.excerpt,
            "This source is not in your materials. Check that it exists, or remove it.",
        ));
    }
}

/// Whether the assignment asks for a story, where quotation marks hold invented speech.
fn asks_for_a_story(assignment: &str) -> bool {
    const STORY: &[&str] = &[
        "short story",
        "a story",
        "your story",
        "dialogue",
        "a narrative",
        "skit",
        "a scene",
        "a script",
        "un cuento",
        "una historia corta",
        "un relato",
        "dialogo",
        "un recit",
        "un conte",
        "une histoire",
        "eine geschichte",
        "kurzgeschichte",
        "einen dialog",
        "\u{7269}\u{8a9e}\u{3092}",
        "\u{4f1a}\u{8a71}\u{6587}",
        "\u{c774}\u{c57c}\u{ae30}\u{b97c}",
        "\u{b300}\u{d654}\u{bb38}",
    ];
    let low = crate::helpers::fold_latin_diacritics(assignment);
    STORY.iter().any(|w| low.contains(w))
}

/// Corner brackets in Japanese also mark emphasis and thoughts, so a quotation needs a word near it
/// that says somebody said or wrote it.
fn is_attributed(draft: &str, quote: &str) -> bool {
    const CUES: &[&str] = &[
        "\u{8ff0}\u{3079}",
        "\u{5f15}\u{7528}",
        "\u{8a00}",
        "\u{66f8}\u{3044}",
        "\u{66f8}\u{304b}",
        "\u{8a18}\u{3055}",
        "\u{8cc7}\u{6599}",
        "\u{7b46}\u{8005}",
        "\u{8457}\u{8005}",
        "\u{b9d0}",
        "\u{c11c}\u{c220}",
        "\u{c778}\u{c6a9}",
        "\u{c790}\u{b8cc}",
        "\u{d544}\u{c790}",
    ];
    let Some(at) = draft.find(quote) else {
        return true;
    };
    let before = &draft[..at];
    if !before.ends_with(['\u{300c}', '\u{300e}']) {
        return true;
    }
    let lead: String = before
        .chars()
        .rev()
        .take(16)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let tail: String = draft[at + quote.len()..].chars().take(14).collect();
    CUES.iter().any(|c| lead.contains(c) || tail.contains(c))
}

fn check_trace(materials: &Materials, draft: &str, trace: &Trace, report: &mut TrustReport) {
    let story = asks_for_a_story(&materials.assignment);
    let quotes = trace.quotes.iter();
    for quote in quotes.filter(|q| !story && is_attributed(draft, q)) {
        report.concerns.push(Concern::new(
            ConcernKind::Quotation,
            quote,
            "These words are in quotation marks but not in your materials. Check them against the original, or put the idea in your own words.",
        ));
    }
    for equation in &trace.equations_wrong {
        report.concerns.push(Concern::new(
            ConcernKind::Calculation,
            equation,
            "The two sides do not come out equal. Work it through again.",
        ));
    }
    // A wrong result is listed with its calculation already.
    let (different, unknown): (Vec<_>, Vec<_>) = trace
        .figures
        .iter()
        .filter(|f| !trace.equations_wrong.iter().any(|e| f.excerpt.contains(e)))
        .partition(|f| f.instead.is_some());
    for figure in different {
        report.concerns.push(Concern::new(
            ConcernKind::Contradiction,
            &figure.excerpt,
            format!(
                "The draft says {}. The assignment says {}.",
                figure.label,
                figure.instead.as_deref().unwrap_or_default()
            ),
        ));
    }
    if unknown.is_empty() {
        return;
    }
    if unknown.len() > MAX_SINGLE_FIGURES || !trace.has_given_figures {
        let labels: Vec<&str> = unknown.iter().map(|f| f.label.as_str()).collect();
        report.concerns.push(Concern::new(
            ConcernKind::Figure,
            &labels.join("; "),
            if trace.has_given_figures {
                "These numbers are not in your materials, and the program could not work them out from there. Check where they come from."
            } else {
                "Your materials give no numbers, so these come from somewhere else. Look each one up."
            },
        ));
        return;
    }
    for figure in unknown {
        report.concerns.push(Concern::new(
            ConcernKind::Figure,
            &figure.excerpt,
            format!(
                "The number {} is not in your materials, and the program could not work it out from there. Check where it comes from.",
                figure.label
            ),
        ));
    }
}

const NOT_JUDGED: &str = "The program cannot tell whether an argument is good, whether facts from outside your materials are true, or whether a date or a plain count is right. Read those parts yourself.";

impl TrustReport {
    /// The list as plain lines, or the one sentence that says nothing was found.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        if self.concerns.is_empty() {
            return vec![if self.compared {
                "The program compared the sources, quotations and numbers in this draft with your materials and found nothing to point out.".to_owned()
            } else {
                "The program had no assignment text to compare this draft with, so it checked nothing. Check every source, quotation and number yourself.".to_owned()
            }];
        }
        let mut out: Vec<String> = self
            .concerns
            .iter()
            .take(MAX_SHOWN)
            .map(Concern::line)
            .collect();
        if self.concerns.len() > MAX_SHOWN {
            out.push(format!(
                "{} more are in `notes/trust-check.json` in the work folder of this job.",
                self.concerns.len() - MAX_SHOWN
            ));
        }
        out
    }

    /// The opening section of `handoff.md`.
    #[must_use]
    pub fn to_markdown(&self, job_id: &str) -> String {
        let mut out = String::from("## Check these first\n");
        if self.concerns.is_empty() {
            let _ = writeln!(out, "{}", self.lines().join(" "));
        } else {
            for (n, line) in self.lines().iter().enumerate() {
                let _ = writeln!(out, "{}. {}", n + 1, plain_markdown(line));
            }
        }
        if self.compared {
            let _ = writeln!(out, "\n{NOT_JUDGED}");
        }
        if !self.matched.is_empty() {
            let _ = writeln!(
                out,
                "\nIn {} statement(s), every number and quotation is in your materials or was recalculated. They are listed in `work/{job_id}/notes/trust-check.json`.",
                self.matched.len()
            );
        }
        out
    }

    /// Sorts the rows of the claim sheet. Returns those that still need the reader: everything
    /// else is counted here.
    pub(crate) fn settle_claims<'a>(
        &mut self,
        traced: &Traced,
        sources: &[SourceRecord],
        rows: &'a [ClaimCheckRow],
    ) -> Vec<&'a ClaimCheckRow> {
        if !self.compared {
            return rows.iter().collect();
        }
        let from_assignment = |id: &String| {
            sources
                .iter()
                .any(|s| s.id == *id && s.route == "assignment-brief")
        };
        let listed = |row: &ClaimCheckRow| traced.entries.iter().any(|e| e.contains(&row.sentence));
        let mut open = Vec::new();
        for row in rows {
            let assignment_only = row.status == ClaimSupportStatus::Supported
                && row.cited_ids.iter().all(from_assignment);
            let supports = traced.trace.supports(&row.sentence);
            let bin = match row.status {
                ClaimSupportStatus::UncitedFactualClaim if listed(row) => {
                    // Already at the top, or known. A piece of a reference is not a statement.
                    continue;
                }
                ClaimSupportStatus::UncitedFactualClaim => match supports {
                    Some(true) => &mut self.matched,
                    None => &mut self.not_compared,
                    Some(false) => {
                        open.push(row);
                        continue;
                    }
                },
                _ if assignment_only && supports != Some(false) => &mut self.matched,
                _ => {
                    open.push(row);
                    continue;
                }
            };
            if bin.len() < MAX_STATEMENTS {
                bin.push(row.sentence.clone());
            }
        }
        open
    }

    fn to_json(&self) -> JsonValue {
        let list = |v: &[String]| JsonValue::Array(v.iter().map(JsonValue::string).collect());
        let concerns = self
            .concerns
            .iter()
            .map(|c| {
                JsonValue::Object(vec![
                    ("kind".into(), JsonValue::string(c.kind.as_str())),
                    ("excerpt".into(), JsonValue::string(&c.excerpt)),
                    ("advice".into(), JsonValue::string(&c.advice)),
                ])
            })
            .collect();
        JsonValue::Object(vec![
            ("schema".into(), JsonValue::string(TRUST_SCHEMA)),
            ("compared".into(), JsonValue::Bool(self.compared)),
            ("check_first".into(), JsonValue::Array(concerns)),
            ("matched_statements".into(), list(&self.matched)),
            ("statements_not_compared".into(), list(&self.not_compared)),
        ])
    }

    /// Writes the report to `notes/trust-check.json`.
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] when the file cannot be written.
    pub fn save(&self, layout: &JobLayout) -> io::Result<()> {
        fs::create_dir_all(layout.notes_dir())?;
        write_atomic(
            &layout.notes_dir().join("trust-check.json"),
            self.to_json().to_pretty_string().as_bytes(),
        )
    }

    /// Reads the saved report. `None` for a job delivered before there was one.
    #[must_use]
    pub fn read(layout: &JobLayout) -> Option<Self> {
        let raw = fs::read_to_string(layout.notes_dir().join("trust-check.json")).ok()?;
        let root = json::parse(&raw).ok()?;
        if root.get_str("schema") != Some(TRUST_SCHEMA) {
            return None;
        }
        let list = |key: &str| -> Vec<String> {
            root.get_array(key)
                .unwrap_or(&[])
                .iter()
                .filter_map(JsonValue::as_str)
                .map(str::to_owned)
                .collect()
        };
        let concerns = root
            .get_array("check_first")?
            .iter()
            .filter_map(|c| {
                let kind = c.get_str("kind")?;
                Some(Concern {
                    kind: ConcernKind::ALL.into_iter().find(|k| k.as_str() == kind)?,
                    excerpt: c.get_str("excerpt")?.to_owned(),
                    advice: c.get_str("advice")?.to_owned(),
                })
            })
            .collect();
        Some(Self {
            concerns,
            matched: list("matched_statements"),
            not_compared: list("statements_not_compared"),
            compared: root.get_bool("compared").unwrap_or(false),
        })
    }
}

/// Draft text made safe to show inside a Markdown list, without changing its words.
fn plain_markdown(line: &str) -> String {
    crate::quality::plain_math(line)
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests;
