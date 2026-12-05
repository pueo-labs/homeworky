//! homeworky: a local-first, quota-aware pipeline that turns one assignment,
//! or any long-form brief, into one reviewed draft to consider.
//!
//! This crate is a docs-first skeleton. It names the pipeline stages and
//! nothing else. Behavior arrives wave by wave; see `ROADMAP.md`.

use std::fmt;

/// One step of the pipeline, in execution order.
///
/// The order is a contract: every stage reads the job workspace the stages
/// before it wrote. Stages can loop (see [`Stage::Loop`]). The quota planner
/// decides how many versions and loops each stage gets. See
/// `docs/architecture.md` for what each stage reads and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    /// Ingest the assignment, rubric, and formatting rules into a per-job workspace folder.
    Ingest,
    /// Fan out deep research across the user's AI tools and sources into `research/`.
    Research,
    /// Outline, checked against the assignment's tasks and formatting requirements.
    Outline,
    /// Build out the sections or components.
    Build,
    /// Read the whole draft through and refine it.
    Refine,
    /// Run more research and refinement loops where gaps show up.
    Loop,
    /// Check the draft against the rubric and requirements: citations, length, format.
    Qa,
    /// Refine the writing itself.
    Polish,
    /// Voice: the user rewrites in their own voice, or retonr does it at scale.
    Voice,
}

impl Stage {
    /// Every stage, in execution order.
    pub const ALL: [Stage; 9] = [
        Stage::Ingest,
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
            Stage::Ingest => "ingest",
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
    fn ingest_is_first_and_voice_is_last() {
        assert_eq!(Stage::ALL.first(), Some(&Stage::Ingest));
        assert_eq!(Stage::ALL.last(), Some(&Stage::Voice));
    }

    #[test]
    fn display_matches_name() {
        for stage in Stage::ALL {
            assert_eq!(stage.to_string(), stage.name());
        }
    }
}
