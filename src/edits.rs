//! Section- and paragraph-scoped structured editing (`EditSet`, zero external dependencies).
//!
//! Solves the whole-draft truncation ceiling (`~1,800` words) and redundant decode cost
//! described in Issue #35 (`AdaEdit` / `LongWriter` style):
//! - The engine assigns deterministic paragraph IDs (`P1..Pn`) under protected Markdown
//!   headings (`#` / `##`), keeping fenced code blocks intact as single atomic blocks so
//!   `##` lines inside code examples are never treated as headings.
//! - The model emits a small JSON [`EditSet`] (`replace`, `insert_after`, `delete`) keyed
//!   exclusively to engine-assigned IDs (no fragile line numbers or fuzzy matching).
//! - Edits are applied deterministically via an exact-ID ladder, persisted to
//!   `work/<job-id>/draft/edits-<stage>.json`, and verified through the same deterministic
//!   diff and citation-preservation guards as whole-draft stages.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::PathBuf;

use crate::json::{self, JsonValue};
use crate::paths::{JobLayout, write_atomic};

/// Maximum number of paragraph edits accepted in a single [`EditSet`].
pub const MAX_EDITS_PER_SET: usize = 64;
/// Maximum byte length accepted for one paragraph edit replacement/insertion.
pub const MAX_EDIT_TEXT_BYTES: usize = 32 * 1024;

/// One structural block inside an [`IndexedDocument`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocBlock {
    /// Heading line (`# ...` or `## ...`), preserved verbatim and never deleted by paragraph edits.
    Heading {
        /// Heading level (`1` for `# `, `2` for `## `).
        level: usize,
        /// Full heading line as written (trimmed of trailing newline).
        line: String,
    },
    /// Numbered editable paragraph or atomic fenced block (`P1`, `P2`, ...).
    Paragraph {
        /// Engine-assigned stable identifier (`"P1"`, `"P2"`, ...).
        id: String,
        /// Nearest enclosing `## ` heading, if any.
        section_heading: Option<String>,
        /// Block text (may span multiple lines for lists, tables, or fenced code blocks).
        text: String,
    },
}

/// Markdown document partitioned into protected headings and engine-numbered paragraphs (`P1..Pn`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedDocument {
    /// Ordered blocks representing the complete document.
    pub blocks: Vec<DocBlock>,
}

impl IndexedDocument {
    /// Parses `markdown` into protected headings and numbered paragraph blocks (`P1..Pn`),
    /// treating fenced code blocks (` ``` ` and `~~~`) as indivisible atomic blocks.
    #[must_use]
    pub fn parse(markdown: &str) -> Self {
        let mut blocks = Vec::new();
        let mut current_section: Option<String> = None;
        let mut para_buf: Vec<String> = Vec::new();
        let mut fence_char: Option<char> = None;
        let mut next_id = 1usize;

        let flush_para = |buf: &mut Vec<String>,
                          blocks: &mut Vec<DocBlock>,
                          section: &Option<String>,
                          next_id: &mut usize| {
            let text = buf.join("\n").trim().to_owned();
            buf.clear();
            if !text.is_empty() {
                let id = format!("P{}", *next_id);
                *next_id += 1;
                blocks.push(DocBlock::Paragraph {
                    id,
                    section_heading: section.clone(),
                    text,
                });
            }
        };

        for raw_line in markdown.lines() {
            let trimmed = raw_line.trim();
            if let Some(ch) = fence_char {
                para_buf.push(raw_line.to_owned());
                if (ch == '`' && trimmed.starts_with("```"))
                    || (ch == '~' && trimmed.starts_with("~~~"))
                {
                    fence_char = None;
                }
                continue;
            }
            if trimmed.starts_with("```") {
                fence_char = Some('`');
                para_buf.push(raw_line.to_owned());
                continue;
            }
            if trimmed.starts_with("~~~") {
                fence_char = Some('~');
                para_buf.push(raw_line.to_owned());
                continue;
            }
            if trimmed.is_empty() {
                flush_para(&mut para_buf, &mut blocks, &current_section, &mut next_id);
                continue;
            }
            if let Some(h2) = trimmed.strip_prefix("## ") {
                flush_para(&mut para_buf, &mut blocks, &current_section, &mut next_id);
                let heading_text = h2.trim().to_owned();
                current_section = Some(heading_text);
                blocks.push(DocBlock::Heading {
                    level: 2,
                    line: trimmed.to_owned(),
                });
                continue;
            }
            if trimmed.starts_with("# ") && !trimmed.starts_with("## ") {
                flush_para(&mut para_buf, &mut blocks, &current_section, &mut next_id);
                blocks.push(DocBlock::Heading {
                    level: 1,
                    line: trimmed.to_owned(),
                });
                continue;
            }
            para_buf.push(raw_line.to_owned());
        }
        flush_para(&mut para_buf, &mut blocks, &current_section, &mut next_id);

        Self { blocks }
    }

