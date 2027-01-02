//! Question labels that the draft's answer list keeps apart from the question text.

use std::fmt::Write as _;

use homeworky::json::JsonValue;

use super::PdfAnswer;
use super::matching::{question_label, strip_letter};

/// The question with the number and letter that are printed on the sheet in front of it.
pub(super) fn with_label(item: &JsonValue, prompt: &str) -> String {
    let piece = |key| item.get("label").and_then(|l| l.get_str(key));
    let Some(number) = piece("number").map(str::trim) else {
        return prompt.to_owned();
    };
    let label = format!("{number}{}. ", piece("sub").unwrap_or_default().trim());
    // Anything but a plain number such as `2` or `2a` says nothing about the print.
    if question_label(&label).is_some_and(|l| l.at == label.len()) {
        label + prompt
    } else {
        prompt.to_owned()
    }
}

/// One lettered part of a question, as in `Simplify it.` and `(This is part a of: ...)`.
struct Part<'a> {
    number: u32,
    letter: char,
    text: &'a str,
    stem: &'a str,
    answer: &'a str,
    /// The answer started with the number of the question.
    numbered: bool,
}

fn part(item: &PdfAnswer) -> Option<Part<'_>> {
    let label = question_label(&item.prompt)?;
    let letter = label.part?;
    let (text, rest) = item.prompt[label.at..].rsplit_once("\n(This is part ")?;
    let stem = rest
        .strip_prefix(letter)?
        .strip_prefix(" of: ")?
        .strip_suffix(')')?;
    let mut answer = item.answer.trim();
    let mut numbered = false;
    if let Some(own) = question_label(answer)
        && own.number == label.number
        && own.part.is_none_or(|p| p == letter)
    {
        answer = answer[own.at..].trim();
        numbered = true;
    }
    if let (Some(own), rest) = strip_letter(answer) {
        if own != letter {
            return None;
        }
        answer = rest;
    }
    (!answer.is_empty()).then_some(Part {
        number: label.number,
        letter,
        text,
        stem,
        answer,
        numbered,
    })
}

/// Puts the lettered parts of one printed question back together, with an answer such as
/// `a) 4` and `b) 5` on two lines. Nothing is joined when a part has no answer.
pub(super) fn join_parts(answers: &mut Vec<PdfAnswer>) {
    let mut out: Vec<PdfAnswer> = Vec::with_capacity(answers.len());
    let mut rest = answers.as_slice();
    while let Some(first) = rest.first() {
        let asked = |a: &PdfAnswer| {
            let label = question_label(&a.prompt).filter(|l| l.part.is_some())?;
            let stem = a.prompt.rsplit_once(" of: ")?.1.to_owned();
            Some((label.number, stem))
        };
        let same = asked(first);
        let count = rest
            .iter()
            .take_while(|a| same.is_some() && asked(a) == same)
            .count()
            .max(1);
        let (run, after) = rest.split_at(count);
        rest = after;
        let parts: Option<Vec<Part<'_>>> = run.iter().map(part).collect();
        let Some(parts) =
            parts.filter(|p| p.len() > 1 && p.windows(2).all(|w| w[0].letter < w[1].letter))
        else {
            out.extend_from_slice(run);
            continue;
        };
        let mut prompt = format!("{}. {}", parts[0].number, parts[0].stem);
        let mut lines = Vec::new();
        for p in &parts {
            let _ = write!(prompt, "\n{}) {}", p.letter, p.text);
            lines.push(format!("{}) {}", p.letter, p.answer));
        }
        if parts[0].numbered {
            lines[0].insert_str(0, &format!("{}. ", parts[0].number));
        }
        out.push(PdfAnswer {
            id: String::new(),
            prompt,
            answer: lines.join("\n"),
        });
    }
    *answers = out;
}
