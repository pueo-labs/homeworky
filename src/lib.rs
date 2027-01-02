//! homeworky: a local-first, quota-aware pipeline that turns one assignment,
//! or any long-form brief, into one reviewed draft to consider.
//!
//! One engine behind every surface; see `ROADMAP.md` and `docs/architecture.md`.

use std::fmt;

pub mod adaptive;
pub mod authority;
pub mod checks;
pub mod citations;
pub mod cli;
pub mod code_verify;
pub mod coherence;
pub mod courses;
pub mod data_checks;
pub mod deliver;
pub mod drafting;
pub mod edits;
pub mod embeddings;
pub mod eval;
pub mod figures;
mod finish;
pub mod fun;
pub mod harness;
pub mod helpers;
pub mod http;
pub mod intake;
pub mod inventory;
pub mod json;
mod language;
pub mod listen;
pub mod math;
mod pairing;
pub mod passages;
pub mod paths;
pub mod planner;
pub mod profile;
pub mod qa;
pub mod quality;
mod questions;
pub mod quiz;
pub mod read_aloud;
pub mod retention;
pub mod retonr;
pub mod review;
mod revise;
pub mod routes;
pub mod schema;
pub mod scope;
pub mod sources;
pub mod stats;
pub mod student_workflow;
pub mod studio;
pub mod study_guide;
pub mod synthesis;
mod tool_group;
pub mod trust;
pub mod tutor;
pub mod vision;
pub mod worksheet;

/// One step of the pipeline, in execution order.
///
/// The order is a contract: every stage reads the job workspace the stages
/// before it wrote. Stages can loop (see [`Stage::Loop`]). The quota planner
/// decides how many versions and loops each stage gets. See
/// `docs/architecture.md` for what each stage reads and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    /// Intake the assignment, bind the profile, build the framing brief, and extract requirements.
    Intake,
    /// Gather course readings, optional Nemalo lookups, authorized transcripts, and fan-out research.
    Research,
    /// Outline from multi-perspective passes, checked against tasks and formatting requirements.
    Outline,
    /// Build out the sections, components, or form answers pitched to the bound profile.
    Build,
    /// Read the whole draft through and refine flow, gaps, and repetition.
    Refine,
    /// Run bounded research and refinement loops where gaps show up.
    Loop,
    /// Critique and fix the draft against the rubric, framing brief, and profile level.
    Qa,
    /// Refine the writing itself under a diff guard preserving facts, quotes, and citations.
    Polish,
    /// Voice pass (user slow path or retonr), then write deliverable, study guide, and handoff to `output/`.
    Voice,
}

impl Stage {
    /// Every stage, in execution order.
    pub const ALL: [Stage; 9] = [
        Stage::Intake,
        Stage::Research,
        Stage::Outline,
        Stage::Build,
        Stage::Refine,
        Stage::Loop,
        Stage::Qa,
        Stage::Polish,
        Stage::Voice,
    ];

    /// The stable lowercase name used in receipts and on the command line.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Stage::Intake => "intake",
            Stage::Research => "research",
            Stage::Outline => "outline",
            Stage::Build => "build",
            Stage::Refine => "refine",
            Stage::Loop => "loop",
            Stage::Qa => "qa",
            Stage::Polish => "polish",
            Stage::Voice => "voice",
        }
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::Stage;
    use std::collections::HashSet;

    #[test]
    fn stage_names_are_unique_and_lowercase() {
        let names: HashSet<&str> = Stage::ALL.iter().map(|s| s.name()).collect();
        assert_eq!(names.len(), Stage::ALL.len());
        assert!(
            names
                .iter()
                .all(|n| n.chars().all(|c| c.is_ascii_lowercase()))
        );
    }

    #[test]
    fn intake_is_first_and_voice_is_last() {
        assert_eq!(Stage::ALL.first(), Some(&Stage::Intake));
        assert_eq!(Stage::ALL.last(), Some(&Stage::Voice));
    }

    #[test]
    fn display_matches_name() {
        for stage in Stage::ALL {
            assert_eq!(stage.to_string(), stage.name());
        }
    }
}
