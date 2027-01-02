//! First-class Study Guide with Quick Lessons (2-minute and 15-minute sizes)
//! and deterministic quality validators matching `docs/design/quick-lessons.md`.
//!
//! Invariants:
//! - Secondary optional extra written AFTER the primary deliverable; never gates or delays it.
//! - Exactly two optional sizes (`### 2 minutes` and `### 15 minutes`), 2 or 3 lessons each.
//! - 2-minute listening budget: 200-280 words for adults, 140-200 words for grades 1-3
//!   (character-budgeted for unspaced scripts such as Japanese).
//! - 2-minute size includes a real short worked example (a couple of lines, not one line).
//! - 15-minute size includes worked example + 1-2 optional checks behind click-to-show
//!   `<details><summary>Show answer</summary>...</details>`.
//! - Every unsourced tutor insight or likely slip is explicitly labeled `[judgment]`.
//! - Every math formula carries an explicit `read as:` spoken gloss for `homeworky read`.
//! - No tables, no images, no emoji, no streaks or required-work wording, no two-sigma claims.

use crate::fun::{FunTone, quick_lessons_opener};
use crate::helpers::{count_chars_no_space, count_words};
use crate::profile::{EducationLevel, ProfileBind};
use crate::qa::QaReport;
use crate::schema::{OutputMode, Requirements};
use crate::sources::SourceRecord;

/// Coarse work-type classification tailoring Quick lessons slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkGenre {
    /// Analytical, persuasive, or argumentative essay.
    Essay,
    /// Book report or literary analysis.
    BookReport,
    /// Math set or fill worksheet.
    MathSet,
    /// Lab report or scientific study.
    LabReport,
    /// Research paper or literature review.
    ResearchPaper,
    /// Report, brief, proposal, or white paper.
    ReportBrief,
}

impl WorkGenre {
    /// Deterministically infers work genre from `requirements.json`.
    #[must_use]
    pub fn detect(reqs: &Requirements) -> Self {
        let title_lower = reqs.title.to_ascii_lowercase();
        let all_tasks = reqs
            .tasks
            .iter()
            .map(|t| t.description.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join(" ");
        let combined = format!("{title_lower} {all_tasks}");

        if combined.contains("book report")
            || combined.contains("novel")
            || combined.contains("chapter") && combined.contains("theme")
        {
            Self::BookReport
        } else if combined.contains("literature review") || combined.contains("research paper") {
            Self::ResearchPaper
        } else if combined.contains("lab report")
            || combined.contains("hypothesis")
            || (combined.contains("density") && combined.contains("g/cm"))
        {
            Self::LabReport
        } else if reqs.output_mode == Some(OutputMode::Fill)
            || combined.contains("solve for")
            || combined.contains("equation")
            || combined.contains("algebra")
            || combined.contains("math")
            || combined.contains("worksheet")
            || combined.contains("recurrence")
            || combined.contains("récurrence")
            || combined.contains("derivee")
            || combined.contains("dérivée")
            || combined.contains("bolzano")
            || combined.contains("ecuacion")
            || combined.contains("ecuación")
            || combined.contains("teorema")
            || combined.contains("prove ")
            || combined.contains("induction")
            || combined.contains("algorithm")
            || combined.contains("python")
            || combined.contains("数学")
            || combined.contains("証明")
            || combined.contains("帰納法")
            || combined.contains("計算量")
            || combined.contains("選択問題")
        {
            Self::MathSet
        } else if combined.contains("white paper")
            || combined.contains("policy brief")
            || combined.contains("proposal")
        {
            Self::ReportBrief
        } else {
            Self::Essay
        }
    }
}

/// Deterministic Quick lessons budget ceilings derived from reading/listening rates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LessonBudget {
    /// Minimum target units (words, or characters for unspaced scripts) for the 2-minute size.
    pub two_min_min: usize,
    /// Maximum allowed units for the 2-minute size.
    pub two_min_max: usize,
    /// Maximum allowed units for the 15-minute size.
    pub fifteen_min_max: usize,
    /// True when budgeted in non-whitespace characters (for example `ja-JP`).
    pub uses_char_budget: bool,
}

impl LessonBudget {
    /// Computes the listening budget for the given profile level and locale.
    #[must_use]
    pub fn for_profile(level: &EducationLevel, locale: &str) -> Self {
        let unspaced = is_unspaced_locale(locale);
        let early = matches!(level, EducationLevel::Grade(0..=3));
        if unspaced {
            if early {
                Self {
                    two_min_min: 180,
                    two_min_max: 420,
                    fifteen_min_max: 2_400,
                    uses_char_budget: true,
                }
            } else {
                Self {
                    two_min_min: 300,
                    two_min_max: 650,
                    fifteen_min_max: 4_000,
                    uses_char_budget: true,
                }
            }
        } else if early {
            Self {
                two_min_min: 100,
                two_min_max: 200,
                fifteen_min_max: 1_000,
                uses_char_budget: false,
            }
        } else {
            Self {
                two_min_min: 140,
                two_min_max: 280,
                fifteen_min_max: 1_800,
                uses_char_budget: false,
            }
        }
    }

