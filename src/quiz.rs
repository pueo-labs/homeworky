//! Opt-in `Quiz me` (`homeworky quiz`) secondary learning aid.
//!
//! Invariants:
//! - Strictly opt-in; NEVER written during default Stage 9 delivery.
//! - From grade 6 up, generates at least 20 mixed questions (`recall`, `why`, `apply`, `spot-the-slip`,
//!   and `near-transfer` for math sets) grounded in the job's sources, draft, and Quick lessons.
//! - Every explanation cites `[S<n>]` when backed by a source or labels `[judgment]` explicitly.
//! - Supports both study-sheet mode (`<details><summary>Show answer</summary>`) and
//!   one-question-at-a-time interactive mode with skip/stop any time, boss-question finale,
//!   and fun tone dial (`Plain`..`Unhinged`).
//! - Saves optional session state ONLY inside `work/<job-id>/quiz-session.json` (never outside
//!   `work/<job-id>/`, zero cross-job streaks, zero telemetry).

use std::fmt;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use crate::fun::{FunTone, quiz_feedback_line, render_local_meme_card};
use crate::json::JsonValue;
use crate::paths::{JobLayout, write_atomic};
use crate::profile::{EducationLevel, ProfileBind};
use crate::retention::now_epoch_secs;
use crate::schema::Requirements;
use crate::sources::SourceRecord;
use crate::study_guide::WorkGenre;

/// Minimum question count for a generated `Quiz me` bank from grade 6 up. Younger learners get
/// fewer questions, all of them about their own page.
pub const MIN_QUIZ_QUESTIONS: usize = 20;

/// Question category in a mixed `Quiz me` bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestionKind {
    /// Core concept recall.
    Recall,
    /// Deeper causal / conceptual explanation.
    Why,
    /// Applying the idea to a new case.
    Apply,
    /// Diagnosing a planted common slip.
    SpotTheSlip,
    /// Near-transfer parallel problem (math sets and problem worksheets).
    NearTransfer,
}

impl QuestionKind {
    /// Canonical lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Recall => "recall",
            Self::Why => "why",
            Self::Apply => "apply",
            Self::SpotTheSlip => "spot-the-slip",
            Self::NearTransfer => "near-transfer",
        }
    }

    /// Calibrated 2PL IRT item difficulty and discrimination heuristic by question category.
    #[must_use]
    pub const fn irt_item(self) -> crate::stats::IrtItem {
        match self {
            Self::Recall => crate::stats::IrtItem {
                difficulty: -0.8,
                discrimination: 1.0,
            },
            Self::SpotTheSlip => crate::stats::IrtItem {
                difficulty: -0.2,
                discrimination: 1.15,
            },
            Self::Why => crate::stats::IrtItem {
                difficulty: 0.3,
                discrimination: 1.25,
            },
            Self::Apply => crate::stats::IrtItem {
                difficulty: 0.8,
                discrimination: 1.3,
            },
            Self::NearTransfer => crate::stats::IrtItem {
                difficulty: 1.2,
                discrimination: 1.4,
            },
        }
    }
}

/// Exact reduced rational quantity (`numerator / denominator`, `denominator > 0`).
///
/// Used by the deterministic numeric quiz oracle so value-preserving representations
/// (such as `1/2`, `2/4`, and `0.5`) compare strictly as mathematical quantities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactRational {
    /// Signed reduced numerator.
    pub numerator: i128,
    /// Strictly positive reduced denominator.
    pub denominator: i128,
}

impl ExactRational {
    /// Constructs a reduced [`ExactRational`], returning `None` on zero denominator or overflow.
    #[must_use]
    pub fn new(numerator: i128, denominator: i128) -> Option<Self> {
        if denominator == 0 {
            return None;
        }
        let (num, den) = if denominator < 0 {
            (numerator.checked_neg()?, denominator.checked_neg()?)
        } else {
            (numerator, denominator)
        };
        if num == 0 {
            return Some(Self {
                numerator: 0,
                denominator: 1,
            });
        }
        let g = gcd_u128(num.unsigned_abs(), den.unsigned_abs());
        let g_i128 = i128::try_from(g).ok()?;
        Some(Self {
            numerator: num / g_i128,
            denominator: den / g_i128,
        })
    }

    /// Constructs an exact integer rational (`n / 1`).
    #[must_use]
    pub const fn from_integer(n: i128) -> Self {
        Self {
            numerator: n,
            denominator: 1,
        }
    }

    /// Parses an exact fraction string `p/q` (checked `i128`, non-zero denominator).
    #[must_use]
    pub fn parse_fraction(raw: &str) -> Option<Self> {
        let (num_str, den_str) = raw.split_once('/')?;
        if num_str.is_empty() || den_str.is_empty() || den_str.contains('/') {
            return None;
        }
        if !is_signed_ascii_int(num_str) || !is_signed_ascii_int(den_str) {
            return None;
        }
        let num = num_str.parse::<i128>().ok()?;
        let den = den_str.parse::<i128>().ok()?;
        Self::new(num, den)
    }

    /// Parses an exact signed integer or dot-decimal string (rejecting commas, exponents, and overflow).
    #[must_use]
    pub fn parse_decimal(raw: &str) -> Option<Self> {
        if raw.is_empty() || raw.contains(',') || raw.contains('/') {
            return None;
        }
        let (negative, unsigned) = if let Some(rest) = raw.strip_prefix('-') {
            (true, rest)
        } else if let Some(rest) = raw.strip_prefix('+') {
            (false, rest)
        } else {
            (false, raw)
        };
        if unsigned.is_empty() {
            return None;
        }
        let (int_part, frac_part) = match unsigned.split_once('.') {
            Some((i, f)) => {
                if f.contains('.') || (i.is_empty() && f.is_empty()) {
                    return None;
                }
                (i, f)
            }
            None => (unsigned, ""),
        };
        if !int_part.bytes().all(|b| b.is_ascii_digit())
            || !frac_part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let mut mag: i128 = 0;
        for b in int_part.bytes().chain(frac_part.bytes()) {
            mag = mag.checked_mul(10)?.checked_add(i128::from(b - b'0'))?;
        }
        let scale = 10_i128.checked_pow(u32::try_from(frac_part.len()).ok()?)?;
        let signed = if negative { mag.checked_neg()? } else { mag };
        Self::new(signed, scale)
    }
}

fn is_signed_ascii_int(s: &str) -> bool {
    let digits = s
        .strip_prefix('-')
        .or_else(|| s.strip_prefix('+'))
        .unwrap_or(s);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

const fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

/// Narrow typed grading contract for explicit numeric short-answer questions.
///
/// Representation rules and unit policy always come from the question, never inferred from the
/// user's response text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumericAnswerContract {
    /// Expected exact rational quantity.
    pub expected: ExactRational,
    /// Whether fraction notation (`a/b`) is permitted.
    pub allow_fraction: bool,
    /// Whether decimal notation (`0.5`) is permitted in addition to integers.
    pub allow_decimal: bool,
    /// Optional required unit token (exact case-insensitive match).
    pub required_unit: Option<String>,
}

