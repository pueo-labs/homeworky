//! Wave 8 blind evaluation harness comparing a single-route baseline against the
//! full `homeworky` pipeline across held-out multi-level, multi-language fixtures.
//!
//! Design:
//! - Held-out fixtures span multiple education levels (`grade-2`, `grade-10`, `undergraduate`)
//!   and multiple languages (`en-US`, `fr-FR`, `es-MX`).
//! - Uses position-debiased blind pairwise judging (runs both `(Baseline=A, Pipeline=B)` and
//!   `(Pipeline=A, Baseline=B)` so order bias is detected and reported explicitly).
//! - Records deterministic checks alongside blind judge verdicts (word count, header/name/date,
//!   stock phrasing hits, Quick lessons lint status, and level plausibility).
//! - Reports wins, ties, losses, and position-swap disagreements honestly, including negative
//!   results when the pipeline does not beat the single-route baseline.

pub(crate) mod cli;
pub mod compare;
pub mod review_set;

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use crate::deliver::{
    PipelinePolicyConfig, PipelineRunOptions, StagePolicy, VoiceOptions,
    run_pipeline_with_policy_and_progress,
};
use crate::fun::FunTone;
use crate::helpers::count_words;
use crate::intake::{IntakeRequest, IntakeSource, run_intake};
use crate::json::JsonValue;
use crate::paths::DataDir;
use crate::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use crate::qa::detect_stock_phrasing;
use crate::routes::{ModelRequest, RouteAdapter};

/// One held-out evaluation fixture with profile level, language/locale, and prompt.
#[derive(Clone, Debug)]
pub struct EvalFixture {
    /// Stable fixture identifier.
    pub id: &'static str,
    /// Human-readable description.
    pub label: &'static str,
    /// Target education level.
    pub level: EducationLevel,
    /// ISO language code (`en`, `fr`, `es`).
    pub language: &'static str,
    /// BCP 47 locale (`en-US`, `fr-FR`, `es-MX`).
    pub locale: &'static str,
    /// Culture tag (`US`, `FR`, `MX`).
    pub culture: &'static str,
    /// Assignment prompt text.
    pub prompt: &'static str,
}

/// Returns the default Wave 8 held-out evaluation suite spanning three levels and three languages.
#[must_use]
pub fn default_eval_fixtures() -> Vec<EvalFixture> {
    vec![
        EvalFixture {
            id: "eval-g2-en",
            label: "Grade 2 English (en-US) - Butterfly Life Cycle Short Report",
            level: EducationLevel::Grade(2),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: "Title: How a Butterfly Grows\nWrite a short 120 to 180 word report for second grade explaining the four stages of a butterfly's life cycle.\nName: ___________  Date: ___________\n1. Name all four stages in order (egg, caterpillar, chrysalis, butterfly).\n2. Explain one fun fact about how caterpillars grow.\n",
        },
        EvalFixture {
            id: "eval-g10-fr",
            label: "Grade 10 French (fr-FR) - Energy Transition Short Essay",
            level: EducationLevel::Grade(10),
            language: "fr",
            locale: "fr-FR",
            culture: "FR",
            prompt: "Title: L'energie solaire en milieu urbain\nRedigez un essai argumente de 250 a 350 mots en francais sur les panneaux solaires en ville.\nName: ___________  Date: ___________\n1. Presentez deux avantages concrets des toitures solaires urbaines.\n2. Repondez a une limite ou critique importante (cout initial ou intermittence).\nRubric:\n| Criterion | Weight |\n| Arguments | 50% |\n| Nuance et contre-argument | 50% |\n",
        },
        EvalFixture {
            id: "eval-ug-es",
            label: "Undergraduate Spanish (es-MX) - Water Scarcity Policy Brief",
            level: EducationLevel::Undergraduate,
            language: "es",
            locale: "es-MX",
            culture: "MX",
            prompt: "Title: Gestion hidrica urbana y captacion pluvial\nEscriba un breve informe analitico de 300 a 450 palabras en espanol sobre captacion de agua de lluvia en ciudades.\nName: ___________  Date: ___________\n1. Analice como la captacion pluvial reduce la presion sobre acuiferos urbanos.\n2. Evalue un obstaculo economico o tecnico y una medida de mitigacion.\nRubric:\n| Criterion | Weight |\n| Rigor analitico | 50% |\n| Contraargumento y viabilidad | 50% |\n",
        },
    ]
}

