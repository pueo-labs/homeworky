//! Figures drawn by the core render to PNG and appear in the Word export.

use std::fs;
use std::io::Read;

use homeworky::figures::{example, kind_names, render, render_blocks, write_figures};
use homeworky_docs::docx::export_markdown_to_docx;
use homeworky_docs::picture::svg_to_png;

/// Width and height from a PNG header.
fn png_size(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let at = |i: usize| u32::from_be_bytes(png[i..i + 4].try_into().unwrap());
    (at(16), at(20))
}

#[test]
fn every_kind_of_figure_renders_to_png() {
    for kind in kind_names() {
        let figure = render(example(kind).unwrap()).unwrap();
        let png = match svg_to_png(&figure.svg, 0.5) {
            Ok(png) => png,
            // A computer without fonts is told so instead of getting a figure without labels.
            Err(e) if e.to_string().contains("no fonts") => return,
            Err(e) => panic!("{kind}: {e}"),
        };
        let (width, height) = png_size(&png);
        assert_eq!(width, 360, "{kind}");
        assert!(height > 50 && png.len() > 1_000, "{kind}: {}", png.len());
    }
}

#[test]
fn word_export_holds_the_picture_and_its_alt_text() {
    let dir = std::env::temp_dir().join(format!("homeworky-figdocx-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let draft = format!(
        "# Pets\n\nHere is the **graph**.\n\n```figure\n{}\n```\n\nThe end.\n",
        example("bar_chart").unwrap()
    );
    let rendered = render_blocks(&draft);
    write_figures(&dir.join("figures"), &rendered).unwrap();
    let out = dir.join("pets.docx");
    export_markdown_to_docx(&rendered.markdown, "Pets", &out).unwrap();

    let mut zip = zip::ZipArchive::new(fs::File::open(&out).unwrap()).unwrap();
    let mut part = |name: &str| {
        let mut bytes = Vec::new();
        zip.by_name(name)
            .map(|mut f| f.read_to_end(&mut bytes).unwrap())
            .ok()?;
        Some(bytes)
    };
    let document = String::from_utf8(part("word/document.xml").unwrap()).unwrap();
    assert!(document.contains("Dog: 9; Cat: 7; Fish: 3"), "{document}");
    assert!(!document.contains("!["));
    if let Some(png) = part("word/media/figure1.png") {
        assert_eq!(png_size(&png).0, 1440);
        assert!(document.contains("r:embed=\"rIdFigure1\"") && document.contains("descr=\""));
        let rels = String::from_utf8(part("word/_rels/document.xml.rels").unwrap()).unwrap();
        assert!(rels.contains("media/figure1.png"));
        let types = String::from_utf8(part("[Content_Types].xml").unwrap()).unwrap();
        assert!(types.contains("image/png"));
        assert!(dir.join("figures").join("figure-1.png").is_file());
    } else {
        assert!(
            svg_to_png(&rendered.drawn[0].svg, 1.0).is_err(),
            "the picture is missing although it can be rendered"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn text_that_starts_with_a_non_latin_letter_exports() {
    let dir = std::env::temp_dir().join(format!("homeworky-figtext-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let out = dir.join("text.docx");
    export_markdown_to_docx(
        "水は**温度**で変わる。\n\n- \u{e9}t\u{e9} `x`\n",
        "水",
        &out,
    )
    .unwrap();
    let mut xml = String::new();
    zip::ZipArchive::new(fs::File::open(&out).unwrap())
        .unwrap()
        .by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(xml.contains("温度") && xml.contains("で変わる。") && xml.contains("\u{e9}t\u{e9} "));
    let _ = fs::remove_dir_all(&dir);
}
