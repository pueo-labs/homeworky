//! Pure-Rust OOXML (`.docx`) text extraction, content-control form fill-in (`w:sdt`),
//! and Markdown-to-DOCX composer (`zip` + `quick-xml`, zero external binaries required).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{Cursor, Write};
use std::path::Path;

use homeworky::math::{MathDocument, MathSpan, Piece, ScriptPlace};
use homeworky::paths::write_atomic;
use quick_xml::events::{BytesEnd, BytesRef, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer, XmlVersion};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::numbering::{WordItem, WordNumbers, labelled};
use crate::omml::{MATH_NAMESPACE, display_equation, inline_equation};
use crate::security::{
    MAX_ARCHIVE_BYTES, MAX_ENTRY_UNCOMPRESSED_BYTES, MAX_TOTAL_UNCOMPRESSED_BYTES,
    ensure_parent_dir, open_bounded_file, read_bounded_stream, read_bounded_zip_entry,
    validate_zip_archive,
};
use crate::{DocError, FillReport, FormField};

/// Result of extracting readable text and form controls from a `.docx` archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocxExtract {
    /// Clean UTF-8 text (paragraphs and Markdown-formatted tables).
    pub text: String,
    /// Discovered content controls (`w:sdt`) and legacy form fields (`w:ffData`).
    pub form_fields: Vec<FormField>,
}

/// Extracts readable paragraphs, tables, and form field metadata from a local `.docx` file.
///
/// # Errors
///
/// Returns [`DocError`] on I/O, ZIP security guard, or XML parsing failure.
pub fn extract_docx(path: &Path) -> Result<DocxExtract, DocError> {
    let file = open_bounded_file(path, MAX_ARCHIVE_BYTES)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| DocError::Format(format!("invalid DOCX archive '{}': {e}", path.display())))?;
    validate_zip_archive(&mut archive)?;

    let mut sections = Vec::new();
    let mut form_fields = Vec::new();
    let mut part = |name| {
        read_bounded_zip_entry(&mut archive, name, MAX_ENTRY_UNCOMPRESSED_BYTES).unwrap_or_default()
    };
    let numbering = part("word/numbering.xml");
    let styles = part("word/styles.xml");
    let numbers = || WordNumbers::read(&numbering, &styles);

    if let Ok(header_bytes) = read_bounded_zip_entry(
        &mut archive,
        "word/header1.xml",
        MAX_ENTRY_UNCOMPRESSED_BYTES,
    ) && let Ok((hdr_text, _)) = parse_word_xml(&header_bytes, numbers())
        && !hdr_text.trim().is_empty()
    {
        sections.push(hdr_text);
    }

    let doc_bytes = read_bounded_zip_entry(
        &mut archive,
        "word/document.xml",
        MAX_ENTRY_UNCOMPRESSED_BYTES,
    )?;
    let (body_text, fields) = parse_word_xml(&doc_bytes, numbers())?;
    if !body_text.trim().is_empty() {
        sections.push(body_text);
    }
    form_fields.extend(fields);

    Ok(DocxExtract {
        text: sections.join("\n\n"),
        form_fields,
    })
}

#[derive(Default)]
struct SdtCapture {
    active: bool,
    in_content: bool,
    tag: Option<String>,
    alias: Option<String>,
    text: String,
}

#[derive(Default)]
struct WordParseState {
    output_lines: Vec<String>,
    fields: Vec<FormField>,
    table_depth: usize,
    table_row_index: usize,
    current_row_cells: Vec<String>,
    in_cell: bool,
    current_para: String,
    in_para: bool,
    in_text: bool,
    sdt: SdtCapture,
    numbers: WordNumbers,
    item: WordItem,
    /// Inside the properties that a tracked change replaced.
    in_old_properties: bool,
}

impl WordParseState {
    fn flush_paragraph(&mut self) {
        let item = std::mem::take(&mut self.item);
        let (label, level) = self.numbers.next(&item).unwrap_or_default();
        let level = if self.in_cell { 0 } else { level };
        let text = labelled(&label, level, self.current_para.trim());
        if !text.is_empty() {
            if self.in_cell {
                if let Some(cell) = self.current_row_cells.last_mut() {
                    if !cell.is_empty() {
                        cell.push(' ');
                    }
                    cell.push_str(&text);
                }
            } else {
                self.output_lines.push(text);
            }
        }
        self.current_para.clear();
    }