impl NumericAnswerContract {
    /// Convenience contract for an exact integer answer (allows exact equivalent fractions/decimals
    /// only when opted in; defaults to integer/decimal/fraction exact rational equivalence without unit).
    #[must_use]
    pub const fn exact_integer(value: i128) -> Self {
        Self {
            expected: ExactRational::from_integer(value),
            allow_fraction: true,
            allow_decimal: true,
            required_unit: None,
        }
    }

    /// Convenience contract for an exact rational quantity allowing both fraction and decimal notation.
    #[must_use]
    pub const fn exact_rational(expected: ExactRational) -> Self {
        Self {
            expected,
            allow_fraction: true,
            allow_decimal: true,
            required_unit: None,
        }
    }
}

/// One quiz question in the generated bank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuizQuestion {
    /// Stable question number (`1..=N`).
    pub number: usize,
    /// Mixed question kind.
    pub kind: QuestionKind,
    /// Prompt text pitched to the bound profile.
    pub prompt: String,
    /// Concise model answer.
    pub expected_answer: String,
    /// Keywords checked for deterministic local grading in interactive mode.
    pub key_terms: Vec<String>,
    /// Optional narrow typed contract for explicit numeric short answers.
    pub numeric_contract: Option<NumericAnswerContract>,
    /// Explanation citing `[S<n>]` or labeled `[judgment]`.
    pub explanation: String,
    /// Which Quick lesson this question maps back to (`"Lesson 1"` or `"Lesson 2"`).
    pub lesson_ref: String,
    /// True for the finale boss question.
    pub is_boss: bool,
}

/// Complete generated quiz bank for a job.
#[derive(Clone, Debug)]
pub struct QuizBank {
    /// Job identifier.
    pub job_id: String,
    /// Assignment title.
    pub title: String,
    /// Bound profile level canonical label.
    pub level: String,
    /// Tone dial selected for this quiz.
    pub tone: FunTone,
    /// Questions (at least [`MIN_QUIZ_QUESTIONS`] from grade 6 up).
    pub questions: Vec<QuizQuestion>,
}

/// Grading outcome for one interactive quiz response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerGrade {
    /// Strong match against expected key terms or exact numeric contract.
    Correct,
    /// Some key terms present; partial credit.
    Partial,
    /// Key concept or required quantity/unit missed.
    Incorrect,
    /// Response could not be reliably graded deterministically (ambiguous prose, unsupported
    /// locale separator, or numeric overflow); explicit ungraded/review outcome.
    NeedsReview,
    /// User chose to skip this question.
    Skipped,
}

impl AnswerGrade {
    /// Canonical lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Correct => "correct",
            Self::Partial => "partial",
            Self::Incorrect => "incorrect",
            Self::NeedsReview => "needs_review",
            Self::Skipped => "skipped",
        }
    }
}

/// Recorded response to one interactive quiz question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuizAttempt {
    /// Question number.
    pub number: usize,
    /// Question category.
    pub kind: QuestionKind,
    /// Grading outcome.
    pub grade: AnswerGrade,
    /// Quick lesson reference for review mapping.
    pub lesson_ref: String,
}

/// Summary of an interactive `Quiz me` session saved ONLY inside `work/<job-id>/quiz-session.json`.
#[derive(Clone, Debug)]
pub struct QuizSessionSummary {
    /// Job identifier.
    pub job_id: String,
    /// Tone dial used.
    pub tone: FunTone,
    /// Questions attempted (excluding stopped early).
    pub attempted: usize,
    /// Number of full-credit answers.
    pub correct: usize,
    /// Number of partial-credit answers.
    pub partial: usize,
    /// Number of ungraded responses requiring manual review.
    pub needs_review: usize,
    /// Number of skipped questions.
    pub skipped: usize,
    /// Quick lessons mapped to missed concepts.
    pub review_lessons: Vec<String>,
    /// Individual attempts.
    pub attempts: Vec<QuizAttempt>,
}

impl QuizSessionSummary {
    /// Serializes session results to JSON for `work/<job-id>/quiz-session.json`.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let attempts_json = self
            .attempts
            .iter()
            .map(|a| {
                JsonValue::Object(vec![
                    ("number".into(), JsonValue::u64(a.number as u64)),
                    ("kind".into(), JsonValue::string(a.kind.as_str())),
                    ("grade".into(), JsonValue::string(a.grade.as_str())),
                    ("lesson_ref".into(), JsonValue::string(&a.lesson_ref)),
                ])
            })
            .collect();
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            ("job_id".into(), JsonValue::string(&self.job_id)),
            (
                "saved_at_epoch_secs".into(),
                JsonValue::u64(now_epoch_secs()),
            ),
            ("tone".into(), JsonValue::string(self.tone.as_str())),
            ("attempted".into(), JsonValue::u64(self.attempted as u64)),
            ("correct".into(), JsonValue::u64(self.correct as u64)),
            ("partial".into(), JsonValue::u64(self.partial as u64)),
            (
                "needs_review".into(),
                JsonValue::u64(self.needs_review as u64),
            ),
            ("skipped".into(), JsonValue::u64(self.skipped as u64)),
            (
                "review_lessons".into(),
                JsonValue::Array(self.review_lessons.iter().map(JsonValue::string).collect()),
            ),
            ("attempts".into(), JsonValue::Array(attempts_json)),
            (
                "scope_notice".into(),
                JsonValue::string(
                    "Stored only inside work/<job-id>/quiz-session.json. No cross-job streaks or telemetry.",
                ),
            ),
        ])
    }
}

/// Deterministically builds a mixed `QuizBank` of at least 20 questions from a job's
/// requirements, sources, draft, and bound profile.
#[must_use]
pub fn generate_quiz_bank(
    job_id: &str,
    reqs: &Requirements,
    profile: &ProfileBind,
    sources: &[SourceRecord],
    draft: &str,
    tone: FunTone,
) -> QuizBank {
    let genre = WorkGenre::detect(reqs);
    let level = profile.effective_level();
    let is_fr = profile.locale.to_ascii_lowercase().starts_with("fr");
    let first_src = sources.first().map_or("brief", |s| s.id.as_str());
    // Essay and algebra questions make no sense before they are taught.
    let young = match crate::early::school_grade(level) {
        Some(0..=2) => Some(early_questions(reqs)),
        Some(3..=5) => Some(elementary_questions(reqs, sources, first_src)),
        _ => None,
    };
    if let Some(questions) = young {
        return QuizBank {
            job_id: job_id.to_owned(),
            title: reqs.title.clone(),
            level: level.as_canonical(),
            tone,
            questions,
        };
    }
    let headings: Vec<String> = draft
        .lines()
        .filter_map(|l| l.trim().strip_prefix("## ").map(|s| s.trim().to_owned()))
        .collect();
    let primary_section = headings
        .first()
        .cloned()
        .unwrap_or_else(|| "the opening section".into());
    let secondary_section = headings
        .get(1)
        .cloned()
        .unwrap_or_else(|| primary_section.clone());

    let mut questions = Vec::with_capacity(22);
    append_grounded_questions(
        &mut questions,
        reqs,
        sources,
        level,
        first_src,
        &primary_section,
    );

    let templates = genre_question_templates(
        genre,
        reqs,
        first_src,
        &primary_section,
        &secondary_section,
        is_fr,
    );
    for (kind, prompt, expected, terms, explanation, lesson_ref) in templates {
        let idx = questions.len() + 1;
        questions.push(QuizQuestion {
            number: idx,
            kind,
            prompt: pitch_prompt(level, &prompt),
            expected_answer: expected,
            key_terms: terms,
            numeric_contract: None,
            explanation,
            lesson_ref,
            is_boss: false,
        });
    }

    pad_to_minimum_questions(
        &mut questions,
        reqs,
        level,
        first_src,
        &primary_section,
        &secondary_section,
    );
    questions.push(build_boss_question(
        questions.len() + 1,
        genre,
        reqs,
        level,
        first_src,
    ));

    QuizBank {
        job_id: job_id.to_owned(),
        title: reqs.title.clone(),
        level: level.as_canonical().clone(),
        tone,
        questions,
    }
}