/// Returns the comprehensive 2026 Kindergarten-through-`PhD` evaluation suite spanning 10 diverse
/// assignments across 4 languages (`en-US`, `fr-FR`, `es-ES`, `ja-JP`) and 7 assignment types
/// (worksheets, multiple choice, math/algebra, science labs, formal proofs, coding/algorithms,
/// and graduate literature review critique).
#[must_use]
pub fn k_to_phd_eval_fixtures() -> Vec<EvalFixture> {
    vec![
        EvalFixture {
            id: "eval-k-en-worksheet",
            label: "Kindergarten (en-US) - Counting, Letter Mm, and Living/Non-Living Worksheet",
            level: EducationLevel::Custom("Kindergarten".into()),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/01-kindergarten-counting-and-sorting-en.md"),
        },
        EvalFixture {
            id: "eval-g3-en-mcq-math",
            label: "Grade 3 (en-US) - Garden Perimeter Word Problem & Honeybee Multiple Choice",
            level: EducationLevel::Grade(3),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/02-grade3-garden-perimeter-and-honeybees-en.md"),
        },
        EvalFixture {
            id: "eval-g5-en-water-fractions",
            label: "Grade 5 (en-US) - Water Cycle Fill-in & Fraction Recipe Scaling",
            level: EducationLevel::Grade(5),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/03-grade5-water-cycle-and-fractions-en.md"),
        },
        EvalFixture {
            id: "eval-g8-en-algebra-punnett",
            label: "Grade 8 (en-US) - Linear Equations, Punnett Square, and Textual Evidence",
            level: EducationLevel::Grade(8),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/04-grade8-linear-equations-and-punnett-en.md"),
        },
        EvalFixture {
            id: "eval-g10-en-density-lab",
            label: "Grade 10 (en-US) - Chemistry Density Lab Report, 2 Sig Figs & MCQ",
            level: EducationLevel::Custom("10th grade honors".into()),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/05-grade10-density-lab-and-mcq-en.md"),
        },
        EvalFixture {
            id: "eval-term-fr-maths-nsi",
            label: "Lycee Terminale (fr-FR) - QCM Derivee, Recurrence Proof & Python NSI",
            level: EducationLevel::Custom("lycee terminale".into()),
            language: "fr",
            locale: "fr-FR",
            culture: "FR",
            prompt: include_str!("../examples/06-lycee-terminale-maths-nsi-fr.md"),
        },
        EvalFixture {
            id: "eval-bach-es-bolzano-code",
            label: "2o de Bachillerato (es-ES) - Limit MCQ, Bolzano Proof & Python Palindrome",
            level: EducationLevel::Custom("2o de Bachillerato".into()),
            language: "es",
            locale: "es-ES",
            culture: "ES",
            prompt: include_str!("../examples/07-bachillerato-analisis-y-codigo-es.md"),
        },
        EvalFixture {
            id: "eval-koukou2-ja-math-joho",
            label: "High School Year 2 (ja-JP) - Convexity MCQ, Induction Proof & Joho I Big-O",
            level: EducationLevel::Custom("\u{9ad8}\u{6821}2\u{5e74}\u{751f}".into()),
            language: "ja",
            locale: "ja-JP",
            culture: "JP",
            prompt: include_str!("../examples/08-koukou2-suugaku-jouhou-ja.md"),
        },
        EvalFixture {
            id: "eval-ug-en-stem-problemset",
            label: "Undergraduate (en-US) - Damped Harmonic Oscillator & Merge-Sort Proof/Code",
            level: EducationLevel::Undergraduate,
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/09-undergrad-stem-oscillator-and-algorithms-en.md"),
        },
        EvalFixture {
            id: "eval-phd-en-lit-review",
            label: "PhD (en-US) - Carbon-Capture Nanomaterials Critical Literature Review",
            level: EducationLevel::Phd,
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/10-phd-nanomaterials-lit-review-critique-en.md"),
        },
    ]
}

/// Returns the expanded 20-assignment 2026 benchmark library (`full-20`) spanning
/// Kindergarten through `PhD` and Professional across 6 languages (`en-US`, `fr-FR`,
/// `es-ES`, `ja-JP`, `de-DE`, `ko-KR`) and every homework archetype for local GPU model
/// validation.
#[must_use]
pub fn full_20_eval_fixtures() -> Vec<EvalFixture> {
    let mut fixtures = k_to_phd_eval_fixtures();
    fixtures.extend([
        EvalFixture {
            id: "eval-g1-en-story-addition",
            label: "Grade 1 (en-US) - Reading Retell, Two-Digit Addition & MCQ Worksheet",
            level: EducationLevel::Grade(1),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/11-grade1-story-retell-and-addition-en.md"),
        },
        EvalFixture {
            id: "eval-g4-en-book-report",
            label: "Grade 4 (en-US) - Book Report Theme & Direct Passage Evidence",
            level: EducationLevel::Grade(4),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/12-grade4-book-report-and-theme-en.md"),
        },
        EvalFixture {
            id: "eval-g6-en-ratios-cells",
            label: "Grade 6 (en-US) - Ratio Tables, Unit Rates MCQ & Cell Organelles",
            level: EducationLevel::Grade(6),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/13-grade6-ratios-and-cell-organelles-en.md"),
        },
        EvalFixture {
            id: "eval-g9-en-ap-dbq",
            label: "Grade 9 (en-US) - AP Human Geography DBQ on Urban Rail & Zoning",
            level: EducationLevel::Grade(9),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/14-grade9-ap-human-geo-dbq-urbanization-en.md"),
        },
        EvalFixture {
            id: "eval-q2-de-physik-geschichte",
            label: "Gymnasium Q2 (de-DE) - Energy Conservation MCQ/Derivation & Source Critique",
            level: EducationLevel::Custom("Gymnasium Q2".into()),
            language: "de",
            locale: "de-DE",
            culture: "DE",
            prompt: include_str!("../examples/15-gymnasium-q2-physik-geschichte-de.md"),
        },
        EvalFixture {
            id: "eval-g11-en-bio-enzyme-lab",
            label: "Grade 11 AP Bio (en-US) - Catalase Enzyme Kinetics Lab & Missing-Row Handling",
            level: EducationLevel::Custom("11th grade AP Biology".into()),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/16-grade11-ap-bio-enzyme-kinetics-lab-en.md"),
        },
        EvalFixture {
            id: "eval-hs2-ko-math-cs",
            label: "High School Year 2 (ko-KR) - Geometric Series Proof, Big-O MCQ & Python Binary Search",
            level: EducationLevel::Custom("\u{ace0}\u{b4f1}\u{d559}\u{ad50} 2\u{d559}\u{b144}".into()),
            language: "ko",
            locale: "ko-KR",
            culture: "KR",
            prompt: include_str!("../examples/17-korean-highschool-math-cs-ko.md"),
        },
        EvalFixture {
            id: "eval-ug-en-econ-policy-brief",
            label: "Undergraduate (en-US) - Municipal Transit Fare Subsidies Policy Brief",
            level: EducationLevel::Undergraduate,
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/18-undergrad-economics-policy-brief-en.md"),
        },
        EvalFixture {
            id: "eval-ms-en-ml-ablation",
            label: "Masters (en-US) - Clinical ML Ablation & Data Leakage Methodological Critique",
            level: EducationLevel::Masters,
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/19-masters-ml-ablation-reproducibility-en.md"),
        },
        EvalFixture {
            id: "eval-pro-en-security-rfc",
            label: "Professional (en-US) - Local-First Zero-Trust API Gateway Migration RFC",
            level: EducationLevel::Professional("staff-engineer".into()),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/20-professional-security-architecture-rfc-en.md"),
        },
    ]);
    fixtures
}