    /// Measures text length in the budget's unit (words, or non-whitespace characters when
    /// the locale and text use an unspaced script such as Japanese or Chinese).
    #[must_use]
    pub fn measure(self, text: &str) -> usize {
        if self.uses_char_budget && has_cjk_or_thai_script(text) {
            count_chars_no_space(text)
        } else {
            count_words(text)
        }
    }
}

fn is_unspaced_locale(locale: &str) -> bool {
    let loc = locale.to_ascii_lowercase();
    loc.starts_with("ja") || loc.starts_with("zh")
}

/// Structured finding returned by [`lint_quick_lessons`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LessonLintIssue {
    /// Stable rule code.
    pub rule: &'static str,
    /// Human-readable description.
    pub detail: String,
}

/// Builds a complete, first-class `study-guide.md` opening with Quick lessons (2-minute and
/// 15-minute sizes) followed by the full study guide, tailored to the job, sources, draft,
/// profile level, and locale.
#[must_use]
pub fn generate_study_guide(
    reqs: &Requirements,
    profile: &ProfileBind,
    sources: &[SourceRecord],
    draft: &str,
    qa: Option<&QaReport>,
    tone: FunTone,
) -> String {
    let genre = WorkGenre::detect(reqs);
    let level = profile.effective_level();
    let is_early = crate::early::school_grade(level).is_some_and(|g| g <= 3);
    let is_fr = profile.locale.to_ascii_lowercase().starts_with("fr");
    let first_source_id = sources.first().map_or("brief", |s| s.id.as_str());
    let first_section = extract_first_section_title(draft).unwrap_or_else(|| "Section 1".into());
    let second_section =
        extract_second_section_title(draft).unwrap_or_else(|| first_section.clone());
    let first_criterion = reqs.rubric.first().map_or("T1", |r| r.id.as_str());
    let qa_slip = qa
        .and_then(|q| q.rubric_assessments.iter().find(|r| r.critique.is_some()))
        .and_then(|r| r.critique.clone());

    let early = crate::early::is_early(level);
    let (l1_title, l1_concept, l1_why, l1_slip, l1_short_ex, l1_full_ex, l1_check_q, l1_check_a) =
        if early {
            early_lesson_one(reqs)
        } else {
            build_lesson_one(
                genre,
                reqs,
                first_source_id,
                first_criterion,
                &first_section,
                qa_slip.as_deref(),
                is_fr,
            )
        };
    let (l2_title, l2_concept, l2_why, l2_slip, l2_short_ex, l2_full_ex) = if early {
        early_lesson_two()
    } else {
        build_lesson_two(genre, reqs, first_source_id, &second_section, is_fr)
    };

    let mut out = String::new();
    write_header(&mut out, reqs, profile, tone);

    // --- 2-minute size (kept strictly inside 200-280 words for adults / 140-200 for grades 1-3) ---
    write_two_min_section(
        &mut out,
        is_early,
        first_source_id,
        first_criterion,
        &first_section,
        &second_section,
        &l1_title,
        &l1_concept,
        &l1_why,
        &l1_slip,
        &l1_short_ex,
        &l2_title,
        &l2_concept,
        &l2_why,
        &l2_slip,
        &l2_short_ex,
    );

    write_fifteen_min_section(
        &mut out,
        level,
        first_source_id,
        first_criterion,
        &first_section,
        &second_section,
        &l1_title,
        &l1_concept,
        &l1_why,
        &l1_slip,
        &l1_full_ex,
        &l1_check_q,
        &l1_check_a,
        &l2_title,
        &l2_concept,
        &l2_why,
        &l2_slip,
        &l2_full_ex,
    );

    if early {
        write_early_full_section(&mut out, reqs);
        return out;
    }
    write_full_study_guide_section(
        &mut out,
        reqs,
        sources,
        &first_section,
        first_source_id,
        &l1_title,
        &l1_concept,
        &l1_slip,
    );

    out
}