/// Adds a question with the next number.
fn push_question(
    questions: &mut Vec<QuizQuestion>,
    kind: QuestionKind,
    prompt: String,
    answer: (String, Vec<String>),
    explanation: &str,
) {
    questions.push(QuizQuestion {
        number: questions.len() + 1,
        kind,
        prompt,
        expected_answer: answer.0,
        key_terms: answer.1,
        numeric_contract: None,
        explanation: explanation.to_owned(),
        lesson_ref: "Lesson 1".into(),
        is_boss: false,
    });
}

fn number_answer(n: u32) -> (String, Vec<String>) {
    let word = crate::early::number_word(n);
    (format!("{n} ({word})"), vec![n.to_string(), word])
}

/// An answer only the learner knows. It is never marked right or wrong.
fn own_answer(hint: &str) -> (String, Vec<String>) {
    (hint.to_owned(), Vec::new())
}

fn task_text(reqs: &Requirements) -> String {
    let lines: Vec<String> = reqs
        .tasks
        .iter()
        .enumerate()
        .map(|(i, t)| format!("{}. {}", i + 1, t.description))
        .collect();
    lines.join("\n")
}

/// Kindergarten to grade 2: the worksheet's own numbers, the numbers next to them, and a few
/// things to tell someone. Few questions, because there is little to ask about one page.
fn early_questions(reqs: &Requirements) -> Vec<QuizQuestion> {
    const WORKED_OUT: &str = "Worked out from the numbers in the question.";
    let sheet = crate::early::read_worksheet(&task_text(reqs));
    let mut questions = Vec::new();
    let mut numbers: Vec<u32> = Vec::new();
    for card in sheet.cards.iter().take(12) {
        if let Some(n) = card.answer {
            let prompt = card.source.replace("___", " ").replace('`', "");
            let prompt = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
            push_question(
                &mut questions,
                QuestionKind::Recall,
                prompt,
                number_answer(n),
                WORKED_OUT,
            );
            if !numbers.contains(&n) {
                numbers.push(n);
            }
        }
    }
    for n in numbers.iter().copied().filter(|n| *n < 20).take(4) {
        push_question(
            &mut questions,
            QuestionKind::NearTransfer,
            format!("What number is one more than {n}?"),
            number_answer(n + 1),
            "One more is the next number when you count.",
        );
    }
    for (prompt, hint) in [
        (
            "Pick one question on this page. Tell someone how you found the answer.",
            "There is no one right answer. Any way of showing it is fine.",
        ),
        (
            "Which question on this page did you like best?",
            "Only you know this one.",
        ),
        (
            "Was there a question you want to do again with a grown-up?",
            "It is fine to say yes, and it is fine to say no.",
        ),
    ] {
        push_question(
            &mut questions,
            QuestionKind::Apply,
            prompt.into(),
            own_answer(hint),
            "Telling someone helps you remember [judgment].",
        );
    }
    questions
}

/// Arithmetic in the range of grades 3 to 5, with other numbers than the assignment.
fn arithmetic_questions(questions: &mut Vec<QuizQuestion>) {
    for (prompt, n, why) in [
        ("What is 6 times 7?", 42, "6 groups of 7 make 42."),
        (
            "What is 45 minus 18?",
            27,
            "45 minus 20 is 25, and 2 more is 27.",
        ),
        ("What is 56 divided by 8?", 7, "7 groups of 8 make 56."),
        (
            "A bag holds 4 books. How many bags do you need for 24 books?",
            6,
            "6 bags of 4 make 24.",
        ),
        (
            "Spot the slip: Sam says 38 plus 27 is 55. What is it really?",
            65,
            "8 plus 7 is 15, so one ten moves to the tens: 65.",
        ),
    ] {
        let kind = if prompt.starts_with("Spot") {
            QuestionKind::SpotTheSlip
        } else {
            QuestionKind::NearTransfer
        };
        push_question(
            questions,
            kind,
            prompt.into(),
            (n.to_string(), vec![n.to_string()]),
            why,
        );
    }
    push_question(
        questions,
        QuestionKind::Why,
        "How can you check a subtraction answer with addition?".into(),
        (
            "Add the answer to the number you took away. You should get the number you started with.".into(),
            vec!["add".into(), "started".into()],
        ),
        "Adding undoes taking away.",
    );
}

/// Grades 3 to 5: the assignment's own questions, arithmetic when it asks for arithmetic, and
/// checking habits. No algebra and no essay terms.
fn elementary_questions(
    reqs: &Requirements,
    sources: &[SourceRecord],
    first_src: &str,
) -> Vec<QuizQuestion> {
    let mut questions = Vec::new();
    for task in &reqs.tasks {
        push_question(
            &mut questions,
            QuestionKind::Recall,
            format!(
                "What does this question ask you to find or do? ({})",
                task.description
            ),
            (
                task.description.clone(),
                extract_keywords(&task.description),
            ),
            &format!("This comes straight from the assignment [{first_src}]."),
        );
    }
    for src in sources.iter().skip(1).take(4) {
        push_question(
            &mut questions,
            QuestionKind::Why,
            format!("What is one thing you learned from '{}'?", src.title),
            own_answer("Look for a fact in the text that helped you answer a question."),
            &format!("From [{}].", src.id),
        );
    }
    for crit in reqs.rubric.iter().take(4) {
        push_question(
            &mut questions,
            QuestionKind::Apply,
            format!(
                "Your teacher looks for this: {}. Where does your work show it?",
                crit.name
            ),
            own_answer("Point to the line or the number that shows it."),
            "Checking against the list finds missing parts [judgment].",
        );
    }
    let text = task_text(reqs).to_lowercase();
    let sums = [
        "multiply",
        "divide",
        "add ",
        "subtract",
        "fraction",
        "perimeter",
        "area",
        " sum",
    ]
    .iter()
    .any(|w| text.contains(w))
        || text.contains(['+', '=', '\u{d7}', '\u{f7}']);
    if sums {
        arithmetic_questions(&mut questions);
    }
    for (kind, prompt, hint) in [
        (
            QuestionKind::SpotTheSlip,
            "A question has two parts and the answer covers only one. What should you do?",
            "Read the question again and answer the second part too.",
        ),
        (
            QuestionKind::Why,
            "Why does it help to read the question again after you answer it?",
            "You can see whether your answer fits what was asked.",
        ),
        (
            QuestionKind::Apply,
            "Explain one of your answers to someone in your own words.",
            "If you can explain it without looking, you know it.",
        ),
    ] {
        push_question(
            &mut questions,
            kind,
            prompt.into(),
            own_answer(hint),
            "A good habit for any homework [judgment].",
        );
    }
    questions
}

