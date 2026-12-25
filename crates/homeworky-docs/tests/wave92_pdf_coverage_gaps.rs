//! Wave 92 test verifying explicit per-page PDF coverage-gap warnings (`nemalo` pattern)
//! when a multi-page PDF mixes readable text pages with blank/image-only pages.

use std::fs;
use std::path::PathBuf;

use homeworky_docs::{DocumentKind, ExtractOptions, extract_document};
use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, Stream, dictionary};

fn tmp_pdf(label: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "homeworky-docs-w92-{label}-{}-{}.pdf",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_file(&p);
    p
}

#[test]
fn mixed_readable_and_blank_pdf_reports_explicit_unreadable_page_coverage_gap() {
    let mut doc = Document::with_version("1.5");
    let root_pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });

    // Page 1: readable text layer.
    let content1 = Content {
        operations: vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 12.into()]),
            Operation::new("Td", vec![72.into(), 720.into()]),
            Operation::new(
                "Tj",
                vec![Object::string_literal(
                    "Chemistry Lab: Density of Aluminum and Copper samples.",
                )],
            ),
            Operation::new("ET", vec![]),
        ],
    };
    let stream1_id = doc.add_object(Stream::new(dictionary! {}, content1.encode().unwrap()));
    let first_page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => root_pages_id,
        "Contents" => stream1_id,
    });

    // Page 2: empty/scanned-image page (no extractable text).
    let stream2_id = doc.add_object(Stream::new(dictionary! {}, Vec::new()));
    let second_page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => root_pages_id,
        "Contents" => stream2_id,
    });

    doc.objects.insert(
        root_pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![first_page_id.into(), second_page_id.into()],
            "Count" => 2,
            "Resources" => resources_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        }),
    );
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => root_pages_id,
    });
    doc.trailer.set("Root", catalog_id);

    let path = tmp_pdf("coverage-gap");
    doc.save(&path).unwrap();

    let extracted = extract_document(&path, &ExtractOptions::default()).unwrap();
    assert_eq!(extracted.kind, DocumentKind::PdfText);
    assert_eq!(extracted.page_count, Some(2));
    assert!(
        extracted
            .text
            .as_deref()
            .is_some_and(|t| t.contains("Density of Aluminum"))
    );
    let warning = extracted.warning.expect("expected coverage gap warning");
    assert!(
        warning.contains("PDF coverage gap") && warning.contains("page(s) 2 of 2"),
        "unexpected warning: {warning}"
    );

    let _ = fs::remove_file(&path);
}
