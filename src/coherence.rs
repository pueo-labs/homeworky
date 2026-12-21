//! Global document-wide cross-section coherence, repetition, directional
//! consistency, and acronym auditor (`Issue #27`, zero external dependencies).
//!
//! Catches long-form drafting failure modes missed by single-section checks:
//! looped/near-duplicate paragraphs across sections, unhedged opposing directional
//! claims on shared concepts across sections, undefined repeated acronyms, and
//! conflicting acronym expansions.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::PathBuf;

use crate::json::{self, JsonValue};
use crate::paths::{JobLayout, MAX_TEXT_FILE_BYTES, read_bounded_text_file, write_atomic};

/// Category of global cross-section coherence finding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoherenceKind {
    /// Two paragraphs share high 3-word shingle Jaccard overlap (`>= 0.65`).
    DuplicateParagraph,
    /// Two different sections assert opposing directional/modal claims on shared domain terms.
    CrossSectionDirectionalConflict,
    /// An uppercase acronym appears repeatedly (`>= 2` times) without an explicit expansion.
    UndefinedAcronym,
    /// An acronym is defined with conflicting expansions in different places.
    ConflictingAcronymExpansion,
}

impl CoherenceKind {
    /// Lowercase identifier written to `notes/coherence-report.json`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DuplicateParagraph => "duplicate_paragraph",
            Self::CrossSectionDirectionalConflict => "cross_section_directional_conflict",
            Self::UndefinedAcronym => "undefined_acronym",
            Self::ConflictingAcronymExpansion => "conflicting_acronym_expansion",
        }
    }
}

/// One global coherence issue identified across the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoherenceFinding {
    /// Classification of the finding.
    pub kind: CoherenceKind,
    /// Section heading where the first occurrence appears.
    pub section_a: String,
    /// Section heading where the conflicting or repeated occurrence appears.
    pub section_b: String,
    /// Concise human-readable description.
    pub detail: String,
}

impl CoherenceFinding {
    fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("kind".into(), JsonValue::string(self.kind.as_str())),
            ("section_a".into(), JsonValue::string(&self.section_a)),
            ("section_b".into(), JsonValue::string(&self.section_b)),
            ("detail".into(), JsonValue::string(&self.detail)),
        ])
    }
}

/// Summary coherence report persisted to `notes/coherence-report.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoherenceReport {
    /// Distinct Markdown sections analyzed.
    pub sections_checked: usize,
    /// Non-trivial paragraphs analyzed.
    pub paragraphs_checked: usize,
    /// All global coherence findings.
    pub findings: Vec<CoherenceFinding>,
    /// Bounded diagnostic coherence score (`0..=100`, never a predicted school grade).
    pub coherence_score_pct: u8,
}

impl CoherenceReport {
    /// Serializes to JSON for `notes/coherence-report.json`.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            (
                "sections_checked".into(),
                JsonValue::u64(self.sections_checked as u64),
            ),
            (
                "paragraphs_checked".into(),
                JsonValue::u64(self.paragraphs_checked as u64),
            ),
            (
                "coherence_score_pct".into(),
                JsonValue::u64(u64::from(self.coherence_score_pct)),
            ),
            (
                "finding_count".into(),
                JsonValue::u64(self.findings.len() as u64),
            ),
            (
                "findings".into(),
                JsonValue::Array(
                    self.findings
                        .iter()
                        .map(CoherenceFinding::to_json)
                        .collect(),
                ),
            ),
        ])
    }
}

struct DocParagraph {
    section: String,
    text: String,
}

/// Runs deterministic cross-section coherence checks over a composed or edited Markdown draft.
#[must_use]
pub fn audit_document_coherence(markdown: &str) -> CoherenceReport {
    let paragraphs = extract_section_paragraphs(markdown);
    let distinct_sections: HashSet<&str> = paragraphs.iter().map(|p| p.section.as_str()).collect();

    let mut findings = Vec::new();
    check_duplicate_paragraphs(&paragraphs, &mut findings);
    check_cross_section_directional(&paragraphs, &mut findings);
    check_acronyms(&paragraphs, &mut findings);

    let penalty = u8::try_from(findings.len().saturating_mul(15).min(100)).unwrap_or(100);
    CoherenceReport {
        sections_checked: distinct_sections.len(),
        paragraphs_checked: paragraphs.len(),
        coherence_score_pct: 100_u8.saturating_sub(penalty),
        findings,
    }
}