fn append_grounded_questions(
    questions: &mut Vec<QuizQuestion>,
    reqs: &Requirements,
    sources: &[SourceRecord],
    level: &EducationLevel,
    first_src: &str,
    primary_section: &str,
) {
    for task in &reqs.tasks {
        let idx = questions.len() + 1;
        let kw = extract_keywords(&task.description);
        questions.push(QuizQuestion {
            number: idx,
            kind: QuestionKind::Recall,
            prompt: pitch_prompt(
                level,
                &format!(
                    "What specific ask does requirement {} ('{}') require your work to cover?",
                    task.id, task.description
                ),
            ),
            expected_answer: task.description.clone(),
            key_terms: kw,
            numeric_contract: None,
            explanation: format!(
                "Requirement {} comes directly from the assignment brief [{first_src}].",
                task.id
            ),
            lesson_ref: "Lesson 1".into(),
            is_boss: false,
        });
    }

    for src in sources.iter().take(4) {
        let idx = questions.len() + 1;
        let kw = extract_keywords(&src.title);
        questions.push(QuizQuestion {
            number: idx,
            kind: QuestionKind::Why,
            prompt: pitch_prompt(
                level,
                &format!(
                    "Why is source [{}] ('{}') relevant to '{}'?",
                    src.id, src.title, reqs.title
                ),
            ),
            expected_answer: format!(
                "It provides direct evidence ({}) supporting the draft's main claims.",
                src.title
            ),
            key_terms: kw,
            numeric_contract: None,
            explanation: format!(
                "Grounded in source [{}] ({}). Every factual claim in the draft traces back to a stored source.",
                src.id, src.url_or_citation
            ),
            lesson_ref: "Lesson 1".into(),
            is_boss: false,
        });
    }

    for crit in reqs.rubric.iter().take(4) {
        let idx = questions.len() + 1;
        let kw = extract_keywords(&format!("{} {}", crit.name, crit.description));
        questions.push(QuizQuestion {
            number: idx,
            kind: QuestionKind::Apply,
            prompt: pitch_prompt(
                level,
                &format!(
                    "How does your draft satisfy rubric criterion {} ('{}')?",
                    crit.id, crit.name
                ),
            ),
            expected_answer: format!(
                "By explicitly addressing '{}' with cited evidence in {primary_section}.",
                crit.description
            ),
            key_terms: kw,
            numeric_contract: None,
            explanation: format!(
                "Rubric criterion {} guides revision and ranks drafts (never a predicted grade) [judgment].",
                crit.id
            ),
            lesson_ref: "Lesson 1".into(),
            is_boss: false,
        });
    }
}

fn pad_to_minimum_questions(
    questions: &mut Vec<QuizQuestion>,
    reqs: &Requirements,
    level: &EducationLevel,
    first_src: &str,
    primary_section: &str,
    secondary_section: &str,
) {
    let mut pad_idx = 1usize;
    while questions.len() < MIN_QUIZ_QUESTIONS - 1 {
        let idx = questions.len() + 1;
        let (kind, prompt, expected, terms, explanation, lesson) = match pad_idx % 4 {
            1 => (
                QuestionKind::Recall,
                format!(
                    "In your own words, what is the central focus of '{primary_section}' in '{}'?",
                    reqs.title
                ),
                format!(
                    "'{primary_section}' develops the primary answer to '{}'.",
                    reqs.title
                ),
                extract_keywords(&format!("{primary_section} {}", reqs.title)),
                format!(
                    "Check heading '{primary_section}' in your deliverable and anchor it to [{first_src}]."
                ),
                "Lesson 1",
            ),
            2 => (
                QuestionKind::SpotTheSlip,
                format!(
                    "Spot the slip #{pad_idx}: A draft adds a bold statistic about '{}' with no source tag. What is wrong?",
                    reqs.title
                ),
                "Every factual claim needs a real source citation or must be removed or marked unsourced.".into(),
                vec!["source".into(), "citation".into(), "unsourced".into()],
                "Presenting an unsourced statistic as fact violates source discipline [judgment]."
                    .into(),
                "Lesson 2",
            ),
            3 => (
                QuestionKind::Why,
                format!(
                    "Why should '{secondary_section}' acknowledge a counterargument or boundary condition?"
                ),
                "Naming a limit shows balanced reasoning rather than cherry-picking.".into(),
                vec!["counterargument".into(), "limit".into(), "evidence".into()],
                "Engaging the strongest objection makes the argument sharper [judgment].".into(),
                "Lesson 2",
            ),
            _ => (
                QuestionKind::Apply,
                format!(
                    "Apply the rubric: If an instructor asks where '{}' proves its claim, which section and source do you point to?",
                    reqs.title
                ),
                format!("Point to '{primary_section}' and source [{first_src}]."),
                vec![first_src.to_ascii_lowercase(), "evidence".into()],
                format!("Direct trace from claim in '{primary_section}' back to [{first_src}]."),
                "Lesson 1",
            ),
        };
        questions.push(QuizQuestion {
            number: idx,
            kind,
            prompt: pitch_prompt(level, &prompt),
            expected_answer: expected,
            key_terms: terms,
            numeric_contract: None,
            explanation,
            lesson_ref: lesson.into(),
            is_boss: false,
        });
        pad_idx += 1;
    }
}

fn build_boss_question(
    boss_num: usize,
    genre: WorkGenre,
    reqs: &Requirements,
    level: &EducationLevel,
    first_src: &str,
) -> QuizQuestion {
    let raw_prompt = if genre == WorkGenre::MathSet {
        "BOSS QUESTION: Solve a fresh two-step problem (8m - 5 = 27, read as: eight m minus five equals twenty seven) and explain how you verify your answer.".to_owned()
    } else {
        format!(
            "BOSS QUESTION: Without looking at the draft, state the main thesis of '{}', cite one backing piece of evidence ([{first_src}]), and name one counterargument or slip to avoid.",
            reqs.title
        )
    };
    QuizQuestion {
        number: boss_num,
        kind: if genre == WorkGenre::MathSet {
            QuestionKind::NearTransfer
        } else {
            QuestionKind::Apply
        },
        prompt: pitch_prompt(level, &raw_prompt),
        expected_answer: if genre == WorkGenre::MathSet {
            "Add 5 to get 8m = 32, divide by 8 to get m = 4, then substitute 8(4) - 5 = 27 to verify.".into()
        } else {
            format!(
                "State the core answer to '{}', support it with [{first_src}], and explicitly address the main counterargument.",
                reqs.title
            )
        },
        key_terms: if genre == WorkGenre::MathSet {
            vec![
                "4".into(),
                "32".into(),
                "substitute".into(),
                "verify".into(),
            ]
        } else {
            vec![
                "evidence".into(),
                "counterargument".into(),
                first_src.to_ascii_lowercase(),
            ]
        },
        numeric_contract: None,
        explanation: if genre == WorkGenre::MathSet {
            "Inverse operations in reverse order plus substitution verification catch sign and arithmetic slips [judgment].".into()
        } else {
            format!(
                "Combines Lesson 1 (claim backed by [{first_src}]) and Lesson 2 (engaging counterarguments) [judgment]."
            )
        },
        lesson_ref: "Lesson 1 and Lesson 2".into(),
        is_boss: true,
    }
}

