//! Automatic lists in Word and ODF files are read with the numbers that stand on the page.

use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky_docs::docx::extract_docx;
use homeworky_docs::odt::extract_odt;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Writes an archive with these entries and reads it back with `read`.
fn with_archive<T>(ext: &str, entries: &[(&str, &str)], read: impl Fn(&PathBuf) -> T) -> T {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("homeworky-lists-{}-{n}.{ext}", std::process::id()));
    let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
    for (name, text) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let out = read(&path);
    let _ = fs::remove_file(&path);
    out
}

const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

fn docx(body: &str, numbering: &str, styles: &str) -> Vec<String> {
    let body = format!("<w:document {W}><w:body>{body}</w:body></w:document>");
    let numbering = format!("<w:numbering {W}>{numbering}</w:numbering>");
    let styles = format!("<w:styles {W}>{styles}</w:styles>");
    let entries = [
        ("word/document.xml", body.as_str()),
        ("word/numbering.xml", numbering.as_str()),
        ("word/styles.xml", styles.as_str()),
    ];
    with_archive("docx", &entries, |path| extract_docx(path).unwrap().text)
        .lines()
        .map(str::to_owned)
        .collect()
}

fn level(at: usize, format: &str, text: &str, more: &str) -> String {
    format!(
        r#"<w:lvl w:ilvl="{at}"><w:start w:val="1"/><w:numFmt w:val="{format}"/><w:lvlText w:val="{text}"/>{more}</w:lvl>"#
    )
}