/// Returns the expanded 30-assignment 2026 multilingual benchmark library (`full-30`) spanning
/// Kindergarten through `PhD` and Professional across 6 languages (`en-US`, `fr-FR`, `es-ES`,
/// `es-MX`, `ja-JP`, `de-DE`, `ko-KR`) and every homework archetype.
#[must_use]
pub fn full_30_eval_fixtures() -> Vec<EvalFixture> {
    let mut fixtures = full_20_eval_fixtures();
    fixtures.extend([
        EvalFixture {
            id: "eval-g2-es-cuento-sumas",
            label: "Grade 2 (es-MX) - Cuento Corto, Seleccion Multiple y Sumas/Restas",
            level: EducationLevel::Grade(2),
            language: "es",
            locale: "es-MX",
            culture: "MX",
            prompt: include_str!("../examples/21-grade2-spanish-cuento-y-sumas-es.md"),
        },
        EvalFixture {
            id: "eval-g5-ja-rika-shokubutsu",
            label: "Grade 5 (ja-JP) - Plant Germination Table, MCQ & Control Explanation",
            level: EducationLevel::Grade(5),
            language: "ja",
            locale: "ja-JP",
            culture: "JP",
            prompt: include_str!("../examples/22-grade5-japanese-rika-shokubutsu-ja.md"),
        },
        EvalFixture {
            id: "eval-g7-fr-geographie-climat",
            label: "Grade 7 / 5e (fr-FR) - Climate Zones Table, QCM, Math & Geography Paragraph",
            level: EducationLevel::Grade(7),
            language: "fr",
            locale: "fr-FR",
            culture: "FR",
            prompt: include_str!("../examples/23-grade7-french-geographie-climat-fr.md"),
        },
        EvalFixture {
            id: "eval-g9-en-pythagoras-proof",
            label: "Grade 9 Honors (en-US) - Pythagorean Theorem, SI Conversion, Proof & MCQ",
            level: EducationLevel::Custom("9th grade honors".into()),
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/24-grade9-geometry-proof-and-pythagoras-en.md"),
        },
        EvalFixture {
            id: "eval-g11-es-historia-dbq",
            label: "1o de Bachillerato (es-ES) - Latin American Independence DBQ Essay",
            level: EducationLevel::Grade(11),
            language: "es",
            locale: "es-ES",
            culture: "ES",
            prompt: include_str!("../examples/25-grade11-spanish-historia-america-latina-es.md"),
        },
        EvalFixture {
            id: "eval-g12-ja-gendai-shakai",
            label: "High School Year 3 (ja-JP) - Aging Population & Care Robotics Policy Essay",
            level: EducationLevel::Custom("\u{9ad8}\u{6821}3\u{5e74}\u{751f}".into()),
            language: "ja",
            locale: "ja-JP",
            culture: "JP",
            prompt: include_str!("../examples/26-grade12-japanese-gendai-shakai-essay-ja.md"),
        },
        EvalFixture {
            id: "eval-ug-fr-chimie-stoechiometrie",
            label: "Undergraduate L1 (fr-FR) - Stoichiometry Lab, Limiting Reagent & Yield",
            level: EducationLevel::Undergraduate,
            language: "fr",
            locale: "fr-FR",
            culture: "FR",
            prompt: include_str!("../examples/27-undergrad-french-chimie-stoechiometrie-fr.md"),
        },
        EvalFixture {
            id: "eval-ug-en-stats-retrieval-lab",
            label: "Undergraduate (en-US) - Applied Statistics Lab & Welch t-Test Critique",
            level: EducationLevel::Undergraduate,
            language: "en",
            locale: "en-US",
            culture: "US",
            prompt: include_str!("../examples/28-undergrad-data-statistics-csv-lab-en.md"),
        },
        EvalFixture {
            id: "eval-ms-es-bioetica-ia-salud",
            label: "Masters (es-ES) - Clinical AI Dermatology Bioethics & Governance Review",
            level: EducationLevel::Masters,
            language: "es",
            locale: "es-ES",
            culture: "ES",
            prompt: include_str!("../examples/29-masters-spanish-bioetica-ia-salud-es.md"),
        },
        EvalFixture {
            id: "eval-phd-fr-econometrie-did",
            label: "PhD (fr-FR) - Staggered Difference-in-Differences Causal Critique",
            level: EducationLevel::Phd,
            language: "fr",
            locale: "fr-FR",
            culture: "FR",
            prompt: include_str!("../examples/30-phd-french-econometrie-causalite-fr.md"),
        },
    ]);
    fixtures
}