type TemplateTuple = (QuestionKind, String, String, Vec<String>, String, String);

fn genre_question_templates(
    genre: WorkGenre,
    reqs: &Requirements,
    first_src: &str,
    primary_section: &str,
    secondary_section: &str,
    is_fr: bool,
) -> Vec<TemplateTuple> {
    match genre {
        WorkGenre::MathSet => math_question_templates(is_fr),
        WorkGenre::BookReport => {
            book_report_templates(reqs, first_src, primary_section, secondary_section)
        }
        _ => essay_question_templates(reqs, first_src, primary_section, secondary_section),
    }
}

fn math_question_templates(is_fr: bool) -> Vec<TemplateTuple> {
    let dec_half = if is_fr { "3,5" } else { "3.5" };
    vec![
        (
            QuestionKind::NearTransfer,
            "Near-transfer check 1: Solve 5t + 4 = 29, read as: five t plus four equals twenty nine.".into(),
            "Subtract 4 to get 5t = 25, then divide by 5 to get t = 5.".into(),
            vec!["5".into(), "25".into(), "subtract".into()],
            "Undo addition first, then undo multiplication on both sides [judgment].".into(),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::NearTransfer,
            "Near-transfer check 2: Solve 4y - 7 = 17, read as: four y minus seven equals seventeen.".into(),
            "Add 7 to get 4y = 24, then divide by 4 to get y = 6.".into(),
            vec!["6".into(), "24".into(), "add".into()],
            "Inverse of subtraction is addition; keep both sides balanced [judgment].".into(),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::NearTransfer,
            "Near-transfer check 3: Solve 2z - 3 = 4, read as: two z minus three equals four.".into(),
            format!("Add 3 to get 2z = 7, then divide by 2 to get z = {dec_half}."),
            vec![dec_half.into(), "7".into(), "divide".into()],
            "Non-integer answers are valid when substitution checks out [judgment].".into(),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::SpotTheSlip,
            "Spot the slip: A student solves 3k + 9 = 24 by writing 3k = 33 and k = 11. What went wrong?".into(),
            "They added 9 instead of subtracting 9 from both sides; 3k should equal 15 so k = 5.".into(),
            vec!["subtract".into(), "15".into(), "5".into()],
            "Use the inverse operation (subtract 9) and substitute back to catch sign errors [judgment].".into(),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::SpotTheSlip,
            "Spot the slip: A student divides only the left side of 6w = 42 by 6 and writes w = 42. What rule was broken?".into(),
            "Both sides of an equation must be divided by 6, giving w = 7.".into(),
            vec!["both".into(), "sides".into(), "7".into()],
            "Balance requires applying the same operation to both sides [judgment].".into(),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::Why,
            "Why does substituting your final value back into the original equation catch mistakes better than re-reading your algebra lines?".into(),
            "Because plugging into the original equation tests truth independently of any earlier sign slip.".into(),
            vec!["original".into(), "sign".into(), "check".into()],
            "Substitution checks the original statement directly [judgment].".into(),
            "Lesson 2".into(),
        ),
        (
            QuestionKind::Apply,
            "Near-transfer word problem: A bus pass costs 12 upfront plus 3 per ride. If you spent 30, how many rides did you take?".into(),
            "3r + 12 = 30 -> 3r = 18 -> r = 6 rides.".into(),
            vec!["6".into(), "18".into(), "rides".into()],
            "Translate fixed cost + rate * quantity = total, then isolate the variable [judgment].".into(),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::NearTransfer,
            "Near-transfer check 4: Solve 7a + 2 = 30, read as: seven a plus two equals thirty.".into(),
            "Subtract 2 to get 7a = 28, divide by 7 to get a = 4.".into(),
            vec!["4".into(), "28".into()],
            "Undo +2 first, then divide by 7 [judgment].".into(),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::NearTransfer,
            "Near-transfer check 5: Solve 9b - 6 = 21, read as: nine b minus six equals twenty one.".into(),
            "Add 6 to get 9b = 27, divide by 9 to get b = 3.".into(),
            vec!["3".into(), "27".into()],
            "Add 6 to both sides, then divide by 9 [judgment].".into(),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::Recall,
            "What does 'inverse operation' mean when solving linear equations?".into(),
            "An operation that undoes another (addition undoes subtraction; division undoes multiplication).".into(),
            vec!["undo".into(), "addition".into(), "division".into()],
            "Inverse pairs strip away operations wrapping the variable [judgment].".into(),
            "Lesson 1".into(),
        ),
    ]
}

fn book_report_templates(
    reqs: &Requirements,
    first_src: &str,
    primary_section: &str,
    secondary_section: &str,
) -> Vec<TemplateTuple> {
    vec![
        (
            QuestionKind::Recall,
            format!("What is the difference between plot summary and thematic analysis in '{}'?", reqs.title),
            "Plot summary retells what happened; thematic analysis explains why a passage matters and what it reveals.".into(),
            vec!["plot".into(), "theme".into(), "analysis".into()],
            format!("Anchored to [{first_src}] and Lesson 1 [judgment]."),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::SpotTheSlip,
            "Spot the slip: A paragraph drops a 4-line quote from the novel and immediately moves to the next topic. What is missing?".into(),
            "An explanation (warrant) linking the quote to the book's central theme.".into(),
            vec!["explain".into(), "theme".into(), "warrant".into()],
            "Quotes do not speak for themselves; interpret how they prove your claim [judgment].".into(),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::Apply,
            format!("Pick one turning point discussed in '{primary_section}'. How does it change the main character?"),
            "It forces the character to make a choice that illustrates the central theme.".into(),
            vec!["character".into(), "choice".into(), "theme".into()],
            format!("Connects '{primary_section}' back to textual evidence [{first_src}]."),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::Why,
            format!("Why is '{secondary_section}' stronger when it considers an alternate reading of the character's motives?"),
            "Considering another reading shows nuance and proves your interpretation fits the text better.".into(),
            vec!["reading".into(), "evidence".into(), "text".into()],
            "Addressing alternate readings strengthens literary arguments [judgment].".into(),
            "Lesson 2".into(),
        ),
        (
            QuestionKind::SpotTheSlip,
            "Spot the slip: A book report claims a character 'always acted bravely' without checking earlier chapters. How do you fix it?".into(),
            "Qualify the claim and cite both earlier hesitation and later change from the text.".into(),
            vec!["qualify".into(), "cite".into(), "chapter".into()],
            "Absolute claims break quickly against counter-evidence in the text [judgment].".into(),
            "Lesson 2".into(),
        ),
        (
            QuestionKind::Recall,
            "Why should every direct quote from the book include a page, chapter, or source tag?".into(),
            "So any reader can verify the exact passage in the source text.".into(),
            vec!["verify".into(), "passage".into(), "source".into()],
            "Verifiable citations protect accuracy [judgment].".into(),
            "Lesson 1".into(),
        ),
    ]
}