    fn flush_table_row(&mut self) {
        if self.current_row_cells.is_empty() {
            return;
        }
        let cleaned: Vec<String> = self
            .current_row_cells
            .drain(..)
            .map(|c| c.replace('|', "/").trim().to_owned())
            .collect();
        if cleaned.iter().all(String::is_empty) {
            return;
        }
        self.output_lines
            .push(format!("| {} |", cleaned.join(" | ")));
        if self.table_row_index == 0 {
            let sep = vec!["---"; cleaned.len()].join(" | ");
            self.output_lines.push(format!("| {sep} |"));
        }
        self.table_row_index += 1;
    }

    /// Notes the style and the list of the paragraph that is being read.
    fn note_list(&mut self, e: &BytesStart<'_>) {
        if !self.in_para || self.in_old_properties {
            return;
        }
        match local_name(e.name().as_ref()) {
            "pStyle" => self.item.style = attr_val(e, "val"),
            "numId" => self.item.list = attr_val(e, "val"),
            "ilvl" => self.item.level = attr_val(e, "val").and_then(|v| v.parse().ok()),
            _ => {}
        }
    }

    fn finish_sdt(&mut self) {
        if self.sdt.tag.is_some() || self.sdt.alias.is_some() {
            let name = self
                .sdt
                .tag
                .take()
                .or_else(|| self.sdt.alias.clone())
                .unwrap_or_else(|| format!("field_{}", self.fields.len() + 1));
            self.fields.push(FormField {
                name,
                label: self.sdt.alias.take(),
                current_value: self.sdt.text.trim().to_owned(),
            });
        }
        self.sdt = SdtCapture::default();
    }
}

fn parse_word_xml(
    xml_bytes: &[u8],
    numbers: WordNumbers,
) -> Result<(String, Vec<FormField>), DocError> {
    let mut reader = Reader::from_reader(xml_bytes);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut st = WordParseState {
        numbers,
        ..WordParseState::default()
    };

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => handle_word_start(e, &mut st),
            Ok(Event::Empty(ref e)) => handle_word_empty(e, &mut st),
            Ok(Event::Text(ref e)) => {
                if st.in_text {
                    let txt = e.xml10_content();
                    if st.in_para {
                        st.current_para.push_str(&txt);
                    }
                    if st.sdt.active && st.sdt.in_content {
                        st.sdt.text.push_str(&txt);
                    }
                }
            }
            Ok(Event::GeneralRef(ref e)) => {
                if st.in_text
                    && let Some(resolved) = resolve_xml_entity(e)
                {
                    if st.in_para {
                        st.current_para.push_str(&resolved);
                    }
                    if st.sdt.active && st.sdt.in_content {
                        st.sdt.text.push_str(&resolved);
                    }
                }
            }
            Ok(Event::End(ref e)) => handle_word_end(e, &mut st),
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => {
                return Err(DocError::Format(format!(
                    "malformed DOCX XML at byte {}: {err}",
                    reader.error_position()
                )));
            }
        }
        buf.clear();
    }

    Ok((st.output_lines.join("\n"), st.fields))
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

fn attr_val(e: &BytesStart<'_>, target_local: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        if local_name(attr.key.as_ref()) == target_local
            && let Ok(val) = attr.normalized_value(XmlVersion::default())
        {
            return Some(val.into_owned());
        }
    }
    None
}

fn handle_word_start(e: &BytesStart<'_>, st: &mut WordParseState) {
    st.note_list(e);
    match local_name(e.name().as_ref()) {
        "tbl" => {
            st.table_depth += 1;
            if st.table_depth == 1 {
                st.table_row_index = 0;
            }
        }
        "tr" if st.table_depth > 0 => {
            st.current_row_cells.clear();
        }
        "tc" if st.table_depth > 0 => {
            st.in_cell = true;
            st.current_row_cells.push(String::new());
        }
        "p" => {
            st.in_para = true;
            st.current_para.clear();
            st.item = WordItem::default();
        }
        "pPrChange" => st.in_old_properties = true,
        "t" => st.in_text = true,
        "sdt" => {
            st.sdt = SdtCapture {
                active: true,
                ..SdtCapture::default()
            };
        }
        "sdtContent" if st.sdt.active => st.sdt.in_content = true,
        "tag" if st.sdt.active => {
            if let Some(v) = attr_val(e, "val") {
                st.sdt.tag = Some(v);
            }
        }
        "alias" if st.sdt.active => {
            if let Some(v) = attr_val(e, "val") {
                st.sdt.alias = Some(v);
            }
        }
        "name" => {
            if let Some(v) = attr_val(e, "val")
                && !st.sdt.active
            {
                st.fields.push(FormField {
                    name: v,
                    label: None,
                    current_value: String::new(),
                });
            }
        }
        _ => {}
    }
}

