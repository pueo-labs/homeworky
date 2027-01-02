//! Optional "Make it fun" layer for secondary learning extras (`Quiz me` and `Quick lessons`).
//!
//! Invariants:
//! - Never delays or alters the primary deliverable.
//! - Never adds required work and never gates any answer.
//! - On by default (`Chill`) for optional extras, with an explicit `Plain` option.
//! - 100% local by default (bundled ASCII templates or user-dropped local templates;
//!   online GIF search is off by default under the no-telemetry invariant).
//! - Kind, school-appropriate, scaled to profile level; roasts target the mistake, never the person.

use std::fmt;

use crate::profile::EducationLevel;

/// Tone dial for optional learning extras.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FunTone {
    /// Straightforward, zero banter.
    Plain,
    /// Warm, light humor (default for optional extras).
    #[default]
    Chill,
    /// Energetic game-show hype with combo callouts.
    Hype,
    /// Over-the-top silly themed rounds and absurd ASCII cards (still kind and school-appropriate).
    Unhinged,
}

impl FunTone {
    /// Canonical lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Chill => "chill",
            Self::Hype => "hype",
            Self::Unhinged => "unhinged",
        }
    }

    /// Parses a tone dial setting strictly.
    ///
    /// # Errors
    ///
    /// Returns an error string on unrecognized tone names.
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "plain" | "off" | "none" => Ok(Self::Plain),
            "chill" => Ok(Self::Chill),
            "hype" => Ok(Self::Hype),
            "unhinged" => Ok(Self::Unhinged),
            other => Err(format!(
                "unknown tone '{other}' (expected plain, chill, hype, or unhinged)"
            )),
        }
    }
}

impl fmt::Display for FunTone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Renders a local-only ASCII caption card (zero network, zero emoji, school-appropriate).
#[must_use]
pub fn render_local_meme_card(tone: FunTone, level: &EducationLevel, caption: &str) -> String {
    if tone == FunTone::Plain {
        return String::new();
    }
    let clean_owned: String = caption
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(60)
        .collect();
    let header = match (tone, level) {
        (FunTone::Chill, EducationLevel::Grade(0..=3)) => "[ BUDDY CARD ]",
        (FunTone::Chill, EducationLevel::Masters | EducationLevel::Phd) => "[ MARGINALIA ]",
        (FunTone::Chill, _) => "[ STUDY CARD ]",
        (FunTone::Hype, _) => "[ COMBO HYPE ]",
        (FunTone::Unhinged, _) => "[ CHAOS BONUS ROUND ]",
        (FunTone::Plain, _) => "",
    };
    let cap_chars = clean_owned.chars().count();
    let hdr_chars = header.chars().count();
    let width = cap_chars.max(hdr_chars).clamp(24, 60);
    let hdr_pad = " ".repeat(width.saturating_sub(hdr_chars));
    let cap_pad = " ".repeat(width.saturating_sub(cap_chars));
    let border = "+".to_owned() + &"-".repeat(width + 2) + "+";
    format!("{border}\n| {header}{hdr_pad} |\n| {clean_owned}{cap_pad} |\n{border}")
}

/// Returns kind, level-scaled feedback for a quiz answer, roasting the mistake (never the person).
#[must_use]
pub fn quiz_feedback_line(
    tone: FunTone,
    level: &EducationLevel,
    correct: bool,
    combo: usize,
    is_boss: bool,
) -> String {
    if tone == FunTone::Plain {
        return if correct {
            "Correct.".into()
        } else {
            "Not quite. Review the explanation below.".into()
        };
    }

    if correct {
        if is_boss {
            return match (tone, level) {
                (_, EducationLevel::Masters | EducationLevel::Phd) => {
                    "Boss question cleared. Reviewer #2 reluctantly nods.".into()
                }
                (FunTone::Unhinged, _) => {
                    "BOSS QUESTION DEFEATED. The textbook just folded itself in respect.".into()
                }
                (FunTone::Hype, _) => {
                    format!("BOSS CLEARED! Combo x{combo} finish!")
                }
                _ => "Boss question nailed. Solid finish.".into(),
            };
        }
        return match (tone, level) {
            (_, EducationLevel::Grade(0..=3)) => {
                format!("Boom! High-five! You got {combo} in a row right now!")
            }
            (_, EducationLevel::Masters | EducationLevel::Phd) => {
                format!("Clean hit ({combo} straight). Methodology holds up.")
            }
            (FunTone::Unhinged, _) => {
                format!("ACCURACY OVERLOAD (combo x{combo}). That slip did not stand a chance.")
            }
            (FunTone::Hype, _) => format!("LOCKED IN! Combo x{combo} -- keep rolling!"),
            _ => format!("Nice work (combo x{combo})."),
        };
    }

    // Incorrect: target the tricky mistake, never the person.
    match (tone, level) {
        (_, EducationLevel::Grade(0..=3)) => {
            "Oof, that sneaky trick question tried to trip us up! Look at the clue below:".into()
        }
        (_, EducationLevel::Masters | EducationLevel::Phd) => {
            "Classic trap in the literature -- that distractor earns its keep. Note the distinction:"
                .into()
        }
        (FunTone::Unhinged, _) => {
            "That common slip just ambushed the answer like a rogue minus sign. Here is the fix:"
                .into()
        }
        (FunTone::Hype, _) => {
            "Plot twist! That slip is a repeat offender -- let's knock it out right here:".into()
        }
        _ => "Close -- that common slip catches a lot of people. Here is why:".into(),
    }
}

