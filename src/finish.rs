//! Finishes drafts that stopped at the model's output limit, and keeps track of the parts that
//! could not be finished so that delivery can say so.

use std::fs;

use crate::json::{self, JsonValue};
use crate::paths::{JobLayout, write_atomic};
use crate::routes::{ModelReply, RouteAdapter, estimate_prompt_tokens};

/// Most follow-up calls for one answer.
pub(crate) const MAX_CONTINUATIONS: u64 = 2;
/// Output tokens for a whole draft with no stated length.
const OPEN_ROOM: u64 = 4_000;
const MAX_ROOM: u64 = 8_000;
/// Repeated text is searched for in this many characters.
const MAX_OVERLAP: usize = 1_500;
/// An overlap this long is a repetition wherever it starts.
const LONG_OVERLAP: usize = 12;
/// Opening characters that show an answer was started again.
const RESTART: usize = 60;
const MAX_PARTS: usize = 12;

/// Output tokens for one call that writes a whole draft of `words` words.
pub(crate) fn draft_room(words: Option<u64>) -> u64 {
    // Most languages need two to three tokens a word, and working needs some room as well.
    words.map_or(OPEN_ROOM, |w| {
        w.saturating_mul(4).saturating_add(300).clamp(600, MAX_ROOM)
    })
}

/// Whether a finish reason says that the output limit ended the reply.
pub(crate) fn hit_limit(reason: Option<&str>) -> bool {
    reason.is_some_and(|r| r.eq_ignore_ascii_case("length") || r.eq_ignore_ascii_case("max_tokens"))
}

/// An answer after any follow-up calls.
pub(crate) struct Completed {
    pub text: String,
    /// The end is still missing.
    pub cut_off: bool,
}

/// Lets the model finish `text` when it was cut off.
///
/// `user` is the message that `text` answers and `call` sends another one to the same model. A
/// follow-up that fails keeps what is there.
///
/// # Errors
///
/// Returns the error of a follow-up that `stops` the run, such as a policy refusal.
pub(crate) fn complete<E>(
    adapter: &dyn RouteAdapter,
    model: &str,
    user: &str,
    text: String,
    cut_off: bool,
    stops: impl Fn(&E) -> bool,
    mut call: impl FnMut(&str) -> Result<ModelReply, E>,
) -> Result<Completed, E> {
    let mut done = Completed { text, cut_off };
    if !done.cut_off || done.text.trim().is_empty() {
        return Ok(done);
    }
    let window = adapter.probed_context_window(model);
    for _ in 0..MAX_CONTINUATIONS {
        let kept = without_partial_word(&done.text);
        let prompt = format!(
            "{user}\n\n<answer_so_far>\n{kept}\n</answer_so_far>\nYour answer so far stopped at the output limit. Write only the rest of it, starting with the very next word. Do not start again, do not repeat anything and do not comment. Keep the language and formatting, and keep the remaining parts short enough to finish."
        );
        // A prompt that fills the window leaves no room to write in.
        if window.is_some_and(|w| estimate_prompt_tokens(&prompt) + 300 > w) {
            break;
        }
        let reply = match call(&prompt) {
            Ok(r) if r.text.trim().is_empty() => break,
            Ok(r) => r,
            Err(err) if stops(&err) => return Err(err),
            Err(_) => break,
        };
        let still_cut = hit_limit(reply.finish_reason.as_deref());
        let joined = join(kept, &reply.text, !still_cut);
        let grew = joined.chars().count() > done.text.chars().count();
        if still_cut && !grew {
            break;
        }
        done = Completed {
            text: joined,
            cut_off: still_cut,
        };
        if !still_cut {
            break;
        }
    }
    Ok(done)
}

/// Drops the last word, which may be half a word or half a number. Text without spaces keeps it.
fn without_partial_word(text: &str) -> &str {
    let Some((at, space)) = text.char_indices().rfind(|(_, c)| c.is_whitespace()) else {
        return text;
    };
    let end = at + space.len_utf8();
    let last = &text[end..];
    if last.chars().count() > 40
        || last.chars().any(crate::quality::is_cjk)
        || text[..end].trim().is_empty()
    {
        text
    } else {
        &text[..end]
    }
}

/// Characters other than spaces, each with its byte position.
fn solid(text: &str) -> impl DoubleEndedIterator<Item = (usize, char)> + '_ {
    text.char_indices().filter(|(_, c)| !c.is_whitespace())
}

