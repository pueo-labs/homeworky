//! Pictures for homework, drawn by our own code from a small checked JSON spec.
//!
//! A writer, a person or a model, states the data. This module validates it, solves the geometry
//! and draws the SVG, so the picture always matches the numbers. A figure that cannot exist or
//! cannot be read is refused with a reason. `docs/figures.md` documents the spec.
//!
//! Guarantees for every figure returned by [`render`]:
//! - A title, and alt text written from the data.
//! - No overlapping or clipped labels, by a conservative estimate of text size.
//! - All text escaped; no scripts, links, styles or references to anything outside the file.

// Coordinates are floating point and short geometric names read better here than long ones.
#![allow(
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    clippy::similar_names
)]

mod blocks;
mod canvas;
mod charts;
mod claims;
pub mod cli;
mod counting;
mod diagram;
mod expr;
mod fences;
mod geometry;
mod number;
mod number_line;
mod plane;
mod plot;
mod requests;
mod spec;

pub use blocks::{
    DrawnFigure, FigureProblem, RenderedBlocks, blocks_not_saved, check_blocks, keep_blocks_note,
    keeps_figures, prose_only, render_blocks, same_blocks, write_figures, writer_note,
};

use crate::json;
use canvas::Canvas;
use spec::Fields;

/// Largest spec accepted, in bytes.
pub const MAX_SPEC_BYTES: usize = 64 * 1024;

const MAX_ALT_CHARS: usize = 1_500;

/// A finished figure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Figure {
    /// Kind named by the spec, such as `number_line`.
    pub kind: &'static str,
    /// Title shown above the drawing.
    pub title: String,
    /// Description that states the data, for readers who cannot see the drawing.
    pub alt: String,
    /// The SVG document.
    pub svg: String,
    /// How far down the title reaches, in SVG units. The drawing itself is below.
    pub content_top: u32,
}

/// What a kind draws: the canvas, where its content ends, and the alt text.
struct Drawn {
    canvas: Canvas,
    bottom: f64,
    alt: String,
}

type DrawFn = fn(&json::JsonValue, &str) -> Result<Drawn, String>;

/// One kind of figure: its name, a working example, and how to draw it.
struct Kind {
    name: &'static str,
    example: &'static str,
    draw: DrawFn,
}

/// Every kind, youngest grades first. Each example is a complete, valid spec.
const KINDS: [Kind; 17] = [
    Kind {
        name: "objects",
        example: r#"{"kind":"objects","title":"3 + 2 apples","groups":[{"count":3,"label":"red apples","shape":"apple"},{"count":2,"label":"green apples","shape":"apple"}],"operator":"+"}"#,
        draw: counting::objects,
    },
    Kind {
        name: "ten_frame",
        example: r#"{"kind":"ten_frame","title":"8 and 5 more","counts":[8,5]}"#,
        draw: counting::ten_frame,
    },
    Kind {
        name: "number_line",
        example: r#"{"kind":"number_line","title":"3 + 4 = 7","min":0,"max":10,"step":1,"jumps":[{"from":3,"to":7}],"points":[{"value":7,"label":"7"}]}"#,
        draw: number_line::draw,
    },
    Kind {
        name: "fractions",
        example: r#"{"kind":"fractions","title":"Compare 1/2 and 3/4","style":"bar","items":["1/2","3/4"]}"#,
        draw: counting::fractions,
    },
    Kind {
        name: "bar_chart",
        example: r#"{"kind":"bar_chart","title":"Favorite pets","x_label":"Pet","y_label":"Students","categories":["Dog","Cat","Fish"],"values":[9,7,3]}"#,
        draw: charts::bar,
    },
    Kind {
        name: "line_chart",
        example: r#"{"kind":"line_chart","title":"Plant height","x_label":"Day","y_label":"Height (cm)","points":[[0,2],[3,3.5],[6,5]]}"#,
        draw: charts::line,
    },
    Kind {
        name: "scatter",
        example: r#"{"kind":"scatter","title":"Study time and score","x_label":"Hours","y_label":"Score (%)","points":[[1,62],[2,70],[4,81]],"fit":"linear"}"#,
        draw: charts::scatter,
    },
    Kind {
        name: "histogram",
        example: r#"{"kind":"histogram","title":"Heights","x_label":"Height (cm)","data":[150,152,158,161,163,170],"bin_width":5}"#,
        draw: charts::histogram,
    },
    Kind {
        name: "plane",
        example: r#"{"kind":"plane","title":"A parabola and a line","x":[-5,5],"y":[-6,6],"functions":[{"expr":"x^2 - 4"}],"lines":[{"slope":1,"intercept":2}],"points":[{"at":[3,5],"label":"A"}]}"#,
        draw: plane::draw,
    },
    Kind {
        name: "triangle",
        example: r#"{"kind":"triangle","title":"Triangle ABC","a":5,"b":6,"C":50,"unit":"cm"}"#,
        draw: geometry::triangle,
    },
    Kind {
        name: "right_triangle",
        example: r#"{"kind":"right_triangle","title":"Find x","a":3,"b":4,"unit":"cm","labels":{"c":"x"}}"#,
        draw: geometry::right_triangle,
    },
    Kind {
        name: "rectangle",
        example: r#"{"kind":"rectangle","title":"Garden","width":8,"height":5,"unit":"m"}"#,
        draw: geometry::rectangle,
    },
    Kind {
        name: "circle",
        example: r#"{"kind":"circle","title":"Circle","radius":4,"unit":"cm"}"#,
        draw: geometry::circle,
    },
    Kind {
        name: "angles",
        example: r#"{"kind":"angles","title":"Angles on a line","angles":[{"degrees":130},{"degrees":50,"label":"x"}]}"#,
        draw: geometry::angles,
    },
    Kind {
        name: "cycle",
        example: r#"{"kind":"cycle","title":"The water cycle","steps":["Evaporation","Condensation","Precipitation","Collection"]}"#,
        draw: diagram::cycle,
    },
    Kind {
        name: "chain",
        example: r#"{"kind":"chain","title":"A food chain","steps":["Grass","Grasshopper","Frog","Snake"],"arrows_mean":"is eaten by"}"#,
        draw: diagram::chain,
    },
    Kind {
        name: "timeline",
        example: r#"{"kind":"timeline","title":"Early flight","events":[{"when":"1903-12-17","label":"First powered flight"},{"when":1927,"label":"Solo flight across the Atlantic"}]}"#,
        draw: diagram::timeline,
    },
];