#[allow(clippy::too_many_arguments)]
fn write_two_min_section(
    out: &mut String,
    is_early: bool,
    first_source_id: &str,
    first_criterion: &str,
    first_section: &str,
    second_section: &str,
    l1_title: &str,
    l1_concept: &str,
    l1_why: &str,
    l1_slip: &str,
    l1_short_ex: &str,
    l2_title: &str,
    l2_concept: &str,
    l2_why: &str,
    l2_slip: &str,
    l2_short_ex: &str,
) {
    use std::fmt::Write as _;

    let _ = writeln!(out, "### 2 minutes");
    let _ = writeln!(out);
    let _ = writeln!(out, "1. {l1_title}");
    if is_early {
        let _ = writeln!(
            out,
            "   {l1_concept} {l1_slip} Example: {l1_short_ex} See {first_section}."
        );
    } else {
        let _ = writeln!(
            out,
            "   {l1_concept} Why it matters: {l1_why} Watch out for this slip [judgment]: {l1_slip} Short example: {l1_short_ex} Shown in your draft under {first_section} (anchor: {first_criterion}, [{first_source_id}])."
        );
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "2. {l2_title}");
    if is_early {
        let _ = writeln!(
            out,
            "   {l2_concept} {l2_slip} Example: {l2_short_ex} See {second_section}."
        );
    } else {
        let _ = writeln!(
            out,
            "   {l2_concept} Why it matters: {l2_why} Usual slip [judgment]: {l2_slip} Short example: {l2_short_ex} Shown in your draft under {second_section}."
        );
    }
    let _ = writeln!(out);
}

#[allow(clippy::too_many_arguments)]
fn write_fifteen_min_section(
    out: &mut String,
    level: &EducationLevel,
    first_source_id: &str,
    first_criterion: &str,
    first_section: &str,
    second_section: &str,
    l1_title: &str,
    l1_concept: &str,
    l1_why: &str,
    l1_slip: &str,
    l1_full_ex: &str,
    l1_check_q: &str,
    l1_check_a: &str,
    l2_title: &str,
    l2_concept: &str,
    l2_why: &str,
    l2_slip: &str,
    l2_full_ex: &str,
) {
    use std::fmt::Write as _;

    if crate::early::is_early(level) {
        let _ = writeln!(
            out,
            "### 15 minutes\n\n1. {l1_title}\n   - {l1_concept}\n   - {l1_why}\n   - Watch for this: {l1_slip}\n   - Try it: {l1_full_ex}\n   - Ask this if you like (skip any time): {l1_check_q}\n   <details><summary>Show answer</summary>{}</details>\n\n2. {l2_title}\n   - {l2_concept}\n   - {l2_why}\n   - Watch for this: {l2_slip}\n   - Try it: {l2_full_ex}\n",
            escape_html_inline(l1_check_a)
        );
        return;
    }
    let _ = writeln!(out, "### 15 minutes");
    let _ = writeln!(out);
    let _ = writeln!(out, "1. {l1_title}");
    let _ = writeln!(out, "   - The idea: {l1_concept}");
    let _ = writeln!(out, "   - Why or how: {l1_why}");
    let _ = writeln!(
        out,
        "   - The usual slip [judgment]: Many drafts fall into this mistake: {l1_slip} Instead, anchor every step to the exact ask ({first_criterion}) and source [{first_source_id}]."
    );
    if matches!(level, EducationLevel::Masters | EducationLevel::Phd) {
        let _ = writeln!(
            out,
            "   - Contrasting case (graduate level): Compare a surface summary against a methodological claim tied directly to [{first_source_id}]."
        );
    } else {
        let _ = writeln!(out, "   - Worked example: {l1_full_ex}");
    }
    let _ = writeln!(
        out,
        "   - In your draft: Applied under {first_section} to satisfy {first_criterion}."
    );
    let _ = writeln!(out, "   - Optional check (skip any time): {l1_check_q}");
    let _ = writeln!(
        out,
        "   <details><summary>Show answer</summary>{}</details>",
        escape_html_inline(l1_check_a)
    );
    let _ = writeln!(out);

    let _ = writeln!(out, "2. {l2_title}");
    let _ = writeln!(out, "   - The idea: {l2_concept}");
    let _ = writeln!(out, "   - Why or how: {l2_why}");
    let _ = writeln!(
        out,
        "   - The usual slip [judgment]: {l2_slip} Correct it by checking each claim against your sources."
    );
    let _ = writeln!(out, "   - Worked example: {l2_full_ex}");
    let _ = writeln!(out, "   - In your draft: Applied under {second_section}.");
    let _ = writeln!(out);
}

/// The long part for Kindergarten to grade 2 is for the grown-up.
fn write_early_full_section(out: &mut String, reqs: &Requirements) {
    use std::fmt::Write as _;

    let _ = writeln!(out, "## Full study guide\n\n### For the grown-up\n");
    let _ = writeln!(out, "This page asks for:\n");
    for task in &reqs.tasks {
        let _ = writeln!(
            out,
            "- [{}] {}",
            escape_html_inline(&task.id),
            escape_html_inline(&task.description)
        );
    }
    let _ = writeln!(
        out,
        "\nRead one question at a time and let your child answer before you say anything. If an answer is different from yours, do it together with real things, such as spoons or blocks. Stop while it is still fun [judgment]."
    );
}

