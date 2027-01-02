//! Pure-Rust PDF text extraction and scanned-PDF / `AcroForm` field detection via `lopdf`.

use std::path::Path;
use std::time::{Duration, Instant};

use lopdf::{Document, LoadOptions, Object, ObjectId};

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

/// How much of a PDF is read before giving up on it.
#[derive(Clone, Copy, Debug)]
struct ReadLimits {
    /// Unpacked size of one part of the file, or of the text instructions of one page.
    part_bytes: usize,
    /// Unpacked size of all pages and their fonts together.
    total_bytes: usize,
    /// Size of the text that is found.
    text_bytes: usize,
    time: Duration,
}

/// Far more than a long textbook needs. Reading takes many times the unpacked size in memory.
const READ_LIMITS: ReadLimits = ReadLimits {
    part_bytes: 8 * 1024 * 1024,
    total_bytes: 256 * 1024 * 1024,
    text_bytes: 32 * 1024 * 1024,
    time: Duration::from_secs(60),
};

/// Extracts readable text and `AcroForm` field names from a local PDF file in pure Rust.
///
/// A page that unpacks to far more data than a page of text is listed as unreadable.
///
/// # Errors
///
/// Returns [`DocError`] if the file exceeds size limits, takes too long to read, cannot be read,
/// or is malformed PDF.
pub fn extract_pdf(path: &Path) -> Result<PdfExtract, DocError> {
    extract_within(path, READ_LIMITS)
}