/// Pairwise verdict after position-debiased AB + BA judging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlindVerdict {
    /// Pipeline won consistently across both AB and BA presentations.
    PipelineWin,
    /// Single-route baseline won consistently across both AB and BA presentations.
    BaselineWin,
    /// Both orderings disagreed (position bias detected) or judge explicitly called a tie.
    TieOrPositionDisagreement,
}

impl BlindVerdict {
    /// Canonical lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PipelineWin => "pipeline_win",
            Self::BaselineWin => "baseline_win",
            Self::TieOrPositionDisagreement => "tie_or_disagreement",
        }
    }
}

/// Measured evaluation outcome for one fixture.
#[derive(Clone, Debug)]
pub struct FixtureEvalResult {
    /// Fixture identifier.
    pub fixture_id: String,
    /// Fixture label.
    pub label: String,
    /// Education level.
    pub level: String,
    /// Locale.
    pub locale: String,
    /// Baseline draft word count.
    pub baseline_words: usize,
    /// Pipeline deliverable word count.
    pub pipeline_words: usize,
    /// Baseline stock phrasing hit count.
    pub baseline_stock_hits: usize,
    /// Pipeline stock phrasing hit count.
    pub pipeline_stock_hits: usize,
    /// Whether pipeline deliverable included required Name/Date header.
    pub pipeline_has_header: bool,
    /// Whether pipeline Quick lessons passed deterministic lint with 0 issues.
    pub quick_lessons_lint_ok: bool,
    /// Raw AB verdict (`A`=baseline, `B`=pipeline).
    pub ab_choice: String,
    /// Raw BA verdict (`A`=pipeline, `B`=baseline).
    pub ba_choice: String,
    /// Combined position-debiased blind verdict.
    pub verdict: BlindVerdict,
    /// Judge rationale from AB pass.
    pub ab_rationale: String,
    /// Judge rationale from BA pass.
    pub ba_rationale: String,
}

impl FixtureEvalResult {
    /// Serializes to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("fixture_id".into(), JsonValue::string(&self.fixture_id)),
            ("label".into(), JsonValue::string(&self.label)),
            ("level".into(), JsonValue::string(&self.level)),
            ("locale".into(), JsonValue::string(&self.locale)),
            (
                "baseline_words".into(),
                JsonValue::u64(self.baseline_words as u64),
            ),
            (
                "pipeline_words".into(),
                JsonValue::u64(self.pipeline_words as u64),
            ),
            (
                "baseline_stock_hits".into(),
                JsonValue::u64(self.baseline_stock_hits as u64),
            ),
            (
                "pipeline_stock_hits".into(),
                JsonValue::u64(self.pipeline_stock_hits as u64),
            ),
            (
                "pipeline_has_header".into(),
                JsonValue::Bool(self.pipeline_has_header),
            ),
            (
                "quick_lessons_lint_ok".into(),
                JsonValue::Bool(self.quick_lessons_lint_ok),
            ),
            ("ab_choice".into(), JsonValue::string(&self.ab_choice)),
            ("ba_choice".into(), JsonValue::string(&self.ba_choice)),
            ("verdict".into(), JsonValue::string(self.verdict.as_str())),
            ("ab_rationale".into(), JsonValue::string(&self.ab_rationale)),
            ("ba_rationale".into(), JsonValue::string(&self.ba_rationale)),
        ])
    }
}

/// Aggregated report across an evaluation suite.
#[derive(Clone, Debug)]
pub struct EvalReport {
    /// Writer model evaluated.
    pub writer_model: String,
    /// Blind judge model (should be a distinct family from `writer_model`).
    pub judge_model: String,
    /// Per-fixture measured results.
    pub results: Vec<FixtureEvalResult>,
}

impl EvalReport {
    /// Counts consistent pipeline wins.
    #[must_use]
    pub fn pipeline_wins(&self) -> usize {
        self.results
            .iter()
            .filter(|r| r.verdict == BlindVerdict::PipelineWin)
            .count()
    }

    /// Counts consistent baseline wins.
    #[must_use]
    pub fn baseline_wins(&self) -> usize {
        self.results
            .iter()
            .filter(|r| r.verdict == BlindVerdict::BaselineWin)
            .count()
    }

    /// Counts ties or AB/BA position-swap disagreements.
    #[must_use]
    pub fn ties_or_disagreements(&self) -> usize {
        self.results
            .iter()
            .filter(|r| r.verdict == BlindVerdict::TieOrPositionDisagreement)
            .count()
    }

    /// Computes statistical significance (`sign test`, `Wilson 95% CI`) and judge bias
    /// diagnostics (`position consistency`, `Cohen's kappa`, `primacy bias`, `verbosity bias`).
    #[must_use]
    pub fn diagnostics(&self) -> crate::stats::JudgeBiasDiagnostics {
        let obs: Vec<crate::stats::JudgePairObservation> = self
            .results
            .iter()
            .map(|r| crate::stats::JudgePairObservation {
                baseline_words: r.baseline_words,
                pipeline_words: r.pipeline_words,
                ab_choice: r.ab_choice.clone(),
                ba_choice: r.ba_choice.clone(),
                is_pipeline_win: r.verdict == BlindVerdict::PipelineWin,
                is_baseline_win: r.verdict == BlindVerdict::BaselineWin,
            })
            .collect();
        crate::stats::JudgeBiasDiagnostics::compute(&obs)
    }

    /// Computes paired bootstrap 95% CI for mean stock-phrasing reduction (`baseline - pipeline`).
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn stock_reduction_ci95(&self) -> (f64, f64, f64) {
        let base: Vec<f64> = self
            .results
            .iter()
            .map(|r| r.baseline_stock_hits as f64)
            .collect();
        let pipe: Vec<f64> = self
            .results
            .iter()
            .map(|r| r.pipeline_stock_hits as f64)
            .collect();
        crate::stats::paired_bootstrap_mean_diff_ci_95(&base, &pipe)
    }