fn handle_word_empty(e: &BytesStart<'_>, st: &mut WordParseState) {
    st.note_list(e);
    match local_name(e.name().as_ref()) {
        "tab" if st.in_para => st.current_para.push('\t'),
        "br" | "cr" if st.in_para => st.current_para.push(' '),
        "tag" if st.sdt.active => {
            if let Some(v) = attr_val(e, "val") {
                st.sdt.tag = Some(v);
            }
        }
        "alias" if st.sdt.active => {
            if let Some(v) = attr_val(e, "val") {
                st.sdt.alias = Some(v);
            }
        }
        "name" if !st.sdt.active => {
            if let Some(v) = attr_val(e, "val") {
                st.fields.push(FormField {
                    name: v,
                    label: None,
                    current_value: String::new(),
                });
            }
        }
        _ => {}
    }
}

fn handle_word_end(e: &BytesEnd<'_>, st: &mut WordParseState) {
    match local_name(e.name().as_ref()) {
        "t" => st.in_text = false,
        "pPrChange" => st.in_old_properties = false,
        "p" => {
            st.flush_paragraph();
            st.in_para = false;
        }
        "tc" => st.in_cell = false,
        "tr" if st.table_depth > 0 => st.flush_table_row(),
        "tbl" => {
            st.table_depth = st.table_depth.saturating_sub(1);
            if st.table_depth == 0 {
                st.table_row_index = 0;
            }
        }
        "sdtContent" => st.sdt.in_content = false,
        "sdt" => st.finish_sdt(),
        _ => {}
    }
}

/// Fills matched `<w:sdt>` content controls in `src_path` and writes the updated `.docx`
/// atomically to `dst_path`, leaving all styles, headers, media, and untouched parts intact.
///
/// Keys in `answers` match either `<w:tag w:val="..."/>` or `<w:alias w:val="..."/>` (exact or
/// case-insensitive).
///
/// # Errors
///
/// Returns [`DocError`] on I/O, ZIP security limit, or XML rewrite failure.
pub fn fill_docx_form(
    src_path: &Path,
    dst_path: &Path,
    answers: &BTreeMap<String, String>,
) -> Result<FillReport, DocError> {
    let file = open_bounded_file(src_path, MAX_ARCHIVE_BYTES)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| DocError::Format(format!("invalid DOCX archive: {e}")))?;
    validate_zip_archive(&mut archive)?;

    let mut out_bytes = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(&mut out_bytes);
    let mut total_uncompressed: u64 = 0;
    let mut report = FillReport::default();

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
        total_uncompressed = total_uncompressed.saturating_add(bytes.len() as u64);
        if total_uncompressed > MAX_TOTAL_UNCOMPRESSED_BYTES {
            return Err(DocError::Format(
                "DOCX uncompressed content exceeded total safety limit".into(),
            ));
        }

        let options = SimpleFileOptions::default().compression_method(method);
        writer
            .start_file(&name, options)
            .map_err(|e| DocError::Format(e.to_string()))?;
        if name == "word/document.xml" {
            let (rewritten, rpt) = rewrite_docx_sdt_controls(&bytes, answers)?;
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

fn lookup_answer<'a>(
    answers: &'a BTreeMap<String, String>,
    tag: Option<&str>,
    alias: Option<&str>,
) -> Option<&'a str> {
    for candidate in [tag, alias].into_iter().flatten() {
        if let Some(v) = answers.get(candidate) {
            return Some(v.as_str());
        }
        if let Some((_, v)) = answers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(candidate))
        {
            return Some(v.as_str());
        }
    }
    None
}