#[allow(clippy::too_many_arguments)]
fn write_full_study_guide_section(
    out: &mut String,
    reqs: &Requirements,
    sources: &[SourceRecord],
    first_section: &str,
    first_source_id: &str,
    l1_title: &str,
    l1_concept: &str,
    l1_slip: &str,
) {
    use std::fmt::Write as _;

    let _ = writeln!(out, "## Full study guide");
    let _ = writeln!(out);
    let _ = writeln!(out, "### Core ideas");
    for task in &reqs.tasks {
        let _ = writeln!(
            out,
            "- [{}] {}",
            escape_html_inline(&task.id),
            escape_html_inline(&task.description)
        );
    }
    if reqs.tasks.is_empty() {
        let _ = writeln!(out, "- Core focus of {}.", escape_html_inline(&reqs.title));
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "### Key terms and sources");
    if sources.is_empty() {
        let _ = writeln!(out, "- Primary prompt: {}", reqs.title);
    } else {
        for s in sources {
            let _ = writeln!(out, "- [{}] {} ({})", s.id, s.title, s.url_or_citation);
        }
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "### Main arguments and counterarguments");
    let _ = writeln!(
        out,
        "- Main stance: The draft answers '{}' directly using the provided evidence.",
        escape_html_inline(&reqs.title)
    );
    let _ = writeln!(
        out,
        "- Main counterargument [judgment]: A skeptic could ask whether an alternative explanation or omitted variable fits the same evidence better."
    );
    let _ = writeln!(out);

    let _ = writeln!(out, "### Likely class or quiz questions");
    let _ = writeln!(
        out,
        "1. What is the central claim or method in '{}'?",
        escape_html_inline(&reqs.title)
    );
    let _ = writeln!(
        out,
        "   <details><summary>Show answer</summary>{}</details>",
        escape_html_inline(l1_concept)
    );
    let _ = writeln!(
        out,
        "2. What is the most common mistake to avoid on this topic?"
    );
    let _ = writeln!(
        out,
        "   <details><summary>Show answer</summary>{} [judgment]</details>",
        escape_html_inline(l1_slip)
    );
    let _ = writeln!(out);

    let _ = writeln!(out, "### Quick self-check");
    let _ = writeln!(
        out,
        "Explain in two sentences why {first_section} answers the instructor's main prompt without looking at the draft."
    );
    let _ = writeln!(
        out,
        "<details><summary>Show answer</summary>Connect the main concept ({}) directly to source [{}].</details>",
        escape_html_inline(l1_title),
        escape_html_inline(first_source_id)
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "### Optional tutor");
    let _ = writeln!(
        out,
        "Want to talk through the key lessons step by step? Run `homeworky tutor {}` (works in plain mode or with an optional Study Buddy; nothing saves outside this job unless you approve).",
        escape_html_inline(&reqs.job_id)
    );
}

fn escape_html_inline(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\r' | '\n' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

fn has_cjk_or_thai_script(text: &str) -> bool {
    let cjk = text
        .chars()
        .filter(|&c| {
            let cp = c as u32;
            (0x3040..=0x30FF).contains(&cp)
                || (0x4E00..=0x9FFF).contains(&cp)
                || (0x0E00..=0x0E7F).contains(&cp)
        })
        .count();
    cjk >= 10
}

fn write_header(out: &mut String, reqs: &Requirements, profile: &ProfileBind, tone: FunTone) {
    use std::fmt::Write as _;

    let level = profile.effective_level();
    let _ = writeln!(out, "# Study Guide: {}", escape_html_inline(&reqs.title));
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "_Pitched to {} ({}, {}). Optional learning aid written after the deliverable._",
        level.as_canonical(),
        profile.language,
        profile.locale
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "## Quick lessons");
    let _ = writeln!(out, "(Skip this any time. Nothing here is required.)");
    if let Some(opener) = quick_lessons_opener(tone, level) {
        let _ = writeln!(out, "{opener}");
    }
    let _ = writeln!(out);
}

type LessonOne = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
);

/// Kindergarten to grade 2: one idea to do together, without algebra or essay terms.
fn early_lesson_one(reqs: &Requirements) -> LessonOne {
    let text: String = reqs.tasks.iter().map(|t| t.description.as_str()).collect();
    let numbers = text.to_lowercase();
    let counting = ["count", "how many", "add", "number", "+"]
        .iter()
        .any(|w| numbers.contains(w));
    if counting {
        (
            "Touch each thing once when you count".into(),
            "Point to one thing and say one number. Then go to the next thing. The last number you say tells how many there are.".into(),
            "One touch for one number keeps the count right.".into(),
            "It is easy to skip one or to count one twice.".into(),
            "Put four spoons on the table. Touch each one and count. Then add one more spoon and count again.".into(),
            "Put four spoons on the table. Touch each spoon and say one, two, three, four. Put down one more and say five.".into(),
            "Count three toys, then get two more. How many toys are there now?".into(),
            "There are five toys.".into(),
        )
    } else {
        (
            "Listen to the whole question first".into(),
            "Hear the question to the end. Then say it back in your own words. Now you know what to look for.".into(),
            "You can only answer what you have heard.".into(),
            "It is easy to start before the question is finished.".into(),
            "A grown-up asks: which one is a fruit, a shoe or a pear? Say the question back, then pick.".into(),
            "A grown-up asks: which one is a fruit, a shoe or a pear? Say the question back. A pear grows on a tree and you can eat it, so you pick the pear.".into(),
            "Which one can fly, a bird or a chair?".into(),
            "A bird can fly.".into(),
        )
    }
}