fn extract_section_paragraphs(markdown: &str) -> Vec<DocParagraph> {
    let mut section = String::from("Document");
    let mut cur_lines: Vec<String> = Vec::new();
    let mut out = Vec::new();
    let mut in_fence = false;

    let flush = |sec: &str, lines: &mut Vec<String>, out: &mut Vec<DocParagraph>| {
        if lines.is_empty() {
            return;
        }
        let text = lines.join(" ");
        lines.clear();
        if !text.trim().is_empty() {
            out.push(DocParagraph {
                section: sec.to_owned(),
                text,
            });
        }
    };

    for raw in markdown.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") {
            flush(&section, &mut cur_lines, &mut out);
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        if let Some(h) = trimmed
            .strip_prefix("## ")
            .or_else(|| trimmed.strip_prefix("### "))
        {
            flush(&section, &mut cur_lines, &mut out);
            h.trim().clone_into(&mut section);
            continue;
        }
        if trimmed.is_empty()
            || trimmed.starts_with("# ")
            || trimmed.starts_with("---")
            || trimmed.starts_with('|')
            || trimmed.starts_with("_Draft")
            || trimmed.starts_with("Name:")
            || trimmed.starts_with("Course:")
            || trimmed.starts_with("Date:")
        {
            flush(&section, &mut cur_lines, &mut out);
            continue;
        }
        cur_lines.push(trimmed.to_owned());
    }
    flush(&section, &mut cur_lines, &mut out);
    out
}

#[allow(clippy::cast_precision_loss)]
fn check_duplicate_paragraphs(paragraphs: &[DocParagraph], findings: &mut Vec<CoherenceFinding>) {
    let shingles: Vec<HashSet<String>> = paragraphs
        .iter()
        .map(|p| word_shingles_3(&p.text))
        .collect();
    for i in 0..paragraphs.len() {
        if shingles[i].len() < 10 {
            continue;
        }
        for j in (i + 1)..paragraphs.len() {
            if shingles[j].len() < 10 {
                continue;
            }
            let inter = shingles[i].intersection(&shingles[j]).count();
            let union = shingles[i].len() + shingles[j].len() - inter;
            let jaccard = if union == 0 {
                0.0
            } else {
                (inter as f64) / (union as f64)
            };
            if jaccard >= 0.65 {
                findings.push(CoherenceFinding {
                    kind: CoherenceKind::DuplicateParagraph,
                    section_a: paragraphs[i].section.clone(),
                    section_b: paragraphs[j].section.clone(),
                    detail: format!(
                        "Near-duplicate paragraph across '{}' and '{}' ({:.0}% 3-gram overlap).",
                        paragraphs[i].section,
                        paragraphs[j].section,
                        jaccard * 100.0
                    ),
                });
            }
        }
    }
}

fn word_shingles_3(text: &str) -> HashSet<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_ascii_lowercase)
        .filter(|w| !w.is_empty())
        .collect();
    words
        .windows(3)
        .map(|w| format!("{} {} {}", w[0], w[1], w[2]))
        .collect()
}