fn rewrite_docx_sdt_controls(
    xml_bytes: &[u8],
    answers: &BTreeMap<String, String>,
) -> Result<(Vec<u8>, FillReport), DocError> {
    let mut reader = Reader::from_reader(xml_bytes);
    reader.config_mut().trim_text(false);
    let mut writer = Writer::new(Vec::with_capacity(xml_bytes.len()));
    let mut buf = Vec::new();
    let mut report = FillReport::default();

    let mut in_sdt = false;
    let mut sdt_tag: Option<String> = None;
    let mut sdt_alias: Option<String> = None;
    let mut in_sdt_content = false;
    let mut active_replacement: Option<String> = None;
    let mut replaced_first_text = false;
    let mut in_text_element = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let loc = local_name(e.name().as_ref()).to_owned();
                if loc == "sdt" {
                    in_sdt = true;
                    sdt_tag = None;
                    sdt_alias = None;
                    active_replacement = None;
                    replaced_first_text = false;
                } else if in_sdt && loc == "tag" {
                    sdt_tag = attr_val(&e, "val");
                } else if in_sdt && loc == "alias" {
                    sdt_alias = attr_val(&e, "val");
                } else if in_sdt && loc == "sdtContent" {
                    in_sdt_content = true;
                    if let Some(val) =
                        lookup_answer(answers, sdt_tag.as_deref(), sdt_alias.as_deref())
                    {
                        active_replacement = Some(val.to_owned());
                        report.fields_filled += 1;
                    } else if let Some(name) = sdt_tag.clone().or_else(|| sdt_alias.clone()) {
                        report.unmatched_fields.push(name);
                    }
                } else if in_sdt_content && active_replacement.is_some() && loc == "t" {
                    in_text_element = true;
                }
                writer
                    .write_event(Event::Start(e.into_owned()))
                    .map_err(|err| DocError::Format(err.to_string()))?;
            }
            Ok(Event::Empty(e)) => {
                let loc = local_name(e.name().as_ref()).to_owned();
                if in_sdt && loc == "tag" {
                    sdt_tag = attr_val(&e, "val");
                } else if in_sdt && loc == "alias" {
                    sdt_alias = attr_val(&e, "val");
                }
                writer
                    .write_event(Event::Empty(e.into_owned()))
                    .map_err(|err| DocError::Format(err.to_string()))?;
            }
            Ok(Event::Text(e)) => {
                if in_sdt_content
                    && in_text_element
                    && let Some(ref repl) = active_replacement
                {
                    if !replaced_first_text {
                        writer
                            .write_event(Event::Text(BytesText::new(repl)))
                            .map_err(|err| DocError::Format(err.to_string()))?;
                        replaced_first_text = true;
                    }
                } else {
                    writer
                        .write_event(Event::Text(e.into_owned()))
                        .map_err(|err| DocError::Format(err.to_string()))?;
                }
            }
            Ok(Event::End(e)) => {
                let loc = local_name(e.name().as_ref()).to_owned();
                if loc == "t" {
                    in_text_element = false;
                } else if loc == "sdtContent" {
                    in_sdt_content = false;
                    active_replacement = None;
                } else if loc == "sdt" {
                    in_sdt = false;
                }
                writer
                    .write_event(Event::End(e.into_owned()))
                    .map_err(|err| DocError::Format(err.to_string()))?;
            }
            Ok(Event::Eof) => break,
            Ok(other) => {
                writer
                    .write_event(other.into_owned())
                    .map_err(|err| DocError::Format(err.to_string()))?;
            }
            Err(err) => {
                return Err(DocError::Format(format!("malformed DOCX XML: {err}")));
            }
        }
        buf.clear();
    }

    Ok((writer.into_inner(), report))
}