fn essay_question_templates(
    reqs: &Requirements,
    first_src: &str,
    primary_section: &str,
    secondary_section: &str,
) -> Vec<TemplateTuple> {
    vec![
        (
            QuestionKind::Recall,
            format!("What are the three parts of an evidence-backed body paragraph in '{}'?", reqs.title),
            "A clear claim, cited evidence, and a warrant explaining how the evidence proves the claim.".into(),
            vec!["claim".into(), "evidence".into(), "warrant".into()],
            "Claim-evidence-warrant structure anchors every paragraph to the thesis [judgment].".into(),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::SpotTheSlip,
            "Spot the slip: A paragraph quotes a fact from [S1] and ends without explaining how it connects to the thesis. What is missing?".into(),
            "A warrant sentence linking the evidence back to the main argument.".into(),
            vec!["warrant".into(), "link".into(), "thesis".into()],
            "Evidence requires explanation to earn rubric credit [judgment].".into(),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::Why,
            "Why does a strong draft state the best counterargument fairly before answering it?".into(),
            "Fairly engaging a serious objection proves the thesis withstands scrutiny rather than attacking a straw man.".into(),
            vec!["objection".into(), "fair".into(), "evidence".into()],
            "Steel-manning counterarguments improves credibility [judgment].".into(),
            "Lesson 2".into(),
        ),
        (
            QuestionKind::Apply,
            format!("If a classmate challenges your claim in '{primary_section}', what specific evidence from [{first_src}] would you point to first?"),
            format!("Cite the concrete data or passage stored in [{first_src}] and explain why it backs '{primary_section}'."),
            vec![first_src.to_ascii_lowercase(), "evidence".into()],
            format!("Direct evidence trace to [{first_src}]."),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::SpotTheSlip,
            "Spot the slip: A student replaces a cited date during final copy-editing without checking the source. Why is that risky?".into(),
            "Copy-editing must never change dates, numbers, quotes, or citations without verifying the source.".into(),
            vec!["date".into(), "source".into(), "verify".into()],
            "Stage 8 Polish enforces a diff guard specifically to prevent silent factual drift [judgment].".into(),
            "Lesson 2".into(),
        ),
        (
            QuestionKind::Why,
            format!("How does '{secondary_section}' build on '{primary_section}' instead of repeating it?"),
            "It advances the argument with a distinct reason, evidence, or counterargument response.".into(),
            vec!["distinct".into(), "argument".into(), "evidence".into()],
            "Each section should advance the thesis rather than repeat earlier paragraphs [judgment].".into(),
            "Lesson 2".into(),
        ),
        (
            QuestionKind::Apply,
            "Rewrite this weak opener into a sharp claim: 'In today's fast-paced world, it is important to note that this topic has many sides.'".into(),
            "Cut the stock throat-clearing and state your exact claim plus primary reason in one concrete sentence.".into(),
            vec!["claim".into(), "concrete".into(), "direct".into()],
            "Cutting stock phrases clarifies the thesis immediately [judgment].".into(),
            "Lesson 1".into(),
        ),
        (
            QuestionKind::Recall,
            "What does a rubric rating inside homeworky mean, and what does it NOT mean?".into(),
            "It ranks drafts and highlights gaps to fix; it is never a predicted grade.".into(),
            vec!["rank".into(), "not".into(), "grade".into()],
            "Product invariant: rubric ratings guide revision only, never predict grades [judgment].".into(),
            "Lesson 2".into(),
        ),
    ]
}

fn pitch_prompt(level: &EducationLevel, raw: &str) -> String {
    match level {
        EducationLevel::Grade(0..=3) => format!("Quick question: {raw}"),
        EducationLevel::Masters | EducationLevel::Phd => format!("Seminar check: {raw}"),
        _ => raw.to_owned(),
    }
}

fn extract_keywords(text: &str) -> Vec<String> {
    let stopwords = [
        "the", "and", "for", "with", "that", "this", "from", "into", "your", "have", "about",
        "what", "does", "using", "write", "explain",
    ];
    let mut out = Vec::new();
    for tok in text.split(|c: char| !c.is_alphanumeric()) {
        let lower = tok.to_lowercase();
        if lower.chars().count() >= 4
            && !stopwords.contains(&lower.as_str())
            && !out.contains(&lower)
        {
            out.push(lower);
        }
        if out.len() >= 5 {
            break;
        }
    }
    if out.is_empty() {
        out.push("evidence".into());
    }
    out
}

/// Renders a study-sheet Markdown view of [`QuizBank`] with click-to-show answers.
///
/// Never gates answers; every question includes `<details><summary>Show answer</summary>`.
#[must_use]
pub fn render_quiz_sheet(bank: &QuizBank, level: &EducationLevel) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    let _ = writeln!(out, "# Quiz Me: {}", escape_html_quiz(&bank.title));
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "_Opt-in study sheet ({} questions, level: {}, tone: {}). Skip any question you want._",
        bank.questions.len(),
        bank.level,
        bank.tone
    );
    let _ = writeln!(out);

    let card = render_local_meme_card(
        bank.tone,
        level,
        "Optional practice round. Answers open any time.",
    );
    if !card.is_empty() {
        let _ = writeln!(out, "```text");
        let _ = writeln!(out, "{card}");
        let _ = writeln!(out, "```");
        let _ = writeln!(out);
    }

    for q in &bank.questions {
        let tag = if q.is_boss {
            format!("[BOSS / {}]", q.kind.as_str())
        } else {
            format!("[{}]", q.kind.as_str())
        };
        let _ = writeln!(out, "{}. {} {}", q.number, tag, escape_html_quiz(&q.prompt));
        let _ = writeln!(
            out,
            "   <details><summary>Show answer</summary><strong>Answer:</strong> {} - {} (See Quick lessons: {})</details>",
            escape_html_quiz(&q.expected_answer),
            escape_html_quiz(&q.explanation),
            escape_html_quiz(&q.lesson_ref)
        );
        let _ = writeln!(out);
    }
    out
}

