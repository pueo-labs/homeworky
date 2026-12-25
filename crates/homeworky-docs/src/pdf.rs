//! Pure-Rust PDF text extraction and scanned-PDF / `AcroForm` field detection via `lopdf`.

use std::path::Path;

use lopdf::{Document, Object};

use crate::security::{MAX_ARCHIVE_BYTES, read_bounded_bytes};
use crate::{DocError, FormField};

/// Classification of a PDF document after local text extraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfExtractKind {
    /// Extractable text layer found across one or more pages.
    ReadableText,
    /// Document contains pages with negligible text (likely scanned or image-only).
    ScannedOrImageOnly,
}

/// Result of extracting text and form metadata from a local `.pdf` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfExtract {
    /// Whether readable text was found or the PDF appears scanned/image-only.
    pub kind: PdfExtractKind,
    /// Total number of pages in the PDF.
    pub page_count: usize,
    /// 1-based page numbers with negligible extractable text (likely scanned images).
    pub unreadable_pages: Vec<u32>,
    /// Extracted UTF-8 text (empty when [`PdfExtractKind::ScannedOrImageOnly`]).
    pub text: String,
    /// Interactive `AcroForm` field names discovered in `/AcroForm/Fields`, if any.
    pub form_fields: Vec<FormField>,
}

/// Minimum non-whitespace characters required to consider a PDF as having a readable text layer.
const MIN_READABLE_CHARS: usize = 16;
/// Minimum non-whitespace characters on an individual page before flagging it as a coverage gap.
const MIN_PAGE_READABLE_CHARS: usize = 8;

/// Extracts readable text and `AcroForm` field names from a local PDF file in pure Rust.
///
/// # Errors
///
/// Returns [`DocError`] if the file exceeds size limits, cannot be read, or is malformed PDF.
pub fn extract_pdf(path: &Path) -> Result<PdfExtract, DocError> {
    let bytes = read_bounded_bytes(path, MAX_ARCHIVE_BYTES)?;
    let doc = Document::load_mem(&bytes)
        .map_err(|err| DocError::Format(format!("invalid PDF '{}': {err}", path.display())))?;

    let pages = doc.get_pages();
    let page_count = pages.len();
    let mut page_texts = Vec::new();
    let mut unreadable_pages = Vec::new();

    for &page_num in pages.keys() {
        let cleaned = doc
            .extract_text(&[page_num])
            .ok()
            .map_or_default(|raw| normalize_pdf_text(&raw));
        let page_chars = cleaned.chars().filter(|c| !c.is_whitespace()).count();
        if page_chars < MIN_PAGE_READABLE_CHARS {
            unreadable_pages.push(page_num);
        }
        if !cleaned.is_empty() {
            page_texts.push(cleaned);
        }
    }

    let combined = page_texts.join("\n\n");
    let non_ws_chars = combined.chars().filter(|c| !c.is_whitespace()).count();
    let form_fields = discover_acroform_fields(&doc);

    let (kind, text) = if non_ws_chars >= MIN_READABLE_CHARS {
        (PdfExtractKind::ReadableText, combined)
    } else {
        (PdfExtractKind::ScannedOrImageOnly, String::new())
    };

    Ok(PdfExtract {
        kind,
        page_count,
        unreadable_pages,
        text,
        form_fields,
    })
}

fn normalize_pdf_text(raw: &str) -> String {
    let mut lines = Vec::new();
    for line in raw.lines() {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !collapsed.is_empty() {
            lines.push(collapsed);
        }
    }
    lines.join("\n")
}

fn discover_acroform_fields(doc: &Document) -> Vec<FormField> {
    let mut fields = Vec::new();
    let Ok(catalog) = doc.catalog() else {
        return fields;
    };
    let Ok(acro_obj) = catalog.get(b"AcroForm") else {
        return fields;
    };
    let Some(acro_dict) = resolve_dict(doc, acro_obj) else {
        return fields;
    };
    let Ok(fields_obj) = acro_dict.get(b"Fields") else {
        return fields;
    };
    let Some(field_refs) = resolve_array(doc, fields_obj) else {
        return fields;
    };
    for (idx, item) in field_refs.iter().enumerate() {
        if let Some(dict) = resolve_dict(doc, item) {
            let name = dict
                .get(b"T")
                .ok()
                .and_then(|o| pdf_string_to_rust(doc, o))
                .unwrap_or_else(|| format!("field_{}", idx + 1));
            let current = dict
                .get(b"V")
                .ok()
                .and_then(|o| pdf_string_to_rust(doc, o))
                .unwrap_or_default();
            fields.push(FormField {
                name,
                label: None,
                current_value: current,
            });
        }
    }
    fields
}

fn resolve_dict<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a lopdf::Dictionary> {
    match obj {
        Object::Reference(id) => doc.get_dictionary(*id).ok(),
        Object::Dictionary(d) => Some(d),
        _ => None,
    }
}

fn resolve_array<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a [Object]> {
    match obj {
        Object::Reference(id) => doc.get_object(*id).ok()?.as_array().ok().map(Vec::as_slice),
        Object::Array(a) => Some(a.as_slice()),
        _ => None,
    }
}

fn pdf_string_to_rust(doc: &Document, obj: &Object) -> Option<String> {
    let resolved = match obj {
        Object::Reference(id) => doc.get_object(*id).ok()?,
        other => other,
    };
    match resolved {
        Object::String(bytes, _) | Object::Name(bytes) => {
            Some(String::from_utf8_lossy(bytes).trim().to_owned())
        }
        _ => None,
    }
}