    /// Returns the number of editable paragraph blocks (`P1..Pn`).
    #[must_use]
    pub fn paragraph_count(&self) -> usize {
        self.blocks
            .iter()
            .filter(|b| matches!(b, DocBlock::Paragraph { .. }))
            .count()
    }

    /// Returns all paragraph IDs in document order.
    #[must_use]
    pub fn paragraph_ids(&self) -> Vec<String> {
        self.blocks
            .iter()
            .filter_map(|b| match b {
                DocBlock::Paragraph { id, .. } => Some(id.clone()),
                DocBlock::Heading { .. } => None,
            })
            .collect()
    }

    /// Returns the ID of the first paragraph whose text contains `needle` (case-insensitive),
    /// useful for pointing an agent directly to the paragraph needing an `edit_paragraph` fix.
    #[must_use]
    pub fn find_paragraph_containing(&self, needle: &str) -> Option<&str> {
        let probe: String = needle
            .split_whitespace()
            .take(8)
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        if probe.len() < 6 {
            return None;
        }
        for b in &self.blocks {
            if let DocBlock::Paragraph { id, text, .. } = b {
                let norm = text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_ascii_lowercase();
                if norm.contains(&probe) {
                    return Some(id.as_str());
                }
            }
        }
        None
    }

    /// Returns `(id, text)` pairs for all editable paragraphs in document order.
    #[must_use]
    pub fn paragraphs(&self) -> Vec<(&str, &str)> {
        self.blocks
            .iter()
            .filter_map(|b| match b {
                DocBlock::Paragraph { id, text, .. } => Some((id.as_str(), text.as_str())),
                DocBlock::Heading { .. } => None,
            })
            .collect()
    }

    /// Returns all distinct `## ` section headings in document order.
    #[must_use]
    pub fn section_headings(&self) -> Vec<String> {
        let mut out = Vec::new();
        for b in &self.blocks {
            if let DocBlock::Heading { level: 2, line } = b
                && let Some(title) = line.strip_prefix("## ")
            {
                out.push(title.trim().to_owned());
            }
        }
        out
    }

    /// Renders the document with `[P1]`, `[P2]`, ... tags before each editable paragraph so a
    /// model can return targeted JSON edits without re-typing unchanged text.
    #[must_use]
    pub fn render_numbered_for_prompt(&self) -> String {
        let mut out = String::new();
        for b in &self.blocks {
            match b {
                DocBlock::Heading { line, .. } => {
                    let _ = writeln!(out, "{line}\n");
                }
                DocBlock::Paragraph { id, text, .. } => {
                    let _ = writeln!(out, "[{id}] {text}\n");
                }
            }
        }
        out
    }

    /// Renders ONLY the numbered paragraphs under `section_heading` (case-insensitive match)
    /// so long documents can be revised one section at a time without growing prompt size.
    #[must_use]
    pub fn render_section_numbered(&self, section_heading: &str) -> Option<String> {
        let target = section_heading.trim();
        let mut out = String::new();
        let mut found = false;
        for b in &self.blocks {
            match b {
                DocBlock::Heading { level: 2, line } => {
                    if line
                        .strip_prefix("## ")
                        .is_some_and(|h| h.trim().eq_ignore_ascii_case(target))
                    {
                        found = true;
                        let _ = writeln!(out, "{line}\n");
                    }
                }
                DocBlock::Paragraph {
                    id,
                    section_heading: Some(sec),
                    text,
                } if sec.eq_ignore_ascii_case(target) => {
                    found = true;
                    let _ = writeln!(out, "[{id}] {text}\n");
                }
                _ => {}
            }
        }
        if found { Some(out) } else { None }
    }