fn escape_html_quiz(raw: &str) -> String {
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

fn tokenize_lower(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '.' && c != ',')
        .map(|s| {
            let trimmed = s.trim_matches(|c: char| matches!(c, '.' | ','));
            // Preserve leading '-' for negative numbers like `-5`, strip stray punctuation hyphens.
            if trimmed.starts_with('-')
                && trimmed.len() > 1
                && trimmed.as_bytes()[1].is_ascii_digit()
            {
                trimmed.trim_end_matches('-')
            } else {
                trimmed.trim_matches('-')
            }
        })
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Deterministically evaluates a user's response against a [`QuizQuestion`].
///
/// When `question.numeric_contract` is present, grades strictly as an exact rational quantity
/// with the question's representation and unit policy, abstaining (`AnswerGrade::NeedsReview`)
/// on ambiguous prose, unsupported locale separators, or numeric overflow.
#[must_use]
pub fn grade_response(question: &QuizQuestion, response: &str) -> AnswerGrade {
    let trimmed = response.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("skip") || trimmed == "s" {
        return AnswerGrade::Skipped;
    }

    if let Some(contract) = &question.numeric_contract {
        return grade_numeric_response(contract, trimmed);
    }

    // Nothing to compare with, so no claim that it is right.
    if question.key_terms.is_empty() {
        return AnswerGrade::NeedsReview;
    }

    let tokens = tokenize_lower(trimmed);
    let matches_key = |kw: &str| -> bool {
        let kw_lower = kw.to_lowercase();
        let is_numeric = !kw_lower.is_empty()
            && kw_lower
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-'));
        if is_numeric {
            // Never accept a numeric token immediately preceded by an explicit negation word.
            tokens.iter().enumerate().any(|(idx, tok)| {
                tok == &kw_lower
                    && !idx
                        .checked_sub(1)
                        .and_then(|prev| tokens.get(prev))
                        .is_some_and(|prev| {
                            matches!(prev.as_str(), "not" | "no" | "never" | "except")
                        })
            })
        } else {
            tokens.iter().any(|tok| {
                tok == &kw_lower
                    || (kw_lower.chars().count() >= 4
                        && tok.starts_with(&kw_lower)
                        && tok.chars().count() <= kw_lower.chars().count() + 3)
            })
        }
    };

    let hits = question
        .key_terms
        .iter()
        .filter(|kw| matches_key(kw))
        .count();
    let total = question.key_terms.len();
    if hits * 2 >= total || hits >= 2 {
        AnswerGrade::Correct
    } else if hits >= 1 {
        AnswerGrade::Partial
    } else {
        AnswerGrade::Incorrect
    }
}

fn grade_numeric_response(contract: &NumericAnswerContract, raw: &str) -> AnswerGrade {
    let lower = raw.trim().to_ascii_lowercase();

    // Explicit negation / contradiction markers prevent accepting a mentioned expected value.
    let has_contradiction = contains_word(&lower, "not")
        || contains_word(&lower, "never")
        || contains_word(&lower, "except")
        || lower.contains("isn't")
        || lower.contains("is not")
        || lower.contains("aren't")
        || lower.contains("!=")
        || lower.contains("=/=");

    // Hedging / ambiguous prose triggers explicit abstain (`NeedsReview`) unless contradictory.
    let has_hedge = contains_word(&lower, "maybe")
        || contains_word(&lower, "probably")
        || contains_word(&lower, "around")
        || contains_word(&lower, "about")
        || contains_word(&lower, "approximately")
        || contains_word(&lower, "approx")
        || contains_word(&lower, "either")
        || contains_word(&lower, "between")
        || contains_word(&lower, "or");

    // Strip a single clean variable assignment prefix (`x = ...`, `t = ...`, `answer: ...`).
    let core = strip_numeric_prefix(raw.trim());

    // Scan all numeric-like spans in the full response so multi-value contradictions
    // (like `not 12; my answer is 13`) are caught deterministically.
    let numeric_spans = extract_numeric_like_tokens(&lower);
    if numeric_spans.is_empty() {
        return if has_hedge || lower.split_whitespace().count() > 3 {
            AnswerGrade::NeedsReview
        } else {
            AnswerGrade::Incorrect
        };
    }
    if numeric_spans.len() > 1 {
        return if has_contradiction {
            AnswerGrade::Incorrect
        } else {
            AnswerGrade::NeedsReview
        };
    }
    if has_contradiction {
        return AnswerGrade::Incorrect;
    }
    if has_hedge {
        return AnswerGrade::NeedsReview;
    }

    // Parse the single numeric expression and optional trailing unit from `core`.
    let Some((num_token, trailing_unit)) = split_single_quantity_and_unit(core) else {
        return AnswerGrade::NeedsReview;
    };

    // Mixed or unsupported locale separators (such as `1,234.5`, `1.234,5`, `0,5`) must abstain.
    if num_token.contains(',') {
        return AnswerGrade::NeedsReview;
    }

    let parsed = if num_token.contains('/') {
        if let Some((p_str, q_str)) = num_token.split_once('/')
            && !q_str.contains('/')
            && is_signed_ascii_int(p_str)
            && is_signed_ascii_int(q_str)
        {
            if let Ok(q) = q_str.parse::<i128>()
                && q == 0
            {
                return AnswerGrade::Incorrect;
            }
            match ExactRational::parse_fraction(num_token) {
                Some(r) => {
                    if !contract.allow_fraction {
                        return AnswerGrade::Incorrect;
                    }
                    r
                }
                None => return AnswerGrade::NeedsReview,
            }
        } else {
            return AnswerGrade::NeedsReview;
        }
    } else {
        let is_decimal = num_token.contains('.');
        if is_decimal && !contract.allow_decimal {
            return AnswerGrade::Incorrect;
        }
        match ExactRational::parse_decimal(num_token) {
            Some(r) => r,
            None => return AnswerGrade::NeedsReview,
        }
    };

    // Enforce unit policy strictly from the question contract.
    match &contract.required_unit {
        Some(expected_unit) => {
            let Some(got_unit) = trailing_unit else {
                return AnswerGrade::Incorrect;
            };
            if !got_unit.eq_ignore_ascii_case(expected_unit.trim()) {
                return AnswerGrade::Incorrect;
            }
        }
        None => {
            if trailing_unit.is_some() {
                return AnswerGrade::NeedsReview;
            }
        }
    }

    if parsed == contract.expected {
        AnswerGrade::Correct
    } else {
        AnswerGrade::Incorrect
    }
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    haystack
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .any(|w| w == needle)
}

fn strip_numeric_prefix(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some((lhs, rhs)) = trimmed.split_once('=') {
        let lhs_t = lhs.trim();
        if !lhs_t.is_empty()
            && lhs_t.len() <= 8
            && lhs_t.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
        {
            return rhs.trim();
        }
    }
    if let Some((lhs, rhs)) = trimmed.split_once(':') {
        let lhs_t = lhs.trim().to_ascii_lowercase();
        if matches!(lhs_t.as_str(), "answer" | "ans" | "result" | "value") {
            return rhs.trim();
        }
    }
    trimmed
}

fn extract_numeric_like_tokens(text: &str) -> Vec<&str> {
    text.split(|c: char| c.is_whitespace() || matches!(c, ';' | '(' | ')' | '[' | ']' | '=' | ':'))
        .map(|s| s.trim_matches(|c: char| matches!(c, '?' | '!' | '"' | '\'')))
        .filter(|s| !s.is_empty() && s.bytes().any(|b| b.is_ascii_digit()))
        .collect()
}

fn split_single_quantity_and_unit(core: &str) -> Option<(&str, Option<&str>)> {
    let trimmed = core.trim().trim_end_matches(['.', ';', '!']);
    if trimmed.is_empty() {
        return None;
    }

    let bytes = trimmed.as_bytes();
    let mut end = 0usize;
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b',' | b'/') {
            end += 1;
        } else {
            break;
        }
    }
    if end == 0 {
        return None;
    }
    let num_part = trimmed[..end].trim_end_matches('.');
    if num_part.is_empty() || !num_part.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let rest = trimmed[end..].trim();
    if rest.is_empty() {
        return Some((num_part, None));
    }
    // Reject multi-word prose after the quantity as ambiguous (`NeedsReview`).
    if rest.split_whitespace().count() > 1 {
        return None;
    }
    // Single trailing unit token (e.g., `m`, `cm`, `%`, `kg`, `m/s`).
    if rest
        .chars()
        .all(|c| c.is_ascii_alphabetic() || matches!(c, '%' | '/' | '^' | '2' | '3' | '°'))
    {
        Some((num_part, Some(rest)))
    } else {
        None
    }
}

