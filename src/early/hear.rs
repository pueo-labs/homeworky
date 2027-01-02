//! Matching spoken words to a question's choices.
//!
//! Every word a child says must belong to the answer. Anything that fits no choice, fits more
//! than one, or has words left over is not an answer: the child is asked again and sees the
//! choices.

use super::forms::{is_plural, singular};
use super::{Answer, Card, HIGHEST_NUMBER, Task};

const SMALL: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 8] = [
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
/// Longest answer kept, in characters.
const MAX_SAID: usize = 300;

/// A number from 0 to 99 as a word.
#[must_use]
pub fn number_word(n: u32) -> String {
    let n = n as usize;
    if let Some(word) = SMALL.get(n) {
        return (*word).into();
    }
    match TENS.get(n / 10 - 2) {
        Some(tens) if n.is_multiple_of(10) => (*tens).into(),
        Some(tens) => format!("{tens} {}", SMALL[n % 10]),
        None => n.to_string(),
    }
}

/// Lowercase words without punctuation.
pub(super) fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace(['\u{2019}', '\''], "")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The value of a number word or of digits.
pub(super) fn number_value(word: &str) -> Option<u32> {
    if let Ok(n) = word.parse() {
        return Some(n);
    }
    if let Some(n) = SMALL.iter().position(|w| *w == word) {
        return u32::try_from(n).ok();
    }
    let tens = TENS.iter().position(|w| *w == word)?;
    u32::try_from((tens + 2) * 10).ok()
}

/// Every number in the words, with "twenty three" as one number.
fn numbers(words: &[String]) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut tens_before = false;
    for word in words {
        let Some(n) = number_value(word) else {
            // "a hundred" is no number a child can tap, so it must not read as a smaller one.
            if matches!(word.as_str(), "hundred" | "thousand" | "million") {
                out.push(HIGHEST_NUMBER + 1);
            }
            tens_before = false;
            continue;
        };
        if tens_before && (1..10).contains(&n) {
            if let Some(last) = out.last_mut() {
                *last += n;
            }
            tens_before = false;
        } else {
            tens_before = TENS.contains(&word.as_str());
            out.push(n);
        }
    }
    out
}

/// Words around an answer that change nothing.
fn is_filler(word: &str) -> bool {
    matches!(
        word,
        "um" | "umm"
            | "uh"
            | "er"
            | "hmm"
            | "hm"
            | "well"
            | "so"
            | "i"
            | "think"
            | "its"
            | "it"
            | "is"
            | "they"
            | "are"
            | "please"
            | "my"
            | "answer"
    )
}

/// `card` names the things that may be counted: "seven apples" is seven.
fn said_number(said: &[String], card: &Card, highest: u32) -> Option<u32> {
    // Speech tools write these for a number said alone.
    let alone = match said {
        [one] => match one.as_str() {
            "to" | "too" => Some(2),
            "for" => Some(4),
            "ate" => Some(8),
            "won" => Some(1),
            "oh" | "none" | "nothing" => Some(0),
            _ => None,
        },
        _ => None,
    };
    let things: Vec<String> = words(&card.show)
        .iter()
        .filter(|w| w.len() > 2 && is_plural(w))
        .map(|w| singular(w))
        .collect();
    let understood = |(i, word): (usize, &String)| {
        let before = i.checked_sub(1).and_then(|i| said.get(i));
        number_value(word).is_some()
            || is_filler(word)
            || matches!(
                word.as_str(),
                "there" | "theres" | "see" | "have" | "counted" | "number"
            )
            // "The answer is", but not "the one".
            || word == "the"
                && said
                    .get(i + 1)
                    .is_some_and(|w| w == "answer" || w == "number")
            || before.is_some_and(|w| number_value(w).is_some())
                && things.contains(&singular(word))
    };
    if alone.is_none() && !said.iter().enumerate().all(understood) {
        return None;
    }
    let found = numbers(said);
    let n = match found[..] {
        [] => alone?,
        [n] => n,
        // Counting aloud: one, two, three.
        [1, ..] if found.windows(2).all(|w| w[1] == w[0] + 1) => *found.last()?,
        // The same number said twice.
        [n, ..] if found.iter().all(|m| *m == n) => n,
        _ => return None,
    };
    (n <= highest).then_some(n)
}

/// Whether `said` is a yes or a no and nothing else. "I don't know" is neither.
fn said_yes(said: &[String]) -> Option<bool> {
    const YES: [&str; 8] = ["yes", "yeah", "yep", "yup", "yah", "ok", "okay", "sure"];
    const NO: [&str; 3] = ["no", "nope", "nah"];
    /// Words that only go with a no.
    const NEGATIVE: [&str; 7] = ["not", "isnt", "dont", "doesnt", "arent", "cant", "cannot"];
    const WHOLE_NO: [&str; 9] = [
        "i dont think so",
        "it isnt",
        "its not",
        "it is not",
        "it doesnt",
        "it cant",
        "they dont",
        "they arent",
        "they cant",
    ];
    if WHOLE_NO.contains(&said.join(" ").as_str()) {
        return Some(false);
    }
    let any = |list: &[&str]| said.iter().any(|w| list.contains(&w.as_str()));
    let (yes, no, negative) = (any(&YES), any(&NO), any(&NEGATIVE));
    let all = said.iter().all(|w| {
        let w = w.as_str();
        is_filler(w)
            || YES.contains(&w)
            || NO.contains(&w)
            || NEGATIVE.contains(&w)
            || matches!(w, "does" | "do" | "can" | "he" | "she")
    });
    (all && yes != no && !(yes && negative)).then_some(yes)
}