    /// Deterministically reassembles clean Markdown with no `[P<n>]` markers.
    #[must_use]
    pub fn render_markdown(&self) -> String {
        let mut parts = Vec::with_capacity(self.blocks.len());
        for b in &self.blocks {
            match b {
                DocBlock::Heading { line, .. } => parts.push(line.as_str()),
                DocBlock::Paragraph { text, .. } => parts.push(text.as_str()),
            }
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!("{}\n", parts.join("\n\n"))
        }
    }
}

/// Supported paragraph-scoped edit operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditOp {
    /// Replace paragraph `id` with `text`.
    Replace,
    /// Insert a new paragraph containing `text` immediately after paragraph `id`.
    InsertAfter,
    /// Delete paragraph `id`.
    Delete,
}

impl EditOp {
    /// Parses an operation name (`replace`, `insert_after`, `delete`).
    ///
    /// # Errors
    ///
    /// Returns a descriptive error string on unsupported operation names.
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "replace" => Ok(Self::Replace),
            "insert_after" => Ok(Self::InsertAfter),
            "delete" => Ok(Self::Delete),
            other => Err(format!(
                "unsupported edit op '{other}' (expected replace, insert_after, or delete)"
            )),
        }
    }

    /// Canonical lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::InsertAfter => "insert_after",
            Self::Delete => "delete",
        }
    }
}

/// One exact-ID paragraph edit emitted by a model or tool call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParagraphEdit {
    /// Target engine-assigned paragraph ID (for example `"P3"`).
    pub id: String,
    /// Operation to apply.
    pub op: EditOp,
    /// Replacement or inserted text (ignored for `Delete`).
    pub text: String,
}

impl ParagraphEdit {
    /// Serializes this edit to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("id".into(), JsonValue::string(&self.id)),
            ("op".into(), JsonValue::string(self.op.as_str())),
            ("text".into(), JsonValue::string(&self.text)),
        ])
    }
}

/// Set of exact-ID paragraph edits returned by a structured edit pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditSet {
    /// Ordered edits to apply to an [`IndexedDocument`].
    pub edits: Vec<ParagraphEdit>,
}

impl EditSet {
    /// Strict JSON Schema for `response_format: json_schema` / Ollama `format` constrained decoding.
    #[must_use]
    pub fn json_schema() -> JsonValue {
        Self::build_json_schema(None)
    }

    /// Document-specific JSON Schema that constrains `"id"` via an exact `"enum"` of the
    /// document's `P1..Pn` paragraph IDs (for documents with `1..=120` paragraphs), preventing
    /// small local models from inventing invalid IDs such as `"edit_1"`.
    #[must_use]
    pub fn json_schema_for_doc(doc: &IndexedDocument) -> JsonValue {
        let ids = doc.paragraph_ids();
        if !ids.is_empty() && ids.len() <= 120 {
            Self::build_json_schema(Some(&ids))
        } else {
            Self::build_json_schema(None)
        }
    }

    fn build_json_schema(allowed_ids: Option<&[String]>) -> JsonValue {
        let mut id_prop = vec![("type".into(), JsonValue::string("string"))];
        if let Some(ids) = allowed_ids {
            id_prop.push((
                "enum".into(),
                JsonValue::Array(ids.iter().map(JsonValue::string).collect()),
            ));
        }
        JsonValue::Object(vec![
            ("type".into(), JsonValue::string("object")),
            (
                "properties".into(),
                JsonValue::Object(vec![(
                    "edits".into(),
                    JsonValue::Object(vec![
                        ("type".into(), JsonValue::string("array")),
                        ("maxItems".into(), JsonValue::u64(32)),
                        (
                            "items".into(),
                            JsonValue::Object(vec![
                                ("type".into(), JsonValue::string("object")),
                                (
                                    "properties".into(),
                                    JsonValue::Object(vec![
                                        ("id".into(), JsonValue::Object(id_prop)),
                                        (
                                            "op".into(),
                                            JsonValue::Object(vec![
                                                ("type".into(), JsonValue::string("string")),
                                                (
                                                    "enum".into(),
                                                    JsonValue::Array(vec![
                                                        JsonValue::string("replace"),
                                                        JsonValue::string("insert_after"),
                                                        JsonValue::string("delete"),
                                                    ]),
                                                ),
                                            ]),
                                        ),
                                        (
                                            "text".into(),
                                            JsonValue::Object(vec![(
                                                "type".into(),
                                                JsonValue::string("string"),
                                            )]),
                                        ),
                                    ]),
                                ),
                                (
                                    "required".into(),
                                    JsonValue::Array(vec![
                                        JsonValue::string("id"),
                                        JsonValue::string("op"),
                                        JsonValue::string("text"),
                                    ]),
                                ),
                                ("additionalProperties".into(), JsonValue::Bool(false)),
                            ]),
                        ),
                    ]),
                )]),
            ),
            (
                "required".into(),
                JsonValue::Array(vec![JsonValue::string("edits")]),
            ),
            ("additionalProperties".into(), JsonValue::Bool(false)),
        ])
    }

