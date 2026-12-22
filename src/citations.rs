//! Publication-grade citation formatting (`APA 7`, `MLA 9`, `Chicago`, `IEEE`)
//! and `BibTeX` / `CSL-JSON` export (`Issue #29`, zero external dependencies).
//!
//! Translates grounded [`SourceRecord`] entries into standardized bibliography items,
//! in-text parenthetical or numbered references, `.bib` records, and `CSL-JSON` items
//! while keeping internal `[S<n>]` provenance intact inside `handoff.md`.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::json::JsonValue;
use crate::paths::write_atomic;
use crate::sources::{SourceKind, SourceRecord};

/// Supported publication citation formatting styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CitationStyleKind {
    /// APA 7th edition author-date style.
    Apa7,
    /// MLA 9th edition author-work style.
    Mla9,
    /// Chicago Manual of Style (17th edition author-date).
    Chicago,
    /// IEEE numbered bracketed style (`[1]`).
    Ieee,
}

impl CitationStyleKind {
    /// Parses a style name from requirements or CLI input, defaulting to [`CitationStyleKind::Apa7`].
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.contains("mla") {
            Self::Mla9
        } else if lower.contains("chicago") || lower.contains("turabian") {
            Self::Chicago
        } else if lower.contains("ieee") {
            Self::Ieee
        } else {
            Self::Apa7
        }
    }

    /// Canonical lowercase identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Apa7 => "apa",
            Self::Mla9 => "mla",
            Self::Chicago => "chicago",
            Self::Ieee => "ieee",
        }
    }
}

/// Structured bibliographic entry derived deterministically from one [`SourceRecord`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BibEntry {
    /// Internal source identifier (for example `"S1"`).
    pub source_id: String,
    /// Collision-resistant ASCII `BibTeX` key (for example `"s1_2022_solar"`).
    pub cite_key: String,
    /// Extracted author or organization labels.
    pub authors: Vec<String>,
    /// Extracted 4-digit publication year (`1900..=2100`), if detected.
    pub year: Option<String>,
    /// Clean single-line title.
    pub title: String,
    /// Source locator string, citation, or URL.
    pub url_or_citation: String,
    /// Optional container or archive label derived from [`SourceKind`].
    pub container: Option<String>,
    /// Retrieval epoch timestamp in seconds.
    pub accessed_epoch: u64,
}

impl BibEntry {
    /// Converts one [`SourceRecord`] into a clean bibliographic entry.
    #[must_use]
    pub fn from_source_record(rec: &SourceRecord) -> Self {
        let title = strip_controls(&rec.title);
        let url_or_citation = strip_controls(&rec.url_or_citation);
        let year = extract_year(&title).or_else(|| extract_year(&url_or_citation));
        let authors = infer_authors(rec, &url_or_citation);
        let container = match rec.kind {
            SourceKind::ProvidedReading => Some("Course Reading".to_owned()),
            SourceKind::NemaloBook => Some("Local Book Library".to_owned()),
            SourceKind::AuthorizedTranscript => Some("Course Lecture Transcript".to_owned()),
            SourceKind::SavedWebEvidence => Some("Web Archive".to_owned()),
            SourceKind::AuthorizedWebFetch => Some("Web Source".to_owned()),
            SourceKind::ModelResearch => Some("Model Research Note".to_owned()),
        };
        let cite_key = build_cite_key(&rec.id, year.as_deref(), &title);
        Self {
            source_id: rec.id.clone(),
            cite_key,
            authors,
            year,
            title,
            url_or_citation,
            container,
            accessed_epoch: rec.retrieved_at_epoch_secs,
        }
    }

    fn primary_author_label(&self) -> &str {
        self.authors
            .first()
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.title)
    }
}