/// Names of every figure kind, youngest grades first.
pub fn kind_names() -> impl Iterator<Item = &'static str> {
    KINDS.iter().map(|k| k.name)
}

/// A complete, valid example spec for `kind`.
#[must_use]
pub fn example(kind: &str) -> Option<&'static str> {
    KINDS.iter().find(|k| k.name == kind).map(|k| k.example)
}

/// Draws the figure described by `spec`.
///
/// # Errors
///
/// Returns a plain reason when the spec is not valid, when the figure cannot exist (a triangle
/// with sides 1, 2 and 10), or when its labels cannot be shown without overlapping.
pub fn render(spec: &str) -> Result<Figure, String> {
    if spec.len() > MAX_SPEC_BYTES {
        return Err(format!("the spec is larger than {MAX_SPEC_BYTES} bytes"));
    }
    let value = json::parse(spec.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    if value.as_object().is_none() {
        return Err("the spec must be a JSON object".into());
    }
    let named = spec::clean(value.get_str("kind").unwrap_or_default());
    let kind = KINDS.iter().find(|k| k.name == named).ok_or_else(|| {
        let shown: String = named.chars().take(40).collect();
        let list = kind_names().collect::<Vec<_>>().join(", ");
        if shown.is_empty() {
            format!("\"kind\" is missing; the kinds are: {list}")
        } else {
            format!("there is no kind \"{shown}\"; the kinds are: {list}")
        }
    })?;
    let title = value
        .get("title")
        .map_or(Ok(String::new()), |t| spec::label(t, "\"title\""))?;
    if title.is_empty() {
        return Err("\"title\" is missing; every figure needs one".into());
    }
    let drawn = (kind.draw)(&value, &title)?;
    // Small and positive: a title has a few lines at most.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let content_top = Canvas::new(&title).top as u32;
    let mut alt = format!("{title}. {}", drawn.alt);
    if alt.chars().count() > MAX_ALT_CHARS {
        alt = alt.chars().take(MAX_ALT_CHARS - 40).collect();
        alt.push_str("... (shortened; the spec has all values)");
    }
    let svg = drawn.canvas.finish(drawn.bottom, &alt)?;
    Ok(Figure {
        kind: kind.name,
        title,
        alt,
        svg,
        content_top,
    })
}

/// Reads the top-level object of a spec with the shared fields plus `extra`.
fn top<'a>(value: &'a json::JsonValue, extra: &[&str]) -> Result<Fields<'a>, String> {
    let mut allowed = vec!["kind", "title"];
    allowed.extend_from_slice(extra);
    Fields::new(value, "the spec", &allowed)
}

/// Joins words as `a, b and c`.
fn join_words(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_draws_its_example() {
        for kind in &KINDS {
            let fig = render(kind.example).unwrap_or_else(|e| panic!("{}: {e}", kind.name));
            assert_eq!(fig.kind, kind.name);
            assert!(fig.svg.starts_with("<svg ") && fig.svg.ends_with("</svg>\n"));
            assert!(fig.alt.len() > fig.title.len() + 10, "{}", fig.alt);
        }
    }

    #[test]
    fn a_missing_title_kind_or_bad_json_is_refused_with_a_reason() {
        for (spec, want) in [
            ("{\"kind\":\"circle\",\"radius\":1}", "title"),
            ("{\"title\":\"x\"}", "kind"),
            ("{\"kind\":\"pie3d\",\"title\":\"x\"}", "pie3d"),
            ("[1]", "object"),
            ("{", "JSON"),
            (
                "{\"kind\":\"circle\",\"title\":\"x\",\"radius\":1,\"colour\":1}",
                "colour",
            ),
        ] {
            let err = render(spec).unwrap_err();
            assert!(err.contains(want), "{spec}: {err}");
        }
        assert!(render(&" ".repeat(MAX_SPEC_BYTES + 1)).is_err());
    }
}