fn check_cross_section_directional(
    paragraphs: &[DocParagraph],
    findings: &mut Vec<CoherenceFinding>,
) {
    let mut sentences: Vec<(&str, String)> = Vec::new();
    for p in paragraphs {
        for raw in p.text.split(['.', '!', '?']) {
            let trimmed = raw.trim();
            if trimmed.split_whitespace().count() >= 5 {
                sentences.push((p.section.as_str(), trimmed.to_ascii_lowercase()));
            }
        }
    }

    let mut seen_pairs: HashSet<(String, String, &'static str)> = HashSet::new();
    for i in 0..sentences.len() {
        for j in (i + 1)..sentences.len() {
            if sentences[i].0 == sentences[j].0 {
                continue;
            }
            if has_contrast_cue(&sentences[i].1) || has_contrast_cue(&sentences[j].1) {
                continue;
            }
            let Some(label) = opposing_direction(&sentences[i].1, &sentences[j].1) else {
                continue;
            };
            if shared_domain_tokens(&sentences[i].1, &sentences[j].1) < 3 {
                continue;
            }
            let (s_a, s_b) = if sentences[i].0 <= sentences[j].0 {
                (sentences[i].0.to_owned(), sentences[j].0.to_owned())
            } else {
                (sentences[j].0.to_owned(), sentences[i].0.to_owned())
            };
            if seen_pairs.insert((s_a.clone(), s_b.clone(), label)) {
                findings.push(CoherenceFinding {
                    kind: CoherenceKind::CrossSectionDirectionalConflict,
                    section_a: sentences[i].0.to_owned(),
                    section_b: sentences[j].0.to_owned(),
                    detail: format!(
                        "Unhedged opposing {label} claims across '{}' and '{}'.",
                        sentences[i].0, sentences[j].0
                    ),
                });
            }
        }
    }
}

fn has_contrast_cue(lower: &str) -> bool {
    [
        "however",
        "whereas",
        "conversely",
        "in contrast",
        "although",
        "nevertheless",
        "despite",
        "on the other hand",
    ]
    .iter()
    .any(|cue| lower.contains(cue))
}

fn opposing_direction(a: &str, b: &str) -> Option<&'static str> {
    const PAIRS: &[(&str, &[&str], &[&str])] = &[
        (
            "increase/decrease",
            &[
                "increase",
                "increased",
                "increases",
                "rose",
                "grew",
                "higher",
            ],
            &[
                "decrease",
                "decreased",
                "decreases",
                "fell",
                "dropped",
                "declined",
                "lower",
                "reduced",
            ],
        ),
        (
            "allow/prohibit",
            &["allowed", "allows", "permitted", "permits", "legal"],
            &["prohibited", "prohibits", "banned", "forbidden", "illegal"],
        ),
        (
            "before/after",
            &["before", "prior", "preceded"],
            &["after", "subsequent"],
        ),
    ];

    let wa = split_word_set(a);
    let wb = split_word_set(b);
    for (label, side_a, side_b) in PAIRS {
        let a_hi = side_a.iter().any(|w| wa.contains(w));
        let a_lo = side_b.iter().any(|w| wa.contains(w));
        let b_hi = side_a.iter().any(|w| wb.contains(w));
        let b_lo = side_b.iter().any(|w| wb.contains(w));
        if (a_hi && !a_lo && b_lo && !b_hi) || (a_lo && !a_hi && b_hi && !b_lo) {
            return Some(label);
        }
    }
    None
}

fn split_word_set(s: &str) -> HashSet<&str> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect()
}

fn domain_token_set(s: &str) -> HashSet<&str> {
    const STOP: &[&str] = &[
        "this",
        "that",
        "with",
        "from",
        "into",
        "their",
        "there",
        "these",
        "those",
        "which",
        "when",
        "where",
        "while",
        "what",
        "will",
        "would",
        "could",
        "should",
        "during",
        "over",
        "under",
        "between",
        "through",
        "increase",
        "increased",
        "increases",
        "decrease",
        "decreased",
        "decreases",
        "allowed",
        "prohibited",
        "before",
        "after",
    ];
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 4 && !STOP.contains(w))
        .collect()
}

fn shared_domain_tokens(a: &str, b: &str) -> usize {
    domain_token_set(a)
        .intersection(&domain_token_set(b))
        .count()
}

