//! Worksheets for children who cannot read yet (Kindergarten to grade 2).
//!
//! [`read_worksheet`] turns a worksheet into single questions that can be answered by tapping,
//! with fixed rules and no model. [`understand`] matches spoken words to the choices.
//! [`ChildWork`] keeps what the child answered, apart from any draft.
//!
//! Three rules hold everywhere. A question is given to the child only when a rule accounts for
//! every word, number and sign in it. Every line around it must be understood too: a direction,
//! a heading or its story. All other questions wait for the grown-up, who can make them ready
//! ([`Checked`]). And a right answer is only ever claimed for a number that this code worked out
//! itself.

mod check;
mod forms;
mod hear;
mod lines;
mod read;
mod record;

pub use check::{Checked, Choice, LineIs, Way, by_hand, read_checked};
pub use forms::aloud;
pub use hear::{number_word, understand};
pub use read::read_worksheet;
pub use record::{ChildWork, Entry, RecordError, assignment_text};

use crate::profile::EducationLevel;

/// Largest number a child can tap in.
pub const HIGHEST_NUMBER: u32 = 99;
/// Most objects shown one by one for counting together.
pub const MOST_TO_COUNT: u32 = 20;

/// A worksheet as a list of questions, in the order of the page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Worksheet {
    /// Every question, including the ones for the grown-up.
    pub cards: Vec<Card>,
    /// What the grown-up should know about the sheet as a whole.
    pub notes: Vec<String>,
    /// Lines that are not understood. They may change the questions near them, so those wait
    /// until the grown-up says what the line is.
    pub unclear: Vec<String>,
}

impl Worksheet {
    /// The questions a child answers on screen.
    pub fn for_child(&self) -> impl Iterator<Item = &Card> {
        self.cards
            .iter()
            .filter(|c| !matches!(c.task, Task::GrownUp { .. }))
    }
}

/// One question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// Stable name within the worksheet, such as `1` or `3b`.
    pub id: String,
    /// The worksheet's own words.
    pub source: String,
    /// The question in few words, for the screen.
    pub show: String,
    /// The question as it is read out, with its choices.
    pub say: String,
    /// A story the question is about.
    pub story: Option<String>,
    /// The directions above it on the page.
    pub above: String,
    /// How it is answered.
    pub task: Task,
    /// A picture of the data, when the question gives the data.
    pub picture: Option<Picture>,
    /// The number this code worked out, when there is one.
    pub answer: Option<u32>,
    /// What a child would see if the grown-up agrees. Only on cards for the grown-up.
    pub proposal: Option<Box<Card>>,
}

/// How a question is answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// Tap a number from 0 to `highest`.
    Number {
        /// Largest number offered: 10, 20 or 99.
        highest: u32,
    },
    /// Tap one choice, or several when `many` is true.
    Choose {
        /// The choices, as on the worksheet.
        options: Vec<String>,
        /// Whether more than one may be chosen.
        many: bool,
    },
    /// Say a short answer.
    Say,
    /// Not for the child alone. `why` tells the grown-up the reason.
    GrownUp {
        /// Plain reason.
        why: String,
    },
}

/// Objects to look at and count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Shape name known to the figures module.
    pub shape: &'static str,
    /// How many objects each group has.
    pub groups: Vec<u32>,
    /// How many objects at the end of the first group are crossed out.
    pub taken: u32,
    /// Shown as counters in ten frames instead of loose objects.
    pub frame: bool,
}

impl Picture {
    /// The figure spec for [`crate::figures::render`].
    #[must_use]
    pub fn spec(&self) -> String {
        if self.frame {
            let counts: Vec<String> = self.groups.iter().map(ToString::to_string).collect();
            return format!(
                r#"{{"kind":"ten_frame","title":"Look","counts":[{}]}}"#,
                counts.join(",")
            );
        }
        let groups: Vec<String> = self
            .groups
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let crossed = if i == 0 { self.taken } else { 0 };
                format!(
                    r#"{{"count":{n},"shape":"{}","crossed_out":{crossed}}}"#,
                    self.shape
                )
            })
            .collect();
        format!(
            r#"{{"kind":"objects","title":"Look","show_counts":false,"groups":[{}]}}"#,
            groups.join(",")
        )
    }

    /// How many objects are left to count.
    #[must_use]
    pub fn total(&self) -> u32 {
        self.groups.iter().sum::<u32>().saturating_sub(self.taken)
    }
}

