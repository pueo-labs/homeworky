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
/// Most places quoted in one item, except for unanswered questions. The saved report holds all.
const MAX_QUOTED: usize = 5;
/// Items of one kind shown before the other kinds had their turn.
const MAX_OF_A_KIND: usize = 2;

/// Instruction for every prompt that writes or rewrites a draft. Kept short for small windows.
/// With supplied readings the draft has to cite them, so only the first rule applies.
pub(crate) const fn source_rule(has_readings: bool) -> &'static str {
    if has_readings {
        "Never invent a source, author, year, study or quotation: name only those in the assignment or the supplied sources. Where a source is needed and none fits, write [add your source]."
    } else {
        "Never invent a source, author, year, study or quotation: name only those in the assignment. Add no reference list and no citations unless the assignment asks for them. Where a source is needed, write [add your source]."
    }
}

/// Whether the student supplied anything besides the assignment itself.
pub(crate) fn has_readings(layout: &JobLayout) -> bool {
    crate::sources::read_source_records(&layout.sources_path()).is_ok_and(|all| any_reading(&all))
}

/// Notes that a model wrote are no reading.
pub(crate) fn any_reading(sources: &[SourceRecord]) -> bool {
    sources
        .iter()
        .any(|s| s.kind != SourceKind::ModelResearch && s.route != "assignment-brief")
}

/// What kind of problem an item is, most serious first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConcernKind {
    /// The draft stops early or answers were cut off.
    Unfinished,
    /// A question of the assignment without an answer.
    Unanswered,
    /// A problem that an earlier step found and could not solve.
    Problem,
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
    /// A person or work that may be a source or may be what the text is about.
    Name,
    /// A gap the student has to fill in.
    Placeholder,
}

impl ConcernKind {
    const ALL: [Self; 10] = [
        Self::Unfinished,
        Self::Unanswered,
        Self::Problem,
        Self::Source,
        Self::Quotation,
        Self::Contradiction,
        Self::Calculation,
        Self::Figure,
        Self::Name,
        Self::Placeholder,
    ];

    /// Stable lowercase name used in the saved report.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unfinished => "unfinished",
            Self::Unanswered => "unanswered",
            Self::Problem => "problem",
            Self::Source => "source",
            Self::Quotation => "quotation",
            Self::Contradiction => "contradiction",
            Self::Calculation => "calculation",
            Self::Figure => "figure",
            Self::Name => "name",
            Self::Placeholder => "placeholder",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Unfinished => "Not finished",
            Self::Unanswered => "No answer",
            Self::Problem => "Open problem",
            Self::Source => "Source",
            Self::Quotation => "Quotation",
            Self::Contradiction => "Different number",
            Self::Calculation => "Calculation",
            Self::Figure => "Number",
            Self::Name => "Names",
            Self::Placeholder => "To fill in",
        }
    }
}

/// One thing to check, with the exact words of the draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Concern {
    /// What kind of problem it is.
    pub kind: ConcernKind,
    /// Words of the draft, one entry for each place. Empty when the item is about the whole draft.
    pub excerpts: Vec<String>,
    /// What to do about it.
    pub advice: String,
}

impl Concern {
    fn new(kind: ConcernKind, excerpt: &str, advice: &str) -> Self {
        Self::grouped(kind, std::iter::once(excerpt), advice)
    }