fn check_acronyms(paragraphs: &[DocParagraph], findings: &mut Vec<CoherenceFinding>) {
    const STANDARD: &[&str] = &[
        "US", "USA", "UK", "EU", "UN", "SI", "AI", "DNA", "RNA", "GDP", "HTTP", "HTTPS", "JSON",
        "PDF", "CSV", "TSV", "URL", "API", "CPU", "GPU", "RAM", "APA", "MLA", "IEEE", "UTC", "BC",
        "AD", "AM", "PM", "IQ", "EQ", "OK", "ID", "QA", "UI", "CLI", "TUI", "GUI", "MCP", "OS",
        "KB", "MB", "GB", "MW", "KW", "HZ", "ML", "PH", "TV", "DC", "AC", "LED", "CRT", "OCR",
        "TTS", "BKT", "IRT", "CAT", "MMR", "RRF", "BTL", "FDR", "ECE", "OLS", "SD", "CI", "NSI",
        "CSL", "ODT", "WAV", "PNG", "JPG", "WEBP", "DOCX", "STEM", "MCQ", "II", "III", "IV", "VI",
        "VII", "VIII", "IX", "WHO", "NASA", "ISO", "UNESCO",
    ];

    let mut counts: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut defs: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();

    for p in paragraphs {
        collect_parenthesized_defs(&p.text, &p.section, &mut defs);
        for raw in p.text.split_whitespace() {
            let trimmed = raw.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '[');
            if trimmed.starts_with('[') {
                continue;
            }
            let clean = trimmed.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            if (2..=6).contains(&clean.len())
                && clean.bytes().all(|b| b.is_ascii_uppercase())
                && !STANDARD.contains(&clean)
            {
                let entry = counts
                    .entry(clean.to_owned())
                    .or_insert_with(|| (0, p.section.clone()));
                entry.0 += 1;
            }
        }
    }

    for (acr, def_list) in &defs {
        let distinct_exps: HashSet<&str> = def_list.iter().map(|(e, _)| e.as_str()).collect();
        if distinct_exps.len() >= 2 {
            findings.push(CoherenceFinding {
                kind: CoherenceKind::ConflictingAcronymExpansion,
                section_a: def_list[0].1.clone(),
                section_b: def_list[def_list.len() - 1].1.clone(),
                detail: format!("Acronym '{acr}' is defined with multiple conflicting expansions."),
            });
        }
    }

    for (acr, (count, first_sec)) in counts {
        if count >= 2 && !defs.contains_key(&acr) {
            findings.push(CoherenceFinding {
                kind: CoherenceKind::UndefinedAcronym,
                section_a: first_sec.clone(),
                section_b: first_sec,
                detail: format!("Acronym '{acr}' is used {count} times without expansion."),
            });
        }
    }
}

fn collect_parenthesized_defs(
    text: &str,
    section: &str,
    defs: &mut BTreeMap<String, Vec<(String, String)>>,
) {
    let words: Vec<&str> = text.split_whitespace().collect();
    for (idx, w) in words.iter().enumerate() {
        let trimmed = w.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if let Some(inner) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')'))
            && (2..=6).contains(&inner.len())
            && inner.bytes().all(|b| b.is_ascii_uppercase())
            && idx >= inner.len()
        {
            let start = idx - inner.len();
            let phrase = words[start..idx]
                .iter()
                .map(|pw| {
                    pw.trim_matches(|c: char| !c.is_ascii_alphanumeric())
                        .to_ascii_lowercase()
                })
                .filter(|pw| !pw.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if !phrase.is_empty() {
                defs.entry(inner.to_owned())
                    .or_default()
                    .push((phrase, section.to_owned()));
            }
        }
    }
}

/// Writes `work/<job-id>/notes/coherence-report.json` atomically.
///
/// # Errors
///
/// Returns an `io::Error` if creating `notes/` or writing the report fails.
pub fn write_coherence_report(layout: &JobLayout, report: &CoherenceReport) -> io::Result<PathBuf> {
    fs::create_dir_all(layout.notes_dir())?;
    let path = layout.notes_dir().join("coherence-report.json");
    write_atomic(&path, report.to_json().to_pretty_string().as_bytes())?;
    Ok(path)
}

/// Reads `notes/coherence-report.json` into a one-line handoff summary when present.
#[must_use]
pub fn read_coherence_summary(layout: &JobLayout) -> Option<String> {
    let path = layout.notes_dir().join("coherence-report.json");
    let raw = read_bounded_text_file(&path, MAX_TEXT_FILE_BYTES).ok()?;
    let val = json::parse(&raw).ok()?;
    let score = val.get_u64("coherence_score_pct")?;
    let count = val.get_u64("finding_count")?;
    let secs = val.get_u64("sections_checked").unwrap_or(0);
    Some(format!(
        "{score}% across {secs} section(s) ({count} finding(s))"
    ))
}