/// Puts `next` behind `kept` without the words that `next` repeats.
fn join(kept: &str, next: &str, finished: bool) -> String {
    let opening: Vec<char> = solid(kept).take(RESTART).map(|(_, c)| c).collect();
    if opening.len() == RESTART && solid(next).map(|(_, c)| c).take(RESTART).eq(opening) {
        // The model wrote the whole answer again.
        return if finished || next.len() > kept.len() {
            next.to_owned()
        } else {
            kept.to_owned()
        };
    }
    // A table row that is begun again replaces the piece of it.
    let row = kept.rfind('\n').map_or(0, |at| at + 1);
    let piece = kept[row..].trim();
    if piece.starts_with('|')
        && solid(next)
            .map(|(_, c)| c)
            .take(solid(piece).count())
            .eq(solid(piece).map(|(_, c)| c))
    {
        return format!("{}{}", &kept[..row], next.trim_start());
    }
    // One bar between two cells is enough.
    let next = if piece.starts_with('|') && piece.ends_with('|') {
        next.trim_start().strip_prefix('|').unwrap_or(next)
    } else {
        next
    };
    let rest = &next[repeated(kept, next)..];
    let repeats = rest.len() < next.len();
    let base = kept.trim_end();
    let (kept_gap, next_gap) = (
        &kept[base.len()..],
        &rest[..rest.len() - rest.trim_start().len()],
    );
    let rest = rest.trim_start();
    let no_spaces = |c: Option<char>| c.is_some_and(crate::quality::is_cjk);
    let gap = if repeats || next_gap.contains('\n') {
        next_gap
    } else if rest.starts_with("## ") || rest.starts_with("### ") {
        "\n\n"
    } else if !kept_gap.is_empty() {
        kept_gap
    } else if !next_gap.is_empty() {
        next_gap
    } else if no_spaces(base.chars().next_back()) || no_spaces(rest.chars().next()) {
        ""
    } else {
        " "
    };
    format!("{base}{gap}{rest}")
}

/// How many bytes at the start of `next` only repeat the end of `kept`. Spaces may differ.
fn repeated(kept: &str, next: &str) -> usize {
    let mut tail: Vec<(usize, char)> = solid(kept).rev().take(MAX_OVERLAP).collect();
    tail.reverse();
    let head: Vec<(usize, char)> = solid(next).take(MAX_OVERLAP).collect();
    for n in (2..=tail.len().min(head.len())).rev() {
        let same = &tail[tail.len() - n..];
        if !same.iter().zip(&head).all(|(a, b)| a.1 == b.1) {
            continue;
        }
        let (at, last) = head[n - 1];
        let end = at + last.len_utf8();
        // `the` at the end and `then` at the start are two words.
        let goes_on = next[end..].chars().next().is_some_and(|c| {
            c.is_alphanumeric() && last.is_alphanumeric() && !crate::quality::is_cjk(c)
        });
        let starts_word = kept[..same[0].0]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        // Table rows often begin alike, and short numbers repeat by chance.
        let telling = same[0].1 == '#'
            || same.iter().any(|(_, c)| c.is_alphabetic()) && !same.iter().any(|(_, c)| *c == '|');
        if !goes_on && (n >= LONG_OVERLAP || starts_word && telling) {
            return end;
        }
    }
    0
}

/// Parts of an agent's draft that stopped at the output limit and were not written again.
#[derive(Clone, Default)]
pub(crate) struct OpenParts {
    parts: Vec<String>,
    lost_call: bool,
}

impl OpenParts {
    /// Starts from what an earlier run on the same draft left open.
    pub(crate) fn load(layout: &JobLayout, has_draft: bool) -> Self {
        Self {
            parts: if has_draft {
                unfinished_parts(layout)
            } else {
                Vec::new()
            },
            lost_call: false,
        }
    }

    /// Records a section that was just written.
    pub(crate) fn wrote(&mut self, heading: &str, cut_off: bool) {
        self.lost_call = false;
        let heading = part_name(heading);
        self.parts.retain(|p| *p != heading);
        if cut_off {
            self.parts.push(heading);
        }
    }

    /// Records a reply that ended before its tool call was complete.
    pub(crate) fn lost(&mut self) {
        self.lost_call = true;
    }

    pub(crate) fn edited(&mut self) {
        self.lost_call = false;
    }

    pub(crate) fn any(&self) -> bool {
        self.lost_call || !self.parts.is_empty()
    }

    /// How many saved sections may lack their end.
    pub(crate) fn cut_short(&self) -> usize {
        self.parts.len()
    }

    /// Whether the section called `heading` may lack its end.
    pub(crate) fn names(&self, heading: &str) -> bool {
        self.parts.contains(&part_name(heading))
    }

    /// Goes back to the parts that were open in an earlier draft.
    pub(crate) fn restore(&mut self, earlier: Self) {
        self.parts = earlier.parts;
    }

    /// What to tell the agent before it finishes.
    pub(crate) fn request(&self) -> String {
        if self.parts.is_empty() {
            "Your last reply stopped at its output limit before its tool call was complete, so nothing was saved. Send it again with a shorter body, or split it into two sections.".into()
        } else {
            format!(
                "These sections stopped at the output limit and may lack their end: {}. Write each one again in full with write_section, shorter or split in two.",
                self.parts.join("; ")
            )
        }
    }