fn definition(id: usize, levels: &str) -> String {
    format!(r#"<w:abstractNum w:abstractNumId="{id}">{levels}</w:abstractNum>"#)
}

fn list(id: usize, definition: usize, more: &str) -> String {
    format!(r#"<w:num w:numId="{id}"><w:abstractNumId w:val="{definition}"/>{more}</w:num>"#)
}

fn plain(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn item(list: usize, level: usize, text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{list}"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
    )
}

#[test]
fn word_lists_print_their_numbers_and_letters() {
    let levels = level(0, "decimal", "%1.", "") + &level(1, "lowerLetter", "%2)", "");
    let numbering = definition(4, &levels)
        + &list(1, 4, "")
        + &list(
            2,
            4,
            r#"<w:lvlOverride w:ilvl="0"><w:startOverride w:val="6"/></w:lvlOverride>"#,
        );
    let body = plain("Math sheet")
        + &item(1, 0, "Solve.")
        + &item(1, 1, "x + 1 = 2")
        + &item(1, 1, "x + 2 = 5")
        + &plain("Text between the questions")
        + &item(1, 0, "Simplify.")
        + &item(1, 1, "2x + x")
        + &item(2, 0, "A list that starts at six")
        + &item(2, 0, "and goes on")
        + &item(0, 0, "No list");
    assert_eq!(
        docx(&body, &numbering, ""),
        [
            "Math sheet",
            "1. Solve.",
            "   a) x + 1 = 2",
            "   b) x + 2 = 5",
            "Text between the questions",
            "2. Simplify.",
            "   a) 2x + x",
            "6. A list that starts at six",
            "7. and goes on",
            "No list",
        ]
    );
}

#[test]
fn word_lists_print_roman_padded_and_joined_numbers() {
    let levels = level(0, "upperRoman", "%1.", "")
        + &level(1, "decimalZero", "%2)", "")
        + &level(2, "decimal", "%1.%2.%3", "<w:isLgl/>")
        + &level(3, "decimal", "(%4)", r#"<w:lvlRestart w:val="0"/>"#);
    let numbering = definition(0, &levels)
        + &definition(1, &level(0, "bullet", "\u{2022}", ""))
        + &definition(2, &level(0, "decimal", "%1", ""))
        + &definition(
            3,
            &level(0, "lowerLetter", "%1.", r#"<w:start w:val="26"/>"#),
        )
        + &list(1, 0, "")
        + &list(2, 1, "")
        + &list(3, 2, "")
        + &list(4, 3, "");
    let body = item(1, 0, "one")
        + &item(1, 3, "deep")
        + &item(1, 0, "two")
        + &item(1, 0, "three")
        + &item(1, 0, "four")
        + &item(1, 1, "padded")
        + &item(1, 2, "joined")
        + &item(1, 3, "counts on")
        + &item(2, 0, "bullet")
        + &item(3, 0, "no point")
        + &item(4, 0, "last letter")
        + &item(4, 0, "double");
    assert_eq!(
        docx(&body, &numbering, ""),
        [
            "I. one",
            "         (1) deep",
            "II. two",
            "III. three",
            "IV. four",
            "   01) padded",
            "      4.1.1\tjoined",
            "         (2) counts on",
            "bullet",
            "1\tno point",
            "z. last letter",
            "aa. double",
        ]
    );
}

#[test]
fn word_styles_can_number_a_paragraph() {
    let numbering = definition(
        0,
        &(level(0, "decimal", "Question %1:", r#"<w:pStyle w:val="Ask"/>"#)
            + &level(1, "lowerLetter", "(%2)", r#"<w:pStyle w:val="Part"/>"#)),
    ) + &definition(1, r#"<w:numStyleLink w:val="Linked"/>"#)
        + &definition(
            2,
            &level(0, "decimal", "%1)", r#"<w:pStyle w:val="Linked"/>"#),
        )
        + &list(5, 0, "")
        + &list(6, 1, "")
        + &list(7, 2, "");
    let style = |id: &str, inner: &str| {
        format!(r#"<w:style w:type="paragraph" w:styleId="{id}">{inner}</w:style>"#)
    };
    let in_list = |n: usize| format!(r#"<w:pPr><w:numPr><w:numId w:val="{n}"/></w:numPr></w:pPr>"#);
    let styles = style("Ask", &in_list(5))
        + &style("Part", &in_list(5))
        + &style("Child", r#"<w:basedOn w:val="Ask"/>"#)
        + &style("Linked", &in_list(7))
        + &style("Loop", r#"<w:basedOn w:val="Loop"/>"#);
    let paragraph = |id: &str, more: &str, text: &str| {
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="{id}"/>{more}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let none = r#"<w:numPr><w:numId w:val="0"/></w:numPr>"#;
    let old =
        r#"<w:pPrChange><w:pPr><w:numPr><w:numId w:val="5"/></w:numPr></w:pPr></w:pPrChange>"#;
    let body = paragraph("Ask", "", "first")
        + &paragraph("Part", "", "its part")
        + &paragraph("Child", "", "second")
        + &paragraph("Ask", none, "taken out")
        + &paragraph("Loop", old, "never numbered")
        + &item(6, 0, "linked");
    assert_eq!(
        docx(&body, &numbering, &styles),
        [
            "Question 1: first",
            "   (a) its part",
            "Question 2: second",
            "taken out",
            "never numbered",
            "1) linked",
        ]
    );
}

#[test]
fn numbers_stand_in_the_cells_of_a_word_table() {
    let numbering = definition(0, &level(0, "decimal", "%1.", "")) + &list(1, 0, "");
    let cell = |inner: &str| format!("<w:tc>{inner}</w:tc>");
    let row = |cells: &str| format!("<w:tr>{cells}</w:tr>");
    let empty =
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr></w:p>"#;
    let body = format!(
        "<w:tbl>{}{}</w:tbl>",
        row(&(cell(&item(1, 0, "3 + 4 =")) + &cell(&item(1, 0, "5 + 1 =")))),
        row(&(cell(empty) + &cell(&plain("6 + 6 ="))))
    );
    let lines = docx(&body, &numbering, "");
    assert_eq!(lines[0], "| 1. 3 + 4 = | 2. 5 + 1 = |");
    assert_eq!(lines[2], "| 3. | 6 + 6 = |");
}

#[test]
fn damaged_or_huge_list_settings_do_no_harm() {
    let text = "%1".repeat(5_000);
    let numbering = definition(
        0,
        &format!(
            r#"{}<w:lvl w:ilvl="99"><w:numFmt w:val="decimal"/></w:lvl>"#,
            level(0, "lowerLetter", &text, r#"<w:start w:val="4294967295"/>"#)
        ),
    ) + &list(1, 0, "");
    let body = item(1, 0, "a") + &item(1, 99, "b") + &item(77, 0, "c") + &item(1, 0, "d");
    let lines = docx(&body, &numbering, "");
    assert_eq!(lines.len(), 4);
    assert!(lines.iter().all(|l| l.len() < 60), "{lines:?}");
    assert_eq!(lines[2], "c");

    let entries = [
        (
            "word/document.xml",
            format!("<w:document {W}>{}</w:document>", item(1, 0, "kept")),
        ),
        (
            "word/numbering.xml",
            "<w:numbering><w:abstractNum".to_owned(),
        ),
    ];
    let entries = entries
        .each_ref()
        .map(|(name, text)| (*name, text.as_str()));
    let text = with_archive("docx", &entries, |path| extract_docx(path).unwrap().text);
    assert_eq!(text, "kept");
}

fn odt(styles: &str, lists: &str, body: &str) -> Vec<String> {
    let root = |inner: &str| format!("<office:document>{inner}</office:document>");
    let content = root(&format!("{lists}<office:text>{body}</office:text>"));
    let styles = root(styles);
    let entries = [
        ("content.xml", content.as_str()),
        ("styles.xml", styles.as_str()),
    ];
    with_archive("odt", &entries, |path| extract_odt(path).unwrap().text)
        .lines()
        .map(str::to_owned)
        .collect()
}

const ODF_LIST: &str = r#"<text:list-style style:name="L"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."/><text:list-level-style-number text:level="2" style:num-format="a" style:num-prefix="(" style:num-suffix=")"/><text:list-level-style-number text:level="3" style:num-format="i" text:display-levels="3"/></text:list-style><text:list-style style:name="B"><text:list-level-style-bullet text:level="1" text:bullet-char="-"/></text:list-style>"#;

fn odf_list(attributes: &str, items: &[&str]) -> String {
    let mut out = format!("<text:list {attributes}>");
    for item in items {
        let _ = write!(out, "<text:list-item>{item}</text:list-item>");
    }
    out + "</text:list>"
}

#[test]
fn odf_lists_print_their_numbers_and_letters() {
    let inner = odf_list(
        "",
        &["<text:p>x + 1 = 2</text:p>", "<text:p>x + 2 = 5</text:p>"],
    );
    let deep = odf_list("", &[&odf_list("", &["<text:p>deep</text:p>"])]);
    let solve = format!("<text:p>Solve.</text:p>{inner}");
    let again = format!("<text:p>Again.</text:p><text:p>More text.</text:p>{deep}");
    let body = [
        odf_list(r#"text:style-name="L""#, &[&solve]),
        "<text:p>Text between</text:p>".to_owned(),
        odf_list(
            r#"xml:id="one" text:style-name="L" text:continue-numbering="true""#,
            &[&again],
        ),
        odf_list(r#"text:style-name="L""#, &["<text:p>A new list</text:p>"]),
        odf_list(
            r#"text:continue-list="one" text:style-name="L""#,
            &["<text:p>Back to the first</text:p>", "<text:p/>"],
        ),
        odf_list(r#"text:style-name="B""#, &["<text:p>bullet</text:p>"]),
        r#"<text:list text:style-name="L"><text:list-header><text:p>No number</text:p></text:list-header><text:list-item text:start-value="9"><text:p>Nine</text:p></text:list-item></text:list>"#.to_owned(),
    ]
    .concat();
    let expected = [
        "1. Solve.",
        "   (a) x + 1 = 2",
        "   (b) x + 2 = 5",
        "Text between",
        "2. Again.",
        "More text.",
        "      2.a.i\tdeep",
        "1. A new list",
        "3. Back to the first",
        "4.",
        "bullet",
        "No number",
        "9. Nine",
    ];
    assert_eq!(odt("", ODF_LIST, &body), expected);
    assert_eq!(odt(ODF_LIST, "", &body), expected);
}

#[test]
fn odf_headings_and_paragraph_styles_can_be_numbered() {
    let outline = r#"<text:outline-style><text:outline-level-style text:level="1" style:num-format="1" style:num-suffix="."/><text:outline-level-style text:level="2" style:num-format=""/></text:outline-style>"#;
    let lists = format!(r#"{ODF_LIST}<style:style style:name="P1" style:list-style-name="L"/>"#);
    let body = format!(
        r#"<text:h text:outline-level="1">Forces</text:h><text:h text:outline-level="2">Plain</text:h><text:h text:outline-level="1">Energy</text:h>{}"#,
        odf_list(
            "",
            &[r#"<text:p text:style-name="P1">By its style</text:p>"#]
        )
    );
    assert_eq!(
        odt(outline, &lists, &body),
        ["1. Forces", "Plain", "2. Energy", "1. By its style"]
    );
}

#[test]
fn several_spaces_in_odf_keep_their_width() {
    let body =
        r#"<text:p>1. 2 + 2 =<text:s text:c="4"/>2. 3 + 3 =<text:s text:c="999999999"/>.</text:p>"#;
    let lines = odt("", "", body);
    assert!(
        lines[0].starts_with("1. 2 + 2 =    2. 3 + 3 = "),
        "{lines:?}"
    );
    assert!(lines[0].len() < 80);
}
