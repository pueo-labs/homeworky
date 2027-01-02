//! Pure-Rust `OpenDocument` Text (`.odt`) text extraction and `form:current-value` form fill-in
//! following ODF 1.3 Part 2 & Part 3.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::path::Path;

use homeworky::paths::write_atomic;
use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::{Reader, Writer, XmlVersion};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::numbering::{OdfNumbers, attribute, labelled};
use crate::security::{
    MAX_ARCHIVE_BYTES, MAX_ENTRY_UNCOMPRESSED_BYTES, MAX_TOTAL_UNCOMPRESSED_BYTES,
    ensure_parent_dir, open_bounded_file, read_bounded_stream, read_bounded_zip_entry,
    validate_zip_archive,
};
use crate::{DocError, FillReport, FormField};

/// Most spaces that one `text:s` adds.
const MAX_SPACES: usize = 40;

/// Result of extracting readable text and form controls from an `.odt` package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OdtExtract {
    /// Clean UTF-8 text extracted from `content.xml`.
    pub text: String,
    /// Discovered `<form:text>` and `<form:textarea>` controls.
    pub form_fields: Vec<FormField>,
}

/// Extracts readable text and ODF form control metadata from a local `.odt` file.
///
/// # Errors
///
/// Returns [`DocError`] on I/O, ZIP security limit, or XML parse failure.
pub fn extract_odt(path: &Path) -> Result<OdtExtract, DocError> {
    let file = open_bounded_file(path, MAX_ARCHIVE_BYTES)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| DocError::Format(format!("invalid ODT archive '{}': {e}", path.display())))?;
    validate_zip_archive(&mut archive)?;

    let content_bytes =
        read_bounded_zip_entry(&mut archive, "content.xml", MAX_ENTRY_UNCOMPRESSED_BYTES)?;
    let styles = read_bounded_zip_entry(&mut archive, "styles.xml", MAX_ENTRY_UNCOMPRESSED_BYTES)
        .unwrap_or_default();
    let (text, form_fields) =
        parse_odt_content_xml(&content_bytes, OdfNumbers::read(&styles, &content_bytes))?;
    Ok(OdtExtract { text, form_fields })
}

fn parse_odt_content_xml(
    xml_bytes: &[u8],
    mut numbers: OdfNumbers,
) -> Result<(String, Vec<FormField>), DocError> {
    let mut reader = Reader::from_reader(xml_bytes);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut lines = Vec::new();
    let mut fields = Vec::new();
    let mut in_text_block = false;
    let mut current = String::new();
    let mut label = None;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let qn = e.name();
                let loc = local_name(qn.as_ref());
                if loc == "p" || loc == "h" {
                    in_text_block = true;
                    current.clear();
                    label = numbers.next(e);
                } else if loc == "list" {
                    numbers.open_list(e);
                } else if loc == "list-item" || loc == "list-header" {
                    numbers.open_item(e, loc == "list-item");
                } else if loc == "text" || loc == "textarea" {
                    maybe_record_odt_field(e, &mut fields);
                }
            }
            Ok(Event::Empty(ref e)) => {
                let qn = e.name();
                let loc = local_name(qn.as_ref());
                if loc == "text" || loc == "textarea" {
                    maybe_record_odt_field(e, &mut fields);
                } else if loc == "p" || loc == "h" {
                    if let Some((label, level)) = numbers.next(e) {
                        lines.push(labelled(&label, level, ""));
                    }
                } else if loc == "s" && in_text_block {
                    let count = attribute(e, "c").and_then(|c| c.parse().ok()).unwrap_or(1);
                    current.extend(std::iter::repeat_n(' ', count.clamp(1, MAX_SPACES)));
                } else if loc == "tab" && in_text_block {
                    current.push('\t');
                }
            }
            Ok(Event::Text(ref e)) if in_text_block => {
                current.push_str(&e.xml10_content());
            }
            Ok(Event::GeneralRef(ref e)) if in_text_block => {
                if let Some(resolved) = resolve_xml_entity(e) {
                    current.push_str(&resolved);
                }
            }
            Ok(Event::End(ref e)) => {
                let qn = e.name();
                let loc = local_name(qn.as_ref());
                if loc == "p" || loc == "h" {
                    let (label, level) = label.take().unwrap_or_default();
                    let text = labelled(&label, level, current.trim());
                    if !text.is_empty() {
                        lines.push(text);
                    }
                    current.clear();
                    in_text_block = false;
                } else if loc == "list" {
                    numbers.close_list();
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => {
                return Err(DocError::Format(format!("malformed ODT XML: {err}")));
            }
        }
        buf.clear();
    }

    Ok((lines.join("\n"), fields))
}

fn resolve_xml_entity(e: &BytesRef<'_>) -> Option<String> {
    if let Ok(Some(ch)) = e.resolve_char_ref() {
        return Some(ch.to_string());
    }
    match e.as_ref() {
        "amp" => Some("&".into()),
        "lt" => Some("<".into()),
        "gt" => Some(">".into()),
        "quot" => Some("\"".into()),
        "apos" => Some("'".into()),
        _ => None,
    }
}

fn local_name(raw: &str) -> &str {
    raw.rsplit(':').next().unwrap_or(raw)
}

fn attr_value(e: &BytesStart<'_>, name: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == name
            && let Ok(val) = attr.normalized_value(XmlVersion::default())
        {
            return Some(val.into_owned());
        }
    }
    None
}

