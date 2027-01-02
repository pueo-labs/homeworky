//! Integration and security tests for `homeworky-docs`:
//! - Pure-Rust Markdown-to-DOCX export and round-trip extraction
//! - DOCX `w:sdt` content-control discovery and package-preserving form fill-in
//! - ODT extraction and ODF 1.3 `form:current-value` fill-in (uncompressed `mimetype` entry 0)
//! - PDF text extraction, `AcroForm` discovery, and honest scanned-PDF detection
//! - Security guards (path-traversal archive rejection, bad OCR lang rejection)

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::intake::{IntakeRequest, IntakeSource, run_intake};
use homeworky::paths::DataDir;
use homeworky::profile::{CivilDate, EducationLevel, Profile, ProfileStore};
use homeworky_docs::docx::{export_markdown_to_docx, extract_docx, fill_docx_form};
use homeworky_docs::ocr::{
    detect_local_tesseract, is_safe_ocr_lang, ocr_image_local, ocr_image_with_binary,
};
use homeworky_docs::odt::{extract_odt, fill_odt_form};
use homeworky_docs::pdf::{PdfExtractKind, extract_pdf};
use homeworky_docs::security::{open_bounded_file, validate_archive_entry_name};
use homeworky_docs::{
    DocError, DocumentKind, ExtractOptions, extract_document, intake_sources_from_document,
};
use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, Stream, dictionary};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("homeworky-docs-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("mkdir");
    root
}