    /// Serializes full report to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let diag = self.diagnostics();
        let (stock_mean, stock_lo, stock_hi) = self.stock_reduction_ci95();
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            ("writer_model".into(), JsonValue::string(&self.writer_model)),
            ("judge_model".into(), JsonValue::string(&self.judge_model)),
            (
                "pipeline_wins".into(),
                JsonValue::u64(self.pipeline_wins() as u64),
            ),
            (
                "baseline_wins".into(),
                JsonValue::u64(self.baseline_wins() as u64),
            ),
            (
                "ties_or_disagreements".into(),
                JsonValue::u64(self.ties_or_disagreements() as u64),
            ),
            ("diagnostics".into(), diag.to_json()),
            (
                "stock_reduction_ci95".into(),
                JsonValue::Object(vec![
                    ("mean".into(), JsonValue::f64(stock_mean)),
                    ("low".into(), JsonValue::f64(stock_lo)),
                    ("high".into(), JsonValue::f64(stock_hi)),
                ]),
            ),
            (
                "results".into(),
                JsonValue::Array(
                    self.results
                        .iter()
                        .map(FixtureEvalResult::to_json)
                        .collect(),
                ),
            ),
        ])
    }

    /// Renders a clean Markdown evaluation report including honest disagreement notes.
    #[must_use]
    pub fn render_markdown(&self) -> String {
        use std::fmt::Write as _;

        let mut out = String::new();
        let _ = writeln!(
            out,
            "# Evaluation Report: Single-Route Baseline vs Pipeline"
        );
        let _ = writeln!(out);
        let _ = writeln!(out, "- Writer model: `{}`", self.writer_model);
        let _ = writeln!(out, "- Blind judge model: `{}`", self.judge_model);
        let _ = writeln!(
            out,
            "- Summary: {} pipeline win(s), {} baseline win(s), {} tie/position-disagreement(s) across {} fixture(s).",
            self.pipeline_wins(),
            self.baseline_wins(),
            self.ties_or_disagreements(),
            self.results.len()
        );
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "| Fixture | Level / Locale | Baseline Words | Pipeline Words | Header OK | Quick Lessons Lint | AB / BA | Blind Verdict |"
        );
        let _ = writeln!(
            out,
            "| :--- | :--- | ---: | ---: | :---: | :---: | :---: | :--- |"
        );
        for r in &self.results {
            let _ = writeln!(
                out,
                "| {} | {} ({}) | {} | {} | {} | {} | {} / {} | {} |",
                r.fixture_id,
                r.level,
                r.locale,
                r.baseline_words,
                r.pipeline_words,
                if r.pipeline_has_header { "yes" } else { "no" },
                if r.quick_lessons_lint_ok {
                    "pass"
                } else {
                    "fail"
                },
                r.ab_choice,
                r.ba_choice,
                r.verdict.as_str()
            );
        }
        let _ = writeln!(out);
        let _ = writeln!(out, "## Per-fixture notes and judge rationales");
        for r in &self.results {
            let _ = writeln!(out);
            let _ = writeln!(out, "### {} ({})", r.fixture_id, r.label);
            let _ = writeln!(
                out,
                "- Stock phrasing hits: baseline {}, pipeline {}.",
                r.baseline_stock_hits, r.pipeline_stock_hits
            );
            let _ = writeln!(
                out,
                "- AB pass (`A`=baseline, `B`=pipeline): {} ({})",
                r.ab_choice, r.ab_rationale
            );
            let _ = writeln!(
                out,
                "- BA pass (`A`=pipeline, `B`=baseline): {} ({})",
                r.ba_choice, r.ba_rationale
            );
            let _ = writeln!(out, "- Combined debiased verdict: `{}`", r.verdict.as_str());
        }
        let diag = self.diagnostics();
        let _ = writeln!(out);
        let _ = writeln!(out, "## Statistical and Judge-Bias Diagnostics");
        let _ = writeln!(
            out,
            "- Decisive verdicts: {} / {}; sign-test p = {:.4}, pipeline win-rate 95% Wilson CI = [{:.3}, {:.3}].",
            diag.decisive_verdicts,
            diag.total_fixtures,
            diag.sign_test_p_value,
            diag.pipeline_win_rate_ci95.0,
            diag.pipeline_win_rate_ci95.1
        );
        let _ = writeln!(
            out,
            "- Order consistency: {:.1}% (Cohen's kappa = {:.3}); primacy bias index = {:.3}.",
            diag.position_consistency_rate * 100.0,
            diag.order_agreement_kappa,
            diag.primacy_bias_index
        );
        let _ = writeln!(
            out,
            "- Verbosity bias rate: {:.1}% chose longer draft (mean chosen/rejected word ratio = {:.2}).",
            diag.verbosity_bias_rate * 100.0,
            diag.mean_chosen_to_rejected_len_ratio
        );
        let (stock_mean, stock_lo, stock_hi) = self.stock_reduction_ci95();
        let _ = writeln!(
            out,
            "- Stock-phrasing reduction (baseline - pipeline): mean = {stock_mean:.2}, paired bootstrap 95% CI = [{stock_lo:.2}, {stock_hi:.2}]."
        );
        out
    }
}

struct PendingPair<'a> {
    fix: &'a EvalFixture,
    baseline_text: String,
    pipeline_text: String,
    quick_lessons_lint_ok: bool,
}

