//! Fenced `figure` blocks in a draft: finding them, drawing them at delivery, and telling a
//! writer about them.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::io;
use std::path::Path;

use super::fences::{Piece, split};
use super::requests::{asks_for_drawing, kinds_named};
use super::{example, render};
use crate::paths::write_atomic;

/// Most figures drawn for one draft.
const MAX_FIGURES: usize = 24;

/// A figure drawn from a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawnFigure {
    /// File stem, such as `figure-1`.
    pub name: String,
    /// Figure title.
    pub title: String,
    /// The SVG document.
    pub svg: String,
    /// The spec it was drawn from.
    pub spec: String,
}

/// A block that could not be drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FigureProblem {
    /// File stem the figure would have had.
    pub name: String,
    /// Why it was refused.
    pub reason: String,
    /// The spec as written.
    pub spec: String,
}

/// A draft with its figure blocks replaced.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderedBlocks {
    /// The draft, with an image line where each block was.
    pub markdown: String,
    /// Blocks that were left alone because they stand inside other code.
    pub left_as_text: usize,
    /// Set when the figures could not be written to disk.
    pub unsaved: bool,
    /// Figures that were drawn.
    pub drawn: Vec<DrawnFigure>,
    /// Blocks that were not.
    pub problems: Vec<FigureProblem>,
}

/// Draws every figure block in `markdown` and puts an image line in its place.
///
/// A block that cannot be drawn becomes a short visible line, and is listed in `problems`. Text
/// that stands inside a block stays in the draft. A draft without blocks is returned unchanged.
#[must_use]
pub fn render_blocks(markdown: &str) -> RenderedBlocks {
    replace_blocks(markdown, render)
}

/// Like [`render_blocks`], for when the figures cannot be saved: every block becomes the visible
/// line, with `reason` as its problem unless the block is wrong in itself.
#[must_use]
pub fn blocks_not_saved(markdown: &str, reason: &str) -> RenderedBlocks {
    let mut out = replace_blocks(markdown, |spec| {
        render(spec).and_then(|_| Err(reason.to_owned()))
    });
    out.unsaved = true;
    out
}

fn replace_blocks(
    markdown: &str,
    draw: impl Fn(&str) -> Result<super::Figure, String>,
) -> RenderedBlocks {
    let mut out = RenderedBlocks::default();
    if !may_have_blocks(markdown) {
        markdown.clone_into(&mut out.markdown);
        return out;
    }
    let pieces = split(markdown);
    out.left_as_text = pieces.left_as_text;
    let line_end = if markdown.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut text = String::with_capacity(markdown.len());
    let mut number = 0;
    // Quote mark of the image just written, while it still needs a blank line after it.
    let mut after_image: Option<&str> = None;
    for piece in pieces.list {
        let (spec, quote) = match piece {
            Piece::Text(line) => {
                if let Some(quote) = after_image.take()
                    && !is_blank(&line)
                {
                    text.push_str(quote.trim_end());
                    text.push_str(line_end);
                }
                match line {
                    Cow::Borrowed(l) => text.push_str(l),
                    Cow::Owned(l) => {
                        text.push_str(l.trim_end_matches('\n'));
                        text.push_str(line_end);
                    }
                }
                continue;
            }
            Piece::Block { spec, quote } => (spec, quote),
        };
        number += 1;
        let name = format!("figure-{number}");
        let result = if number > MAX_FIGURES {
            Err(format!("a draft can hold at most {MAX_FIGURES} figures"))
        } else {
            draw(&spec)
        };
        // Blank lines around the image keep it a paragraph of its own.
        if !text.is_empty() && !text.ends_with('\n') {
            text.push_str(line_end);
        }
        if text.lines().next_back().is_some_and(|l| !is_blank(l)) {
            text.push_str(quote.trim_end());
            text.push_str(line_end);
        }
        text.push_str(quote);
        match result {
            Ok(fig) => {
                let _ = write!(text, "![{}](figures/{name}.svg)", image_text(&fig.alt));
                out.drawn.push(DrawnFigure {
                    name,
                    title: fig.title,
                    svg: fig.svg,
                    spec,
                });
            }
            Err(reason) => {
                let _ = write!(
                    text,
                    "_Figure {number} could not be drawn. See handoff.md for the reason._"
                );
                out.problems.push(FigureProblem { name, reason, spec });
            }
        }
        text.push_str(line_end);
        after_image = Some(quote);
    }
    out.markdown = text;
    out
}

/// Whether a line holds nothing, apart from quote marks.
fn is_blank(line: &str) -> bool {
    line.chars().all(|c| c.is_whitespace() || c == '>')
}