/// Composes a clean, standards-compliant `.docx` Word document directly from Markdown in pure
/// Rust (zero external tools required) and writes it atomically to `out_path`.
///
/// # Errors
///
/// Returns [`DocError`] on ZIP assembly or atomic write failure.
pub fn export_markdown_to_docx(
    markdown: &str,
    title: &str,
    out_path: &Path,
) -> Result<(), DocError> {
    let (markdown, pictures) = crate::picture::Pictures::take(markdown, out_path.parent());
    let document_xml = pictures.place(build_document_xml(&markdown));
    let content_types_xml = pictures.content_types(CONTENT_TYPES_XML);
    let doc_rels_xml = pictures.relationships(DOC_RELS_XML);
    let core_xml = build_core_props_xml(title);

    let mut out_bytes = Cursor::new(Vec::new());
    let mut zip = ZipWriter::new(&mut out_bytes);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let entries: [(&str, &str); 6] = [
        ("[Content_Types].xml", &content_types_xml),
        ("_rels/.rels", ROOT_RELS_XML),
        ("word/_rels/document.xml.rels", &doc_rels_xml),
        ("word/styles.xml", STYLES_XML),
        ("docProps/core.xml", &core_xml),
        ("word/document.xml", &document_xml),
    ];

    for (name, content) in entries {
        zip.start_file(name, opts)
            .map_err(|e| DocError::Format(e.to_string()))?;
        zip.write_all(content.as_bytes())?;
    }
    for (name, png) in pictures.parts() {
        zip.start_file(name, opts)
            .map_err(|e| DocError::Format(e.to_string()))?;
        zip.write_all(png)?;
    }
    zip.finish().map_err(|e| DocError::Format(e.to_string()))?;

    ensure_parent_dir(out_path)?;
    write_atomic(out_path, &out_bytes.into_inner())?;
    Ok(())
}

fn build_document_xml(markdown: &str) -> String {
    let mut body = String::new();
    let doc = MathDocument::parse(markdown);
    let lines: Vec<&str> = doc.text.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        if let Some(next) = emit_code_block(&lines, i, &mut body) {
            i = next;
            continue;
        }
        if let Some(span) = doc.display_line(trimmed) {
            emit_display_math(&mut body, span);
            i += 1;
            continue;
        }
        if trimmed.starts_with('|') && trimmed.ends_with('|') {
            i = emit_docx_table(&lines, i, &mut body, &doc);
            continue;
        }
        if let Some(h1) = trimmed.strip_prefix("# ") {
            emit_styled_para(&mut body, "Heading1", h1.trim(), false, &doc);
            i += 1;
            continue;
        }
        if let Some(h2) = trimmed.strip_prefix("## ") {
            emit_styled_para(&mut body, "Heading2", h2.trim(), false, &doc);
            i += 1;
            continue;
        }
        if let Some(h3) = trimmed
            .strip_prefix("### ")
            .or_else(|| trimmed.strip_prefix("#### "))
        {
            emit_styled_para(&mut body, "Heading3", h3.trim(), false, &doc);
            i += 1;
            continue;
        }
        if let Some(q) = trimmed.strip_prefix('>') {
            emit_styled_para(&mut body, "Quote", q.trim(), false, &doc);
            i += 1;
            continue;
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            body.push_str(
                "<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"4\" w:color=\"CCCCCC\"/></w:pBdr></w:pPr></w:p>",
            );
            i += 1;
            continue;
        }
        if trimmed.starts_with('_')
            && trimmed.ends_with('_')
            && trimmed.len() > 4
            && !trimmed.starts_with("__")
        {
            let clean = trimmed.trim_matches('_').trim();
            emit_styled_para(&mut body, "Notice", clean, true, &doc);
            i += 1;
            continue;
        }
        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            emit_bullet_para(&mut body, "\u{2022}  ", item.trim(), &doc);
            i += 1;
            continue;
        }
        if let Some((prefix, rest)) = parse_numbered(trimmed) {
            emit_bullet_para(&mut body, &format!("{prefix}  "), rest, &doc);
            i += 1;
            continue;
        }

        // Plain paragraph
        emit_styled_para(&mut body, "Normal", trimmed, false, &doc);
        i += 1;
    }

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
xmlns:m=\"{MATH_NAMESPACE}\">\
<w:body>{body}\
<w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>\
</w:body></w:document>"
    )
}

/// Writes a fenced code block word for word and returns the line after it.
fn emit_code_block(lines: &[&str], start: usize, out: &mut String) -> Option<usize> {
    let opening = lines[start].trim();
    let mark = ["```", "~~~"]
        .into_iter()
        .find(|m| opening.starts_with(m))?;
    let length = lines[start + 1..]
        .iter()
        .position(|l| l.trim().starts_with(mark))
        .unwrap_or(lines.len() - start - 1);
    let code = &lines[start + 1..start + 1 + length];
    if !code.is_empty() {
        out.push_str("<w:p><w:pPr><w:pStyle w:val=\"Normal\"/></w:pPr>");
        emit_run(out, &code.join("\n"), false, false, true);
        out.push_str("</w:p>");
    }
    Some((start + length + 2).min(lines.len()))
}