/// What the child answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// A number.
    Number(u32),
    /// One or more of the choices.
    Chosen(Vec<String>),
    /// Spoken words that are not one of a fixed set of choices.
    Said(String),
    /// Words the speech tool heard and the child did not confirm.
    Heard(String),
    /// Told to the grown-up instead of the microphone.
    Told,
    /// Left for later.
    Skipped,
}

impl Answer {
    /// The answer in words, for the grown-up and for reading out.
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Self::Number(n) => n.to_string(),
            Self::Chosen(items) => and_list(items),
            Self::Said(text) => text.clone(),
            Self::Heard(text) => format!("{text} (not confirmed)"),
            Self::Told => "told a grown-up".into(),
            Self::Skipped => "skipped".into(),
        }
    }
}

impl Card {
    /// One kind sentence that is true whatever the answer is.
    #[must_use]
    pub fn thanks(&self, answer: &Answer) -> String {
        match answer {
            Answer::Number(n) => format!("Thank you. You chose {n}."),
            Answer::Chosen(items) => format!("Thank you. You chose {}.", and_list(items)),
            Answer::Said(_) | Answer::Heard(_) | Answer::Told => "Thank you for telling me.".into(),
            Answer::Skipped => "That is fine. You can come back to it.".into(),
        }
    }

    /// Whether it makes sense to offer counting together after `answer`: this code knows the
    /// number, it is a different one, and there are few enough objects.
    #[must_use]
    pub fn count_together(&self, answer: &Answer) -> bool {
        let Some(known) = self.answer else {
            return false;
        };
        matches!(answer, Answer::Number(n) if *n != known)
            && (1..=MOST_TO_COUNT).contains(&known)
            && self.picture.as_ref().is_some_and(|p| p.total() == known)
    }
}

/// Joins words as `a, b and c`.
#[must_use]
pub fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The school grade a level names, with Kindergarten and younger as 0. `None` when the level
/// names no single grade.
#[must_use]
pub fn school_grade(level: &EducationLevel) -> Option<u8> {
    const ORDINALS: [&str; 12] = [
        "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
        "tenth", "eleventh", "twelfth",
    ];
    let text = match level {
        EducationLevel::Grade(n) => return Some(*n),
        EducationLevel::Custom(text) => text.to_lowercase(),
        _ => return None,
    };
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| {
        matches!(
            *w,
            "kindergarten" | "kindergartner" | "kindergartener" | "preschool" | "prek" | "tk"
        )
    }) || matches!(words[..], ["k"] | ["pre" | "grade", "k"])
    {
        return Some(0);
    }
    // "Teaches 2nd grade" or "grade 1 to 5" names no single learner.
    if words.iter().any(|w| w.starts_with("teach")) {
        return None;
    }
    let number = |w: &str| {
        let digits = w.trim_end_matches(|c: char| c.is_alphabetic());
        let ending = &w[digits.len()..];
        matches!(ending, "" | "st" | "nd" | "rd" | "th")
            .then(|| digits.parse::<u8>().ok())
            .flatten()
            .or_else(|| {
                let at = ORDINALS.iter().position(|o| *o == w)?;
                u8::try_from(at + 1).ok()
            })
            .filter(|n| *n <= 12)
    };
    let grades: Vec<u8> = words.iter().filter_map(|w| number(w)).collect();
    let says_grade = words
        .iter()
        .any(|w| matches!(*w, "grade" | "grader" | "graders"));
    match grades[..] {
        [one] if says_grade => Some(one),
        _ => None,
    }
}

/// Whether to offer the child view for this level: Kindergarten to grade 2.
#[must_use]
pub fn is_early(level: &EducationLevel) -> bool {
    school_grade(level).is_some_and(|g| g <= 2)
}