/// Optional fun intro line placed inside Quick lessons only when tone != Plain.
#[must_use]
pub fn quick_lessons_opener(tone: FunTone, level: &EducationLevel) -> Option<String> {
    match (tone, level) {
        (FunTone::Plain, _) => None,
        (_, EducationLevel::Grade(0..=3)) => {
            Some("Quick brain boost: two tiny tricks so this feels super easy.".into())
        }
        (_, EducationLevel::Masters | EducationLevel::Phd) => {
            Some("Colleague's cut: the core moves without the textbook padding.".into())
        }
        (FunTone::Hype, _) => {
            Some("Speed-run briefing: lock down the key ideas in two minutes flat.".into())
        }
        (FunTone::Unhinged, _) => {
            Some("Zero-fluff brain download: dodge the usual trap and sound like you wrote the syllabus.".into())
        }
        (FunTone::Chill, _) => {
            Some("Short tutor dump: the main ideas and the usual slip to watch out for.".into())
        }
    }
}

/// Optional, non-intrusive study companion character persisted locally in `config.json`.
///
/// Strictly optional (`Off` disables completely), never blocks or alters deliverables,
/// and never phones home.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StudyBuddy {
    /// Disabled (hidden).
    #[default]
    Off,
    /// Minimalist owl in round specs: calm study strategist.
    Pip,
    /// Retro-modern CRT cube bot: deadpan pipeline telemetry companion.
    Byte,
    /// Chill tuxedo cat curled on a notebook: focus nudges without hype.
    Nibble,
    /// Geometric origami fox: sharp citation and proof watchdog.
    Kitsune,
}

/// Live workspace state that the optional [`StudyBuddy`] reacts to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuddyMood {
    /// Ready for a new assignment drop or paste.
    Idle,
    /// Actively drafting/checking through Stages 2 through 9.
    Cooking,
    /// Waiting on one or more unanswered gaps in `questions.json`.
    WaitingOnQuestion,
    /// Deliverable is ready in `output/<job-id>/`.
    Delivered,
    /// Recorded refusal or error needs user review.
    NeedsAttention,
}