fn emit_display_math(out: &mut String, span: &MathSpan) {
    out.push_str("<w:p><w:pPr><w:pStyle w:val=\"Normal\"/></w:pPr>");
    match &span.math {
        Some(math) => out.push_str(&display_equation(math)),
        None => emit_run(out, &span.raw, false, false, false),
    }
    out.push_str("</w:p>");
}

/// Writes one styled stretch of text with its formulas as Word equations.
fn emit_text(out: &mut String, text: &str, bold: bool, italic: bool, doc: &MathDocument) {
    for piece in doc.pieces(text) {
        match piece {
            Piece::Text(t) => emit_run(out, &t.replace("\\$", "$"), bold, italic, false),
            Piece::Math(span) => match &span.math {
                Some(_) if let Some(runs) = span.script_runs() => {
                    for (place, text) in runs {
                        emit_script_run(out, &text, bold, italic, place);
                    }
                }
                Some(math) => out.push_str(&inline_equation(math)),
                // Unsupported source stays exactly as the writer typed it.
                None => emit_run(out, &span.raw, bold, italic, false),
            },
        }
    }
}

/// Writes a raised or lowered part of a word, as in `H$_2$O`.
fn emit_script_run(out: &mut String, text: &str, bold: bool, italic: bool, place: ScriptPlace) {
    let align = match place {
        ScriptPlace::Line => return emit_run(out, text, bold, italic, false),
        ScriptPlace::Below => "subscript",
        ScriptPlace::Above => "superscript",
    };
    let _ = write!(
        out,
        "<w:r><w:rPr>{}{}<w:vertAlign w:val=\"{align}\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
        if bold { "<w:b/>" } else { "" },
        if italic { "<w:i/>" } else { "" },
        xml_escape(text)
    );
}

fn emit_docx_table(lines: &[&str], start: usize, out: &mut String, doc: &MathDocument) -> usize {
    out.push_str(
        "<w:tbl><w:tblPr><w:tblBorders>\
<w:top w:val=\"single\" w:sz=\"4\" w:color=\"D4D4D8\"/>\
<w:left w:val=\"none\"/>\
<w:bottom w:val=\"single\" w:sz=\"4\" w:color=\"D4D4D8\"/>\
<w:right w:val=\"none\"/>\
<w:insideH w:val=\"single\" w:sz=\"4\" w:color=\"E4E4E7\"/>\
<w:insideV w:val=\"none\"/>\
</w:tblBorders></w:tblPr><w:tblGrid>",
    );
    for _ in lines[start].trim().trim_matches('|').split('|') {
        out.push_str("<w:gridCol/>");
    }
    out.push_str("</w:tblGrid>");
    let mut i = start;
    let mut row_idx = 0usize;
    while i < lines.len() {
        let t = lines[i].trim();
        if !(t.starts_with('|') && t.ends_with('|')) {
            break;
        }
        let cells: Vec<&str> = t.trim_matches('|').split('|').map(str::trim).collect();
        let is_sep = !cells.is_empty()
            && cells
                .iter()
                .all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')));
        if is_sep {
            i += 1;
            continue;
        }
        out.push_str("<w:tr>");
        for cell in cells {
            out.push_str("<w:tc><w:p>");
            if row_idx == 0 {
                emit_text(out, cell, true, false, doc);
            } else {
                emit_inline_runs(out, cell, false, doc);
            }
            out.push_str("</w:p></w:tc>");
        }
        out.push_str("</w:tr>");
        row_idx += 1;
        i += 1;
    }
    out.push_str("</w:tbl>");
    i
}

fn emit_styled_para(
    out: &mut String,
    style: &str,
    text: &str,
    force_italic: bool,
    doc: &MathDocument,
) {
    let _ = write!(out, "<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr>");
    emit_inline_runs(out, text, force_italic, doc);
    out.push_str("</w:p>");
}

fn emit_bullet_para(out: &mut String, prefix: &str, text: &str, doc: &MathDocument) {
    out.push_str(
        "<w:p><w:pPr><w:pStyle w:val=\"Normal\"/><w:ind w:left=\"540\" w:hanging=\"270\"/></w:pPr>",
    );
    let _ = write!(
        out,
        "<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>",
        xml_escape(prefix)
    );
    emit_inline_runs(out, text, false, doc);
    out.push_str("</w:p>");
}