    /// Parses an [`EditSet`] from raw JSON text (stripping optional markdown code fences).
    ///
    /// # Errors
    ///
    /// Returns a descriptive error string when JSON syntax, schema, or operations are invalid.
    pub fn parse_from_json(raw: &str) -> Result<Self, String> {
        let cleaned = extract_json_object_slice(raw)
            .ok_or_else(|| "no JSON object found in edit response".to_owned())?;
        let val = json::parse(cleaned).map_err(|e| format!("invalid EditSet JSON: {e}"))?;
        let arr = val
            .get("edits")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| "EditSet JSON missing 'edits' array".to_owned())?;
        if arr.len() > MAX_EDITS_PER_SET {
            return Err(format!(
                "EditSet exceeds limit ({} > {MAX_EDITS_PER_SET})",
                arr.len()
            ));
        }

        let mut edits = Vec::with_capacity(arr.len());
        for (idx, item) in arr.iter().enumerate() {
            let id = item
                .get_str("id")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("edit[{idx}] missing non-empty 'id'"))?;
            let op_raw = item.get_str("op").unwrap_or("replace");
            let op = EditOp::parse(op_raw)?;
            let text = item.get_str("text").unwrap_or("").trim().to_owned();
            if text.len() > MAX_EDIT_TEXT_BYTES {
                return Err(format!(
                    "edit[{idx}] text exceeds {MAX_EDIT_TEXT_BYTES}-byte limit"
                ));
            }
            if matches!(op, EditOp::Replace | EditOp::InsertAfter) && text.is_empty() {
                return Err(format!(
                    "edit[{idx}] ({}) requires non-empty 'text'",
                    op.as_str()
                ));
            }
            edits.push(ParagraphEdit {
                id: id.to_owned(),
                op,
                text,
            });
        }
        Ok(Self { edits })
    }

    /// Applies all edits via an exact-ID ladder (never fuzzy matching).
    ///
    /// Rejects unknown IDs, duplicate conflicting operations targeting the same ID, and
    /// edits that would delete every paragraph in the document.
    ///
    /// # Errors
    ///
    /// Returns a descriptive error string if any edit references an unknown or conflicting ID.
    pub fn apply_exact(&self, doc: &IndexedDocument) -> Result<(String, usize), String> {
        if self.edits.is_empty() {
            return Ok((doc.render_markdown(), 0));
        }

        let valid_ids: HashSet<&str> = doc
            .blocks
            .iter()
            .filter_map(|b| match b {
                DocBlock::Paragraph { id, .. } => Some(id.as_str()),
                DocBlock::Heading { .. } => None,
            })
            .collect();

        let mut replace_or_delete: HashMap<&str, &ParagraphEdit> = HashMap::new();
        let mut inserts: HashMap<&str, Vec<&str>> = HashMap::new();

        for edit in &self.edits {
            if !valid_ids.contains(edit.id.as_str()) {
                return Err(format!("unknown paragraph id '{}'", edit.id));
            }
            match edit.op {
                EditOp::Replace | EditOp::Delete => {
                    if replace_or_delete.insert(edit.id.as_str(), edit).is_some() {
                        return Err(format!("duplicate edit targeting paragraph '{}'", edit.id));
                    }
                }
                EditOp::InsertAfter => {
                    inserts
                        .entry(edit.id.as_str())
                        .or_default()
                        .push(edit.text.as_str());
                }
            }
        }

        let mut out_blocks = Vec::with_capacity(doc.blocks.len() + self.edits.len());
        let mut applied = 0usize;
        let mut remaining_paragraphs = 0usize;

        for block in &doc.blocks {
            match block {
                DocBlock::Heading { .. } => out_blocks.push(block.clone()),
                DocBlock::Paragraph {
                    id,
                    section_heading,
                    text,
                } => {
                    if let Some(ed) = replace_or_delete.get(id.as_str()) {
                        applied += 1;
                        match ed.op {
                            EditOp::Replace => {
                                remaining_paragraphs += 1;
                                out_blocks.push(DocBlock::Paragraph {
                                    id: id.clone(),
                                    section_heading: section_heading.clone(),
                                    text: ed.text.clone(),
                                });
                            }
                            EditOp::Delete | EditOp::InsertAfter => {}
                        }
                    } else {
                        remaining_paragraphs += 1;
                        out_blocks.push(DocBlock::Paragraph {
                            id: id.clone(),
                            section_heading: section_heading.clone(),
                            text: text.clone(),
                        });
                    }
                    if let Some(after_list) = inserts.get(id.as_str()) {
                        for ins in after_list {
                            applied += 1;
                            remaining_paragraphs += 1;
                            out_blocks.push(DocBlock::Paragraph {
                                id: format!("{id}+"),
                                section_heading: section_heading.clone(),
                                text: (*ins).to_owned(),
                            });
                        }
                    }
                }
            }
        }

        if doc.paragraph_count() > 0 && remaining_paragraphs == 0 {
            return Err("EditSet would delete every paragraph in the document".into());
        }

        let updated = IndexedDocument { blocks: out_blocks };
        Ok((updated.render_markdown(), applied))
    }

    /// Serializes this edit set to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            (
                "edits".into(),
                JsonValue::Array(self.edits.iter().map(ParagraphEdit::to_json).collect()),
            ),
        ])
    }

    /// Persists this edit set to `work/<job-id>/draft/edits-<stage>.json` for audit/replay.
    ///
    /// # Errors
    ///
    /// Returns [`io::Error`] on write failure.
    pub fn write_stage_edits(&self, layout: &JobLayout, stage: &str) -> io::Result<PathBuf> {
        let safe_stage: String = stage
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let slug = if safe_stage.is_empty() {
            "stage"
        } else {
            &safe_stage
        };
        fs::create_dir_all(layout.draft_dir())?;
        let path = layout.draft_dir().join(format!("edits-{slug}.json"));
        write_atomic(&path, self.to_json().to_pretty_string().as_bytes())?;
        Ok(path)
    }
}