fn maybe_record_odt_field(e: &BytesStart<'_>, fields: &mut Vec<FormField>) {
    if !e.name().as_ref().starts_with("form:") {
        return;
    }
    let name = attr_value(e, "form:name")
        .or_else(|| attr_value(e, "form:id"))
        .unwrap_or_else(|| format!("control_{}", fields.len() + 1));
    let label = attr_value(e, "form:label");
    let current_value = attr_value(e, "form:current-value")
        .or_else(|| attr_value(e, "form:value"))
        .unwrap_or_default();
    fields.push(FormField {
        name,
        label,
        current_value,
    });
}

/// Updates `form:current-value` on matched `<form:text>` / `<form:textarea>` controls in an
/// `.odt` archive, preserving uncompressed `mimetype` as entry 0 per ODF 1.3 Part 2.
///
/// # Errors
///
/// Returns [`DocError`] on I/O, ZIP security limit, or XML rewrite failure.
pub fn fill_odt_form(
    src_path: &Path,
    dst_path: &Path,
    answers: &BTreeMap<String, String>,
) -> Result<FillReport, DocError> {
    let file = open_bounded_file(src_path, MAX_ARCHIVE_BYTES)?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| DocError::Format(format!("invalid ODT archive: {e}")))?;
    validate_zip_archive(&mut archive)?;

    let mut entries_ordered = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| DocError::Format(e.to_string()))?;
        let name = entry
            .name()
            .map_err(|e| DocError::Format(e.to_string()))?
            .into_owned();
        let method = entry.compression();
        let bytes = read_bounded_stream(entry, &name, MAX_ENTRY_UNCOMPRESSED_BYTES)?;
        entries_ordered.push((name, method, bytes));
    }

    // Enforce total uncompressed ceiling across the package.
    let total: u64 = entries_ordered.iter().map(|(_, _, b)| b.len() as u64).sum();
    if total > MAX_TOTAL_UNCOMPRESSED_BYTES {
        return Err(DocError::Format(
            "ODT uncompressed content exceeded total safety limit".into(),
        ));
    }

    // ODF 1.3 Part 2 requires `mimetype` first and Stored (uncompressed).
    entries_ordered.sort_by_key(|(name, _, _)| i32::from(name != "mimetype"));

    let mut out_bytes = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(&mut out_bytes);
    let mut report = FillReport::default();

    for (name, method, bytes) in entries_ordered {
        let comp = if name == "mimetype" {
            CompressionMethod::Stored
        } else {
            method
        };
        let opts = SimpleFileOptions::default().compression_method(comp);
        writer
            .start_file(&name, opts)
            .map_err(|e| DocError::Format(e.to_string()))?;
        if name == "content.xml" {
            let (rewritten, rpt) = rewrite_odt_form_values(&bytes, answers)?;
            report = rpt;
            writer.write_all(&rewritten)?;
        } else {
            writer.write_all(&bytes)?;
        }
    }
    writer
        .finish()
        .map_err(|e| DocError::Format(e.to_string()))?;
    ensure_parent_dir(dst_path)?;
    write_atomic(dst_path, &out_bytes.into_inner())?;
    Ok(report)
}

fn rewrite_odt_form_values(
    xml_bytes: &[u8],
    answers: &BTreeMap<String, String>,
) -> Result<(Vec<u8>, FillReport), DocError> {
    let mut reader = Reader::from_reader(xml_bytes);
    reader.config_mut().trim_text(false);
    let mut writer = Writer::new(Vec::with_capacity(xml_bytes.len()));
    let mut buf = Vec::new();
    let mut report = FillReport::default();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let updated = maybe_update_odt_control(&e, answers, &mut report);
                writer
                    .write_event(Event::Start(updated))
                    .map_err(|err| DocError::Format(err.to_string()))?;
            }
            Ok(Event::Empty(e)) => {
                let updated = maybe_update_odt_control(&e, answers, &mut report);
                writer
                    .write_event(Event::Empty(updated))
                    .map_err(|err| DocError::Format(err.to_string()))?;
            }
            Ok(Event::Eof) => break,
            Ok(other) => {
                writer
                    .write_event(other.into_owned())
                    .map_err(|err| DocError::Format(err.to_string()))?;
            }
            Err(err) => {
                return Err(DocError::Format(format!("malformed ODT XML: {err}")));
            }
        }
        buf.clear();
    }

    Ok((writer.into_inner(), report))
}

fn maybe_update_odt_control(
    e: &BytesStart<'_>,
    answers: &BTreeMap<String, String>,
    report: &mut FillReport,
) -> BytesStart<'static> {
    let qn = e.name();
    let raw_name = qn.as_ref();
    if raw_name != "form:text" && raw_name != "form:textarea" {
        return e.to_owned();
    }
    let ctrl_name = attr_value(e, "form:name").or_else(|| attr_value(e, "form:id"));
    let matched = ctrl_name.as_deref().and_then(|n| {
        answers.get(n).map(String::as_str).or_else(|| {
            answers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(n))
                .map(|(_, v)| v.as_str())
        })
    });
    let Some(new_val) = matched else {
        if let Some(n) = ctrl_name {
            report.unmatched_fields.push(n);
        }
        return e.to_owned();
    };

    report.fields_filled += 1;
    let mut rebuilt = BytesStart::new(raw_name.to_owned());
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() != "form:current-value" {
            rebuilt.push_attribute((attr.key.as_ref(), attr.value.as_ref()));
        }
    }
    rebuilt.push_attribute(("form:current-value", new_val));
    rebuilt
}