    fn grouped<'a>(
        kind: ConcernKind,
        excerpts: impl IntoIterator<Item = &'a str>,
        advice: &str,
    ) -> Self {
        Self {
            kind,
            excerpts: excerpts
                .into_iter()
                .map(|e| bounded_unicode_excerpt(&printable(e), MAX_EXCERPT))
                .filter(|e| !e.is_empty())
                .collect(),
            advice: printable(advice),
        }
    }

    /// All the words of the draft in one text.
    #[must_use]
    pub fn excerpt(&self) -> String {
        self.excerpts.join("; ")
    }

    /// One plain line, the same on every surface.
    #[must_use]
    pub fn line(&self) -> String {
        self.render(|words| format!("\"{words}\""))
    }

    fn render(&self, quote: impl Fn(&str) -> String) -> String {
        // An earlier step words its problems as full sentences.
        let mut out = match self.kind {
            ConcernKind::Problem => String::new(),
            kind => format!("{}: ", kind.label()),
        };
        // A question that goes unnamed here would be handed in empty.
        let most = if self.kind == ConcernKind::Unanswered {
            usize::MAX
        } else {
            MAX_QUOTED
        };
        for (n, words) in self.excerpts.iter().take(most).enumerate() {
            let _ = write!(out, "{}{}", if n > 0 { ", " } else { "" }, quote(words));
        }
        if self.excerpts.len() > most {
            let _ = write!(out, " and {} more", self.excerpts.len() - most);
        }
        if !self.excerpts.is_empty() {
            out.push_str(if self.excerpts.len() > 1 { ". " } else { " " });
        }
        out.push_str(&self.advice);
        out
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
    /// Whether quotations were compared too. In a story they are speech.
    pub quotations_compared: bool,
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
        quotations_compared: !materials.assignment.trim().is_empty()
            && !asks_for_a_story(&materials.assignment),
        ..TrustReport::default()
    };
    if let Some(note) = unfinished {
        let note = note.trim_start_matches("> ").replace("**", "");
        report
            .concerns
            .push(Concern::new(ConcernKind::Unfinished, "", &note));
    }
    let parts = references::split_references(draft);
    check_sources(materials, draft, &parts, &mut report);
    let trace = if report.compared {
        trace_draft(&materials.assignment, &materials.readings, &parts.text)
    } else {
        Trace::default()
    };
    check_trace(draft, &trace, &mut report);
    let gaps = references::placeholders(draft);
    if !gaps.is_empty() {
        report.concerns.push(Concern::grouped(
            ConcernKind::Placeholder,
            gaps.iter().map(String::as_str),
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
    let unknown = references::unknown_sources(&known, parts);
    let list = |may_be_topic: bool| {
        unknown
            .iter()
            .filter(move |s| s.may_be_topic == may_be_topic)
            .map(|s| s.excerpt.as_str())
    };
    match list(false).count() {
        0 => {}
        1 => report.concerns.push(Concern::grouped(
            ConcernKind::Source,
            list(false),
            "This source is not in your materials. Check that it exists, or remove it.",
        )),
        _ => report.concerns.push(Concern::grouped(
            ConcernKind::Source,
            list(false),
            "These sources are not in your materials. Check that each one exists, or remove it.",
        )),
    }
    if list(true).next().is_some() {
        report.concerns.push(Concern::grouped(
            ConcernKind::Name,
            list(true),
            "Not in your materials. If this is meant as a source, check that it exists. If it is part of what the text describes, leave it.",
        ));
    }
}

/// Whether the assignment asks the student to write a story, where quotation marks hold speech.
/// `Write about the theme of a story` does not.
fn asks_for_a_story(assignment: &str) -> bool {
    const WRITE: &[&str] = &[
        "write", "create", "compose", "escrib", "redact", "ecri", "redige", "schreib",
    ];
    const STORY: &[&str] = &[
        "story",
        "dialogue",
        "narrative",
        "skit",
        "cuento",
        "relato",
        "dialogo",
        "recit",
        "conte",
        "geschichte",
        "kurzgeschichte",
        "dialog",
    ];
    const ARTICLES: &[&str] = &[
        "a", "an", "your", "own", "the", "un", "una", "une", "eine", "einen", "ein",
    ];
    const STORY_CJK: &[&str] = &[
        "\u{7269}\u{8a9e}\u{3092}\u{66f8}",
        "\u{4f1a}\u{8a71}\u{6587}\u{3092}\u{66f8}",
        "\u{c774}\u{c57c}\u{ae30}\u{b97c} \u{c4f0}",
        "\u{b300}\u{d654}\u{bb38}\u{c744} \u{c4f0}",
    ];
    let low = crate::helpers::fold_latin_diacritics(assignment);
    if STORY_CJK.iter().any(|w| low.contains(w)) {
        return true;
    }
    low.split(['.', ';', ':', '\n', '!', '?']).any(|clause| {
        let words: Vec<&str> = clause
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        words.iter().enumerate().any(|(i, w)| {
            // `write a funny short story`: the thing to write comes before any preposition.
            WRITE.iter().any(|v| w.starts_with(v))
                && words[i + 1..]
                    .iter()
                    .take(6)
                    .take_while(|w| {
                        w.len() > 3 || ARTICLES.contains(w) || w.bytes().all(|b| b.is_ascii_digit())
                    })
                    .take_while(|w| {
                        !matches!(
                            **w,
                            "about" | "from" | "analysis" | "essay" | "sobre" | "with" | "report"
                        )
                    })
                    .any(|w| STORY.contains(w))
        })
    })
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

fn check_trace(draft: &str, trace: &Trace, report: &mut TrustReport) {
    let quotes = trace.quotes.iter().filter(|_| report.quotations_compared);
    let quotes: Vec<&String> = quotes.filter(|q| is_attributed(draft, q)).collect();
    for quote in quotes {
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
            &format!(
                "The draft says {}. The assignment says {}.",
                figure.label,
                figure.instead.as_deref().unwrap_or_default()
            ),
        ));
    }
    if unknown.is_empty() {
        return;
    }
    if unknown.len() > MAX_SINGLE_FIGURES {
        report.concerns.push(Concern::grouped(
            ConcernKind::Figure,
            unknown.iter().map(|f| f.label.as_str()),
            "These numbers are not in your materials, and the program could not work them out from there. Check where they come from.",
        ));
        return;
    }
    for figure in unknown {
        report.concerns.push(Concern::new(
            ConcernKind::Figure,
            &figure.excerpt,
            &format!(
                "The number {} is not in your materials, and the program could not work it out from there. Check where it comes from.",
                figure.label
            ),
        ));
    }
}

const NOT_JUDGED: &str = "The program cannot tell whether an argument is good, whether facts from outside your materials are true, or whether a date or a plain count is right. Read those parts yourself.";

impl TrustReport {
    /// The items to show, or the one sentence that says nothing was found.
    #[must_use]
    pub fn items(&self) -> Vec<String> {
        self.rendered(Concern::line)
    }

    /// What the program did not judge. Shown under the items everywhere.
    #[must_use]
    pub fn note(&self) -> String {
        if !self.compared {
            return String::new();
        }
        let mut out = NOT_JUDGED.to_owned();
        if !self.quotations_compared {
            out.push_str(" The assignment asks for a story, so words in quotation marks were not compared with anything.");
        }
        out
    }

    /// The items and the note as plain lines for the command line and the apps.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut out = self.items();
        out.extend(Some(self.note()).filter(|n| !n.is_empty()));
        out
    }

    /// Adds problems that an earlier step reports about this draft, so that they open the list.
    pub fn add_problems<S: AsRef<str>>(&mut self, problems: impl IntoIterator<Item = S>) {
        for problem in problems {
            let item = Concern::new(ConcernKind::Problem, "", problem.as_ref());
            // A sum that is listed with its own words needs no second warning.
            let bare = bare_math(&item.advice);
            let listed = self.calculations().any(|sum| bare.contains(&sum));
            if !item.advice.is_empty() && !listed && !self.concerns.contains(&item) {
                self.concerns.push(item);
            }
        }
        self.concerns.sort_by_key(|c| c.kind);
    }

    /// Adds the questions of the assignment for which the draft has no answer, as one item.
    pub fn add_unanswered<S: AsRef<str>>(&mut self, questions: impl IntoIterator<Item = S>) {
        let questions: Vec<S> = questions.into_iter().collect();
        let item = Concern::grouped(
            ConcernKind::Unanswered,
            questions.iter().map(AsRef::as_ref),
            "The program found no answer to this in the draft. Add one, or check where it is.",
        );
        if !item.excerpts.is_empty() {
            self.concerns.push(item);
            self.concerns.sort_by_key(|c| c.kind);
        }
    }

    /// Adds calculations that a formula check found wrong, each written as its equation in
    /// backticks, a colon and what is wrong. One that is listed already gets these words.
    pub fn add_calculations<S: AsRef<str>>(&mut self, mismatches: impl IntoIterator<Item = S>) {
        for mismatch in mismatches {
            let text = mismatch.as_ref();
            let (equation, detail) = text
                .strip_prefix('`')
                .and_then(|t| t.split_once("`: "))
                .unwrap_or((text, "the two sides are not equal"));
            let item = Concern::new(
                ConcernKind::Calculation,
                equation,
                &format!("Work this out again: {detail}."),
            );
            let wanted = bare_math(equation);
            let listed = self.concerns.iter_mut().find(|c| {
                c.kind == ConcernKind::Calculation
                    && c.excerpts.iter().any(|e| bare_math(e) == wanted)
            });
            // The words of the formula check say more than that the sides differ.
            match listed {
                Some(listed) => listed.advice = item.advice,
                None => self.concerns.push(item),
            }
        }
        self.concerns.sort_by_key(|c| c.kind);
    }

    /// Whether the list already names this calculation, however it is spaced or typeset.
    #[must_use]
    pub fn lists_calculation(&self, equation: &str) -> bool {
        let wanted = bare_math(equation);
        !wanted.is_empty() && self.calculations().any(|listed| listed == wanted)
    }

    fn calculations(&self) -> impl Iterator<Item = String> + '_ {
        self.concerns
            .iter()
            .filter(|c| c.kind == ConcernKind::Calculation)
            .flat_map(|c| c.excerpts.iter().map(|e| bare_math(e)))
            .filter(|e| !e.is_empty())
    }

    fn rendered(&self, show: impl Fn(&Concern) -> String) -> Vec<String> {
        if self.concerns.is_empty() {
            return vec![
                match (self.compared, self.quotations_compared) {
                    (false, _) => "The program had no assignment text to compare this draft with, so it checked nothing. Check every source, quotation and number yourself.",
                    (true, true) => "The program compared the sources, quotations and numbers in this draft with your materials and found nothing to point out.",
                    (true, false) => "The program compared the sources and numbers in this draft with your materials and found nothing to point out.",
                }
                .to_owned(),
            ];
        }
        // Each kind gets its turn before one of them fills the list.
        let mut turn = Vec::new();
        let mut later = Vec::new();
        for (n, c) in self.concerns.iter().enumerate() {
            let before = self.concerns[..n].iter().filter(|o| o.kind == c.kind);
            if before.count() < MAX_OF_A_KIND {
                turn.push(n);
            } else {
                later.push(n);
            }
        }
        turn.extend(later);
        turn.truncate(MAX_SHOWN);
        turn.sort_unstable();
        let mut out: Vec<String> = turn.iter().map(|n| show(&self.concerns[*n])).collect();
        if self.concerns.len() > out.len() {
            out.push(format!(
                "{} more are in `notes/trust-check.json` in the work folder of this job.",
                self.concerns.len() - out.len()
            ));
        }
        out
    }

    /// The opening section of `handoff.md`.
    #[must_use]
    pub fn to_markdown(&self, job_id: &str) -> String {
        let mut out = String::from("## Check these first\n");
        // Words of the draft go into code spans, where nothing in them is markup.
        let items = self.rendered(|c| {
            Concern {
                advice: without_markup(&c.advice),
                ..c.clone()
            }
            .render(|words| format!("`{}`", words.replace('`', "'")))
        });
        if self.concerns.is_empty() {
            let _ = writeln!(out, "{}", items.join(" "));
        } else {
            for (n, line) in items.iter().enumerate() {
                let _ = writeln!(out, "{}. {line}", n + 1);
            }
        }
        if self.compared {
            let _ = writeln!(out, "\n{}", self.note());
        }
        let count = |n: usize| {
            if n == 1 {
                "1 statement".to_owned()
            } else {
                format!("{n} statements")
            }
        };
        if !self.matched.is_empty() {
            let _ = writeln!(
                out,
                "\nIn {}, every number and quotation is in your materials or was recalculated.",
                count(self.matched.len())
            );
        }
        if !self.not_compared.is_empty() {
            let _ = writeln!(
                out,
                "\nIn {}, there was no number or quotation to compare.",
                count(self.not_compared.len())
            );
        }
        if !self.matched.is_empty() || !self.not_compared.is_empty() {
            let _ = writeln!(
                out,
                "\nThey are listed in `work/{job_id}/notes/trust-check.json`."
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
        let sums: Vec<String> = self.calculations().collect();
        let has_listed_sum = |row: &ClaimCheckRow| {
            let bare = bare_math(&row.sentence);
            sums.iter().any(|sum| bare.contains(sum))
        };
        let mut open = Vec::new();
        for row in rows {
            let assignment_only = row.status == ClaimSupportStatus::Supported
                && row.cited_ids.iter().all(from_assignment);
            let supports = traced.trace.supports(&row.sentence);
            let bin = match row.status {
                ClaimSupportStatus::UncitedFactualClaim if listed(row) || has_listed_sum(row) => {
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
                    ("excerpt".into(), JsonValue::string(c.excerpt())),
                    ("excerpts".into(), list(&c.excerpts)),
                    ("advice".into(), JsonValue::string(&c.advice)),
                ])
            })
            .collect();
        JsonValue::Object(vec![
            ("schema".into(), JsonValue::string(TRUST_SCHEMA)),
            ("compared".into(), JsonValue::Bool(self.compared)),
            (
                "quotations_compared".into(),
                JsonValue::Bool(self.quotations_compared),
            ),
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
                    excerpts: c
                        .get_array("excerpts")?
                        .iter()
                        .filter_map(JsonValue::as_str)
                        .map(str::to_owned)
                        .collect(),
                    advice: c.get_str("advice")?.to_owned(),
                })
            })
            .collect();
        Some(Self {
            concerns,
            matched: list("matched_statements"),
            not_compared: list("statements_not_compared"),
            compared: root.get_bool("compared").unwrap_or(false),
            quotations_compared: root.get_bool("quotations_compared").unwrap_or(false),
        })
    }
}

/// A calculation without spaces, markup and currency signs, for comparing.
fn bare_math(text: &str) -> String {
    crate::quality::plain_math(text)
        .chars()
        .filter_map(|c| match c {
            '\u{d7}' | '\u{22c5}' | '\u{b7}' => Some('*'),
            '\u{2212}' => Some('-'),
            '\u{f7}' => Some('/'),
            '$' | '`' | '\u{20ac}' | '\u{a3}' | '\u{a5}' | '\u{20a9}' => None,
            c if c.is_whitespace() => None,
            c => Some(c),
        })
        .collect()
}

/// One line of text without control characters, formulas in plain letters.
fn printable(text: &str) -> String {
    crate::quality::plain_math(text)
        .chars()
        // Direction marks could make a line read differently from what it says.
        .filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Advice can hold a figure of the draft or a message of another step.
fn without_markup(advice: &str) -> String {
    if advice.contains("](") || advice.contains(['<', '>', '*', '`', '_']) {
        return format!("`{}`", advice.replace('`', "'"));
    }
    advice.to_owned()
}

#[cfg(test)]
mod tests;