/// Appends one edit-apply outcome (`well_formed`, `applied_count`, `fallback`) to
/// `work/<job-id>/notes/edit-apply-stats.jsonl` so model edit-schema reliability is measured.
pub fn record_edit_apply_stat(
    layout: &JobLayout,
    stage: &str,
    model: &str,
    well_formed: bool,
    applied_count: usize,
    used_fallback: bool,
) {
    let _ = fs::create_dir_all(layout.notes_dir());
    let path = layout.notes_dir().join("edit-apply-stats.jsonl");
    let line = JsonValue::Object(vec![
        ("stage".into(), JsonValue::string(stage)),
        ("model".into(), JsonValue::string(model)),
        ("well_formed".into(), JsonValue::Bool(well_formed)),
        ("applied_count".into(), JsonValue::u64(applied_count as u64)),
        ("used_fallback".into(), JsonValue::Bool(used_fallback)),
    ])
    .to_compact_string();
    let mut existing = fs::read_to_string(&path).unwrap_or_default();
    if !existing.is_empty() && !existing.ends_with('\n') {
        existing.push('\n');
    }
    existing.push_str(&line);
    existing.push('\n');
    let _ = write_atomic(&path, existing.as_bytes());
}

fn extract_json_object_slice(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let start = trimmed.find('{')?;
    let bytes = trimmed.as_bytes();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (idx, &b) in bytes.iter().enumerate().skip(start) {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&trimmed[start..=idx]);
                }
            }
            _ => {}
        }
    }
    None
}
