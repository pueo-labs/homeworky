//! Drawn figures as PNG, and their place in a Word export.
//!
//! `homeworky` writes figures as SVG. Word and many upload forms want PNG, so this module turns
//! an SVG into a PNG with `resvg` and builds the parts a `.docx` needs to show it with alt text.

use std::fmt::Write as _;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use homeworky::paths::write_atomic;
use resvg::{tiny_skia, usvg};

use crate::DocError;

const MAX_SVG_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SIDE: f32 = 6_000.0;
const MAX_PICTURES: usize = 64;
/// English Metric Units per inch, the length unit of Word drawings.
const EMU: f32 = 914_400.0;
/// Private-use character that marks where a picture goes until the document is built.
const MARK: char = '\u{e0f1}';

fn fonts() -> &'static Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        let known = [
            "Arial",
            "Helvetica",
            "Liberation Sans",
            "Noto Sans",
            "DejaVu Sans",
        ];
        let has = |name: &str| {
            db.faces()
                .any(|f| f.families.iter().any(|(family, _)| family == name))
        };
        let family = known
            .iter()
            .find(|name| has(name))
            .map(|name| (*name).to_owned())
            .or_else(|| db.faces().next().map(|f| f.families[0].0.clone()));
        if let Some(family) = family {
            db.set_sans_serif_family(family);
        }
        Arc::new(db)
    })
}

