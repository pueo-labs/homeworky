//! Fenced `figure` blocks in a draft: finding them, drawing them at delivery, and telling a
//! writer about them.

use std::borrow::Cow;
use std::io;
use std::path::Path;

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
    /// Figures that were drawn.
    pub drawn: Vec<DrawnFigure>,
    /// Blocks that were not.
    pub problems: Vec<FigureProblem>,
}

enum Piece<'a> {
    Line(&'a str),
    Block(String),
}

/// Splits a draft into lines and figure blocks. Other fenced code is passed through untouched,
/// so an example of a block inside a longer fence is not drawn.
fn pieces(markdown: &str) -> Vec<Piece<'_>> {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut out = Vec::new();
    let mut code: Option<(char, usize)> = None;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let fence = fence(line);
        if let Some((mark, size)) = code {
            if fence.is_some_and(|(m, n, info)| m == mark && n >= size && info.is_empty()) {
                code = None;
            }
        } else if let Some((mark, size, info)) = fence {
            if info
                .split_whitespace()
                .next()
                .is_some_and(|w| w.eq_ignore_ascii_case("figure"))
            {
                let end = block_end(&lines, i + 1, mark, size);
                out.push(Piece::Block(lines[i + 1..end.0].join("\n")));
                i = end.1;
                continue;
            }
            code = Some((mark, size));
        }
        out.push(Piece::Line(line));
        i += 1;
    }
    out
}

/// Fence character, length and info string when `line` is a code fence.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let text = line.trim();
    let mark = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let size = text.chars().take_while(|c| *c == mark).count();
    (size >= 3).then(|| (mark, size, text[size..].trim()))
}

/// Where a block's content ends and where the text after it starts. A fence that is never closed
/// ends at the first blank line, so it cannot swallow the rest of the draft.
fn block_end(lines: &[&str], start: usize, mark: char, size: usize) -> (usize, usize) {
    for (i, line) in lines.iter().enumerate().skip(start) {
        if let Some((m, n, info)) = fence(line) {
            if m == mark && n >= size && info.is_empty() {
                return (i, i + 1);
            }
            break;
        }
    }
    let end = (start..lines.len())
        .find(|&i| lines[i].trim().is_empty() || fence(lines[i]).is_some())
        .unwrap_or(lines.len());
    (end, end)
}

/// Draws every figure block in `markdown` and puts an image line in its place.
///
/// A block that cannot be drawn becomes a short visible line, and is listed in `problems`.
#[must_use]
pub fn render_blocks(markdown: &str) -> RenderedBlocks {
    let mut out = RenderedBlocks::default();
    let mut lines: Vec<String> = Vec::new();
    let mut number = 0;
    for piece in pieces(markdown) {
        let spec = match piece {
            Piece::Line(line) => {
                lines.push(line.to_owned());
                continue;
            }
            Piece::Block(spec) => spec,
        };
        number += 1;
        let name = format!("figure-{number}");
        let result = if number > MAX_FIGURES {
            Err(format!("a draft can hold at most {MAX_FIGURES} figures"))
        } else {
            render(&spec)
        };
        // Blank lines around the image keep it a paragraph of its own.
        if lines.last().is_some_and(|l| !l.trim().is_empty()) {
            lines.push(String::new());
        }
        match result {
            Ok(fig) => {
                lines.push(format!("![{}](figures/{name}.svg)", image_text(&fig.alt)));
                out.drawn.push(DrawnFigure {
                    name,
                    title: fig.title,
                    svg: fig.svg,
                    spec,
                });
            }
            Err(reason) => {
                lines.push(format!(
                    "_Figure {number} could not be drawn. See handoff.md for the reason._"
                ));
                out.problems.push(FigureProblem { name, reason, spec });
            }
        }
        lines.push(String::new());
    }
    out.markdown = lines.join("\n");
    if markdown.ends_with('\n') && !out.markdown.ends_with('\n') {
        out.markdown.push('\n');
    }
    out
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
    let kept: Vec<&str> = pieces(text)
        .into_iter()
        .filter_map(|p| match p {
            Piece::Line(l) if !(l.starts_with("![") && l.contains("](figures/figure-")) => Some(l),
            _ => None,
        })
        .collect();
    Cow::Owned(kept.join("\n"))
}