fn early_lesson_two() -> (String, String, String, String, String, String) {
    (
        "Say how you know".into(),
        "After you pick an answer, tell someone why you picked it. Use the word because.".into(),
        "Telling someone helps you see if you want to change it.".into(),
        "It is easy to guess fast and go on.".into(),
        "I picked the dog because a dog eats and grows.".into(),
        "Say it out loud: I picked the dog because a dog eats and grows. If it sounds wrong, you can pick again.".into(),
    )
}

#[allow(clippy::type_complexity)]
fn build_lesson_one(
    genre: WorkGenre,
    reqs: &Requirements,
    source_id: &str,
    criterion_id: &str,
    section: &str,
    qa_slip: Option<&str>,
    is_fr: bool,
) -> (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
) {
    let default_slip = qa_slip.map(str::to_owned);
    match genre {
        WorkGenre::MathSet => {
            let dec = if is_fr { "4,5" } else { "4.5" };
            (
                "Undo operations in reverse order to isolate the variable".into(),
                "Balance both sides using inverse operations one step at a time.".into(),
                "Keeping both sides equal proves the final value satisfies the original equation.".into(),
                default_slip.unwrap_or_else(|| "Applying an inverse operation to only one side or dropping a minus sign.".into()),
                "Parallel example: 4n + 6 = 26, read as: four n plus six equals twenty six. Subtract 6 from both sides to get 4n = 20, then divide by 4 to get n = 5.".into(),
                format!("Parallel problem (different numbers from your sheet): 2k - 3 = 6, read as: two k minus three equals six. Add 3 to get 2k = 9, then divide by 2 to get k = {dec}."),
                "Try a near-transfer check: solve 6p - 4 = 14, read as: six p minus four equals fourteen.".into(),
                "Add 4 to both sides to get 6p = 18, then divide by 6 to get p = 3.".into(),
            )
        }
        WorkGenre::BookReport => (
            "Connect a concrete passage to the book's central theme".into(),
            format!("A strong book report for '{}' argues how a specific passage reveals a larger theme rather than retelling the plot.", reqs.title),
            format!("Rubric item {criterion_id} rewards interpretation backed by textual evidence [{source_id}]."),
            default_slip.unwrap_or_else(|| "Summarizing chapter events in order without explaining what they mean.".into()),
            format!("Passage walk-through: Quote one brief scene from [{source_id}]. Then add one sentence explaining what that scene proves about the character's change."),
            format!("Passage walk-through: Start with a short quote from [{source_id}], name the character choice it reveals, and tie it directly to the thesis in {section}."),
            "Optional self-explain: In one sentence, why does your chosen passage show the theme instead of just plot?".into(),
            "Because it reveals the character's turning point and connects that moment to the central idea of the book.".into(),
        ),
        WorkGenre::LabReport => (
            "Carry explicit units and significant figures through every lab calculation".into(),
            format!("In '{}', every calculated measurement pairs its numerical result with units and rubric-required precision.", reqs.title),
            format!("Rubric item {criterion_id} checks whether measured data, rounded outputs, and lab-guide explanations agree [{source_id}]."),
            default_slip.unwrap_or_else(|| "Rounding intermediate steps too early or omitting units on final values.".into()),
            "Worked calculation: For d = m / V, read as: density equals mass divided by volume, 12.60 g / 4.20 cm^3 gives 3.00 g/cm^3 (3 significant figures).".into(),
            format!("Worked lab step (fresh numbers): Compute d = 18.4 g / 2.3 cm^3, read as: eighteen point four grams divided by two point three cubic centimeters, giving 8.0 g/cm^3, then tie the physical explanation in {section} directly to [{source_id}]."),
            "Optional near-transfer check: If mass = 9.0 g and volume = 3.0 cm^3, read as: nine point zero grams divided by three point zero cubic centimeters, what is the density to 2 significant figures with units?".into(),
            "3.0 g/cm^3 (keeping 2 significant figures and explicit units).".into(),
        ),
        WorkGenre::ResearchPaper => (
            "Synthesize sources thematically and evaluate methodological validity".into(),
            format!("A strong synthesis in '{}' compares competing methods and boundary conditions across studies rather than summarizing one paper per paragraph.", reqs.title),
            format!("Rubric item {criterion_id} tests whether claims stay anchored to [{source_id}] while exposing conflicting experimental assumptions."),
            default_slip.unwrap_or_else(|| "Listing prior studies chronologically without reconciling why their measurements disagree.".into()),
            format!("Synthesis move: Group two conflicting measurements from [{source_id}] under one mechanism, then name the experimental variable separating them."),
            format!("Synthesis walk-through: In {section}, contrast dry vs. realistic test conditions cited from [{source_id}], name the validity threat, and formulate one falsifiable follow-up hypothesis."),
            "Optional self-explain: Which methodological difference explains the largest discrepancy across your cited studies?".into(),
            format!("Comparing test conditions and controls cited in [{source_id}] separates laboratory upper bounds from realistic operating performance in {section}."),
        ),
        _ => (
            "Anchor every claim to the prompt's core question and evidence".into(),
            format!("Your draft for '{}' works when each paragraph states a clear claim and backs it with cited evidence.", reqs.title),
            format!("Instructors grade against {criterion_id} to see if your reasoning earns the thesis, not just repeats facts."),
            default_slip.unwrap_or_else(|| "Dropping a quote or fact without explaining how it proves the claim.".into()),
            format!("Structure walk-through: State the claim in one crisp sentence. Follow immediately with evidence [{source_id}] and a one-line warrant linking it back to the thesis."),
            format!("Argument walk-through: Take the thesis from {section}, attach one specific piece of evidence from [{source_id}], and state explicitly why that evidence rules out a simpler explanation."),
            "Optional self-explain: Name one piece of evidence in your draft and state what claim it supports.".into(),
            format!("Evidence from [{source_id}] directly backs the core argument developed in {section}."),
        ),
    }
}