/// Renders an SVG figure to PNG at `scale` pixels per SVG unit. Nothing outside the SVG is read
/// except the fonts of this computer.
///
/// # Errors
///
/// Returns [`DocError`] when the SVG is not valid, is too large, or when this computer has no
/// fonts, because a figure without its labels would be wrong.
pub fn svg_to_png(svg: &str, scale: f32) -> Result<Vec<u8>, DocError> {
    let bad = |e: String| DocError::Format(format!("figure could not be rendered: {e}"));
    if fonts().is_empty() {
        return Err(bad("no fonts are installed for its labels".into()));
    }
    let options = usvg::Options {
        fontdb: Arc::clone(fonts()),
        // Never follow an image reference, in case the file was changed by something else.
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_str(svg, &options).map_err(|e| bad(e.to_string()))?;
    let (width, height) = (tree.size().width() * scale, tree.size().height() * scale);
    if !(1.0..=MAX_SIDE).contains(&width) || !(1.0..=MAX_SIDE).contains(&height) {
        return Err(bad("its size is out of range".into()));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut pixmap = tiny_skia::Pixmap::new(width.ceil() as u32, height.ceil() as u32)
        .ok_or_else(|| bad("its size is out of range".into()))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().map_err(|e| bad(e.to_string()))
}

/// One picture of a Word export.
#[derive(Debug)]
struct Picture {
    png: Vec<u8>,
    alt: String,
}

/// Pictures found in a Markdown document.
#[derive(Debug, Default)]
pub(crate) struct Pictures {
    items: Vec<Picture>,
}

impl Pictures {
    /// Takes figure image lines out of `markdown`, leaving a mark for each picture. A figure that
    /// cannot be rendered is replaced by its alt text, so the reader still gets the data.
    ///
    /// A PNG copy is saved next to each SVG for places that accept no SVG.
    pub(crate) fn take(markdown: &str, folder: Option<&Path>) -> (String, Self) {
        let mut pictures = Self::default();
        let mut out = String::with_capacity(markdown.len());
        for line in markdown.lines() {
            if let Some((alt, name)) = figure_line(line) {
                let png = folder
                    .filter(|_| pictures.items.len() < MAX_PICTURES)
                    .and_then(|f| load(f, name).ok());
                if let Some(png) = png {
                    pictures.items.push(Picture { png, alt });
                    let _ = write!(out, "{MARK}{}{MARK}", pictures.items.len());
                } else {
                    let _ = write!(out, "[Figure, see {name}] {alt}");
                }
            } else {
                out.extend(line.chars().filter(|c| *c != MARK));
            }
            out.push('\n');
        }
        (out, pictures)
    }

    /// Puts the pictures into the finished document XML.
    pub(crate) fn place(&self, mut document: String) -> String {
        for (i, picture) in self.items.iter().enumerate() {
            let n = i + 1;
            let run = format!("<w:r><w:t xml:space=\"preserve\">{MARK}{n}{MARK}</w:t></w:r>");
            document = document.replacen(&run, &picture.drawing(n), 1);
        }
        document
    }

    /// Adds the picture entries to the content type list.
    pub(crate) fn content_types(&self, xml: &str) -> String {
        if self.items.is_empty() {
            return xml.to_owned();
        }
        xml.replacen(
            "</Types>",
            "<Default Extension=\"png\" ContentType=\"image/png\"/></Types>",
            1,
        )
    }

    /// Adds the picture entries to the document relationships.
    pub(crate) fn relationships(&self, xml: &str) -> String {
        let mut entries = String::new();
        for n in 1..=self.items.len() {
            let _ = write!(
                entries,
                "<Relationship Id=\"rIdFigure{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/figure{n}.png\"/>"
            );
        }
        xml.replacen("</Relationships>", &format!("{entries}</Relationships>"), 1)
    }

    /// Archive path and bytes of every picture.
    pub(crate) fn parts(&self) -> impl Iterator<Item = (String, &[u8])> {
        self.items
            .iter()
            .enumerate()
            .map(|(i, p)| (format!("word/media/figure{}.png", i + 1), p.png.as_slice()))
    }
}

impl Picture {
    fn drawing(&self, n: usize) -> String {
        // The PNG header holds the size at fixed places.
        let side = |at: usize| {
            self.png.get(at..at + 4).map_or(1.0, |b| {
                f32::from(u16::from_be_bytes([b[2], b[3]])).max(1.0)
            })
        };
        let (w, h) = (side(16), side(20));
        // As wide as the text, unless that would not fit on the page.
        let width = (6.2f32).min(8.2 * w / h);
        #[allow(clippy::cast_possible_truncation)]
        let (cx, cy) = ((width * EMU) as i64, (width * h / w * EMU) as i64);
        let alt = crate::docx::xml_escape(&self.alt);
        format!(
            "<w:r><w:drawing><wp:inline xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
<wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Figure {n}\" descr=\"{alt}\"/>\
<a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
<pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"figure{n}.png\" descr=\"{alt}\"/><pic:cNvPicPr/></pic:nvPicPr>\
<pic:blipFill><a:blip xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:embed=\"rIdFigure{n}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
<pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
</a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
            id = 100 + n
        )
    }
}

/// Alt text and path when `line` is an image line written by delivery. Any other image is left
/// alone, so a document can never pull in a file of its choosing.
fn figure_line(line: &str) -> Option<(String, &str)> {
    let rest = line.trim().strip_prefix("![")?.strip_suffix(')')?;
    let (alt, name) = rest.rsplit_once("](")?;
    let number = name.strip_prefix("figures/figure-")?.strip_suffix(".svg")?;
    if number.is_empty() || number.len() > 4 || !number.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut plain = String::with_capacity(alt.len());
    let mut chars = alt.chars();
    while let Some(c) = chars.next() {
        plain.extend(if c == '\\' { chars.next() } else { Some(c) });
    }
    Some((plain, name))
}

fn load(folder: &Path, name: &str) -> Result<Vec<u8>, DocError> {
    let path = folder.join(name);
    let is_file = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
    let is_folder = path
        .parent()
        .is_some_and(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()));
    if !is_folder || !is_file(&path) {
        return Err(DocError::Format(format!("{name} is not a plain file")));
    }
    let mut svg = String::new();
    std::fs::File::open(&path)?
        .take(MAX_SVG_BYTES)
        .read_to_string(&mut svg)?;
    let png = svg_to_png(&svg, 2.0)?;
    // The copy is a convenience; the export still works in a folder that cannot be written.
    let _ = write_atomic(&path.with_extension("png"), &png);
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lines_written_by_delivery_are_pictures() {
        let (alt, name) = figure_line("![x \\< 3\\* (a)](figures/figure-2.svg)").unwrap();
        assert_eq!((alt.as_str(), name), ("x < 3* (a)", "figures/figure-2.svg"));
        for line in [
            "![x](figures/../../secret.svg)",
            "![x](/etc/passwd)",
            "![x](https://example.com/figures/figure-1.svg)",
            "![x](figures/figure-.svg)",
            "text ![x](figures/figure-1.svg)",
        ] {
            assert!(figure_line(line).is_none(), "{line}");
        }
    }

    #[test]
    fn a_missing_figure_leaves_its_alt_text() {
        let (text, pictures) =
            Pictures::take("A\n![Bar chart. Dog: 9.](figures/figure-1.svg)\n", None);
        assert!(text.contains("Bar chart. Dog: 9.") && !text.contains("!["));
        assert!(pictures.items.is_empty());
    }

    #[test]
    fn broken_or_oversized_svg_is_an_error() {
        assert!(svg_to_png("<svg", 1.0).is_err());
        let huge = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"99999\" height=\"9\"/>";
        assert!(svg_to_png(huge, 1.0).is_err());
    }
}