impl StudyBuddy {
    /// Canonical lowercase storage identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Pip => "pip",
            Self::Byte => "byte",
            Self::Nibble => "nibble",
            Self::Kitsune => "kitsune",
        }
    }

    /// Integer selector index matching the desktop GUI (`0=Off, 1=Pip, 2=Byte, 3=Nibble, 4=Kitsune`).
    #[must_use]
    pub const fn index(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::Pip => 1,
            Self::Byte => 2,
            Self::Nibble => 3,
            Self::Kitsune => 4,
        }
    }

    /// Converts a GUI selector index back to a [`StudyBuddy`].
    #[must_use]
    pub const fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::Pip,
            2 => Self::Byte,
            3 => Self::Nibble,
            4 => Self::Kitsune,
            _ => Self::Off,
        }
    }

    /// Parses a saved config string cleanly (unknown values default safely to `Off`).
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pip" | "owl" => Self::Pip,
            "byte" | "bot" | "robot" => Self::Byte,
            "nibble" | "cat" => Self::Nibble,
            "kitsune" | "fox" => Self::Kitsune,
            _ => Self::Off,
        }
    }

    /// Short display name for UI labels.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Pip => "Pip",
            Self::Byte => "Byte",
            Self::Nibble => "Nibble",
            Self::Kitsune => "Kitsune",
        }
    }

    /// Short role subtitle.
    #[must_use]
    pub const fn role_tagline(self) -> &'static str {
        match self {
            Self::Off => "Hidden",
            Self::Pip => "Owl strategist",
            Self::Byte => "CRT cube bot",
            Self::Nibble => "Focus cat",
            Self::Kitsune => "Citation fox",
        }
    }

    /// Compact 1-line ASCII badge for `homeworky-tui` footer (no emoji).
    #[must_use]
    pub const fn tui_badge(self, blink: bool) -> &'static str {
        match (self, blink) {
            (Self::Off, _) => "",
            (Self::Pip, false) => "{o,o} Pip",
            (Self::Pip, true) => "{-,-} Pip",
            (Self::Byte, false) => "[o_o] Byte",
            (Self::Byte, true) => "[-_-] Byte",
            (Self::Nibble, false) => "=^.^= Nibble",
            (Self::Nibble, true) => "=-.-= Nibble",
            (Self::Kitsune, false) => "/^.^\\ Kitsune",
            (Self::Kitsune, true) => "/-.-\\ Kitsune",
        }
    }

    /// Returns a concise, genuinely helpful, non-annoying 1-line quip reacting to workspace state.
    #[must_use]
    pub fn quip(self, mood: BuddyMood, tone: FunTone, click_count: usize) -> &'static str {
        if self == Self::Off {
            return "";
        }
        if tone == FunTone::Plain {
            return match mood {
                BuddyMood::Idle => "Drop a file or paste a prompt to begin intake.",
                BuddyMood::Cooking => "Running local pipeline stages in order.",
                BuddyMood::WaitingOnQuestion => {
                    "Open question waiting in Handoff & QA before finalizing."
                }
                BuddyMood::Delivered => "Draft ready in output/. Review claims and citations.",
                BuddyMood::NeedsAttention => "Check Handoff & QA for status details.",
            };
        }

        let lines: &[&str] = match (self, mood) {
            (Self::Pip, BuddyMood::Idle) => &[
                "Drop a PDF, DOCX, or prompt -- I will map the rubric before touching prose.",
                "Pro tip: save class textbooks under Classes so every assignment cites them.",
                "Read twice, plan once, check every claim. Ready whenever you are.",
            ],
            (Self::Pip, BuddyMood::Cooking) => &[
                "Digesting sources into concept notes before drafting.",
                "Cross-checking rubric criteria -- calm speed beats messy rewrites.",
                "Keeping citations anchored and facts locked under the diff guard.",
            ],
            (Self::Pip, BuddyMood::WaitingOnQuestion) => &[
                "One quick question in Handoff & QA -- answer it so I never guess.",
                "Clarify the open gap in Handoff & QA and we lock the constraints.",
            ],
            (Self::Pip, BuddyMood::Delivered) => &[
                "Draft delivered first. Inspect citations, tweak in your voice, own it.",
                "Optional 2-minute Quick lessons waiting in Study Guide if you want a recap.",
            ],
            (Self::Pip, BuddyMood::NeedsAttention) => {
                &["Stopped cleanly without silent switching -- check Handoff & QA."]
            }
            (Self::Byte, BuddyMood::Idle) => &[
                "Local loopback standing by. Zero telemetry, zero cloud tax.",
                "Drop a worksheet or brief. I keep the SHA-256 stage digests tidy.",
                "Tip: enable local Ollama models and benchmark with eval --suite full-20.",
            ],
            (Self::Byte, BuddyMood::Cooking) => &[
                "Scanning passages and compiling sections on local silicon.",
                "Diff guard armed: zero silent changes to numbers, quotes, or [S1] tags.",
                "Cooking Stages 2 through 9. Receipt logs every host and model.",
            ],
            (Self::Byte, BuddyMood::WaitingOnQuestion) => {
                &["Input ambiguity detected. Resolve Q1 in Handoff & QA to proceed cleanly."]
            }
            (Self::Byte, BuddyMood::Delivered) => &[
                "Build green. Deliverable written to permanent output/.",
                "Export the file or hit Retune for a one-line adjustment anytime.",
            ],
            (Self::Byte, BuddyMood::NeedsAttention) => {
                &["Halt logged cleanly in receipt.json. Zero auto-reroute."]
            }
            (Self::Nibble, BuddyMood::Idle) => &[
                "Drop your assignment here. Take a breath -- we will sort the rubric first.",
                "Quiet workspace, sharp draft. Click New Assignment when ready.",
                "You can attach a Class Context so I remember your course syllabus.",
            ],
            (Self::Nibble, BuddyMood::Cooking) => &[
                "Purring along through outline, build, and QA checks.",
                "Keeping the pace steady and cutting filler phrasing.",
            ],
            (Self::Nibble, BuddyMood::WaitingOnQuestion) => {
                &["Tiny pause: answer the open question in Handoff & QA when you have a second."]
            }
            (Self::Nibble, BuddyMood::Delivered) => &[
                "Fresh draft ready in output/. Give it a once-over in your own voice.",
                "Remember this job in your Class library if the next week builds on it.",
            ],
            (Self::Nibble, BuddyMood::NeedsAttention) => {
                &["Hit a snag -- check Handoff & QA for the exact reason."]
            }
            (Self::Kitsune, BuddyMood::Idle) => &[
                "Bring sources and rubrics -- uncited claims never slip past ALCE.",
                "Every primary source stays traceable down to its section locator.",
                "Ready for math proofs, labs, essays, or multilingual problem sets.",
            ],
            (Self::Kitsune, BuddyMood::Cooking) => &[
                "Auditing citations, units, and significant figures while drafting.",
                "Checking that every claim maps to a real stored passage.",
            ],
            (Self::Kitsune, BuddyMood::WaitingOnQuestion) => {
                &["Material gap flagged in Handoff & QA -- lock it down before finalizing."]
            }
            (Self::Kitsune, BuddyMood::Delivered) => &[
                "Deliverable sealed in output/. Check the Citation Support card in Handoff.",
                "Want sharper recall? Try Quiz Me -- strictly optional, zero streaks.",
            ],
            (Self::Kitsune, BuddyMood::NeedsAttention) => {
                &["Boundary triggered cleanly -- inspect the audit trail in Handoff & QA."]
            }
            (Self::Off, _) => &[""],
        };
        lines[click_count % lines.len()]
    }
}