/// Escapes alt text for the brackets of a Markdown image.
fn image_text(alt: &str) -> String {
    let mut out = String::with_capacity(alt.len());
    for c in alt.chars() {
        match c {
            '[' => out.push('('),
            ']' => out.push(')'),
            '<' | '>' | '\\' | '`' | '*' | '_' | '|' | '$' | '&' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

/// Writes figures, and the spec of each, to `dir`. Specs of blocks that failed are written too,
/// so they can be corrected and drawn with `homeworky figure`.
///
/// # Errors
///
/// Returns an error when `dir` is a link or a file, or when a file cannot be written.
pub fn write_figures(dir: &Path, rendered: &RenderedBlocks) -> io::Result<()> {
    if rendered.drawn.is_empty() && rendered.problems.is_empty() {
        return Ok(());
    }
    if let Ok(meta) = std::fs::symlink_metadata(dir)
        && !meta.is_dir()
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the figures folder is not a plain folder",
        ));
    }
    std::fs::create_dir_all(dir)?;
    for fig in &rendered.drawn {
        write_atomic(&dir.join(format!("{}.svg", fig.name)), fig.svg.as_bytes())?;
        write_atomic(&dir.join(format!("{}.json", fig.name)), fig.spec.as_bytes())?;
    }
    for problem in &rendered.problems {
        write_atomic(
            &dir.join(format!("{}.json", problem.name)),
            problem.spec.as_bytes(),
        )?;
        // A drawing left by an earlier run must not pass for this one.
        match std::fs::remove_file(dir.join(format!("{}.svg", problem.name))) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// Reasons for every block in `markdown` that cannot be drawn.
#[must_use]
pub fn check_blocks(markdown: &str) -> Vec<String> {
    if !may_have_blocks(markdown) {
        return Vec::new();
    }
    render_blocks(markdown)
        .problems
        .into_iter()
        .map(|p| format!("{}: {}", p.name, p.reason))
        .collect()
}

fn may_have_blocks(text: &str) -> bool {
    text.to_ascii_lowercase().contains("figure")
}

/// The text without figure blocks and figure image lines, for counting words.
#[must_use]
pub fn prose_only(text: &str) -> Cow<'_, str> {
    let has_block = text.contains("```") || text.contains("~~~");
    let has_image = text.contains("](figures/figure-");
    if !may_have_blocks(text) || !(has_block || has_image) {
        return Cow::Borrowed(text);
    }
    let mut kept = String::with_capacity(text.len());
    for piece in split(text).list {
        if let Piece::Text(l) = piece
            && !(l.starts_with("![") && l.contains("](figures/figure-"))
        {
            kept.push_str(&l);
        }
    }
    Cow::Owned(kept)
}

fn block_specs(text: &str) -> Vec<String> {
    if !may_have_blocks(text) {
        return Vec::new();
    }
    split(text)
        .list
        .into_iter()
        .filter_map(|p| match p {
            Piece::Block { spec, .. } => Some(spec.trim().to_owned()),
            Piece::Text(_) => None,
        })
        .collect()
}

/// Whether both texts hold the same figure blocks in the same order.
#[must_use]
pub fn same_blocks(before: &str, after: &str) -> bool {
    block_specs(before) == block_specs(after)
}

/// Whether a rewrite still has at least as many drawable figures as before.
#[must_use]
pub fn keeps_figures(before: &str, after: &str) -> bool {
    let drawable = |text: &str| {
        block_specs(text)
            .iter()
            .filter(|spec| render(spec).is_ok())
            .count()
    };
    same_blocks(before, after) || drawable(after) >= drawable(before)
}

/// Instruction for a pass that rewrites a draft, when the draft has figure blocks.
#[must_use]
pub fn keep_blocks_note(draft: &str) -> &'static str {
    if block_specs(draft).is_empty() {
        ""
    } else {
        "Copy every ```figure block exactly as it is. "
    }
}