/// Runs an interactive one-question-at-a-time quiz session over `stdin`/`stdout`.
///
/// Users can type `skip` to skip any question or `stop`/`quit` to end at any point.
///
/// # Errors
///
/// Returns [`io::Error`] if writing to `stdout` fails.
pub fn run_interactive_quiz<R: BufRead, W: Write>(
    bank: &QuizBank,
    level: &EducationLevel,
    limit: Option<usize>,
    stdin: &mut R,
    stdout: &mut W,
) -> Result<QuizSessionSummary, io::Error> {
    writeln!(
        stdout,
        "Quiz me: {} ({} questions, tone: {}). Type 'skip' to skip or 'stop' to finish early.",
        bank.title,
        bank.questions.len(),
        bank.tone
    )?;
    let card = render_local_meme_card(bank.tone, level, "Ready? Skip or stop any time.");
    if !card.is_empty() {
        writeln!(stdout, "{card}")?;
    }

    let max_q = limit
        .unwrap_or(bank.questions.len())
        .min(bank.questions.len());
    let mut attempts = Vec::new();
    let mut combo = 0usize;
    let mut correct = 0usize;
    let mut partial = 0usize;
    let mut needs_review = 0usize;
    let mut skipped = 0usize;
    let mut review_lessons = Vec::new();

    for q in bank.questions.iter().take(max_q) {
        writeln!(stdout)?;
        writeln!(stdout, "Q{} [{}]: {}", q.number, q.kind.as_str(), q.prompt)?;
        write!(stdout, "> ")?;
        stdout.flush()?;

        let mut line = String::new();
        let read = stdin.read_line(&mut line)?;
        if read == 0 {
            break;
        }
        let ans = line.trim();
        if ans.eq_ignore_ascii_case("stop") || ans.eq_ignore_ascii_case("quit") {
            writeln!(stdout, "Stopping quiz early. Here is your summary:")?;
            break;
        }

        let grade = grade_response(q, ans);
        record_interactive_grade(
            grade,
            q,
            bank.tone,
            level,
            &mut combo,
            &mut correct,
            &mut partial,
            &mut needs_review,
            &mut skipped,
            &mut review_lessons,
            stdout,
        )?;
        writeln!(stdout, "  Model answer: {}", q.expected_answer)?;
        writeln!(stdout, "  Why: {}", q.explanation)?;

        attempts.push(QuizAttempt {
            number: q.number,
            kind: q.kind,
            grade,
            lesson_ref: q.lesson_ref.clone(),
        });
    }

    let summary = QuizSessionSummary {
        job_id: bank.job_id.clone(),
        tone: bank.tone,
        attempted: attempts.len(),
        correct,
        partial,
        needs_review,
        skipped,
        review_lessons,
        attempts,
    };

    writeln!(stdout)?;
    writeln!(
        stdout,
        "Quiz summary: {}/{} full credit, {} partial, {} needs review, {} skipped.",
        summary.correct, summary.attempted, summary.partial, summary.needs_review, summary.skipped
    )?;
    if !summary.review_lessons.is_empty() {
        writeln!(
            stdout,
            "Quick lessons to revisit: {}",
            summary.review_lessons.join(", ")
        )?;
    }

    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
fn record_interactive_grade<W: Write>(
    grade: AnswerGrade,
    q: &QuizQuestion,
    tone: FunTone,
    level: &EducationLevel,
    combo: &mut usize,
    correct: &mut usize,
    partial: &mut usize,
    needs_review: &mut usize,
    skipped: &mut usize,
    review_lessons: &mut Vec<String>,
    stdout: &mut W,
) -> Result<(), io::Error> {
    match grade {
        AnswerGrade::Correct => {
            *combo += 1;
            *correct += 1;
            writeln!(
                stdout,
                "[correct] {}",
                quiz_feedback_line(tone, level, true, *combo, q.is_boss)
            )?;
        }
        AnswerGrade::Partial => {
            *partial += 1;
            writeln!(
                stdout,
                "[partial] Partial credit -- you caught part of it! {}",
                quiz_feedback_line(tone, level, false, 0, q.is_boss)
            )?;
            if !review_lessons.contains(&q.lesson_ref) {
                review_lessons.push(q.lesson_ref.clone());
            }
        }
        AnswerGrade::Incorrect => {
            *combo = 0;
            writeln!(
                stdout,
                "[incorrect] {}",
                quiz_feedback_line(tone, level, false, 0, q.is_boss)
            )?;
            if !review_lessons.contains(&q.lesson_ref) {
                review_lessons.push(q.lesson_ref.clone());
            }
        }
        AnswerGrade::NeedsReview => {
            *combo = 0;
            *needs_review += 1;
            let young = crate::early::school_grade(level).is_some_and(|g| g <= 5);
            let line = if young {
                "Thank you for your answer. I cannot check this one. Look at the answer below with someone. Does yours mean the same?"
            } else {
                "[needs_review] I could not check this answer. Compare it with the answer below."
            };
            writeln!(stdout, "{line}")?;
        }
        AnswerGrade::Skipped => {
            *combo = 0;
            *skipped += 1;
            writeln!(stdout, "[skipped] Skipped. No penalty.")?;
        }
    }
    Ok(())
}

/// Saves optional quiz session results strictly inside `work/<job-id>/quiz-session.json`.
///
/// # Errors
///
/// Returns [`io::Error`] if writing fails.
pub fn save_quiz_session(
    layout: &JobLayout,
    summary: &QuizSessionSummary,
) -> Result<PathBuf, io::Error> {
    let path = layout.work_dir().join("quiz-session.json");
    write_atomic(&path, summary.to_json().to_pretty_string().as_bytes())?;
    Ok(path)
}

/// Estimates Bayesian EAP practice readiness across already-answered quiz indices.
#[must_use]
pub fn estimate_quiz_readiness(
    questions: &[QuizQuestion],
    answered: &[(usize, bool)],
) -> crate::stats::IrtAbilityEstimate {
    let pairs: Vec<(crate::stats::IrtItem, bool)> = answered
        .iter()
        .filter_map(|&(idx, ok)| questions.get(idx).map(|q| (q.kind.irt_item(), ok)))
        .collect();
    crate::stats::estimate_irt_eap(&pairs)
}

/// Selects the next unanswered quiz question index via Maximum Fisher Information CAT.
#[must_use]
pub fn select_next_adaptive_question_index(
    questions: &[QuizQuestion],
    answered: &[(usize, bool)],
) -> Option<usize> {
    let est = estimate_quiz_readiness(questions, answered);
    let candidates: Vec<(usize, crate::stats::IrtItem)> = questions
        .iter()
        .enumerate()
        .filter(|(idx, _)| !answered.iter().any(|&(seen, _)| seen == *idx))
        .map(|(idx, q)| (idx, q.kind.irt_item()))
        .collect();
    crate::stats::select_next_cat_item(est.theta, &candidates)
}

/// Helper formatting error details cleanly for quiz operations.
#[derive(Debug)]
pub struct QuizError(pub String);

impl fmt::Display for QuizError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for QuizError {}
