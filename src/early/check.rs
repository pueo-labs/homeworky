//! What the grown-up decides before the child starts.
//!
//! The app asks a child only what it fully understands. The grown-up has the paper, and can say
//! that a line changes nothing, agree to a proposal, or write a question with its choices.

use super::forms::{MAX_OPTION, MAX_OPTIONS, aloud, card, choice, read_piece};
use super::read::{Piece, proposed, read_lines};
use super::{Card, HIGHEST_NUMBER, Task, Worksheet};

/// Longest question a grown-up can write.
const MAX_QUESTION: usize = 600;
const KEPT: &str = "You kept this one for yourself.";

/// What a line is that the app does not understand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineIs {
    /// It changes no question.
    Nothing,
    /// It is the story for the questions after it.
    Story,
}

/// How a question is answered that the grown-up wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// One of the choices.
    One,
    /// One or more of the choices.
    Several,
    /// A number up to 99.
    Number,
    /// In the child's own words.
    Say,
}

/// What the grown-up wants for one question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Ask it the way the app proposes.
    AsShown,
    /// Not for the child.
    Mine,
    /// Ask this instead.
    Changed {
        /// The question.
        text: String,
        /// How it is answered.
        way: Way,
        /// The choices, when it has some.
        options: Vec<String>,
    },
}

/// Everything the grown-up decided about one worksheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// Lines of the page, as in [`Worksheet::unclear`].
    pub lines: Vec<(String, LineIs)>,
    /// Questions by name and by the worksheet's own words.
    pub cards: Vec<(String, String, Choice)>,
}

impl Checked {
    /// Whether nothing was decided yet.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.cards.is_empty()
    }

    pub(super) fn line(&self, line: &str) -> Option<LineIs> {
        self.lines.iter().find(|l| l.0 == line).map(|l| l.1)
    }

    pub(super) fn harmless(&self) -> Vec<String> {
        self.lines.iter().map(|l| l.0.clone()).collect()
    }

    /// Keeps what a line is, in place of what was said before.
    pub fn set_line(&mut self, line: &str, is: LineIs) {
        self.lines.retain(|l| l.0 != line);
        self.lines.push((line.to_owned(), is));
    }

    /// Keeps a choice for a question, or takes it back with `None`.
    pub fn set_card(&mut self, id: &str, source: &str, choice: Option<Choice>) {
        self.cards.retain(|c| c.0 != id || c.1 != source);
        if let Some(choice) = choice {
            self.cards.push((id.to_owned(), source.to_owned(), choice));
        }
    }
}

/// The worksheet with what the grown-up decided.
#[must_use]
pub fn read_checked(text: &str, checked: &Checked) -> Worksheet {
    let mut sheet = read_lines(text, checked);
    for card in &mut sheet.cards {
        let found = checked
            .cards
            .iter()
            .find(|c| c.0 == card.id && c.1 == card.source);
        let Some((_, _, choice)) = found else {
            continue;
        };
        *card = match choice {
            Choice::AsShown => match card.proposal.take() {
                Some(proposal) => *proposal,
                None => continue,
            },
            Choice::Mine => match card.proposal.take() {
                Some(proposal) => proposed(&proposal, KEPT),
                None if matches!(card.task, Task::GrownUp { .. }) => continue,
                None => proposed(card, KEPT),
            },
            Choice::Changed { text, way, options } => match by_hand(card, text, *way, options) {
                Ok(changed) => changed,
                Err(_) => continue,
            },
        };
    }
    sheet
}

/// The question the grown-up wrote in place of `from`.
///
/// # Errors
///
/// Returns what to change, in plain words.
pub fn by_hand(
    from: &Card,
    text: &str,
    way: Way,
    options: &[String],
) -> Result<Card, &'static str> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if aloud(&text).is_empty() {
        return Err("Please write the question first.");
    }
    if text.chars().count() > MAX_QUESTION {
        return Err("This question is too long for one page. Please make it shorter.");
    }
    let options: Vec<String> = options
        .iter()
        .map(|o| o.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|o| !o.is_empty())
        .collect();
    let mut made = match way {
        Way::Say => card(&text, text.clone(), &text, Task::Say),
        Way::Number => {
            let piece = Piece {
                text: text.clone(),
                ..Piece::default()
            };
            // A plain sum gets its picture and its number.
            let known = match &read_piece(&piece, &super::forms::Around::default())[..] {
                [one] if one.answer.is_some() => Some(one.clone()),
                _ => None,
            };
            let highest = HIGHEST_NUMBER;
            known.unwrap_or_else(|| card(&text, text.clone(), &text, Task::Number { highest }))
        }
        Way::One | Way::Several => {
            if options.len() < 2 {
                return Err("Please write two choices or more, each on its own line.");
            }
            if options.len() > MAX_OPTIONS {
                return Err("Please write eight choices or fewer.");
            }
            if options.iter().any(|o| o.chars().count() > MAX_OPTION) {
                return Err("A choice is too long for a button. Please make it shorter.");
            }
            if options.iter().any(|o| aloud(o).is_empty()) {
                return Err("Each choice needs a word or a number that can be read out.");
            }
            choice(&text, text.clone(), options.clone(), way == Way::Several)
                .map_err(|_| "Two choices are the same. Please change one.")?
        }
    };
    made.id.clone_from(&from.id);
    made.above.clone_from(&from.above);
    made.story.clone_from(&from.story);
    // Answers belong to these words, so another wording starts a new answer.
    let options = match way {
        Way::One | Way::Several => format!(" ({})", options.join(" / ")),
        Way::Number | Way::Say => String::new(),
    };
    made.source = format!("{}\nAsked as: {text}{options}", from.source);
    Ok(made)
}