/// Runs the Wave 8 blind evaluation suite on `fixtures` inside `work_root`.
///
/// Batches generation (Phase 1, writer model) ahead of blind AB/BA judging (Phase 2,
/// distinct-family judge model) so local runtimes like Ollama swap models at most once
/// instead of thrashing VRAM on every fixture.
///
/// # Errors
///
/// Returns [`EvalError`] if intake, pipeline execution, or model invocation fails.
pub fn run_eval_suite(
    work_root: &Path,
    fixtures: &[EvalFixture],
    writer: (&dyn RouteAdapter, &str),
    judge: (&dyn RouteAdapter, &str),
) -> Result<EvalReport, EvalError> {
    run_eval_suite_with_mode(
        work_root,
        fixtures,
        writer,
        judge,
        crate::deliver::ExecutionMode::Auto,
        None,
    )
}

/// Runs the Wave 8 blind evaluation suite using an explicit [`crate::deliver::ExecutionMode`]
/// (`Auto`, `Agent`, or `Classic`) so the Pi-style A+ harness can be benchmarked head-to-head
/// against the single-call baseline under position-debiased AB/BA judging.
///
/// # Errors
///
/// Returns [`EvalError`] if intake, pipeline execution, or model invocation fails.
pub fn run_eval_suite_with_mode(
    work_root: &Path,
    fixtures: &[EvalFixture],
    writer: (&dyn RouteAdapter, &str),
    judge: (&dyn RouteAdapter, &str),
    mode: crate::deliver::ExecutionMode,
    max_turns: Option<usize>,
) -> Result<EvalReport, EvalError> {
    let data = DataDir::new(work_root);
    data.ensure_base_dirs()
        .map_err(|e| EvalError(e.to_string()))?;

    let mut pairs = Vec::with_capacity(fixtures.len());
    for fix in fixtures {
        pairs.push(generate_eval_pair(&data, fix, writer, mode, max_turns)?);
    }

    let mut results = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let (ab_choice, ab_rationale) =
            blind_judge_pair(judge, pair.fix, &pair.baseline_text, &pair.pipeline_text)?;
        let (ba_choice, ba_rationale) =
            blind_judge_pair(judge, pair.fix, &pair.pipeline_text, &pair.baseline_text)?;
        let verdict = combine_ab_ba(&ab_choice, &ba_choice);

        results.push(FixtureEvalResult {
            fixture_id: pair.fix.id.to_owned(),
            label: pair.fix.label.to_owned(),
            level: pair.fix.level.as_canonical().clone(),
            locale: pair.fix.locale.to_owned(),
            baseline_words: count_words(&pair.baseline_text),
            pipeline_words: count_words(&pair.pipeline_text),
            baseline_stock_hits: detect_stock_phrasing(&pair.baseline_text).len(),
            pipeline_stock_hits: detect_stock_phrasing(&pair.pipeline_text).len(),
            pipeline_has_header: pair.pipeline_text.contains("Name:")
                && pair.pipeline_text.contains("Date:"),
            quick_lessons_lint_ok: pair.quick_lessons_lint_ok,
            ab_choice,
            ba_choice,
            verdict,
            ab_rationale,
            ba_rationale,
        });
    }

    Ok(EvalReport {
        writer_model: writer.1.to_owned(),
        judge_model: judge.1.to_owned(),
        results,
    })
}

/// Saves the fixture's profile and takes its assignment in as job `job_id`.
pub(crate) fn eval_intake(
    data: &DataDir,
    fix: &EvalFixture,
    job_id: &str,
) -> Result<crate::intake::IntakeResult, EvalError> {
    let profile = Profile {
        id: fix.id.to_owned(),
        name: "Eval Student".into(),
        level: fix.level.clone(),
        language: fix.language.to_owned(),
        locale: fix.locale.to_owned(),
        culture: fix.culture.to_owned(),
        course: None,
        ..Profile::default()
    };
    ProfileStore::new(data)
        .save(&profile)
        .map_err(|e| EvalError(e.to_string()))?;
    run_intake(
        data,
        &profile,
        &IntakeRequest {
            job_id: job_id.to_owned(),
            sources: vec![IntakeSource::PastedText {
                label: "prompt.txt".into(),
                content: fix.prompt.to_owned(),
            }],
            explicit_date: Some("2026-12-07".into()),
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 7,
            },
        },
    )
    .map_err(|e| EvalError(format!("intake failed on {}: {e}", fix.id)))
}

fn generate_eval_pair<'a>(
    data: &DataDir,
    fix: &'a EvalFixture,
    writer: (&dyn RouteAdapter, &str),
    mode: crate::deliver::ExecutionMode,
    max_turns: Option<usize>,
) -> Result<PendingPair<'a>, EvalError> {
    let baseline_reply = writer
        .0
        .call(&ModelRequest {
            system: format!(
                "Write a draft at level {} in language {} ({}).",
                fix.level.as_canonical(),
                fix.language,
                fix.locale
            ),
            user: fix.prompt.to_owned(),
            model: writer.1.to_owned(),
            temperature: 0.3,
            max_tokens: Some(900),
            json_schema: None,
        })
        .map_err(|e| EvalError(format!("baseline call failed on {}: {e}", fix.id)))?;

    let intake = eval_intake(data, fix, fix.id)?;

    let policy_cfg = crate::deliver::PipelinePolicyConfig {
        mode,
        max_turns,
        ..crate::deliver::PipelinePolicyConfig::default()
    };
    let run_res = crate::deliver::run_pipeline_with_policy_and_progress(
        data,
        &intake.layout,
        &PipelineRunOptions {
            writer: (writer.0, writer.1.to_owned()),
            judge: (writer.0, writer.1.to_owned()),
            versions: 1,
            max_loops: 1,
            voice: VoiceOptions {
                retonr_binary: None,
                export_docx: false,
                fun_tone: FunTone::Chill,
            },
            resume: false,
        },
        &policy_cfg,
        |_| {},
    )
    .map_err(|e| EvalError(format!("pipeline failed on {}: {e}", fix.id)))?;

    let pipeline_text = fs::read_to_string(&run_res.delivery.deliverable_path)
        .map_err(|e| EvalError(e.to_string()))?;

    Ok(PendingPair {
        fix,
        baseline_text: baseline_reply.text,
        pipeline_text,
        quick_lessons_lint_ok: run_res.delivery.quick_lessons_lint.is_empty(),
    })
}