#[test]
fn markdown_to_docx_export_round_trips_headings_tables_and_intake_rubric() {
    let dir = temp_dir("docx-export");
    let docx_path = dir.join("urban-green-roofs.docx");

    let md = "\
Name: Alex Rivera
Course: Environmental Science 201
Date: December 14, 2026

# Urban Green Roofs Essay

## Stormwater Runoff Reduction

Urban green roofs cut **peak runoff** by *45 percent* (`[S1]`).

- Absorbs early summer storm surge
- Lowers rooftop temperatures

> Municipal retention targets improve across dense corridors.

| Criterion | Weight |
| --- | --- |
| Evidence | 50% |
| Counterargument | 50% |

---

_Draft to consider. Review and edit in your own words._
";
    export_markdown_to_docx(md, "Urban Green Roofs Essay", &docx_path).expect("export docx");

    let extracted = extract_docx(&docx_path).expect("extract exported docx");
    assert!(extracted.text.contains("Name: Alex Rivera"));
    assert!(extracted.text.contains("Urban Green Roofs Essay"));
    assert!(extracted.text.contains("45 percent"));
    assert!(extracted.text.contains("| Criterion | Weight |"));
    assert!(extracted.text.contains("| Evidence | 50% |"));

    // Feed the extracted DOCX directly into homeworky Stage 1 intake and verify rubric extraction!
    let data = DataDir::new(dir.join("data"));
    let profile = Profile {
        id: "alex".into(),
        name: "Alex Rivera".into(),
        level: EducationLevel::Grade(10),
        ..Profile::default()
    };
    ProfileStore::new(&data).save(&profile).expect("save");
    let sources = intake_sources_from_document(&docx_path, false, &ExtractOptions::default())
        .expect("intake sources");
    let intake = run_intake(
        &data,
        &profile,
        &IntakeRequest {
            job_id: "docx-intake".into(),
            sources,
            explicit_date: None,
            level_override: None,
            today: CivilDate {
                year: 2026,
                month: 12,
                day: 14,
            },
        },
    )
    .expect("run intake from docx");
    assert_eq!(intake.requirements.rubric.len(), 2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn docx_sdt_content_control_fill_updates_matched_fields_and_preserves_other_entries() {
    let dir = temp_dir("docx-fill");
    let template = dir.join("worksheet.docx");
    let filled = dir.join("worksheet-filled.docx");

    let doc_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Student Worksheet</w:t></w:r></w:p>
    <w:sdt>
      <w:sdtPr><w:alias w:val="Student Name"/><w:tag w:val="student_name"/></w:sdtPr>
      <w:sdtContent><w:p><w:r><w:t>[enter name]</w:t></w:r></w:p></w:sdtContent>
    </w:sdt>
    <w:sdt>
      <w:sdtPr><w:alias w:val="Question 1"/><w:tag w:val="q1"/></w:sdtPr>
      <w:sdtContent><w:p><w:r><w:t>[blank]</w:t></w:r></w:p></w:sdtContent>
    </w:sdt>
    <w:sdt>
      <w:sdtPr><w:tag w:val="q2"/></w:sdtPr>
      <w:sdtContent><w:p><w:r><w:t>[blank]</w:t></w:r></w:p></w:sdtContent>
    </w:sdt>
  </w:body>
</w:document>"#;

    {
        let file = File::create(&template).expect("create");
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file("word/document.xml", opts).expect("start");
        zip.write_all(doc_xml.as_bytes()).expect("write");
        zip.start_file("word/custom-marker.txt", opts)
            .expect("marker");
        zip.write_all(b"preserve-me-verbatim").expect("write");
        zip.finish().expect("finish");
    }

    let before = extract_docx(&template).expect("extract template");
    assert_eq!(before.form_fields.len(), 3);
    assert_eq!(before.form_fields[0].name, "student_name");
    assert_eq!(before.form_fields[0].label.as_deref(), Some("Student Name"));

    let other = BTreeMap::from([("T9".to_owned(), "x".to_owned())]);
    let nothing = fill_docx_form(&template, &filled, &other).expect("fill docx");
    assert_eq!(nothing.fields_filled, 0);
    assert!(
        !filled.exists(),
        "an unfilled copy must not look like a result"
    );

    let mut answers = BTreeMap::new();
    answers.insert("student_name".into(), "Alex Rivera".into());
    answers.insert("Question 1".into(), "x = 5 & verified".into());
    let report = fill_docx_form(&template, &filled, &answers).expect("fill docx");
    assert_eq!(report.fields_filled, 2);
    assert_eq!(report.unmatched_fields, vec!["q2".to_owned()]);

    let after = extract_docx(&filled).expect("extract filled");
    assert!(after.text.contains("Alex Rivera"));
    assert!(after.text.contains("x = 5 & verified"));
    assert!(!after.text.contains("[enter name]"));

    // Untouched auxiliary file preserved verbatim.
    let mut arch = ZipArchive::new(File::open(&filled).expect("open")).expect("zip");
    let mut marker = String::new();
    std::io::Read::read_to_string(
        &mut arch.by_name("word/custom-marker.txt").expect("m"),
        &mut marker,
    )
    .expect("read");
    assert_eq!(marker, "preserve-me-verbatim");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn odt_form_extract_and_fill_preserves_uncompressed_mimetype_first() {
    let dir = temp_dir("odt-fill");
    let src = dir.join("lab-sheet.odt");
    let dst = dir.join("lab-sheet-filled.odt");

    let content_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:form="urn:oasis:names:tc:opendocument:xmlns:form:1.0">
  <office:body>
    <office:text>
      <office:forms>
        <form:form form:name="Worksheet">
          <form:text form:name="hypothesis" form:current-value=""/>
          <form:textarea form:name="conclusion" form:current-value="old"/>
        </form:form>
      </office:forms>
      <text:h text:outline-level="1">Chemistry Lab Worksheet</text:h>
      <text:p>State your hypothesis and conclusion.</text:p>
    </office:text>
  </office:body>
</office:document-content>"#;

    {
        let file = File::create(&src).expect("create");
        let mut zip = ZipWriter::new(file);
        zip.start_file(
            "mimetype",
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .expect("mimetype");
        zip.write_all(b"application/vnd.oasis.opendocument.text")
            .expect("write");
        zip.start_file(
            "content.xml",
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .expect("content");
        zip.write_all(content_xml.as_bytes()).expect("write");
        zip.finish().expect("finish");
    }

    let extracted = extract_odt(&src).expect("extract odt");
    assert!(extracted.text.contains("Chemistry Lab Worksheet"));
    assert_eq!(extracted.form_fields.len(), 2);

    let other = BTreeMap::from([("T9".to_owned(), "x".to_owned())]);
    let nothing = fill_odt_form(&src, &dst, &other).expect("fill odt");
    assert_eq!(nothing.fields_filled, 0);
    assert!(
        !dst.exists(),
        "an unfilled copy must not look like a result"
    );

    let mut answers = BTreeMap::new();
    answers.insert(
        "hypothesis".into(),
        "Higher surface area increases reaction rate.".into(),
    );
    let report = fill_odt_form(&src, &dst, &answers).expect("fill odt");
    assert_eq!(report.fields_filled, 1);
    assert_eq!(report.unmatched_fields, vec!["conclusion".to_owned()]);

    // Verify ODF 1.3 Part 2 requirement: entry 0 is Stored `mimetype`.
    let mut arch = ZipArchive::new(File::open(&dst).expect("open")).expect("zip");
    let first = arch.by_index(0).expect("first");
    assert_eq!(first.name().expect("name"), "mimetype");
    assert_eq!(first.compression(), CompressionMethod::Stored);
    drop(first);

    let after = extract_odt(&dst).expect("re-extract odt");
    assert_eq!(
        after.form_fields[0].current_value,
        "Higher surface area increases reaction rate."
    );

    let _ = fs::remove_dir_all(&dir);
}

fn write_synthetic_pdf(path: &PathBuf, text: Option<&str>, with_acroform: bool) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });
    let ops = match text {
        Some(t) => vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 12.into()]),
            Operation::new("Td", vec![72.into(), 720.into()]),
            Operation::new("Tj", vec![Object::string_literal(t)]),
            Operation::new("ET", vec![]),
        ],
        None => vec![],
    };
    let content = Content { operations: ops };
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().expect("enc")));
    let first_page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
        "Resources" => resources_id,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![first_page_id.into()],
            "Count" => 1,
        }),
    );

    let mut catalog = dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    };
    if with_acroform {
        let field_id = doc.add_object(dictionary! {
            "FT" => "Tx",
            "T" => Object::string_literal("student_answer_1"),
            "V" => Object::string_literal(""),
        });
        let acro_id = doc.add_object(dictionary! {
            "Fields" => vec![field_id.into()],
        });
        catalog.set("AcroForm", acro_id);
    }
    let catalog_id = doc.add_object(catalog);
    doc.trailer.set("Root", catalog_id);
    doc.save(path).expect("save pdf");
}