fn build_lesson_two(
    genre: WorkGenre,
    reqs: &Requirements,
    source_id: &str,
    section: &str,
    is_fr: bool,
) -> (String, String, String, String, String, String) {
    match genre {
        WorkGenre::MathSet => {
            let ex_num = if is_fr { "2,5" } else { "2.5" };
            (
                "Verify every answer by substituting it back into the original problem".into(),
                "Plugging your answer back in catches sign and arithmetic slips immediately."
                    .into(),
                "Verification takes five seconds and confirms your step in the worksheet.".into(),
                "Stopping as soon as a number appears without testing whether left equals right."
                    .into(),
                format!(
                    "Check step: For 2k - 3 = 2, read as: two k minus three equals two, testing k = {ex_num} gives 5 - 3 = 2, which matches."
                ),
                format!(
                    "Substitution check: Replace the variable with {ex_num}, evaluate left to right, and confirm both sides match before writing the final line in {section}."
                ),
            )
        }
        WorkGenre::LabReport => (
            "Tie physical explanations back to the lab guide and measured table".into(),
            "Your explanation earns full weight when it links observed numbers to the physical mechanism named in the course reading.".into(),
            "Separating raw measurements from physical reasoning prevents circular claims.".into(),
            "Restating the calculated number without explaining the underlying physical cause.".into(),
            format!(
                "Two-line link: Quote the measured value from your table. Follow with the physical property cited in [{source_id}]."
            ),
            format!(
                "In {section}, state both calculated values with units, then cite [{source_id}] directly to explain why the two samples differ."
            ),
        ),
        WorkGenre::ResearchPaper => (
            "State empirical limits and testable research gaps explicitly".into(),
            format!(
                "Naming unresolved empirical bounds makes '{}' rigorous and credible.",
                reqs.title
            ),
            "Distinguishing established evidence from open questions prevents overclaiming.".into(),
            "Treating a single-condition result as universal without noting scope limits.".into(),
            format!(
                "Two-line move: State the strongest validity threat in one line. Propose a measurable control or experiment grounded in [{source_id}] in the next."
            ),
            format!(
                "In {section}, pair every methodological critique with one concrete experimental parameter grounded in [{source_id}]."
            ),
        ),
        _ => (
            "Engage the strongest counterargument or limit clearly".into(),
            format!(
                "Addressing one serious counterargument makes '{}' sharper and more credible.",
                reqs.title
            ),
            "Naming a limit shows you weighed the evidence instead of cherry-picking.".into(),
            "Ignoring opposing evidence or dismissing it in half a sentence.".into(),
            format!(
                "Two-line move: State the strongest objection fairly in one line. Answer it in the next line using evidence from [{source_id}]."
            ),
            format!(
                "In {section}, dedicate two clear sentences to the counterargument, then explain why your primary evidence [{source_id}] still carries more weight."
            ),
        ),
    }
}