fn strip_controls(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn extract_year(text: &str) -> Option<String> {
    for tok in text.split(|c: char| !c.is_ascii_digit()) {
        if tok.len() == 4
            && let Ok(yr) = tok.parse::<u16>()
            && (1900..=2100).contains(&yr)
        {
            return Some(tok.to_owned());
        }
    }
    None
}

fn infer_authors(rec: &SourceRecord, cite: &str) -> Vec<String> {
    let lower = cite.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://"))
        && let Some((head, _)) = cite.split_once('(')
    {
        let cand = head.trim().trim_end_matches(',').trim();
        if !cand.is_empty() && cand.len() <= 80 && cand != rec.title.trim() {
            return vec![cand.to_owned()];
        }
    }
    if !rec.route.trim().is_empty() && rec.kind == SourceKind::ModelResearch {
        return vec![format!("Model Research ({})", rec.route.trim())];
    }
    Vec::new()
}

fn build_cite_key(source_id: &str, year: Option<&str>, title: &str) -> String {
    let id_slug: String = source_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let yr_part = year.unwrap_or("nd");
    let word_slug: String = title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| w.len() >= 2)
        .unwrap_or("source")
        .chars()
        .take(16)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let base = if id_slug.is_empty() {
        "ref".to_owned()
    } else {
        id_slug
    };
    format!("{base}_{yr_part}_{word_slug}")
}

/// Formats an in-text citation token matching `style`.
#[must_use]
pub fn format_in_text_citation(
    entry: &BibEntry,
    style: CitationStyleKind,
    index_1based: usize,
) -> String {
    let who = entry.primary_author_label();
    let yr = entry.year.as_deref().unwrap_or("n.d.");
    match style {
        CitationStyleKind::Apa7 => format!("({who}, {yr})"),
        CitationStyleKind::Mla9 => format!("({who})"),
        CitationStyleKind::Chicago => format!("({who} {yr})"),
        CitationStyleKind::Ieee => format!("[{index_1based}]"),
    }
}

/// Formats a single reference-list entry matching `style`.
#[must_use]
pub fn format_bibliography_entry(
    entry: &BibEntry,
    style: CitationStyleKind,
    index_1based: usize,
) -> String {
    let raw_author = entry.authors.first().map_or("Anonymous", String::as_str);
    let author = raw_author.trim_end_matches('.');
    let title_clean = entry.title.trim_end_matches('.');
    let yr = entry.year.as_deref().unwrap_or("n.d.");
    let container = entry.container.as_deref().unwrap_or("Workspace Source");
    let locator = &entry.url_or_citation;

    match style {
        CitationStyleKind::Apa7 => {
            if entry.authors.is_empty() {
                format!("{title_clean}. ({yr}). {container}. {locator}")
            } else {
                format!("{author}. ({yr}). {title_clean}. {container}. {locator}")
            }
        }
        CitationStyleKind::Mla9 => {
            if entry.authors.is_empty() {
                format!("\"{title_clean}.\" {container}, {yr}, {locator}.")
            } else {
                format!("{author}. \"{title_clean}.\" {container}, {yr}, {locator}.")
            }
        }
        CitationStyleKind::Chicago => {
            if entry.authors.is_empty() {
                format!("\"{title_clean}.\" {container}, {yr}. {locator}.")
            } else {
                format!("{author}. {yr}. \"{title_clean}.\" {container}. {locator}.")
            }
        }
        CitationStyleKind::Ieee => {
            let prefix = if entry.authors.is_empty() {
                String::new()
            } else {
                format!("{raw_author}, ")
            };
            if locator.starts_with("http://") || locator.starts_with("https://") {
                format!(
                    "[{index_1based}] {prefix}\"{title_clean},\" {container}, {yr}. [Online]. Available: {locator}"
                )
            } else {
                format!("[{index_1based}] {prefix}\"{title_clean},\" {container}, {yr}, {locator}.")
            }
        }
    }
}

fn bibtex_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\\' => out.push_str("\\textbackslash{}"),
            '%' => out.push_str("\\%"),
            '\r' | '\n' | '\t' => out.push(' '),
            c if c.is_control() => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

fn sanitize_bibtex_key(raw: &str, fallback_idx: usize) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control() && !matches!(c, '{' | '}' | ',' | '%'))
        .collect();
    if cleaned.is_empty() {
        format!("source_{}", fallback_idx + 1)
    } else {
        cleaned
    }
}