fn extract_within(path: &Path, limits: ReadLimits) -> Result<PdfExtract, DocError> {
    let started = Instant::now();
    let bytes = read_bounded_bytes(path, MAX_ARCHIVE_BYTES)?;
    let too_big = || {
        DocError::Format(format!(
            "'{}' holds too much data to read safely. Save just the pages you need as a new PDF \
             and attach that one.",
            path.display()
        ))
    };
    let options = LoadOptions::with_max_decompressed_size(limits.part_bytes);
    let doc = Document::load_mem_with_options(&bytes, options)
        .map_err(|err| DocError::Format(format!("invalid PDF '{}': {err}", path.display())))?;

    let pages = doc.get_pages();
    let page_count = pages.len();
    let mut page_texts = Vec::new();
    let mut unreadable_pages = Vec::new();
    let mut left = limits.total_bytes;
    let mut text_left = limits.text_bytes;
    let mut skipped = false;

    for (&page_num, &page_id) in &pages {
        if started.elapsed() > limits.time {
            return Err(DocError::Format(format!(
                "'{}' takes too long to read. Save just the pages you need as a new PDF and \
                 attach that one.",
                path.display()
            )));
        }
        let size = unpacked_size(&doc, page_id, limits.part_bytes);
        skipped |= size.is_none();
        left = left
            .checked_sub(size.unwrap_or(limits.part_bytes))
            .ok_or_else(too_big)?;
        let cleaned = size
            .and_then(|_| {
                doc.extract_text_with_limit(&[page_num], limits.part_bytes)
                    .ok()
            })
            .map_or_default(|raw| normalize_pdf_text(&raw));
        text_left = text_left.checked_sub(cleaned.len()).ok_or_else(too_big)?;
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
    if skipped && non_ws_chars < MIN_READABLE_CHARS {
        return Err(too_big());
    }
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

/// Unpacked size of what has to be read for the text of a page: its instructions and the
/// character tables of its fonts. `None` when that is more than `limit`.
fn unpacked_size(doc: &Document, page: ObjectId, limit: usize) -> Option<usize> {
    let too_large = |err: &lopdf::Error| {
        matches!(
            err,
            lopdf::Error::Decompress(lopdf::DecompressError::MemoryLimitExceeded { .. })
        )
    };
    let mut size = match doc.get_page_content_with_limit(page, limit) {
        Ok(content) => content.len(),
        Err(err) if too_large(&err) => return None,
        Err(_) => 0,
    };
    for font in doc.get_page_fonts(page).unwrap_or_default().values() {
        let table = font
            .get_deref(b"ToUnicode", doc)
            .and_then(Object::as_stream)
            .and_then(|s| s.decompressed_content_with_limit(limit.saturating_sub(size)));
        match table {
            Ok(table) => size += table.len(),
            Err(err) if too_large(&err) => return None,
            Err(_) => {}
        }
    }
    (size <= limit).then_some(size)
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use lopdf::{Document, Object, Stream, dictionary};

    use super::{READ_LIMITS, ReadLimits, extract_within};

    const SENTENCE: &str = "BT /F1 12 Tf (Explain how rain forms.) Tj ET\n";

    /// Saves a PDF with one compressed page for each of `pages`.
    fn pdf(name: &str, pages: &[Vec<u8>], font_table: Option<Vec<u8>>) -> PathBuf {
        let mut doc = Document::with_version("1.5");
        let parent = doc.new_object_id();
        let mut font = dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding",
        };
        if let Some(table) = font_table {
            font.set("ToUnicode", packed(&mut doc, table));
        }
        let font = doc.add_object(font);
        let kids: Vec<Object> = pages
            .iter()
            .map(|content| {
                let content = packed(&mut doc, content.clone());
                doc.add_object(dictionary! {
                    "Type" => "Page", "Parent" => parent, "Contents" => content,
                    "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
                    "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
                })
                .into()
            })
            .collect();
        let count = i64::try_from(kids.len()).expect("few pages");
        let tree = dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count };
        doc.objects.insert(parent, tree.into());
        let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => parent });
        doc.trailer.set("Root", root);
        let path = std::env::temp_dir().join(format!(
            "homeworky-text-limits-{}-{name}.pdf",
            std::process::id()
        ));
        doc.save(&path).expect("save");
        path
    }

    fn packed(doc: &mut Document, content: Vec<u8>) -> lopdf::ObjectId {
        let mut stream = Stream::new(dictionary! {}, content);
        stream.compress().expect("compress");
        doc.add_object(stream)
    }

    fn outcome(path: &PathBuf, limits: ReadLimits) -> Result<super::PdfExtract, String> {
        let found = extract_within(path, limits).map_err(|err| err.to_string());
        let _ = std::fs::remove_file(path);
        found
    }

    fn sentence() -> Vec<u8> {
        SENTENCE.as_bytes().to_vec()
    }

    #[test]
    fn a_small_file_that_unpacks_to_too_much_is_refused() {
        let huge = b"q Q ".repeat(READ_LIMITS.part_bytes / 4 + 1);
        let path = pdf("huge", &[huge], None);
        assert!(std::fs::metadata(&path).expect("size").len() < 100_000);
        let err = outcome(&path, READ_LIMITS).expect_err("too much data");
        assert!(err.contains("holds too much data"), "{err}");
    }

    #[test]
    fn a_page_with_too_much_data_is_listed_and_the_others_are_read() {
        let huge = b"q Q ".repeat(READ_LIMITS.part_bytes / 4 + 1);
        let path = pdf("one-huge", &[sentence(), huge], None);
        let found = outcome(&path, READ_LIMITS).expect("first page");
        assert!(found.text.contains("how rain forms"));
        assert_eq!(found.unreadable_pages, [2]);
    }

    #[test]
    fn a_huge_font_table_counts_too() {
        let table = vec![b' '; READ_LIMITS.part_bytes + 1];
        let path = pdf("font", &[sentence()], Some(table));
        let err = outcome(&path, READ_LIMITS).expect_err("too much data");
        assert!(err.contains("holds too much data"), "{err}");
    }

    #[test]
    fn many_pages_together_and_slow_files_are_refused() {
        let pages = vec![sentence(); 4];
        let three = ReadLimits {
            total_bytes: SENTENCE.len() * 3 + 10,
            ..READ_LIMITS
        };
        let err = outcome(&pdf("total", &pages, None), three).expect_err("total");
        assert!(err.contains("holds too much data"), "{err}");
        let short = ReadLimits {
            text_bytes: 30,
            ..READ_LIMITS
        };
        let err = outcome(&pdf("text", &pages, None), short).expect_err("text");
        assert!(err.contains("holds too much data"), "{err}");
        let no_time = ReadLimits {
            time: Duration::ZERO,
            ..READ_LIMITS
        };
        let err = outcome(&pdf("time", &pages, None), no_time).expect_err("time");
        assert!(err.contains("takes too long"), "{err}");
        let all = outcome(&pdf("fine", &pages, None), READ_LIMITS).expect("all pages");
        assert!(all.unreadable_pages.is_empty() && all.page_count == 4);
    }
}