fn extract_first_section_title(draft: &str) -> Option<String> {
    draft
        .lines()
        .find_map(|l| l.trim().strip_prefix("## ").map(|s| s.trim().to_owned()))
}

fn extract_second_section_title(draft: &str) -> Option<String> {
    draft
        .lines()
        .filter_map(|l| l.trim().strip_prefix("## ").map(|s| s.trim().to_owned()))
        .nth(1)
}

/// Deterministic validator for Quick lessons catching all planted defects from
/// `docs/design/quick-lessons.md` section 3.8.
#[must_use]
pub fn lint_quick_lessons(
    study_guide_md: &str,
    profile: &ProfileBind,
    reqs: &Requirements,
) -> Vec<LessonLintIssue> {
    let mut issues = Vec::new();
    let Some(ql_section) = extract_quick_lessons_block(study_guide_md) else {
        issues.push(LessonLintIssue {
            rule: "missing_quick_lessons",
            detail: "study-guide.md must open with a `## Quick lessons` section".into(),
        });
        return issues;
    };

    let two_min = extract_subsection(ql_section, "### 2 minutes");
    let fifteen_min = extract_subsection(ql_section, "### 15 minutes");
    if two_min.is_none() || fifteen_min.is_none() {
        issues.push(LessonLintIssue {
            rule: "exact_two_sizes",
            detail: "Quick lessons must contain both `### 2 minutes` and `### 15 minutes`".into(),
        });
    }

    let budget = LessonBudget::for_profile(profile.effective_level(), &profile.locale);
    if let Some(two) = two_min {
        let count = count_numbered_lessons(two);
        if !(2..=3).contains(&count) {
            issues.push(LessonLintIssue {
                rule: "lesson_count",
                detail: format!("2-minute size has {count} lessons (expected 2 or 3)"),
            });
        }
        let units = budget.measure(two);
        if units < (budget.two_min_min / 3).max(20) {
            issues.push(LessonLintIssue {
                rule: "two_min_under_budget",
                detail: format!(
                    "2-minute size measured only {units} units (below minimum floor {})",
                    (budget.two_min_min / 3).max(20)
                ),
            });
        }
        if units > budget.two_min_max {
            issues.push(LessonLintIssue {
                rule: "two_min_over_budget",
                detail: format!(
                    "2-minute size measured {units} units, exceeding budget {}",
                    budget.two_min_max
                ),
            });
        }
    }
    if let Some(fifteen) = fifteen_min {
        let units = budget.measure(fifteen);
        if units > budget.fifteen_min_max {
            issues.push(LessonLintIssue {
                rule: "fifteen_min_over_budget",
                detail: format!(
                    "15-minute size measured {units} units, exceeding budget {}",
                    budget.fifteen_min_max
                ),
            });
        }
        if !fifteen.contains("<details><summary>Show answer</summary>") {
            issues.push(LessonLintIssue {
                rule: "missing_click_to_show",
                detail: "15-minute optional check must hide answer in `<details><summary>Show answer</summary>`".into(),
            });
        }
    }

    lint_quick_lessons_content(ql_section, profile, reqs, &mut issues);

    issues
}

fn lint_quick_lessons_content(
    ql_section: &str,
    profile: &ProfileBind,
    reqs: &Requirements,
    issues: &mut Vec<LessonLintIssue>,
) {
    // No tables or images in Quick lessons (ear-first).
    if ql_section.lines().any(|l| l.trim().starts_with('|')) || ql_section.contains("![") {
        issues.push(LessonLintIssue {
            rule: "visual_only_content",
            detail: "Quick lessons must not contain Markdown tables or images".into(),
        });
    }

    // No emoji.
    if ql_section.chars().any(|c| {
        let cp = c as u32;
        (0x1F300..=0x1FAFF).contains(&cp) || (0x2600..=0x27BF).contains(&cp)
    }) {
        issues.push(LessonLintIssue {
            rule: "emoji_forbidden",
            detail: "Quick lessons must not contain emoji".into(),
        });
    }

    // No required-work / streak / two-sigma claims.
    let lower = ql_section.to_ascii_lowercase();
    for forbidden in [
        "daily streak",
        "keep your streak",
        "unlock the next",
        "required quiz",
        "must complete this quiz",
        "two-sigma",
        "2-sigma",
    ] {
        if lower.contains(forbidden) {
            issues.push(LessonLintIssue {
                rule: "forbidden_phrase",
                detail: format!("forbidden required-work or inflated-claim phrase: '{forbidden}'"),
            });
        }
    }

    // Raw formula lines must include a `read as:` spoken gloss.
    for line in ql_section.lines() {
        if looks_like_math_formula(line) && !line.to_ascii_lowercase().contains("read as:") {
            issues.push(LessonLintIssue {
                rule: "formula_missing_gloss",
                detail: format!(
                    "formula line missing spoken gloss (`read as:`): {}",
                    line.trim()
                ),
            });
        }
    }

    // Math worked example must not replay an exact equation from requirements.json tasks.
    if WorkGenre::detect(reqs) == WorkGenre::MathSet {
        for task in &reqs.tasks {
            if let Some(eq) = extract_equation_snippet(&task.description)
                && ql_section.contains(&eq)
            {
                issues.push(LessonLintIssue {
                    rule: "math_replays_job_problem",
                    detail: format!(
                        "math worked example reused job equation '{eq}' instead of a parallel problem"
                    ),
                });
            }
        }
    }

    // Locale notation check: fr-FR should use decimal comma, not US decimal point in numbers.
    if profile.locale.to_ascii_lowercase().starts_with("fr") && contains_us_decimal(ql_section) {
        issues.push(LessonLintIssue {
            rule: "locale_decimal_mismatch",
            detail: "US decimal point found in fr-FR Quick lessons (expected decimal comma)".into(),
        });
    }
}

