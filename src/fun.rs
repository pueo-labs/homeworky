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