fn block_specs(text: &str) -> Vec<String> {
    if !may_have_blocks(text) {
        return Vec::new();
    }
    pieces(text)
        .into_iter()
        .filter_map(|p| match p {
            Piece::Block(spec) => Some(spec.trim().to_owned()),
            Piece::Line(_) => None,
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

/// Words that ask for one kind of figure, matched as whole words in the folded assignment.
const TRIGGERS: [(&str, &[&str]); 14] = [
    (
        "number_line",
        &[
            "number line",
            "recta numerica",
            "droite graduee",
            "zahlenstrahl",
            "zahlengerade",
        ],
    ),
    ("ten_frame", &["ten frame", "ten frames", "tens frame"]),
    (
        "fractions",
        &[
            "fraction bar",
            "fraction bars",
            "fraction circle",
            "fraction circles",
            "fraction model",
            "shade the fraction",
        ],
    ),
    (
        "bar_chart",
        &[
            "bar graph",
            "bar chart",
            "bar diagram",
            "grafico de barras",
            "diagramme en barres",
            "diagramme en batons",
            "balkendiagramm",
            "saulendiagramm",
        ],
    ),
    (
        "histogram",
        &["histogram", "histograma", "histogramme", "histogramm"],
    ),
    (
        "scatter",
        &[
            "scatter plot",
            "scatterplot",
            "scatter graph",
            "scatter diagram",
            "line of best fit",
            "nuage de points",
        ],
    ),
    (
        "line_chart",
        &[
            "line graph",
            "line chart",
            "graph the data",
            "plot the data",
            "graph your data",
            "plot your data",
            "graph your results",
            "graph the results",
        ],
    ),
    (
        "plane",
        &[
            "coordinate plane",
            "coordinate grid",
            "graph the function",
            "graph the equation",
            "graph the line",
            "graph each",
            "graph the system",
            "graph the inequality",
            "plot the points",
            "plot the point",
            "plot the function",
            "sketch the graph",
            "sketch the curve",
            "graph of",
            "graph y",
            "graph f",
            "representar graficamente",
            "representacion grafica",
            "tracer la courbe",
            "courbe representative",
            "funktionsgraph",
        ],
    ),
    (
        "right_triangle",
        &["right triangle", "pythagorean", "pythagoras"],
    ),
    (
        "cycle",
        &[
            "cycle diagram",
            "life cycle",
            "water cycle",
            "rock cycle",
            "carbon cycle",
            "nitrogen cycle",
            "cell cycle",
        ],
    ),
    (
        "chain",
        &[
            "food chain",
            "flow chart",
            "flowchart",
            "flow diagram",
            "process diagram",
        ],
    ),
    (
        "timeline",
        &[
            "timeline",
            "time line",
            "linea del tiempo",
            "frise chronologique",
            "zeitstrahl",
            "zeitleiste",
        ],
    ),
    (
        "objects",
        &[
            "draw a picture to show",
            "draw pictures to show",
            "draw circles",
            "draw dots",
            "draw counters",
        ],
    ),
    (
        "triangle",
        &[
            "draw a triangle",
            "draw the triangle",
            "draw triangle",
            "sketch the triangle",
            "construct a triangle",
        ],
    ),
];

/// General words that ask for a drawing of some kind.
const GENERAL: [&str; 32] = [
    "draw",
    "sketch",
    "diagram",
    "diagrams",
    "graph",
    "graphs",
    "chart",
    "charts",
    "illustrate",
    "make a picture",
    "dibuja",
    "dibujar",
    "diagrama",
    "grafica",
    "grafico",
    "dessine",
    "dessiner",
    "schema",
    "graphique",
    "zeichne",
    "zeichnen",
    "diagramm",
    "skizze",
    "skizziere",
    "\u{56f3}\u{3092}",
    "\u{30b0}\u{30e9}\u{30d5}",
    "\u{63cf}\u{304d}\u{306a}\u{3055}\u{3044}",
    "\u{6570}\u{76f4}\u{7dda}",
    "\u{adf8}\u{b798}\u{d504}",
    "\u{adf8}\u{b9ac}",
    "\u{753b}\u{56fe}",
    "\u{56fe}\u{8868}",
];

/// Phrases that use those words without asking for a drawing.
const NOT_DRAWING: [&str; 16] = [
    "draw conclusions",
    "draw a conclusion",
    "draw on evidence",
    "draw on",
    "draw upon",
    "draw from",
    "draw evidence",
    "draw inferences",
    "draw an inference",
    "draw connections",
    "draw a comparison",
    "draw attention",
    "graph theory",
    "graph algorithm",
    "graph traversal",
    "single paragraph graph",
];

/// Lowercases, drops accents and turns everything but letters and digits into single spaces.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            '\u{e0}'..='\u{e5}' => 'a',
            '\u{e7}' => 'c',
            '\u{e8}'..='\u{eb}' => 'e',
            '\u{ec}'..='\u{ef}' => 'i',
            '\u{f1}' => 'n',
            '\u{f2}'..='\u{f6}' => 'o',
            '\u{f9}'..='\u{fc}' => 'u',
            // Combining accents after a plain letter.
            '\u{300}'..='\u{36f}' => continue,
            c => c,
        };
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

fn has_phrase(folded: &str, phrase: &str) -> bool {
    if phrase.is_ascii() {
        folded.contains(&format!(" {phrase} "))
    } else {
        // Scripts without spaces.
        folded.contains(phrase)
    }
}

/// Short instructions for a writer when `assignment` asks for a graph, diagram or drawing.
///
/// Returns `None` otherwise, so other prompts stay the size they were. At most three examples
/// are included, chosen by what the assignment names.
#[must_use]
pub fn writer_note(assignment: &str) -> Option<String> {
    let mut folded = fold(assignment);
    for phrase in NOT_DRAWING {
        folded = folded.replace(&format!(" {phrase} "), " ");
    }
    let mut kinds: Vec<&str> = TRIGGERS
        .iter()
        .filter(|(_, words)| words.iter().any(|w| has_phrase(&folded, w)))
        .map(|(kind, _)| *kind)
        .collect();
    let general = GENERAL.iter().any(|w| has_phrase(&folded, w));
    // A topic such as the water cycle or a right triangle is not a request for a picture.
    let only_topics = kinds
        .iter()
        .all(|k| matches!(*k, "cycle" | "right_triangle"));
    if only_topics && !general {
        return None;
    }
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