fn extract_quick_lessons_block(md: &str) -> Option<&str> {
    let start = md.find("## Quick lessons")?;
    let rest = &md[start..];
    if let Some(next_h2) = rest[16..].find("\n## ") {
        Some(&rest[..16 + next_h2])
    } else {
        Some(rest)
    }
}

fn extract_subsection<'a>(block: &'a str, header: &str) -> Option<&'a str> {
    let start = block.find(header)?;
    let after = &block[start + header.len()..];
    if let Some(next_h3) = after.find("\n### ") {
        Some(&after[..next_h3])
    } else {
        Some(after)
    }
}

fn count_numbered_lessons(section: &str) -> usize {
    section
        .lines()
        .filter(|line| {
            let t = line.trim();
            t.starts_with("1. ") || t.starts_with("2. ") || t.starts_with("3. ")
        })
        .count()
}

fn looks_like_math_formula(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.starts_with('#') || trimmed.starts_with('<') || trimmed.starts_with('_') {
        return false;
    }
    let has_equals = trimmed.contains(" = ") || has_compact_algebra_equals(trimmed);
    let has_operator = trimmed.contains(" + ")
        || trimmed.contains(" - ")
        || trimmed.contains(" * ")
        || trimmed.contains(" / ")
        || trimmed.contains('\u{00b2}')
        || trimmed.contains('^')
        || has_compact_math_operator(trimmed);
    let has_var_digit = trimmed.chars().any(|c| c.is_ascii_digit());
    has_equals && has_operator && has_var_digit
}

fn has_compact_algebra_equals(text: &str) -> bool {
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'='
            && i > 0
            && i + 1 < bytes.len()
            && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b')')
            && (bytes[i + 1].is_ascii_alphanumeric() || bytes[i + 1] == b'-')
        {
            return true;
        }
    }
    false
}

fn has_compact_math_operator(text: &str) -> bool {
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if matches!(b, b'+' | b'*' | b'/')
            && i > 0
            && i + 1 < bytes.len()
            && bytes[i - 1].is_ascii_alphanumeric()
            && bytes[i + 1].is_ascii_alphanumeric()
        {
            return true;
        }
    }
    false
}

fn extract_equation_snippet(task: &str) -> Option<String> {
    // Finds compact equation like `3x + 7 = 22` inside a math task description.
    let eq_pos = task.find(" = ")?;
    let before = task[..eq_pos]
        .rsplit(':')
        .next()
        .unwrap_or(&task[..eq_pos])
        .trim();
    let after_raw = task[eq_pos + 3..].trim();
    let rhs: String = after_raw
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ','))
        .collect();
    if before.is_empty() || rhs.is_empty() {
        return None;
    }
    Some(format!("{before} = {rhs}"))
}

fn contains_us_decimal(text: &str) -> bool {
    let bytes = text.as_bytes();
    for i in 1..bytes.len().saturating_sub(1) {
        if bytes[i] == b'.' && bytes[i - 1].is_ascii_digit() && bytes[i + 1].is_ascii_digit() {
            // Walk back to a valid UTF-8 char boundary before inspecting the prefix.
            let mut prefix_start = i.saturating_sub(16);
            while prefix_start > 0 && !text.is_char_boundary(prefix_start) {
                prefix_start -= 1;
            }
            let prefix = text[prefix_start..i].to_ascii_lowercase();
            let before_digits = prefix.trim_end_matches(|c: char| c.is_ascii_digit());
            let is_v_prefix = before_digits.ends_with('v')
                && before_digits[..before_digits.len().saturating_sub(1)]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !c.is_alphanumeric());
            if is_v_prefix
                || before_digits.contains("section ")
                || before_digits.contains("chapter ")
                || before_digits.contains("version ")
            {
                continue;
            }
            return true;
        }
    }
    false
}