/// Exports deduplicated-key `@misc` / `@article` entries as standard `BibTeX`.
#[must_use]
pub fn export_bibtex(entries: &[BibEntry]) -> String {
    let mut out = String::new();
    let mut seen_keys = HashSet::new();
    for (idx, e) in entries.iter().enumerate() {
        let base_key = sanitize_bibtex_key(&e.cite_key, idx);
        let mut key = base_key.clone();
        if !seen_keys.insert(key.clone()) {
            key = format!("{base_key}_{}", idx + 1);
            seen_keys.insert(key.clone());
        }
        let kind = if !e.authors.is_empty() && e.year.is_some() {
            "article"
        } else {
            "misc"
        };
        let _ = writeln!(out, "@{kind}{{{key},");
        let _ = writeln!(out, "  title = {{{}}},", bibtex_escape(&e.title));
        if !e.authors.is_empty() {
            let joined: Vec<String> = e.authors.iter().map(|a| bibtex_escape(a)).collect();
            let _ = writeln!(out, "  author = {{{}}},", joined.join(" and "));
        }
        if let Some(yr) = &e.year {
            let _ = writeln!(out, "  year = {{{}}},", bibtex_escape(yr));
        }
        if e.url_or_citation.starts_with("http://") || e.url_or_citation.starts_with("https://") {
            let _ = writeln!(out, "  url = {{{}}},", bibtex_escape(&e.url_or_citation));
        }
        let _ = writeln!(
            out,
            "  note = {{homeworky source {}}}",
            bibtex_escape(&e.source_id)
        );
        let _ = writeln!(out, "}}");
        let _ = writeln!(out);
    }
    out
}

/// Exports entries as standard `CSL-JSON` array suitable for `Zotero` / `Pandoc` `citeproc`.
#[must_use]
pub fn export_csl_json(entries: &[BibEntry]) -> JsonValue {
    let items: Vec<JsonValue> = entries
        .iter()
        .map(|e| {
            let item_type = if e.url_or_citation.starts_with("http") {
                "webpage"
            } else if !e.authors.is_empty() {
                "article-journal"
            } else {
                "document"
            };
            let mut fields = vec![
                ("id".into(), JsonValue::string(&e.cite_key)),
                ("type".into(), JsonValue::string(item_type)),
                ("title".into(), JsonValue::string(&e.title)),
            ];
            if !e.authors.is_empty() {
                let auth_arr = e
                    .authors
                    .iter()
                    .map(|a| JsonValue::Object(vec![("literal".into(), JsonValue::string(a))]))
                    .collect();
                fields.push(("author".into(), JsonValue::Array(auth_arr)));
            }
            if let Some(yr) = &e.year
                && let Ok(yr_num) = yr.parse::<u64>()
            {
                fields.push((
                    "issued".into(),
                    JsonValue::Object(vec![(
                        "date-parts".into(),
                        JsonValue::Array(vec![JsonValue::Array(vec![JsonValue::u64(yr_num)])]),
                    )]),
                ));
            }
            if e.url_or_citation.starts_with("http://") || e.url_or_citation.starts_with("https://")
            {
                fields.push(("URL".into(), JsonValue::string(&e.url_or_citation)));
            }
            JsonValue::Object(fields)
        })
        .collect();
    JsonValue::Array(items)
}

/// Writes `references.bib` and `references.csl.json` into `output_dir` when `sources` is non-empty.
///
/// # Errors
///
/// Returns an `io::Error` if writing to `output/<job-id>/` fails.
pub fn write_citation_exports(
    output_dir: &Path,
    sources: &[SourceRecord],
) -> io::Result<Option<(PathBuf, PathBuf)>> {
    if sources.is_empty() {
        return Ok(None);
    }
    fs::create_dir_all(output_dir)?;
    let entries: Vec<BibEntry> = sources.iter().map(BibEntry::from_source_record).collect();
    let bib_path = output_dir.join("references.bib");
    let csl_path = output_dir.join("references.csl.json");
    write_atomic(&bib_path, export_bibtex(&entries).as_bytes())?;
    write_atomic(
        &csl_path,
        export_csl_json(&entries).to_pretty_string().as_bytes(),
    )?;
    Ok(Some((bib_path, csl_path)))
}