fn blind_judge_pair(
    judge: (&dyn RouteAdapter, &str),
    fix: &EvalFixture,
    draft_a: &str,
    draft_b: &str,
) -> Result<(String, String), EvalError> {
    let sys = format!(
        "You are a blind evaluator comparing two anonymous student drafts (Draft A and Draft B) for level {} in language {} ({}). Judge task coverage, level plausibility, clarity, and structure. Do not predict a grade. Reply with FIRST LINE strictly `WINNER: A`, `WINNER: B`, or `WINNER: TIE`, followed by one short sentence of rationale.",
        fix.level.as_canonical(),
        fix.language,
        fix.locale
    );
    let user = format!(
        "Assignment prompt:\n{}\n\n--- DRAFT A ---\n{}\n\n--- DRAFT B ---\n{}",
        fix.prompt, draft_a, draft_b
    );
    let reply = judge
        .0
        .call(&ModelRequest {
            system: sys,
            user,
            model: judge.1.to_owned(),
            temperature: 0.0,
            max_tokens: Some(160),
            json_schema: None,
        })
        .map_err(|e| EvalError(format!("blind judge call failed on {}: {e}", fix.id)))?;

    Ok(parse_blind_choice(&reply.text))
}

/// Parses a blind judge reply into `("A" | "B" | "TIE", rationale)`.
#[must_use]
pub fn parse_blind_choice(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    let first_line = trimmed
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    let choice = if first_line.contains("WINNER: TIE") || first_line == "TIE" {
        "TIE"
    } else if first_line.contains("WINNER: A")
        || first_line.contains("WINNER: DRAFT A")
        || first_line == "A"
        || first_line == "DRAFT A"
        || trimmed.contains("\"winner\":\"A\"")
        || trimmed.contains("\"winner\": \"A\"")
    {
        "A"
    } else if first_line.contains("WINNER: B")
        || first_line.contains("WINNER: DRAFT B")
        || first_line == "B"
        || first_line == "DRAFT B"
        || trimmed.contains("\"winner\":\"B\"")
        || trimmed.contains("\"winner\": \"B\"")
    {
        "B"
    } else {
        "TIE"
    };
    let rationale = trimmed
        .lines()
        .skip(1)
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned();
    let rationale = if rationale.is_empty() {
        trimmed.chars().take(180).collect()
    } else {
        rationale.chars().take(240).collect()
    };
    (choice.to_owned(), rationale)
}

/// Combines AB (`A`=baseline, `B`=pipeline) and BA (`A`=pipeline, `B`=baseline) judge choices.
///
/// Only awards a win when BOTH swapped orderings agree on the same draft.
#[must_use]
pub fn combine_ab_ba(ab: &str, ba: &str) -> BlindVerdict {
    match (ab, ba) {
        ("B", "A") => BlindVerdict::PipelineWin,
        ("A", "B") => BlindVerdict::BaselineWin,
        _ => BlindVerdict::TieOrPositionDisagreement,
    }
}

/// Result of ablating one pipeline stage (`research`, `refine`, `loop`, or `polish`) against
/// the full pipeline using position-debiased blind AB/BA judging (Issue #38).
#[derive(Clone, Debug)]
pub struct StageAblationReport {
    /// Stage ablated (`"research"`, `"refine"`, `"loop"`, `"polish"`).
    pub ablated_stage: String,
    /// Writer model evaluated.
    pub writer_model: String,
    /// Judge model evaluated.
    pub judge_model: String,
    /// Fixtures where the full pipeline (with the stage) beat the ablated variant.
    pub full_wins: usize,
    /// Fixtures where the ablated variant (without the stage) beat the full pipeline.
    pub ablated_wins: usize,
    /// Fixtures with a tie or position disagreement.
    pub ties: usize,
    /// Exact two-sided binomial sign-test `p`-value across decisive pairs.
    pub sign_test_p_value: f64,
    /// Wilson 95% CI for `full_wins / (full_wins + ablated_wins)`.
    pub full_win_rate_ci95: (f64, f64),
    /// Recommended policy derived from this ablation (drops the stage only when it fails to
    /// show a positive edge).
    pub recommended_policy: StagePolicy,
}

impl StageAblationReport {
    /// Serializes the ablation report to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            (
                "ablated_stage".into(),
                JsonValue::string(&self.ablated_stage),
            ),
            ("writer_model".into(), JsonValue::string(&self.writer_model)),
            ("judge_model".into(), JsonValue::string(&self.judge_model)),
            ("full_wins".into(), JsonValue::u64(self.full_wins as u64)),
            (
                "ablated_wins".into(),
                JsonValue::u64(self.ablated_wins as u64),
            ),
            ("ties".into(), JsonValue::u64(self.ties as u64)),
            (
                "sign_test_p_value".into(),
                JsonValue::f64(self.sign_test_p_value),
            ),
            (
                "full_win_rate_ci95".into(),
                JsonValue::Array(vec![
                    JsonValue::f64(self.full_win_rate_ci95.0),
                    JsonValue::f64(self.full_win_rate_ci95.1),
                ]),
            ),
            (
                "recommended_policy".into(),
                self.recommended_policy.to_json(),
            ),
        ])
    }
}

