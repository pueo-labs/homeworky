//! Integration tests for Wave 63 (Issue #31 Part B): opt-in local Docling/Marker PDF
//! layout & formula sidecar bridge in `homeworky-docs`.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use homeworky_docs::sidecar::{
    PdfSidecarKind, count_latex_formulas, count_markdown_tables, extract_pdf_with_sidecar_binary,
};
use homeworky_docs::{DocError, DocumentKind, ExtractOptions, extract_document};

/// Lets one test at a time write and run a mock sidecar. A process started by one test inherits
/// a script another test still has open for writing, and Linux then refuses to run that script
/// ("Text file busy").
fn sidecar_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "homeworky-wave63-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp");
    dir
}

fn minimal_pdf_bytes(text: &str) -> Vec<u8> {
    let body = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET");
    let objs = [
        "1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n".to_owned(),
        "2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n".to_owned(),
        "3 0 obj << /Type /Page /Parent 2 0 R /Resources << /Font << /F1 4 0 R >> >> /MediaBox [0 0 612 792] /Contents 5 0 R >> endobj\n".to_owned(),
        "4 0 obj << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> endobj\n".to_owned(),
        format!(
            "5 0 obj << /Length {} >> stream\n{body}\nendstream endobj\n",
            body.len()
        ),
    ];
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for obj in &objs {
        offsets.push(pdf.len());
        pdf.push_str(obj);
    }
    let xref_offset = pdf.len();
    pdf.push_str("xref\n0 6\n0000000000 65535 f \n");
    for off in offsets {
        let _ = writeln!(pdf, "{off:010} 00000 n ");
    }
    let _ = write!(
        pdf,
        "trailer << /Size 6 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
    );
    pdf.into_bytes()
}

fn create_mock_sidecar(dir: &Path, name: &str, mode: &str) -> PathBuf {
    #[cfg(windows)]
    {
        let p = dir.join(format!("{name}.cmd"));
        let script = match mode {
            "marker-file" => {
                "@echo off\r\nif not \"%OPENAI_API_KEY%\"==\"\" exit /b 9\r\nfor %%A in (%*) do set \"LAST=%%~A\"\r\n(\r\n  echo # Section One\r\n  echo Formula: $a^2 + b^2 = c^2$\r\n  echo ^| Param ^| Val ^|\r\n  echo ^|---^|---^|\r\n  echo ^| alpha ^| 0.5 ^|\r\n) > \"%LAST%\\out.md\"\r\nexit /b 0\r\n"
            }
            "docling-stdout" => {
                "@echo off\r\nif not \"%OPENAI_API_KEY%\"==\"\" exit /b 9\r\necho # Docling Output\r\necho $$\\nabla \\cdot E = \\frac{\\rho}{\\varepsilon_0}$$\r\nexit /b 0\r\n"
            }
            "sleep" => "@echo off\r\nping -n 4 127.0.0.1 >nul 2>&1\r\nexit /b 0\r\n",
            _ => "@echo off\r\nexit /b 0\r\n",
        };
        fs::write(&p, script).expect("write cmd");
        p
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join(name);
        let script = match mode {
            "marker-file" => {
                "#!/bin/sh\nif [ -n \"$OPENAI_API_KEY\" ]; then exit 9; fi\nfor arg in \"$@\"; do last=\"$arg\"; done\nprintf '# Section One\\nFormula: $a^2 + b^2 = c^2$\\n| Param | Val |\\n|---|---|\\n| alpha | 0.5 |\\n' > \"$last/out.md\"\n"
            }
            "docling-stdout" => {
                "#!/bin/sh\nif [ -n \"$OPENAI_API_KEY\" ]; then exit 9; fi\nprintf '# Docling Output\\n$$\\\\nabla \\\\cdot E = \\\\frac{\\\\rho}{\\\\varepsilon_0}$$\\n'\n"
            }
            "sleep" => "#!/bin/sh\nsleep 4\n",
            _ => "#!/bin/sh\nexit 0\n",
        };
        fs::write(&p, script).expect("write sh");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).expect("chmod");
        p
    }
}