fn emit_inline_runs(out: &mut String, text: &str, force_italic: bool, doc: &MathDocument) {
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**")
            && end > 0
        {
            let span = &after[..end];
            emit_text(out, span, true, force_italic, doc);
            rest = &after[end + 2..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
            && end > 0
        {
            let span = &after[..end];
            emit_run(out, span, false, force_italic, true);
            rest = &after[end + 1..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('*')
            && let Some(end) = after.find('*')
            && end > 0
        {
            let span = &after[..end];
            emit_text(out, span, false, true, doc);
            rest = &after[end + 1..];
            continue;
        }
        // Skip the first character, not the first byte: it can be a letter such as `é`.
        let next_special = rest
            .char_indices()
            .skip(1)
            .find(|(_, c)| matches!(c, '*' | '`'))
            .map_or(rest.len(), |(idx, _)| idx);
        emit_text(out, &rest[..next_special], false, force_italic, doc);
        rest = &rest[next_special..];
    }
}

fn emit_run(out: &mut String, text: &str, bold: bool, italic: bool, code: bool) {
    if text.is_empty() {
        return;
    }
    out.push_str("<w:r>");
    if bold || italic || code {
        out.push_str("<w:rPr>");
        // Word expects the font before bold and italic.
        if code {
            out.push_str("<w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\"/>");
        }
        if bold {
            out.push_str("<w:b/>");
        }
        if italic {
            out.push_str("<w:i/>");
        }
        out.push_str("</w:rPr>");
    }
    for (i, line) in text.lines().enumerate() {
        if i > 0 {
            out.push_str("<w:br/>");
        }
        let _ = write!(
            out,
            "<w:t xml:space=\"preserve\">{}</w:t>",
            xml_escape(line)
        );
    }
    out.push_str("</w:r>");
}

fn parse_numbered(trimmed: &str) -> Option<(&str, &str)> {
    let dot = trimmed.find(". ")?;
    if dot == 0 || dot > 4 || !trimmed[..dot].chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((&trimmed[..=dot], trimmed[dot + 2..].trim()))
}

pub(crate) fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

fn build_core_props_xml(title: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
<dc:title>{}</dc:title>\
<dc:description>Draft to consider generated locally by homeworky.</dc:description>\
</cp:coreProperties>",
        xml_escape(title)
    )
}

const CONTENT_TYPES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
  <Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>
</Types>"#;

const ROOT_RELS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
</Relationships>"#;

const DOC_RELS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:style w:type="paragraph" w:default="1" w:styleId="Normal">
    <w:name w:val="Normal"/>
    <w:pPr><w:spacing w:after="140" w:line="276" w:lineRule="auto"/></w:pPr>
    <w:rPr><w:color w:val="18181B"/><w:sz w:val="22"/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Heading1">
    <w:name w:val="heading 1"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr><w:spacing w:before="240" w:after="160"/></w:pPr>
    <w:rPr><w:b/><w:color w:val="18181B"/><w:sz w:val="34"/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Heading2">
    <w:name w:val="heading 2"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr><w:spacing w:before="220" w:after="100"/></w:pPr>
    <w:rPr><w:b/><w:color w:val="18181B"/><w:sz w:val="26"/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Heading3">
    <w:name w:val="heading 3"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr><w:spacing w:before="160" w:after="80"/></w:pPr>
    <w:rPr><w:b/><w:color w:val="3F3F46"/><w:sz w:val="23"/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Quote">
    <w:name w:val="Quote"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr>
      <w:pBdr><w:left w:val="single" w:sz="12" w:space="12" w:color="A1A1AA"/></w:pBdr>
      <w:ind w:left="480"/>
    </w:pPr>
    <w:rPr><w:i/><w:color w:val="52525B"/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Notice">
    <w:name w:val="Notice"/>
    <w:basedOn w:val="Normal"/>
    <w:pPr><w:spacing w:before="200" w:after="80"/></w:pPr>
    <w:rPr><w:i/><w:color w:val="71717A"/><w:sz w:val="19"/></w:rPr>
  </w:style>
</w:styles>"#;