/// Short instructions for a writer when `assignment` asks for a graph, diagram or drawing.
///
/// Returns `None` otherwise, so other prompts stay the size they were. At most three examples
/// are included, chosen by what the assignment names.
#[must_use]
pub fn writer_note(assignment: &str) -> Option<String> {
    let asking = asks_for_drawing(assignment)?;
    let mut kinds = kinds_named(&asking);
    if kinds.is_empty() {
        kinds = vec!["bar_chart", "plane", "chain"];
    }
    kinds.truncate(3);
    let examples: Vec<&str> = kinds.iter().filter_map(|k| example(k)).collect();
    Some(format!(
        "Drawings: where the assignment asks you to draw or graph something, add a fenced code block with the language `figure` holding one JSON object. The app draws it exactly, to scale. Never write SVG or ASCII art. Use only real numbers from the assignment or your worked answer, and keep labels short. Example:\n```figure\n{}\n```\nOther objects that work: {}\nOther kinds: {}.",
        examples[0],
        if examples.len() > 1 {
            examples[1..].join("\n")
        } else {
            example("line_chart").unwrap_or_default().to_owned()
        },
        super::kind_names().collect::<Vec<_>>().join(", "),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{"kind":"circle","title":"A [round] one","radius":4}"#;

    #[test]
    fn blocks_become_images_and_problems_stay_visible() {
        let draft = format!(
            "# Title\n\nBefore.\n```figure\n{GOOD}\n```\nAfter.\n\n```figure\n{{\"kind\":\"triangle\",\"title\":\"x\",\"a\":1,\"b\":2,\"c\":10}}\n```\n"
        );
        let out = render_blocks(&draft);
        assert_eq!((out.drawn.len(), out.problems.len()), (1, 1));
        assert!(
            out.markdown
                .contains("Before.\n\n![A (round) one. Circle with radius labeled 4.](figures/figure-1.svg)\n\nAfter."),
            "{}",
            out.markdown
        );
        assert!(out.markdown.contains("Figure 2 could not be drawn"));
        assert!(!out.markdown.contains("```"));
        assert!(out.problems[0].reason.contains("longer than the longest"));
        assert_eq!(check_blocks(&draft).len(), 1);
    }

    #[test]
    fn other_code_and_plain_text_are_untouched() {
        for text in [
            "No figures here.\n",
            "```python\nprint('figure')\n```\n",
            "````markdown\n```figure\n{}\n```\n````\n",
            "See figure 2.\n\n| a | b |\n|---|---|\n",
        ] {
            let out = render_blocks(text);
            assert_eq!(out.markdown, text);
            assert!(out.drawn.is_empty() && out.problems.is_empty());
        }
    }

    #[test]
    fn an_unclosed_block_does_not_swallow_the_draft() {
        let out = render_blocks(&format!("A\n\n```figure\n{GOOD}\n\nThe rest stays.\n"));
        assert_eq!(out.drawn.len(), 1);
        assert!(out.markdown.contains("The rest stays."));
        // Windows line ends and tilde fences work too.
        let out = render_blocks(&format!("A\r\n~~~ Figure\r\n{GOOD}\r\n~~~\r\nB\r\n"));
        assert_eq!(out.drawn.len(), 1, "{out:?}");
    }

    #[test]
    fn too_many_figures_are_reported() {
        let draft = format!("```figure\n{GOOD}\n```\n").repeat(MAX_FIGURES + 2);
        let out = render_blocks(&draft);
        assert_eq!((out.drawn.len(), out.problems.len()), (MAX_FIGURES, 2));
    }

    #[test]
    fn specs_do_not_count_as_prose() {
        let draft = format!("Two words.\n```figure\n{GOOD}\n```\n");
        assert_eq!(crate::helpers::count_words(&draft), 2);
        assert_eq!(
            crate::helpers::count_words(&render_blocks(&draft).markdown),
            2
        );
        assert_eq!(crate::helpers::count_words("```\nkeep this\n```"), 2);
    }

    #[test]
    fn writers_hear_about_figures_only_when_asked_for_one() {
        for ask in [
            "Draw a number line from 0 to 10.",
            "Make a bar graph of the pets.",
            "Sketch the graph of y = x^2.",
            "Create a timeline of the war.",
            "Draw and label the water cycle.",
            "Dibuja un triangulo.",
            "Trace: dessine un sch\u{e9}ma.",
            "\u{30b0}\u{30e9}\u{30d5}\u{3092}\u{304b}\u{304d}\u{306a}\u{3055}\u{3044}",
        ] {
            assert!(writer_note(ask).is_some(), "{ask}");
        }
        for not in [
            "Write a paragraph about honesty.",
            "Draw conclusions from the evidence and draw on two sources.",
            "Explain the water cycle in three sentences.",
            "Use the Pythagorean theorem to find c.",
            "Figure out the sum.",
            "Describe the plot of the story.",
        ] {
            assert!(writer_note(not).is_none(), "{not}");
        }
        let note = writer_note("Draw a number line from 0 to 10.").unwrap();
        assert!(
            note.contains("\"number_line\"") && note.len() < 1_900,
            "{}",
            note.len()
        );
        // The example a model copies must itself be drawable.
        assert_eq!(render_blocks(&note).drawn.len(), 1);
    }

    #[test]
    fn rewriting_passes_are_told_to_keep_blocks() {
        assert_ne!(keep_blocks_note(&format!("```figure\n{GOOD}\n```")), "");
        assert_eq!(keep_blocks_note("See figure 2."), "");
    }
}