#[test]
fn sidecar_bridge_parses_formulas_tables_scrubs_keys_and_enforces_guards() {
    let _serial = sidecar_lock();
    let dir = temp_dir("bridge");
    let pdf = dir.join("paper.pdf");
    fs::write(&pdf, minimal_pdf_bytes("Two column study text")).expect("write pdf");

    let marker_bin = create_mock_sidecar(&dir, "mock-marker", "marker-file");
    let marker_res = extract_pdf_with_sidecar_binary(
        PdfSidecarKind::Auto,
        &marker_bin,
        &pdf,
        Duration::from_secs(5),
    )
    .expect("marker file extraction");
    assert_eq!(marker_res.backend, PdfSidecarKind::Marker);
    assert!(
        marker_res.markdown.contains("Section One"),
        "got: {}",
        marker_res.markdown
    );
    assert_eq!(marker_res.formula_count, 1);
    assert_eq!(marker_res.table_count, 1);
    assert_eq!(count_latex_formulas(&marker_res.markdown), 1);
    assert_eq!(count_markdown_tables(&marker_res.markdown), 1);

    let docling_bin = create_mock_sidecar(&dir, "mock-docling", "docling-stdout");
    let docling_res = extract_pdf_with_sidecar_binary(
        PdfSidecarKind::Docling,
        &docling_bin,
        &pdf,
        Duration::from_secs(5),
    )
    .expect("docling stdout extraction");
    assert_eq!(docling_res.backend, PdfSidecarKind::Docling);
    assert!(docling_res.markdown.contains("Docling Output"));
    assert_eq!(docling_res.formula_count, 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sidecar_guards_reject_timeouts_bad_magic_and_fallback_when_absent() {
    let _serial = sidecar_lock();
    let dir = temp_dir("guards");
    let pdf = dir.join("paper.pdf");
    fs::write(&pdf, minimal_pdf_bytes("Two column study text")).expect("write pdf");
    let docling_bin = create_mock_sidecar(&dir, "mock-docling", "docling-stdout");

    // Timeout enforcement kills stalled sidecar binary promptly.
    let sleep_bin = create_mock_sidecar(&dir, "mock-sleep", "sleep");
    let timeout_err = extract_pdf_with_sidecar_binary(
        PdfSidecarKind::Docling,
        &sleep_bin,
        &pdf,
        Duration::from_millis(200),
    )
    .expect_err("must time out");
    assert!(
        timeout_err.to_string().contains("timed out"),
        "{timeout_err}"
    );

    // Rejects non-PDF magic bytes, missing files, directories, and empty outputs.
    let fake_pdf = dir.join("fake.pdf");
    fs::write(&fake_pdf, "not a pdf").expect("write fake");
    assert!(matches!(
        extract_pdf_with_sidecar_binary(
            PdfSidecarKind::Docling,
            &docling_bin,
            &fake_pdf,
            Duration::from_secs(2)
        ),
        Err(DocError::Format(_))
    ));
    assert!(matches!(
        extract_pdf_with_sidecar_binary(
            PdfSidecarKind::Docling,
            &docling_bin,
            &dir.join("missing.pdf"),
            Duration::from_secs(2)
        ),
        Err(DocError::Format(_))
    ));
    assert!(matches!(
        extract_pdf_with_sidecar_binary(
            PdfSidecarKind::Docling,
            &docling_bin,
            &dir,
            Duration::from_secs(2)
        ),
        Err(DocError::Format(_))
    ));

    let empty_bin = create_mock_sidecar(&dir, "mock-empty", "empty");
    assert!(matches!(
        extract_pdf_with_sidecar_binary(
            PdfSidecarKind::Docling,
            &empty_bin,
            &pdf,
            Duration::from_secs(2)
        ),
        Err(DocError::Format(_))
    ));

    // Unified extract_document with optional sidecar falls back cleanly to pure-Rust PDF text
    // when sidecar is absent on PATH or returns cleanly when enhanced.
    assert!(DocError::SidecarUnavailable.to_string().contains("docling"));
    let doc = extract_document(
        &pdf,
        &ExtractOptions {
            pdf_sidecar: Some(PdfSidecarKind::Auto),
            ..ExtractOptions::default()
        },
    )
    .expect("fallback extract_document ok");
    assert_eq!(doc.kind, DocumentKind::PdfText);
    assert!(
        doc.text
            .as_deref()
            .unwrap_or("")
            .contains("Two column study text")
    );

    #[cfg(unix)]
    {
        let link = dir.join("sym.pdf");
        if std::os::unix::fs::symlink(&pdf, &link).is_ok() {
            assert!(matches!(
                extract_pdf_with_sidecar_binary(
                    PdfSidecarKind::Docling,
                    &docling_bin,
                    &link,
                    Duration::from_secs(2)
                ),
                Err(DocError::Format(_))
            ));
        }
    }

    let _ = fs::remove_dir_all(&dir);
}
