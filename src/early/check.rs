//! What the grown-up decides before the child starts.
//!
//! The grown-up has the paper. They agree to the questions as shown, keep some for themselves, or
//! write a question with its choices.

use super::forms::{Around, MAX_OPTION, MAX_OPTIONS, aloud, card, choice, read_piece};
use super::read::{Piece, read_worksheet};
use super::{Card, HIGHEST_NUMBER, Stand, Task, Worksheet, assist};
use crate::passages::sha256_hex;

/// Longest question a grown-up can write.
const MAX_QUESTION: usize = 600;
const KEPT: &str = "You kept this one.";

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
    /// Ask it the way it is shown.
    Ask,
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

/// What a local model wrote about one worksheet. It is compared with the page each time it is
/// used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Help {
    /// Stands for the worksheet's text. For any other text the reply does not count.
    pub sheet: String,
    /// The reply as it came.
    pub reply: String,
}

impl Help {
    /// Keeps `reply` for the worksheet `text`.
    #[must_use]
    pub fn new(text: &str, reply: &str) -> Self {
        Self {
            sheet: sha256_hex(text.as_bytes()),
            reply: reply.to_owned(),
        }
    }
}

/// Everything the grown-up decided about one worksheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// Choices by the mark of the question they were made for.
    pub cards: Vec<(String, Choice)>,
    /// What a local model wrote, when the grown-up asked for it.
    pub help: Option<Help>,
}

impl Checked {
    /// The choice for `card`, which must be as [`proposed`] gives it.
    #[must_use]
    pub fn choice(&self, card: &Card) -> Option<&Choice> {
        self.cards
            .iter()
            .find(|c| c.0 == card.mark)
            .map(|(_, choice)| choice)
    }

    /// Keeps a choice for a question, or takes it back with `None`.
    pub fn set(&mut self, card: &Card, choice: Option<Choice>) {
        self.cards.retain(|c| c.0 != card.mark);
        if let Some(choice) = choice {
            self.cards.push((card.mark.clone(), choice));
        }
    }
}

/// The worksheet as the grown-up first sees it, with the help of a local model if there was some.
#[must_use]
pub fn proposed(text: &str, checked: &Checked) -> Worksheet {
    let mut sheet = read_worksheet(text);
    if let Some(help) = &checked.help
        && help.sheet == sha256_hex(text.as_bytes())
    {
        // A question that was decided already stays as it is.
        assist::apply(&mut sheet, &help.reply, |card| {
            checked.choice(card).is_none()
        });
        sheet.sign();
    }
    sheet
}

/// `sheet` with what the grown-up decided. Each question stays in its place.
#[must_use]
pub fn decided(sheet: &Worksheet, checked: &Checked) -> Worksheet {
    let mut sheet = sheet.clone();
    for card in &mut sheet.cards {
        match checked.choice(card) {
            Some(Choice::Ask) if card.task != Task::Paper => card.stand = Stand::Ready,
            Some(Choice::Mine) => card.stand = Stand::Kept(KEPT.into()),
            Some(Choice::Changed { text, way, options }) => {
                if let Ok(changed) = by_hand(card, text, *way, options) {
                    *card = changed;
                }
            }
            Some(Choice::Ask) | None => {}
        }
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
            let known = match &read_piece(&piece, &Around::default())[..] {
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
    made.source.clone_from(&from.source);
    made.above.clone_from(&from.above);
    made.story.clone_from(&from.story);
    made.stand = Stand::Ready;
    // An answer belongs to these words, and to everything that the first ones stood for.
    made.mark = made.signed(&from.mark);
    Ok(made)
}