/// Whether `word` is `wanted`, allowing a plural.
fn same_word(word: &str, wanted: &str) -> bool {
    word == wanted
        || wanted.len() >= 3
            && (word.strip_suffix('s') == Some(wanted) || word.strip_suffix("es") == Some(wanted))
        || wanted.len() >= 4 && wanted.strip_suffix('s') == Some(word)
}

/// The ways a choice can be said, as words.
fn ways_to_say(option: &str) -> Vec<Vec<String>> {
    let signs: &[&str] = match option {
        "<" => &["less than", "less", "smaller than", "smaller"],
        ">" => &[
            "greater than",
            "greater",
            "bigger than",
            "bigger",
            "more than",
            "more",
        ],
        "=" => &["equal to", "equals", "equal", "the same"],
        _ => &[],
    };
    if !signs.is_empty() {
        return signs.iter().map(|s| words(s)).collect();
    }
    let mut ways = vec![words(option)];
    // "Bird" is an answer for "a bird".
    if let [first, rest @ ..] = &ways[0].clone()[..]
        && !rest.is_empty()
        && matches!(first.as_str(), "a" | "an" | "the")
    {
        ways.push(rest.to_vec());
    }
    // "Non-Living" is also said as "nonliving" and "not living".
    if let [first, rest @ ..] = &ways[0].clone()[..]
        && !rest.is_empty()
        && matches!(first.as_str(), "non" | "not")
    {
        ways.push(vec![format!("non{}", rest.concat())]);
        for start in ["not", "non"] {
            let mut way = vec![start.to_owned()];
            way.extend(rest.iter().cloned());
            ways.push(way);
        }
    }
    if let [one] = &ways[0].clone()[..]
        && let Some(n) = number_value(one).filter(|n| *n <= HIGHEST_NUMBER)
    {
        ways.push(vec![n.to_string()]);
        ways.push(words(&number_word(n)));
    }
    ways
}

/// `listed` tells that the choices stand in the question itself, and not in a box of words.
fn said_choices(
    said: &[String],
    options: &[String],
    many: bool,
    listed: bool,
) -> Option<Vec<String>> {
    // "B" or "letter B" names a choice by its letter, unless the choices are letters.
    let letters_taken = options.iter().any(|o| o.trim().chars().count() == 1);
    let letter = match said {
        // "A ..." is how many answers start.
        [one] if one != "a" => Some(one),
        [word, one] if word == "letter" => Some(one),
        _ => None,
    };
    let letter = letter.filter(|_| listed);
    if let Some(letter) = letter
        && !letters_taken
        && let [byte @ b'a'..=b'h'] = letter.as_bytes()
        && options
            .iter()
            .all(|o| !words(o).iter().any(|w| same_word(letter, w)))
    {
        return Some(vec![options.get(usize::from(byte - b'a'))?.clone()]);
    }
    let mut ways: Vec<(usize, Vec<String>)> = options
        .iter()
        .enumerate()
        .flat_map(|(i, o)| ways_to_say(o).into_iter().map(move |w| (i, w)))
        .filter(|(_, w)| !w.is_empty())
        .collect();
    // Longest first, so that "non living" is not taken for "living".
    ways.sort_by_key(|(_, w)| std::cmp::Reverse(w.len()));
    let mut left: Vec<Option<&str>> = said.iter().map(|w| Some(w.as_str())).collect();
    let mut found = vec![false; options.len()];
    for (i, way) in &ways {
        for at in 0..left.len().saturating_sub(way.len() - 1) {
            let here = &left[at..at + way.len()];
            if here
                .iter()
                .zip(way)
                .all(|(w, want)| w.is_some_and(|w| same_word(w, want)))
            {
                found[*i] = true;
                left[at..at + way.len()].fill(None);
            }
        }
    }
    // "Not the rock" and "anything but the cup" choose nothing.
    let numbers = options.iter().all(|o| number_value(o).is_some());
    let extra = |w: &str| {
        is_filler(w)
            || matches!(
                w,
                "and" | "a" | "an" | "pick" | "choose" | "goes" | "in" | "letter"
            )
            || !numbers && matches!(w, "the" | "one" | "ones")
    };
    if !left.iter().flatten().all(|w| extra(w)) {
        return None;
    }
    let chosen: Vec<String> = options
        .iter()
        .zip(&found)
        .filter(|(_, f)| **f)
        .map(|(o, _)| o.clone())
        .collect();
    match chosen.len() {
        0 => None,
        1 => Some(chosen),
        _ => many.then_some(chosen),
    }
}

fn is_yes_no(options: &[String]) -> bool {
    matches!(options, [a, b] if a == "Yes" && b == "No")
}

/// The answer that `said` gives to `card`, or `None` when it is not clearly one of the choices.
#[must_use]
pub fn understand(card: &Card, said: &str) -> Option<Answer> {
    let said: String = said.chars().take(MAX_SAID).collect();
    let heard = words(&said);
    if heard.is_empty() {
        return None;
    }
    match &card.task {
        Task::Number { highest } => said_number(&heard, card, *highest).map(Answer::Number),
        Task::Choose { options, .. } if is_yes_no(options) => {
            said_yes(&heard).map(|yes| Answer::Chosen(vec![options[usize::from(!yes)].clone()]))
        }
        Task::Choose { options, many } => {
            let source = words(&card.source).join(" ");
            let listed = options.iter().all(|o| source.contains(&words(o).join(" ")));
            said_choices(&heard, options, *many, listed).map(Answer::Chosen)
        }
        Task::Say => Some(Answer::Said(said.trim().to_owned())),
        Task::Paper => None,
    }
}
