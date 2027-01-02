//! Word equations in the exported `.docx`: structure, unchanged text, and real assignments
//! from kindergarten to undergraduate level.

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use homeworky::math::{MathDocument, MathNode, parse_math};
use homeworky_docs::docx::export_markdown_to_docx;
use homeworky_docs::omml::{display_equation, inline_equation};
use quick_xml::Reader;
use quick_xml::events::Event;

fn export(markdown: &str, name: &str) -> String {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    export_markdown_to_docx(markdown, name, &path).expect("export");
    let file = fs::File::open(&path).expect("open");
    let mut archive = zip::ZipArchive::new(file).expect("zip");
    let mut xml = String::new();
    archive
        .by_name("word/document.xml")
        .expect("document part")
        .read_to_string(&mut xml)
        .expect("utf-8");
    assert_well_formed(&xml);
    xml
}

fn assert_well_formed(xml: &str) {
    let mut reader = Reader::from_str(xml);
    let mut open: Vec<String> = Vec::new();
    loop {
        match reader.read_event().expect("well-formed XML") {
            Event::Start(e) => open.push(e.name().as_ref().to_owned()),
            Event::End(e) => assert_eq!(open.pop().as_deref(), Some(e.name().as_ref())),
            Event::Eof => break,
            _ => {}
        }
    }
    assert!(open.is_empty(), "unclosed {open:?}");
}

fn omml(source: &str) -> String {
    inline_equation(&parse_math(source).unwrap_or_else(|e| panic!("{source}: {e}")))
}

/// Text of all runs, in order.
fn run_text(xml: &str) -> String {
    let mut out = String::new();
    for part in xml.split("xml:space=\"preserve\">").skip(1) {
        out.push_str(part.split("</").next().unwrap_or_default());
    }
    out
}

#[test]
fn equations_use_native_structures() {
    for (source, needles) in [
        (r"\frac{a+b}{c}", &["<m:f><m:num>", "</m:num><m:den>"][..]),
        ("x^{10}", &["<m:sSup><m:e>", ">10</m:t>"]),
        ("x_1", &["<m:sSub>"]),
        ("x_1^2", &["<m:sSubSup>"]),
        (r"\sqrt{2}", &["<m:degHide m:val=\"1\"/>", "<m:deg/>"]),
        (r"\sqrt[3]{2}", &["<m:rad><m:deg><m:r>"]),
        (r"(x+1)", &["<m:begChr m:val=\"(\"/>"]),
        (
            r"\sum_{i=1}^{n} i + 2",
            &[
                "<m:chr m:val=\"∑\"/><m:limLoc m:val=\"undOvr\"/>",
                "i</m:t></m:r></m:e></m:nary>",
            ],
        ),
        (
            r"\int x + 1 \, dx = 2",
            &["<m:subHide m:val=\"1\"/>", "dx</m:t></m:r></m:e></m:nary>"],
        ),
        (r"\lim_{x \to 0} x", &["<m:func><m:fName><m:limLow>"]),
        (r"\sin x", &["<m:func><m:fName>"]),
        (
            r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}",
            &["<m:m>", "<m:mr>"],
        ),
        (r"{}^{14}_{6}\text{C}", &["<m:sPre><m:sub>"]),
        (r"\vec{v}", &["<m:acc>"]),
        (r"\overline{AB}", &["<m:bar>"]),
        (r"\boxed{4}", &["<m:borderBox>"]),
        (r"\cancel{4}", &["<m:strikeBLTR"]),
        (r"\binom{5}{2}", &["<m:type m:val=\"noBar\"/>"]),
        (r"A \xrightarrow{\Delta} B", &["<m:limUpp>"]),
        (r"\mathbf{F}", &["<m:sty m:val=\"b\"/>"]),
        (r"\text{if } x < 2", &["<m:nor/>", "&lt;"]),
    ] {
        let xml = omml(source);
        assert_well_formed(&xml.replace("m:", "").replace("w:", "").replace("xml:", ""));
        for needle in needles {
            assert!(xml.contains(needle), "{source}: {needle} not in {xml}");
        }
    }
}

#[test]
fn an_empty_slot_never_shows_as_a_dotted_box() {
    for source in [
        r"\sum",
        "^2",
        r"\frac{}{2}",
        r"\sin",
        r"\begin{matrix} 1 & \\ & 2 \end{matrix}",
    ] {
        let xml = omml(source);
        for slot in ["e", "sub", "sup", "num", "den"] {
            assert!(
                !xml.contains(&format!("<m:{slot}></m:{slot}>")),
                "{source}: {xml}"
            );
        }
    }
}

#[test]
fn one_sided_steps_and_charges_are_not_broken_operators() {
    let charge = omml(r"\text{Mg}^{2+}");
    assert!(
        charge.contains("<m:nor/>") && charge.contains(">+</m:t>"),
        "{charge}"
    );
    assert!(charge.contains("\u{200b}</m:t></m:r></m:sup>"), "{charge}");
    let steps = omml(r"\begin{aligned} x &= 6 \\ &= 7 \end{aligned}");
    assert_eq!(
        steps
            .matches("\u{200b}</m:t></m:r><m:r><m:rPr><m:sty m:val=\"p\"/>")
            .count(),
        2,
        "{steps}"
    );
}