#[test]
fn pdf_extraction_distinguishes_readable_text_and_scanned_pdfs_plus_acroforms() {
    let dir = temp_dir("pdf");
    let readable = dir.join("assignment.pdf");
    let scanned = dir.join("scanned-sheet.pdf");

    write_synthetic_pdf(
        &readable,
        Some("Write a 300 word essay explaining watershed conservation in your region."),
        true,
    );
    write_synthetic_pdf(&scanned, None, false);

    let ok_res = extract_pdf(&readable).expect("extract readable pdf");
    assert_eq!(ok_res.kind, PdfExtractKind::ReadableText);
    assert_eq!(ok_res.page_count, 1);
    assert!(ok_res.text.contains("watershed conservation"));
    assert_eq!(ok_res.form_fields.len(), 1);
    assert_eq!(ok_res.form_fields[0].name, "student_answer_1");

    let scan_res = extract_pdf(&scanned).expect("extract scanned pdf");
    assert_eq!(scan_res.kind, PdfExtractKind::ScannedOrImageOnly);
    assert_eq!(scan_res.text, "");

    let unified = extract_document(&scanned, &ExtractOptions::default()).expect("unified");
    assert_eq!(unified.kind, DocumentKind::ScannedPdf);
    assert!(unified.text.is_none());
    assert!(unified.warning.is_some());

    let sources = intake_sources_from_document(&scanned, false, &ExtractOptions::default())
        .expect("scanned intake source");
    assert!(matches!(sources[0], IntakeSource::UnreadFile { .. }));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn security_guards_reject_zip_path_traversal_and_unsafe_ocr_flags() {
    let dir = temp_dir("sec");
    let evil_docx = dir.join("evil.docx");
    {
        let file = File::create(&evil_docx).expect("create");
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file("../escape.xml", opts).expect("start");
        zip.write_all(b"boom").expect("write");
        zip.finish().expect("finish");
    }

    let err = extract_docx(&evil_docx).expect_err("must reject path traversal");
    assert!(err.to_string().contains("unsafe archive entry"));

    assert!(is_safe_ocr_lang("eng"));
    assert!(is_safe_ocr_lang("eng+spa"));
    assert!(!is_safe_ocr_lang("--psm"));
    assert!(!is_safe_ocr_lang("eng; rm -rf /"));
    assert!(validate_archive_entry_name("word/document.xml").is_ok());
    assert!(validate_archive_entry_name("/abs/path.xml").is_err());
    assert!(validate_archive_entry_name("a\\..\\b").is_err());

    let missing_ocr = ocr_image_local(&dir.join("missing.png"), "eng");
    assert!(missing_ocr.is_err());
    let bad_lang = ocr_image_local(&evil_docx, "--psm 6");
    assert!(bad_lang.is_err());
    let _ = detect_local_tesseract();

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn unified_document_extractor_handles_all_file_types_prior_examples_and_errors() {
    let dir = temp_dir("unified-all");

    let md_path = dir.join("prompt.md");
    fs::write(&md_path, "# Prompt\nExplain photosynthesis.").expect("md");
    let txt_path = dir.join("prior.txt");
    fs::write(&txt_path, "Prior Example\nOld sample essay.").expect("txt");
    let png_path = dir.join("diagram.png");
    fs::write(&png_path, b"\x89PNG\r\n\x1a\n").expect("png");
    let bin_path = dir.join("archive.bin");
    fs::write(&bin_path, b"\x00\x01\x02\x03").expect("bin");
    let pdf_path = dir.join("readable.pdf");
    write_synthetic_pdf(&pdf_path, Some("Analyze urban heat islands."), false);
    let docx_path = dir.join("essay.docx");
    export_markdown_to_docx("# Heat Islands\nBody text.", "Heat Islands", &docx_path)
        .expect("docx");

    let opts = ExtractOptions::default();

    let md_doc = extract_document(&md_path, &opts).expect("md doc");
    assert_eq!(md_doc.kind, DocumentKind::PlainText);
    assert!(
        md_doc
            .text
            .as_deref()
            .unwrap_or("")
            .contains("photosynthesis")
    );

    let md_src = intake_sources_from_document(&md_path, false, &opts).expect("md src");
    assert!(matches!(md_src[0], IntakeSource::TextFile(_)));
    let prior_src = intake_sources_from_document(&txt_path, true, &opts).expect("prior src");
    assert!(matches!(prior_src[0], IntakeSource::PriorExampleFile(_)));

    let pdf_doc = extract_document(&pdf_path, &opts).expect("pdf doc");
    assert_eq!(pdf_doc.kind, DocumentKind::PdfText);
    let pdf_src = intake_sources_from_document(&pdf_path, false, &opts).expect("pdf src");
    assert!(matches!(pdf_src[0], IntakeSource::PastedText { .. }));
    let pdf_prior = intake_sources_from_document(&pdf_path, true, &opts).expect("pdf prior");
    assert!(matches!(
        pdf_prior[0],
        IntakeSource::PriorExampleText { .. }
    ));

    let docx_doc = extract_document(&docx_path, &opts).expect("docx doc");
    assert_eq!(docx_doc.kind, DocumentKind::Docx);
    let docx_prior = intake_sources_from_document(&docx_path, true, &opts).expect("docx prior");
    assert!(matches!(
        docx_prior[0],
        IntakeSource::PriorExampleText { .. }
    ));

    let png_doc = extract_document(&png_path, &opts).expect("png doc");
    assert_eq!(png_doc.kind, DocumentKind::Image);
    assert!(png_doc.warning.is_some());
    let png_src = intake_sources_from_document(&png_path, false, &opts).expect("png src");
    assert!(matches!(png_src[0], IntakeSource::UnreadFile { .. }));

    let bin_doc = extract_document(&bin_path, &opts).expect("bin doc");
    assert_eq!(bin_doc.kind, DocumentKind::OtherBinary);
    assert_eq!(bin_doc.kind.label(), "File");
    let bin_src = intake_sources_from_document(&bin_path, false, &opts).expect("bin src");
    assert!(matches!(bin_src[0], IntakeSource::UnreadFile { .. }));

    // Size validator & DocError Display coverage.
    open_bounded_file(&md_path, 4096).expect("size ok");
    assert!(open_bounded_file(&md_path, 2).is_err());
    assert!(open_bounded_file(&dir, 4096).is_err());
    let err_missing = extract_document(&dir.join("nope.pdf"), &opts).expect_err("missing");
    assert_ne!(err_missing.to_string(), "");
    assert!(DocError::OcrUnavailable.to_string().contains("tesseract"));
    assert!(
        DocError::Format("bad format".into())
            .to_string()
            .contains("bad format")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn local_ocr_bridge_handles_mock_tesseract_and_security_guards() {
    let dir = temp_dir("ocr-mock");
    let img = dir.join("scan.png");
    fs::write(&img, b"\x89PNG\r\n\x1a\n").expect("write png");

    #[cfg(windows)]
    let mock_bin = {
        let p = dir.join("mock-tess.cmd");
        fs::write(
            &p,
            "@echo off\r\nif \"%~1\"==\"--fail\" (\r\n  echo ocr err 1>&2\r\n  exit /b 2\r\n)\r\nif not \"%OPENAI_API_KEY%\"==\"\" exit /b 9\r\necho Transcribed equation: 2x + 3 = 11\r\n",
        )
        .expect("write cmd");
        p
    };
    #[cfg(unix)]
    let mock_bin = {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join("mock-tess");
        fs::write(
            &p,
            "#!/bin/sh\nif [ -n \"$OPENAI_API_KEY\" ]; then exit 9; fi\necho \"Transcribed equation: 2x + 3 = 11\"\n",
        )
        .expect("write sh");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).expect("chmod");
        p
    };

    assert!(matches!(
        ocr_image_with_binary(&mock_bin, &img, "-bad"),
        Err(DocError::Format(_))
    ));
    assert!(matches!(
        ocr_image_with_binary(&mock_bin, &dir.join("missing.png"), "eng"),
        Err(DocError::Format(_))
    ));
    assert!(matches!(
        ocr_image_with_binary(&mock_bin, &dir, "eng"),
        Err(DocError::Format(_))
    ));

    let text = ocr_image_with_binary(&mock_bin, &img, "eng").expect("mock ocr ok");
    assert!(text.contains("2x + 3 = 11"), "got: {text}");

    #[cfg(windows)]
    let fail_bin = {
        let p = dir.join("mock-tess-fail.cmd");
        fs::write(&p, "@echo off\r\necho fatal ocr 1>&2\r\nexit /b 3\r\n").expect("write");
        p
    };
    #[cfg(unix)]
    let fail_bin = {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join("mock-tess-fail");
        fs::write(&p, "#!/bin/sh\necho fatal ocr >&2\nexit 3\n").expect("write");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).expect("chmod");
        p
    };
    let err = ocr_image_with_binary(&fail_bin, &img, "eng").expect_err("nonzero fail");
    assert!(err.to_string().contains("fatal ocr"), "err: {err}");

    let _ = fs::remove_dir_all(&dir);
}