/// Runs a blind AB/BA stage ablation comparing the full pipeline against the same pipeline
/// with `ablated_stage` (`"research"`, `"refine"`, `"loop"`, or `"polish"`) disabled (Issue #38).
///
/// # Errors
///
/// Returns [`EvalError`] on invalid stage names or route/IO failure.
#[allow(clippy::too_many_lines)]
pub fn run_eval_ablation(
    work_root: &Path,
    fixtures: &[EvalFixture],
    writer: (&dyn RouteAdapter, &str),
    judge: (&dyn RouteAdapter, &str),
    ablated_stage: &str,
) -> Result<StageAblationReport, EvalError> {
    let stage = ablated_stage.trim().to_ascii_lowercase();
    if !matches!(stage.as_str(), "research" | "refine" | "loop" | "polish") {
        return Err(EvalError(format!(
            "unsupported --ablate stage '{ablated_stage}' (expected research, refine, loop, or polish)"
        )));
    }
    let data = DataDir::new(work_root);
    data.ensure_base_dirs()
        .map_err(|e| EvalError(e.to_string()))?;
    let store = ProfileStore::new(&data);

    let full_policy = StagePolicy::all_enabled(writer.1, judge.1);
    let mut ablated_policy = full_policy.clone();
    match stage.as_str() {
        "research" => ablated_policy.run_research = false,
        "refine" => ablated_policy.run_refine = false,
        "loop" => ablated_policy.run_loop = false,
        "polish" => ablated_policy.run_polish = false,
        _ => {}
    }

    let mut pairs: Vec<(&EvalFixture, String, String)> = Vec::with_capacity(fixtures.len());
    for fix in fixtures {
        let profile = Profile {
            id: format!("abl-{}", fix.id),
            name: "Eval Student".into(),
            level: fix.level.clone(),
            language: fix.language.to_owned(),
            locale: fix.locale.to_owned(),
            culture: fix.culture.to_owned(),
            course: None,
            ..Profile::default()
        };
        store.save(&profile).map_err(|e| EvalError(e.to_string()))?;

        let run_variant = |suffix: &str, policy: &StagePolicy| -> Result<String, EvalError> {
            let intake = run_intake(
                &data,
                &profile,
                &IntakeRequest {
                    job_id: format!("{}-{suffix}", fix.id),
                    sources: vec![IntakeSource::PastedText {
                        label: "prompt.txt".into(),
                        content: fix.prompt.to_owned(),
                    }],
                    explicit_date: Some("2026-12-07".into()),
                    level_override: None,
                    today: CivilDate {
                        year: 2026,
                        month: 12,
                        day: 7,
                    },
                },
            )
            .map_err(|e| EvalError(e.to_string()))?;
            let res = run_pipeline_with_policy_and_progress(
                &data,
                &intake.layout,
                &PipelineRunOptions {
                    writer: (writer.0, writer.1.to_owned()),
                    judge: (writer.0, writer.1.to_owned()),
                    versions: 1,
                    max_loops: 1,
                    voice: VoiceOptions::default(),
                    resume: false,
                },
                &PipelinePolicyConfig {
                    mode: crate::deliver::ExecutionMode::Classic,
                    force_full_pipeline: false,
                    stage_policy: Some(policy.clone()),
                    version_models: Vec::new(),
                    max_turns: None,
                    review: false,
                },
                |_| {},
            )
            .map_err(|e| EvalError(e.to_string()))?;
            fs::read_to_string(&res.delivery.deliverable_path).map_err(|e| EvalError(e.to_string()))
        };

        let ablated_text = run_variant("abl", &ablated_policy)?;
        let full_text = run_variant("full", &full_policy)?;
        pairs.push((fix, ablated_text, full_text));
    }

    let mut full_wins = 0usize;
    let mut ablated_wins = 0usize;
    let mut ties = 0usize;
    for (fix, ablated_text, full_text) in pairs {
        let (ab, _) = blind_judge_pair(judge, fix, &ablated_text, &full_text)?;
        let (ba, _) = blind_judge_pair(judge, fix, &full_text, &ablated_text)?;
        match combine_ab_ba(&ab, &ba) {
            BlindVerdict::PipelineWin => full_wins += 1,
            BlindVerdict::BaselineWin => ablated_wins += 1,
            BlindVerdict::TieOrPositionDisagreement => ties += 1,
        }
    }

    let decisive = full_wins + ablated_wins;
    let sign_test_p_value = crate::stats::exact_binomial_two_sided_p(full_wins, decisive);
    let full_win_rate_ci95 = crate::stats::wilson_ci_95(full_wins, decisive);
    let keep_stage = full_wins > ablated_wins;
    let recommended_policy = if keep_stage {
        full_policy
    } else {
        ablated_policy
    };

    Ok(StageAblationReport {
        ablated_stage: stage,
        writer_model: writer.1.to_owned(),
        judge_model: judge.1.to_owned(),
        full_wins,
        ablated_wins,
        ties,
        sign_test_p_value,
        full_win_rate_ci95,
        recommended_policy,
    })
}

/// Error returned by the Wave 8 evaluation harness.
#[derive(Debug)]
pub struct EvalError(pub String);

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EvalError {}

impl From<io::Error> for EvalError {
    fn from(value: io::Error) -> Self {
        Self(value.to_string())
    }
}