#[test]
fn display_math_gets_its_own_centered_paragraph() {
    let xml = export("Before\n\n$$x = 1$$\n\nand $y$ inline", "display.docx");
    assert_eq!(xml.matches("<m:oMathPara>").count(), 1);
    assert_eq!(xml.matches("<m:oMath>").count(), 2);
    assert!(xml.contains("and </w:t></w:r><m:oMath>"), "{xml}");
    let node = MathNode::Number("1".into());
    assert!(display_equation(&node).starts_with("<m:oMathPara>"));
}

#[test]
fn money_code_and_unsupported_math_keep_their_text() {
    let md = "It costs $5 and $10, or \\$7.\n\n```\n$x^2$ <b>\n  indented\n```\n\nUse `$y$` and $\\weird{a}*b*c$.\n\n$$\n\\weird{x}\n= 2\n$$\n\nOpen $x^2 stays.";
    let xml = export(md, "plain.docx");
    assert!(!xml.contains("<m:oMath>"), "{xml}");
    let text = run_text(&xml);
    for needle in [
        "It costs $5 and $10, or $7.",
        "$x^2$ &lt;b&gt;",
        "  indented",
        "$y$",
        r"$\weird{a}*b*c$",
        r"$$\weird{x}= 2$$",
        "Open $x^2 stays.",
    ] {
        assert!(text.contains(needle), "{needle} not in {text}");
    }
    assert!(!text.contains("```"), "{text}");
}

#[test]
fn a_paragraph_may_start_with_any_letter() {
    let text = run_text(&export(
        "Élève: √4\n\n水の循環 $x^2$\n\n- é",
        "unicode.docx",
    ));
    assert!(text.contains("Élève: √4"), "{text}");
    assert!(text.contains("水の循環 x2"), "{text}");
}

#[test]
fn hostile_input_exports_without_a_panic() {
    let deep = format!("$${}x{}$$", r"\frac{1}{".repeat(400), "}".repeat(400));
    let long = format!("$${}$$", "x+".repeat(200_000));
    for (i, md) in [deep, long, "$".repeat(50_000), "| $a$ |".repeat(2_000)]
        .iter()
        .enumerate()
    {
        export(md, &format!("hostile-{i}.docx"));
    }
}

fn fixtures() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/math");
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .expect("fixtures")
        .map(|e| e.expect("entry").path())
        .collect();
    files.sort();
    files
}

#[test]
fn real_assignments_export_every_supported_formula() {
    let files = fixtures();
    assert_eq!(files.len(), 6);
    for file in files {
        let md = fs::read_to_string(&file).expect("fixture");
        let name = file
            .file_stem()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        let doc = MathDocument::parse(&md);
        let supported = doc.spans.iter().filter(|s| s.math.is_some()).count();
        let unsupported: Vec<&str> = doc
            .spans
            .iter()
            .filter(|s| s.math.is_none())
            .map(|s| s.raw.as_str())
            .collect();
        let expected: &[&str] = if name.starts_with("05") {
            &[r"$\underbrace{x + y}_{z} * 2 * 3$"]
        } else {
            &[]
        };
        assert_eq!(unsupported, expected, "{name}");
        let xml = export(&md, &format!("{name}.docx"));
        assert_eq!(xml.matches("<m:oMath>").count(), supported, "{name}");
        let mut text = run_text(&xml);
        for raw in expected {
            assert!(text.contains(raw), "{name}");
            text = text.replace(raw, "");
        }
        assert!(!text.contains('\\'), "{name}: {text}");
    }
}

#[test]
fn limits_bonds_and_exponents_keep_their_place_in_word() {
    // `\limits` once moved the limits in front of the next term.
    for (with, without) in [
        (r"\sum\limits_{i=1}^{n} i", r"\sum_{i=1}^{n} i"),
        (r"\int\limits_0^1 x", r"\int_0^1 x"),
        (r"\lim\limits_{x \to 0} x", r"\lim_{x \to 0} x"),
    ] {
        let xml = omml(with);
        assert!(!xml.contains("m:sPre"), "{xml}");
        assert_eq!(xml, omml(without));
    }
    // A bond is not a raised minus sign.
    let bond = omml(r"\ce{CH3-CH3}");
    assert!(!bond.contains("m:sup"), "{bond}");
    assert_eq!(run_text(&bond), "CH3-CH3");
    assert!(omml("x^1.5").contains(">1.5</m:t></m:r></m:sup>"));
}

#[test]
fn an_escaped_pipe_in_a_table_cell_is_one_bar() {
    let xml = export(
        "| a | b |\n| --- | --- |\n| $\\|x\\|$ | H$_2$O |\n",
        "pipes.docx",
    );
    assert!(xml.contains("<m:begChr m:val=\"|\"/>"), "{xml}");
    assert!(
        !xml.contains('‖') && xml.contains("<w:vertAlign w:val=\"subscript\"/></w:rPr>"),
        "{xml}"
    );
}

#[test]
fn a_figure_and_an_equation_share_one_document() {
    use homeworky::figures::{example, render_blocks, write_figures};
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("figure-and-math");
    fs::create_dir_all(&dir).expect("dir");
    let rendered = render_blocks(&format!(
        "Élève: $x^2$\n\n```figure\n{}\n```\n\n$$\\frac{{1}}{{2}}$$\n",
        example("bar_chart").expect("example")
    ));
    write_figures(&dir.join("figures"), &rendered).expect("figures");
    let xml = export(&rendered.markdown, "figure-and-math/both.docx");
    assert!(xml.contains("<m:sSup>") && xml.contains("<m:f>"), "{xml}");
    assert!(xml.contains("Dog: 9; Cat: 7; Fish: 3"), "{xml}");
    assert!(xml.contains("Élève: "), "{xml}");
}