    /// Saves and returns what is still open, leaving out sections that are no longer in the draft.
    pub(crate) fn save(mut self, layout: &JobLayout, headings: &[String]) -> Vec<String> {
        let headings: Vec<String> = headings.iter().map(|h| part_name(h)).collect();
        self.parts.retain(|p| headings.contains(p));
        if self.lost_call {
            self.parts.push("a section that could not be saved".into());
        }
        set_unfinished(layout, &self.parts);
        self.parts
    }
}

fn part_name(raw: &str) -> String {
    let heading = crate::drafting::clean_display_heading(raw.trim().trim_start_matches('#'));
    let clean = crate::profile::sanitize_header_field(&heading);
    clean.trim().chars().take(120).collect()
}

fn marker(layout: &JobLayout) -> std::path::PathBuf {
    layout.notes_dir().join("unfinished.json")
}

/// Names of the draft's parts that may lack their end. Empty when the draft is complete.
#[must_use]
pub fn unfinished_parts(layout: &JobLayout) -> Vec<String> {
    let Some(val) = fs::read_to_string(marker(layout))
        .ok()
        .and_then(|raw| json::parse(&raw).ok())
    else {
        return Vec::new();
    };
    val.get("parts")
        .and_then(JsonValue::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(JsonValue::as_str)
        .take(MAX_PARTS)
        .map(part_name)
        .collect()
}

/// Replaces the list of unfinished parts of this draft.
pub(crate) fn set_unfinished(layout: &JobLayout, parts: &[String]) {
    if parts.is_empty() && !marker(layout).exists() {
        return;
    }
    let _ = fs::create_dir_all(layout.notes_dir());
    let list = parts
        .iter()
        .take(MAX_PARTS)
        .map(|p| JsonValue::string(part_name(p)))
        .collect();
    let doc = JsonValue::Object(vec![("parts".into(), JsonValue::Array(list))]);
    let _ = write_atomic(&marker(layout), doc.to_pretty_string().as_bytes());
}

/// Start of the line that marks a deliverable as unfinished.
pub(crate) const NOTE_START: &str = "> **Unfinished draft.**";

/// The line for the learner, or `None` when the draft is complete.
pub(crate) fn note(layout: &JobLayout) -> Option<String> {
    let parts = unfinished_parts(layout);
    (!parts.is_empty()).then(|| {
        format!(
            "{NOTE_START} The model reached its output limit, so text is missing. Cut short: {}. Write the rest yourself, or run the assignment again with a larger context window (`--num-ctx`) or without hidden thinking (`--think off`).",
            parts.join("; ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{draft_room, join, without_partial_word};

    #[test]
    fn a_continuation_joins_without_gaps_or_repeats() {
        for (cut, next, wanted) in [
            // A half number is written again.
            ("Il reste $0,04", "$0,0494$ mol.", "Il reste $0,0494$ mol."),
            (
                "## 3. A\n\nFin.\n\n## 4.",
                "## 4. Bilan\n\nOui.",
                "## 3. A\n\nFin.\n\n## 4. Bilan\n\nOui.",
            ),
            (
                "The mass of the metal is then",
                "of the metal is then 2 g.",
                "The mass of the metal is then 2 g.",
            ),
            (
                "The mass of the metal is ab",
                "metal is about 2 g.",
                "The mass of the metal is about 2 g.",
            ),
            (
                "He stood in the ol",
                "then old hall.",
                "He stood in the then old hall.",
            ),
            (
                "It fell.\n\nNe",
                "Next, it rose.",
                "It fell.\n\nNext, it rose.",
            ),
            (
                "It fell, he sai",
                "## Results\n\nFour.",
                "It fell, he\n\n## Results\n\nFour.",
            ),
            (
                "| a | b |\n|---|---|\n| 3 | 4 |\n| 3",
                "| 3 | 5 |",
                "| a | b |\n|---|---|\n| 3 | 4 |\n| 3 | 5 |",
            ),
            (
                "\u{6771}\u{4eac}\u{306f}\u{65e5}\u{672c}",
                "\u{306e}\u{9996}\u{90fd}\u{3002}",
                "\u{6771}\u{4eac}\u{306f}\u{65e5}\u{672c}\u{306e}\u{9996}\u{90fd}\u{3002}",
            ),
        ] {
            assert_eq!(join(without_partial_word(cut), next, true), wanted);
        }
    }

    #[test]
    fn an_answer_written_again_replaces_the_first() {
        let first =
            "Trains save energy because one train replaces hundreds of cars on the road, and";
        let again = format!("{first} they run on electricity.");
        assert_eq!(join(without_partial_word(first), &again, true), again);
        assert!(join(first, &first[..70], false).len() >= first.len());
    }

    #[test]
    fn room_follows_the_length_asked_for() {
        assert_eq!(draft_room(None), 4_000);
        assert_eq!(draft_room(Some(50)), 600);
        assert_eq!(draft_room(Some(1_000)), 4_300);
        assert_eq!(draft_room(Some(u64::MAX)), 8_000);
    }
}
