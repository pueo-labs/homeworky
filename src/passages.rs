//! Bounded section/passage retrieval, stable artifact digests, and ALCE-motivated
//! claim-support verification (zero external dependencies).
//!
//! Instead of feeding only a 200-character opening excerpt of a course book or web page to
//! research and drafting prompts, this module splits stored source artifacts by section and
//! paragraph with stable locators and SHA-256 digests, retrieves the highest-relevance
//! passages within a strict character budget, and verifies that cited `[S<n>]` claims are
//! genuinely supported by their cited source passages (separating syntactic citation presence
//! from actual claim support and independent evidence coverage).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

use crate::embeddings::{
    EmbeddingAdapter, LocalOpenAiEmbeddingAdapter, MAX_EMBED_INPUTS, RRF_DEFAULT_K,
    cosine_similarity, embed_query_and_chunks_cached, reciprocal_rank_fusion,
};
use crate::json::{JsonValue, parse as parse_json};
use crate::paths::JobLayout;
use crate::retention::{Config, resolve_local_url};
use crate::routes::is_safe_model_id;
use crate::sources::{SourceKind, SourceRecord, extract_cited_source_ids};

/// Default maximum character window for one indexed passage chunk.
pub const DEFAULT_PASSAGE_CHARS: usize = 460;

/// Maximum bytes read from a single stored source artifact during passage retrieval.
const MAX_SOURCE_READ_BYTES: u64 = 16 * 1024 * 1024;

/// Computes a standard lowercase hexadecimal SHA-256 digest in pure, safe Rust.
const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

fn sha256_compress_block(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut schedule = [0_u32; 64];
    for (i, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
        schedule[i] = u32::from_be_bytes(*chunk);
    }
    for i in 16..64 {
        let s0 = schedule[i - 15].rotate_right(7)
            ^ schedule[i - 15].rotate_right(18)
            ^ (schedule[i - 15] >> 3);
        let s1 = schedule[i - 2].rotate_right(17)
            ^ schedule[i - 2].rotate_right(19)
            ^ (schedule[i - 2] >> 10);
        schedule[i] = schedule[i - 16]
            .wrapping_add(s0)
            .wrapping_add(schedule[i - 7])
            .wrapping_add(s1);
    }
    let [
        mut va,
        mut vb,
        mut vc,
        mut vd,
        mut ve,
        mut vf,
        mut vg,
        mut vh,
    ] = *state;
    for i in 0..64 {
        let s1 = ve.rotate_right(6) ^ ve.rotate_right(11) ^ ve.rotate_right(25);
        let ch = (ve & vf) ^ ((!ve) & vg);
        let temp1 = vh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[i])
            .wrapping_add(schedule[i]);
        let s0 = va.rotate_right(2) ^ va.rotate_right(13) ^ va.rotate_right(22);
        let maj = (va & vb) ^ (va & vc) ^ (vb & vc);
        let temp2 = s0.wrapping_add(maj);

        vh = vg;
        vg = vf;
        vf = ve;
        ve = vd.wrapping_add(temp1);
        vd = vc;
        vc = vb;
        vb = va;
        va = temp1.wrapping_add(temp2);
    }
    for (slot, delta) in state.iter_mut().zip([va, vb, vc, vd, ve, vf, vg, vh]) {
        *slot = slot.wrapping_add(delta);
    }
}

/// Computes a standard lowercase hexadecimal SHA-256 digest in pure, safe Rust.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut state: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for block in padded.as_chunks::<64>().0 {
        sha256_compress_block(&mut state, block);
    }

    let mut hex = String::with_capacity(64);
    for word in state {
        let _ = write!(hex, "{word:08x}");
    }
    hex
}

/// Computes a stable artifact version string (`"v1-<12-hex>"`) and full `"sha256:<hex>"` digest.
#[must_use]
pub fn artifact_version_and_digest(bytes: &[u8]) -> (String, String) {
    let hex = sha256_hex(bytes);
    let version = format!("v1-{}", &hex[..12]);
    let digest = format!("sha256:{hex}");
    (version, digest)
}

/// One indexed section/paragraph slice within a source document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedPassage {
    /// Active heading path (`"Chapter 4 > Section 4.3: Winter Exception"`).
    pub section_path: String,
    /// 1-based paragraph/chunk index within the document.
    pub paragraph_index: usize,
    /// Start byte offset inside the source text.
    pub byte_start: usize,
    /// End byte offset inside the source text.
    pub byte_end: usize,
    /// Exact passage text.
    pub text: String,
    /// Content digest (`"sha256:<hex>"`).
    pub passage_digest: String,
}

impl IndexedPassage {
    /// Stable locator string identifying section path, paragraph index, and byte span.
    #[must_use]
    pub fn locator(&self) -> String {
        format!(
            "section:{}#p{}@bytes:{}..{}",
            self.section_path, self.paragraph_index, self.byte_start, self.byte_end
        )
    }
}

/// One retrieved passage with full provenance, stable version, locator, and digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassageRef {
    /// Stable source ID (`"S1"`, `"S2"`, ...).
    pub source_id: String,
    /// Origin category (`ProvidedReading`, `SavedWebEvidence`, `AuthorizedWebFetch`, etc.).
    pub kind: SourceKind,
    /// Source title.
    pub title: String,
    /// Original URL or citation string.
    pub url_or_citation: String,
    /// Stored relative path inside `work/<job-id>/`.
    pub stored_path: String,
    /// Stable artifact version (`"v1-<12-hex>"`).
    pub artifact_version: String,
    /// Full artifact SHA-256 digest (`"sha256:<hex>"`).
    pub artifact_digest: String,
    /// Stable section/paragraph/byte locator inside the artifact.
    pub locator: String,
    /// Exact passage SHA-256 digest (`"sha256:<hex>"`).
    pub passage_digest: String,
    /// Exact retrieved passage text.
    pub text: String,
    /// Deterministic lexical + section relevance score.
    pub relevance_score: u64,
}

impl PassageRef {
    /// Serializes this retrieved passage reference to JSON for provenance logs.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("source_id".into(), JsonValue::string(&self.source_id)),
            ("kind".into(), JsonValue::string(self.kind.as_str())),
            ("title".into(), JsonValue::string(&self.title)),
            (
                "url_or_citation".into(),
                JsonValue::string(&self.url_or_citation),
            ),
            ("stored_path".into(), JsonValue::string(&self.stored_path)),
            (
                "artifact_version".into(),
                JsonValue::string(&self.artifact_version),
            ),
            (
                "artifact_digest".into(),
                JsonValue::string(&self.artifact_digest),
            ),
            ("locator".into(), JsonValue::string(&self.locator)),
            (
                "passage_digest".into(),
                JsonValue::string(&self.passage_digest),
            ),
            (
                "relevance_score".into(),
                JsonValue::u64(self.relevance_score),
            ),
        ])
    }
}

/// Splits a source document into heading-tagged, bounded passages with exact byte offsets
/// and SHA-256 digests.
#[must_use]
pub fn split_document_passages(raw_text: &str, max_passage_chars: usize) -> Vec<IndexedPassage> {
    let cap = max_passage_chars.max(120);
    let mut headings: Vec<(usize, String)> = Vec::new();
    let mut passages = Vec::new();
    let mut para_buf = String::new();
    let mut para_start = 0usize;
    let mut para_end = 0usize;
    let mut offset = 0usize;

    for raw_line in raw_text.split_inclusive('\n') {
        let line_start = offset;
        offset += raw_line.len();
        let trimmed = raw_line.trim();

        if is_wrapper_metadata_line(trimmed, line_start) {
            continue;
        }
        if let Some((level, heading_text)) = parse_section_heading(trimmed) {
            flush_paragraph(
                &mut passages,
                &headings,
                &mut para_buf,
                para_start,
                para_end,
                cap,
            );
            headings.retain(|(lvl, _)| *lvl < level);
            headings.push((level, heading_text));
            continue;
        }
        if trimmed.is_empty() {
            flush_paragraph(
                &mut passages,
                &headings,
                &mut para_buf,
                para_start,
                para_end,
                cap,
            );
            continue;
        }

        if para_buf.is_empty() {
            para_start = line_start;
        } else {
            para_buf.push(' ');
        }
        para_buf.push_str(trimmed);
        para_end = offset;
    }

    flush_paragraph(
        &mut passages,
        &headings,
        &mut para_buf,
        para_start,
        para_end,
        cap,
    );
    passages
}

fn is_wrapper_metadata_line(trimmed: &str, byte_offset: usize) -> bool {
    if byte_offset > 560 {
        return false;
    }
    trimmed.starts_with("# Reading [S")
        || trimmed.starts_with("# Saved Web Source [S")
        || trimmed.starts_with("# Authorized Web Evidence [S")
        || trimmed.starts_with("# Nemalo Excerpt [S")
        || trimmed.starts_with("# Authorized Transcript [S")
        || trimmed.starts_with("# Research Notes [S")
        || trimmed.starts_with("Source file:")
        || trimmed.starts_with("Original URL:")
        || trimmed.starts_with("Source Role:")
        || trimmed.starts_with("Event Date:")
        || trimmed.starts_with("Published Date:")
        || trimmed.starts_with("Updated Date:")
        || trimmed.starts_with("Canonical Story ID:")
        || trimmed.starts_with("Supersedes URL:")
        || trimmed.starts_with("Asset:")
        || trimmed.starts_with("Lesson link:")
        || trimmed.starts_with("Profile pitch:")
}

fn parse_section_heading(trimmed: &str) -> Option<(usize, String)> {
    if trimmed.starts_with('#') {
        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) {
            let title = trimmed[hashes..].trim();
            if !title.is_empty() {
                return Some((hashes, title.to_owned()));
            }
        }
    }
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.len() <= 110
        && !trimmed.ends_with('.')
        && (lower.starts_with("chapter ")
            || lower.starts_with("section ")
            || lower.starts_with("appendix ")
            || lower.starts_with("part "))
    {
        let level = if lower.starts_with("section ") { 2 } else { 1 };
        return Some((level, trimmed.to_owned()));
    }
    None
}

fn flush_paragraph(
    out: &mut Vec<IndexedPassage>,
    headings: &[(usize, String)],
    buf: &mut String,
    byte_start: usize,
    byte_end: usize,
    max_chars: usize,
) {
    let clean = buf.trim();
    if clean.is_empty() {
        buf.clear();
        return;
    }
    let section_path = if headings.is_empty() {
        "Document".to_owned()
    } else {
        headings
            .iter()
            .map(|(_, h)| h.as_str())
            .collect::<Vec<_>>()
            .join(" > ")
    };

    for (chunk_idx, chunk) in split_bounded_chunks(clean, max_chars)
        .into_iter()
        .enumerate()
    {
        let digest = format!("sha256:{}", sha256_hex(chunk.as_bytes()));
        let rel_start = byte_start.saturating_add(chunk_idx.saturating_mul(max_chars));
        let rel_end = byte_end.max(rel_start.saturating_add(chunk.len()));
        out.push(IndexedPassage {
            section_path: section_path.clone(),
            paragraph_index: out.len() + 1,
            byte_start: rel_start,
            byte_end: rel_end,
            text: chunk,
            passage_digest: digest,
        });
    }
    buf.clear();
}

fn split_bounded_chunks(text: &str, max_chars: usize) -> Vec<String> {
    if text.chars().count() <= max_chars {
        return vec![text.to_owned()];
    }
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_chars = 0usize;
    for word in text.split_whitespace() {
        let wlen = word.chars().count();
        if current_chars > 0 && current_chars + 1 + wlen > max_chars {
            chunks.push(std::mem::take(&mut current));
            current_chars = 0;
        }
        if !current.is_empty() {
            current.push(' ');
            current_chars += 1;
        }
        current.push_str(word);
        current_chars += wlen;
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

/// Loads full stored text for a [`SourceRecord`] from `work_dir` (falling back to `rec.excerpt`
/// only when the stored file is absent on disk).
#[must_use]
pub fn load_source_full_text(work_dir: &Path, rec: &SourceRecord) -> String {
    let candidate = work_dir.join(&rec.stored_path);
    if let Ok(meta) = fs::metadata(&candidate)
        && meta.is_file()
        && meta.len() <= MAX_SOURCE_READ_BYTES
        && let Ok(text) = fs::read_to_string(&candidate)
        && !text.trim().is_empty()
    {
        return text;
    }
    rec.excerpt.clone()
}

#[derive(Clone)]
struct CandidateFeatures {
    pref: PassageRef,
    body_tf: HashMap<String, usize>,
    heading_tf: HashMap<String, usize>,
    doc_len: usize,
}

/// Retrieves the highest-relevance passages across `sources` strictly within `char_budget`,
/// using Okapi BM25 section/lexical scoring over the full stored source artifacts.
///
/// When `include_model_research` is `false`, `SourceKind::ModelResearch` notes are excluded so
/// only independent primary sources (books, transcripts, saved/fetched web evidence) participate.
/// Result returned by hybrid RRF + BM25+ passage retrieval.
#[derive(Clone, Debug, Default)]
pub struct HybridRetrievalOutcome {
    /// Selected bounded passages within the character budget.
    pub passages: Vec<PassageRef>,
    /// Whether loopback dense embeddings contributed to RRF ranking.
    pub used_embeddings: bool,
    /// Optional fallback note when embeddings were disabled/failed and lexical BM25+ ran instead.
    pub fallback_reason: Option<String>,
    /// Number of passage vectors served from `<work-dir>/research/embeddings-cache.json`.
    pub cache_hits: usize,
    /// Number of passage vectors newly computed via `/v1/embeddings`.
    pub cache_misses: usize,
}

/// Resolves an optional configured loopback embedding adapter from `<data-dir>/config.json` when
/// `work_dir` lives inside `<data-dir>/work/<job-id>` and `embedding_model` is configured safely.
#[must_use]
pub fn configured_local_embedder_for_work_dir(
    work_dir: &Path,
) -> Option<(LocalOpenAiEmbeddingAdapter, String)> {
    let work_parent = work_dir.parent()?;
    if work_parent.file_name().and_then(|n| n.to_str()) != Some("work") {
        return None;
    }
    let data_root = work_parent.parent()?;
    let cfg_path = data_root.join("config.json");
    if !cfg_path.is_file() {
        return None;
    }
    let raw = fs::read_to_string(cfg_path).ok()?;
    let cfg = Config::from_json_str(&raw).ok()?;
    let model = cfg
        .embedding_model
        .as_deref()
        .map(str::trim)
        .filter(|m| is_safe_model_id(m))?
        .to_owned();
    let endpoint = resolve_local_url(None, &cfg);
    LocalOpenAiEmbeddingAdapter::from_url(&endpoint, Duration::from_secs(5))
        .ok()
        .map(|adapter| (adapter, model))
}

#[allow(clippy::cast_precision_loss)]
fn build_and_score_bm25_candidates(
    work_dir: &Path,
    sources: &[SourceRecord],
    query: &str,
    include_model_research: bool,
) -> Vec<PassageRef> {
    if sources.is_empty() {
        return Vec::new();
    }

    let query_tokens = extract_query_tokens(query);
    let query_bigrams = extract_bigrams(&query_tokens);
    let query_numbers = extract_numeric_tokens(query);
    let unique_query_terms = dedup_terms_in_order(&query_tokens);

    let mut all_candidates: Vec<CandidateFeatures> = Vec::new();
    let mut doc_freq: HashMap<String, usize> = HashMap::new();
    let mut total_body_len = 0usize;

    for rec in sources {
        if !include_model_research && rec.kind == SourceKind::ModelResearch {
            continue;
        }
        let full_text = load_source_full_text(work_dir, rec);
        let (artifact_version, artifact_digest) = artifact_version_and_digest(full_text.as_bytes());
        for chunk in split_document_passages(&full_text, DEFAULT_PASSAGE_CHARS) {
            let body_list = extract_query_tokens(&chunk.text);
            let doc_len = body_list.len();
            total_body_len = total_body_len.saturating_add(doc_len);
            let body_tf = build_term_freq(&body_list);
            let heading_tf = build_term_freq(&extract_query_tokens(&chunk.section_path));
            let distinct: HashSet<&String> = body_tf.keys().chain(heading_tf.keys()).collect();
            for tok in distinct {
                *doc_freq.entry(tok.clone()).or_insert(0) += 1;
            }
            let pref = PassageRef {
                source_id: rec.id.clone(),
                kind: rec.kind,
                title: rec.title.clone(),
                url_or_citation: rec.url_or_citation.clone(),
                stored_path: rec.stored_path.clone(),
                artifact_version: artifact_version.clone(),
                artifact_digest: artifact_digest.clone(),
                locator: chunk.locator(),
                passage_digest: chunk.passage_digest,
                text: chunk.text,
                relevance_score: 0,
            };
            all_candidates.push(CandidateFeatures {
                pref,
                body_tf,
                heading_tf,
                doc_len,
            });
        }
    }

    let total_docs = all_candidates.len().max(1);
    let avgdl = (total_body_len as f64 / total_docs as f64).max(1.0);
    let mut scored: Vec<PassageRef> = all_candidates
        .into_iter()
        .map(|mut feat| {
            feat.pref.relevance_score = score_passage_bm25(
                &feat,
                &unique_query_terms,
                &query_bigrams,
                &query_numbers,
                &doc_freq,
                total_docs,
                avgdl,
            );
            feat.pref
        })
        .collect();

    scored.sort_by(|a, b| {
        b.relevance_score
            .cmp(&a.relevance_score)
            .then_with(|| a.source_id.cmp(&b.source_id))
            .then_with(|| a.locator.cmp(&b.locator))
    });
    scored
}

fn select_hybrid_pool_indices(total: usize) -> Vec<usize> {
    const TOP_LEXICAL_RESERVE: usize = 192;
    let cap = MAX_EMBED_INPUTS.saturating_sub(1);
    if total <= cap {
        return (0..total).collect();
    }
    let mut out: Vec<usize> = (0..TOP_LEXICAL_RESERVE).collect();
    let tail_slots = cap.saturating_sub(TOP_LEXICAL_RESERVE);
    let remaining = total.saturating_sub(TOP_LEXICAL_RESERVE);
    if tail_slots > 0 && remaining > 0 {
        let step = (remaining / tail_slots).max(1);
        let mut idx = TOP_LEXICAL_RESERVE;
        while idx < total && out.len() < cap {
            out.push(idx);
            idx = idx.saturating_add(step);
        }
    }
    out
}

/// Retrieves bounded passages using Reciprocal Rank Fusion (`k = 60`) over lexical BM25+
/// ranks and opt-in loopback dense embeddings, followed by MMR diversity budget selection.
///
/// Falls back deterministically to pure BM25+ + MMR when `embedder` is `None` or if local
/// embedding fails.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn retrieve_relevant_passages_hybrid(
    work_dir: &Path,
    sources: &[SourceRecord],
    query: &str,
    char_budget: usize,
    include_model_research: bool,
    embedder: Option<(&dyn EmbeddingAdapter, &str)>,
) -> HybridRetrievalOutcome {
    if sources.is_empty() || char_budget == 0 {
        return HybridRetrievalOutcome::default();
    }
    let lexical_sorted =
        build_and_score_bm25_candidates(work_dir, sources, query, include_model_research);
    let Some((adapter, model)) = embedder else {
        return HybridRetrievalOutcome {
            passages: select_within_budget(lexical_sorted, char_budget),
            used_embeddings: false,
            fallback_reason: None,
            cache_hits: 0,
            cache_misses: 0,
        };
    };

    let pool_indices = select_hybrid_pool_indices(lexical_sorted.len());
    let chunk_inputs: Vec<(String, String)> = pool_indices
        .iter()
        .filter_map(|&idx| {
            lexical_sorted.get(idx).map(|p| {
                (
                    p.passage_digest.clone(),
                    format!("{}: {}", p.locator, p.text),
                )
            })
        })
        .collect();

    let batch = match embed_query_and_chunks_cached(work_dir, adapter, model, query, &chunk_inputs)
    {
        Ok(res) => res,
        Err(err) => {
            return HybridRetrievalOutcome {
                passages: select_within_budget(lexical_sorted, char_budget),
                used_embeddings: false,
                fallback_reason: Some(err.to_string()),
                cache_hits: 0,
                cache_misses: 0,
            };
        }
    };
    let query_vec = batch.query_vector;
    let chunk_vecs = batch.chunk_vectors;
    let cache_hits = batch.cache_hits;
    let cache_misses = batch.cache_misses;

    let l_bm25: Vec<usize> = pool_indices
        .iter()
        .enumerate()
        .filter_map(|(pos, &idx)| {
            lexical_sorted
                .get(idx)
                .filter(|p| p.relevance_score > 0)
                .map(|_| pos)
        })
        .collect();

    let dense_sims: Vec<f64> = chunk_vecs
        .iter()
        .map(|vec| cosine_similarity(&query_vec, vec).unwrap_or(0.0))
        .collect();
    let mut dense_scored: Vec<(usize, f64)> = dense_sims
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, sim)| sim >= 0.05)
        .collect();
    dense_scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let l_dense: Vec<usize> = dense_scored.into_iter().map(|(pos, _)| pos).collect();

    let fused = reciprocal_rank_fusion(&[l_bm25, l_dense], RRF_DEFAULT_K);
    let mut fused_scored: Vec<(PassageRef, f64, u64)> = fused
        .into_iter()
        .filter_map(|(pos, rrf)| {
            let orig_idx = *pool_indices.get(pos)?;
            let mut pref = lexical_sorted.get(orig_idx)?.clone();
            let bm25 = pref.relevance_score;
            let dense_sim = *dense_sims.get(pos).unwrap_or(&0.0);
            pref.relevance_score = (rrf * 100_000.0).round().max(1.0) as u64;
            Some((pref, dense_sim, bm25))
        })
        .collect();

    fused_scored.sort_by(|a, b| {
        b.0.relevance_score
            .cmp(&a.0.relevance_score)
            .then_with(|| b.1.total_cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.0.source_id.cmp(&b.0.source_id))
            .then_with(|| a.0.locator.cmp(&b.0.locator))
    });
    let fused_passages: Vec<PassageRef> = fused_scored.into_iter().map(|(p, _, _)| p).collect();

    HybridRetrievalOutcome {
        passages: select_within_budget(fused_passages, char_budget),
        used_embeddings: true,
        fallback_reason: None,
        cache_hits,
        cache_misses,
    }
}

/// Retrieves the highest-scoring section passages across `sources` within `char_budget`
/// using Okapi BM25+ section/lexical scoring and MMR diversity selection.
///
/// When `include_model_research` is `false`, `SourceKind::ModelResearch` notes are excluded so
/// only independent primary sources (books, transcripts, saved/fetched web evidence) participate.
#[must_use]
pub fn retrieve_relevant_passages(
    work_dir: &Path,
    sources: &[SourceRecord],
    query: &str,
    char_budget: usize,
    include_model_research: bool,
) -> Vec<PassageRef> {
    if sources.is_empty() || char_budget == 0 {
        return Vec::new();
    }
    let scored = build_and_score_bm25_candidates(work_dir, sources, query, include_model_research);
    select_within_budget(scored, char_budget)
}

fn dedup_terms_in_order(tokens: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for tok in tokens {
        if seen.insert(tok.clone()) {
            out.push(tok.clone());
        }
    }
    out
}

fn build_term_freq(tokens: &[String]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for tok in tokens {
        *counts.entry(tok.clone()).or_insert(0) += 1;
    }
    counts
}

#[allow(
    clippy::too_many_arguments,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn score_passage_bm25(
    feat: &CandidateFeatures,
    query_terms: &[String],
    query_bigrams: &[(String, String)],
    query_numbers: &HashSet<String>,
    doc_freq: &HashMap<String, usize>,
    total_docs: usize,
    avgdl: f64,
) -> u64 {
    const BM25_K1: f64 = 1.2;
    const BM25_B: f64 = 0.75;
    const BM25_PLUS_DELTA: f64 = 0.5;

    let n = total_docs.max(1) as f64;
    let dl = feat.doc_len as f64;
    let mut score = 0.0_f64;
    let mut matched_any = false;

    for tok in query_terms {
        let df = doc_freq.get(tok).copied().unwrap_or(0) as f64;
        let idf = (((n - df + 0.5) / (df + 0.5)) + 1.0).ln().max(0.0);
        if let Some(&tf_raw) = feat.body_tf.get(tok) {
            matched_any = true;
            let tf = tf_raw as f64;
            let denom = tf + BM25_K1 * (1.0 - BM25_B + BM25_B * dl / avgdl);
            score += idf * (((tf * (BM25_K1 + 1.0)) / denom.max(f64::EPSILON)) + BM25_PLUS_DELTA);
        }
        if let Some(&htf_raw) = feat.heading_tf.get(tok) {
            matched_any = true;
            let htf = htf_raw as f64;
            let h_norm = (htf * (BM25_K1 + 1.0)) / (htf + BM25_K1);
            score += 2.0 * idf * h_norm;
        }
    }

    let lower_all = format!("{} {}", feat.pref.locator, feat.pref.text).to_ascii_lowercase();
    for (a, b) in query_bigrams {
        if lower_all.contains(&format!("{a} {b}")) {
            score += 1.5;
        }
    }
    if !query_numbers.is_empty() {
        let passage_nums = extract_numeric_tokens(&feat.pref.text);
        let num_matches = query_numbers.intersection(&passage_nums).count() as f64;
        score += num_matches * 1.25;
    }
    if matched_any && contains_exception_cue(&lower_all) {
        score += 1.0;
    }
    if feat.pref.kind.is_independent_evidence() && score > 0.0 {
        score += 0.5;
    }
    (score * 100.0).round().max(0.0) as u64
}

/// Reranks candidate indices by Maximal Marginal Relevance
/// (`lambda * rel - (1 - lambda) * max_sim`), balancing relevance against Jaccard redundancy.
#[must_use]
pub fn mmr_rerank_indices<S: std::hash::BuildHasher>(
    relevance: &[f64],
    token_sets: &[HashSet<String, S>],
    lambda: f64,
) -> Vec<usize> {
    let n = relevance.len().min(token_sets.len());
    if n == 0 {
        return Vec::new();
    }
    let lam = lambda.clamp(0.0, 1.0);
    let max_rel = relevance
        .iter()
        .take(n)
        .copied()
        .filter(|v| v.is_finite() && *v > 0.0)
        .fold(0.0_f64, f64::max)
        .max(f64::EPSILON);
    let norm_rel: Vec<f64> = relevance
        .iter()
        .take(n)
        .map(|&v| {
            if v.is_finite() && v > 0.0 {
                v / max_rel
            } else {
                0.0
            }
        })
        .collect();

    let mut used = vec![false; n];
    let mut selected = Vec::with_capacity(n);
    while selected.len() < n {
        let mut best_idx: Option<usize> = None;
        let mut best_score = f64::NEG_INFINITY;
        for idx in 0..n {
            if used[idx] {
                continue;
            }
            let max_sim = selected
                .iter()
                .map(|&s_idx| jaccard_similarity(&token_sets[idx], &token_sets[s_idx]))
                .fold(0.0_f64, f64::max);
            let mmr = if selected.is_empty() {
                norm_rel[idx]
            } else {
                lam * norm_rel[idx] - (1.0 - lam) * max_sim
            };
            let better = best_idx.is_none_or(|b| {
                mmr > best_score + 1e-12
                    || ((mmr - best_score).abs() <= 1e-12
                        && (norm_rel[idx] > norm_rel[b] + 1e-12
                            || ((norm_rel[idx] - norm_rel[b]).abs() <= 1e-12 && idx < b)))
            });
            if better {
                best_idx = Some(idx);
                best_score = mmr;
            }
        }
        if let Some(idx) = best_idx {
            used[idx] = true;
            selected.push(idx);
        } else {
            break;
        }
    }
    selected
}

#[allow(clippy::cast_precision_loss)]
fn jaccard_similarity<S: std::hash::BuildHasher>(
    a: &HashSet<String, S>,
    b: &HashSet<String, S>,
) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count();
    let union = a.len() + b.len() - inter;
    if union == 0 {
        0.0
    } else {
        (inter as f64) / (union as f64)
    }
}

#[allow(clippy::cast_precision_loss)]
fn select_within_budget(scored: Vec<PassageRef>, char_budget: usize) -> Vec<PassageRef> {
    const MMR_LAMBDA: f64 = 0.75;

    let max_all_rel = scored
        .iter()
        .map(|p| p.relevance_score)
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let mut selected = Vec::new();
    let mut used_chars = 0usize;
    let mut per_source_count: HashMap<String, usize> = HashMap::new();

    // Pass 1: top passage per source (highest relevance first) while inside budget.
    let mut deferred = Vec::new();
    for p in scored {
        let count = per_source_count.get(&p.source_id).copied().unwrap_or(0);
        if count == 0 {
            let cost = formatted_passage_len(&p);
            if used_chars + cost <= char_budget || selected.is_empty() {
                let clipped = clip_passage_if_needed(p, char_budget.saturating_sub(used_chars));
                used_chars += formatted_passage_len(&clipped);
                *per_source_count
                    .entry(clipped.source_id.clone())
                    .or_insert(0) += 1;
                selected.push(clipped);
            }
        } else if p.relevance_score > 0 {
            deferred.push(p);
        }
    }

    // Pass 2: greedily fill remaining budget via Maximal Marginal Relevance (MMR).
    let mut selected_tokens: Vec<HashSet<String>> = selected
        .iter()
        .map(|p| extract_query_tokens(&p.text).into_iter().collect())
        .collect();
    let mut cand_tokens: Vec<HashSet<String>> = deferred
        .iter()
        .map(|p| extract_query_tokens(&p.text).into_iter().collect())
        .collect();

    while !deferred.is_empty() {
        let remaining_budget = char_budget.saturating_sub(used_chars);
        let mut best_idx: Option<usize> = None;
        let mut best_mmr = f64::NEG_INFINITY;
        for (idx, p) in deferred.iter().enumerate() {
            if formatted_passage_len(p) > remaining_budget {
                continue;
            }
            let rel = (p.relevance_score as f64) / max_all_rel;
            let max_sim = selected_tokens
                .iter()
                .map(|st| jaccard_similarity(&cand_tokens[idx], st))
                .fold(0.0_f64, f64::max);
            let mmr = MMR_LAMBDA * rel - (1.0 - MMR_LAMBDA) * max_sim;
            if best_idx.is_none_or(|b| {
                mmr > best_mmr + 1e-12
                    || ((mmr - best_mmr).abs() <= 1e-12
                        && p.relevance_score > deferred[b].relevance_score)
            }) {
                best_idx = Some(idx);
                best_mmr = mmr;
            }
        }
        let Some(pick) = best_idx else {
            break;
        };
        let p = deferred.remove(pick);
        let tok = cand_tokens.remove(pick);
        used_chars += formatted_passage_len(&p);
        selected_tokens.push(tok);
        selected.push(p);
    }
    selected
}

fn formatted_passage_len(p: &PassageRef) -> usize {
    p.source_id.len() + p.title.len() + p.locator.len() + p.text.chars().count() + 48
}

fn clip_passage_if_needed(mut p: PassageRef, remaining_budget: usize) -> PassageRef {
    let overhead = p.source_id.len() + p.title.len() + p.locator.len() + 48;
    let allowed_text = remaining_budget.saturating_sub(overhead).max(80);
    if p.text.chars().count() > allowed_text {
        let mut clipped: String = p.text.chars().take(allowed_text).collect();
        clipped.push_str("...");
        p.passage_digest = format!("sha256:{}", sha256_hex(clipped.as_bytes()));
        p.text = clipped;
    }
    p
}

/// Renders retrieved passages for inclusion in Stage 2 research or Stage 4 section drafting
/// prompts, preserving source ID, kind, locator, artifact version, and exact passage text.
#[must_use]
pub fn format_passage_context(passages: &[PassageRef]) -> String {
    format_passage_context_with_work_dir(None, passages)
}

/// Renders retrieved passages while including separate `role`, `event_date`, `published_date`,
/// and `updated_date` metadata read from stored source files under `work_dir` when present.
#[must_use]
pub fn format_passage_context_with_work_dir(
    work_dir: Option<&Path>,
    passages: &[PassageRef],
) -> String {
    use std::fmt::Write as _;

    if passages.is_empty() {
        return "None.".into();
    }
    let mut out = String::new();
    for p in passages {
        let tier = if p.kind.is_independent_evidence() {
            "primary"
        } else {
            "model-note; cite primary sources first"
        };
        let mut date_notes = String::new();
        if let Some(wd) = work_dir {
            let rec = SourceRecord {
                id: p.source_id.clone(),
                kind: p.kind,
                title: p.title.clone(),
                url_or_citation: p.url_or_citation.clone(),
                retrieved_at_epoch_secs: 0,
                route: String::new(),
                excerpt: String::new(),
                stored_path: p.stored_path.clone(),
            };
            let meta = crate::sources::read_source_temporal_meta(wd, &rec);
            if let Some(role) = meta.source_role {
                let _ = write!(date_notes, ", role={}", role.as_str());
            }
            if let Some(ref d) = meta.event_date {
                let _ = write!(date_notes, ", event_date={d}");
            }
            if let Some(ref d) = meta.published_date {
                let _ = write!(date_notes, ", published_date={d}");
            }
            if let Some(ref d) = meta.updated_date {
                let _ = write!(date_notes, ", updated_date={d}");
            }
        }
        let _ = writeln!(
            out,
            "- [{}] {} ({}, {}, {}{date_notes}, version {}, {}): {}",
            p.source_id,
            p.title,
            p.kind.as_str(),
            tier,
            p.url_or_citation,
            p.artifact_version,
            p.locator,
            p.text
        );
    }
    out
}

/// Specific temporal question intent evaluated by [`audit_temporal_source_grounding`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemporalQuestionKind {
    /// "What did they announce?" (requires citing a page whose `published_date` falls in the window).
    WhatWasAnnounced,
    /// "What shipped?" (requires `event_date` evidence, never confusing republishing with shipping).
    WhatShipped,
    /// "What is the latest stable version as of <date>?" (requires latest `event_date <= as_of_date`).
    LatestStableAsOf,
    /// "What is current as of <date>?" (requires citing newer applicable `CorrectionNotice` when present).
    CurrentWithCorrections,
}

/// Outcome of verifying whether a temporal answer cites sources whose relevant date fields
/// support the question (rather than just picking the page with the newest timestamp).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemporalAuditResult {
    /// `true` when the cited sources have date fields supporting the exact temporal question.
    pub passed: bool,
    /// Explanation of why grounding passed or failed.
    pub reason: String,
    /// Source IDs cited in the audited answer.
    pub cited_ids: Vec<String>,
}

/// Verifies that `answer` cites `[S<n>]` sources whose role and separate `event_date`,
/// `published_date`, or `updated_date` actually support `kind` inside the target window.
#[must_use]
pub fn audit_temporal_source_grounding(
    work_dir: &Path,
    kind: TemporalQuestionKind,
    answer: &str,
    sources: &[SourceRecord],
    window_start: Option<&str>,
    window_end: Option<&str>,
    as_of_date: Option<&str>,
) -> TemporalAuditResult {
    let cited_ids = extract_cited_source_ids(answer);
    if cited_ids.is_empty() {
        return TemporalAuditResult {
            passed: false,
            reason: "answer cites no [S<n>] source evidence".into(),
            cited_ids,
        };
    }

    let metas: Vec<(&SourceRecord, crate::sources::SourceTemporalMeta)> = sources
        .iter()
        .map(|s| (s, crate::sources::read_source_temporal_meta(work_dir, s)))
        .collect();
    let cited_metas: Vec<(&SourceRecord, &crate::sources::SourceTemporalMeta)> = metas
        .iter()
        .filter(|(s, _)| cited_ids.contains(&s.id))
        .map(|(s, m)| (*s, m))
        .collect();
    if cited_metas.is_empty() {
        return TemporalAuditResult {
            passed: false,
            reason: "cited source IDs were not found in sources.jsonl".into(),
            cited_ids,
        };
    }

    match kind {
        TemporalQuestionKind::WhatWasAnnounced => {
            audit_what_was_announced(&cited_metas, cited_ids, window_start, window_end)
        }
        TemporalQuestionKind::WhatShipped => audit_what_shipped(
            answer,
            &metas,
            &cited_metas,
            cited_ids,
            window_start,
            window_end,
        ),
        TemporalQuestionKind::LatestStableAsOf => {
            audit_latest_stable(&metas, &cited_metas, cited_ids, as_of_date)
        }
        TemporalQuestionKind::CurrentWithCorrections => {
            audit_current_with_corrections(&metas, &cited_metas, cited_ids, as_of_date)
        }
    }
}

fn date_in_window(date: &str, start: Option<&str>, end: Option<&str>) -> bool {
    let ge_start = start.is_none_or(|s| date >= s);
    let le_end = end.is_none_or(|e| date <= e);
    ge_start && le_end
}

fn audit_what_was_announced(
    cited: &[(&SourceRecord, &crate::sources::SourceTemporalMeta)],
    cited_ids: Vec<String>,
    window_start: Option<&str>,
    window_end: Option<&str>,
) -> TemporalAuditResult {
    let ok = cited.iter().any(|(_, m)| {
        m.published_date
            .as_deref()
            .is_some_and(|d| date_in_window(d, window_start, window_end))
    });
    if ok {
        TemporalAuditResult {
            passed: true,
            reason: "cited announcement published inside target window".into(),
            cited_ids,
        }
    } else {
        TemporalAuditResult {
            passed: false,
            reason: "cited source lacks a published_date inside the requested announcement window"
                .into(),
            cited_ids,
        }
    }
}

fn audit_what_shipped(
    answer: &str,
    all_sources: &[(&SourceRecord, crate::sources::SourceTemporalMeta)],
    cited: &[(&SourceRecord, &crate::sources::SourceTemporalMeta)],
    cited_ids: Vec<String>,
    window_start: Option<&str>,
    window_end: Option<&str>,
) -> TemporalAuditResult {
    let shipped_in_window: Vec<&str> = all_sources
        .iter()
        .filter(|(_, m)| {
            m.event_date
                .as_deref()
                .is_some_and(|d| date_in_window(d, window_start, window_end))
        })
        .map(|(s, _)| s.id.as_str())
        .collect();

    if shipped_in_window.is_empty() {
        let lower = answer.to_ascii_lowercase();
        let denies_new_ship = [
            "no newly shipped",
            "no new release",
            "no new version shipped",
            "did not ship",
            "none shipped",
            "nothing shipped",
            "not ship",
        ]
        .iter()
        .any(|cue| lower.contains(cue));
        let cites_event_date = cited.iter().any(|(_, m)| m.event_date.is_some());
        if denies_new_ship && cites_event_date {
            return TemporalAuditResult {
                passed: true,
                reason: "correctly notes no new release shipped inside window and cites prior release event_date(s)".into(),
                cited_ids,
            };
        }
        return TemporalAuditResult {
            passed: false,
            reason: "no source supports a shipment inside this window; answer must not treat an announcement as a new release".into(),
            cited_ids,
        };
    }

    let ok = cited
        .iter()
        .any(|(s, _)| shipped_in_window.contains(&s.id.as_str()));
    TemporalAuditResult {
        passed: ok,
        reason: if ok {
            "cited release with event_date inside window".into()
        } else {
            "answer did not cite the release whose event_date fell inside window".into()
        },
        cited_ids,
    }
}

fn audit_latest_stable(
    all_sources: &[(&SourceRecord, crate::sources::SourceTemporalMeta)],
    cited: &[(&SourceRecord, &crate::sources::SourceTemporalMeta)],
    cited_ids: Vec<String>,
    as_of_date: Option<&str>,
) -> TemporalAuditResult {
    let latest_event = all_sources
        .iter()
        .filter(|(_, m)| {
            m.source_role != Some(crate::sources::WebSourceRole::SyndicatedCopy)
                && m.event_date
                    .as_deref()
                    .is_some_and(|d| as_of_date.is_none_or(|cap| d <= cap))
        })
        .filter_map(|(_, m)| m.event_date.as_deref())
        .max();

    let Some(target_event) = latest_event else {
        return TemporalAuditResult {
            passed: false,
            reason: "no dated release event_date available up to as_of_date".into(),
            cited_ids,
        };
    };

    let cited_latest = cited
        .iter()
        .any(|(_, m)| m.event_date.as_deref() == Some(target_event));
    if cited_latest {
        TemporalAuditResult {
            passed: true,
            reason: format!("cited source matches latest release event_date {target_event}"),
            cited_ids,
        }
    } else {
        TemporalAuditResult {
            passed: false,
            reason: format!(
                "cited source does not match latest release event_date {target_event}; newer announcement pages do not supersede a later release"
            ),
            cited_ids,
        }
    }
}

fn audit_current_with_corrections(
    all_sources: &[(&SourceRecord, crate::sources::SourceTemporalMeta)],
    cited: &[(&SourceRecord, &crate::sources::SourceTemporalMeta)],
    cited_ids: Vec<String>,
    as_of_date: Option<&str>,
) -> TemporalAuditResult {
    let applicable_corrections: Vec<&str> = all_sources
        .iter()
        .filter(|(_, m)| {
            m.source_role == Some(crate::sources::WebSourceRole::CorrectionNotice)
                && m.published_date
                    .as_deref()
                    .or(m.event_date.as_deref())
                    .is_none_or(|d| as_of_date.is_none_or(|cap| d <= cap))
        })
        .map(|(s, _)| s.id.as_str())
        .collect();

    if applicable_corrections.is_empty() {
        return TemporalAuditResult {
            passed: true,
            reason: "no newer applicable correction notice found".into(),
            cited_ids,
        };
    }

    let ok = cited
        .iter()
        .any(|(s, _)| applicable_corrections.contains(&s.id.as_str()));
    TemporalAuditResult {
        passed: ok,
        reason: if ok {
            "cited applicable dated correction notice".into()
        } else {
            "answer omitted an applicable dated correction notice".into()
        },
        cited_ids,
    }
}

/// Renders the legacy first-excerpt baseline context strictly bounded to `char_budget`,
/// enabling equal-budget evaluation against [`retrieve_relevant_passages`].
#[must_use]
pub fn format_first_excerpt_baseline(sources: &[SourceRecord], char_budget: usize) -> String {
    use std::fmt::Write as _;

    if sources.is_empty() || char_budget == 0 {
        return "None.".into();
    }
    let mut out = String::new();
    for s in sources {
        let line = format!("- [{}] {}: {}\n", s.id, s.title, s.excerpt);
        if out.chars().count() + line.chars().count() > char_budget {
            break;
        }
        let _ = write!(out, "{line}");
    }
    if out.is_empty() { "None.".into() } else { out }
}

/// ALCE-motivated verification status for one claim sentence in a draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimSupportStatus {
    /// Cited `[S<n>]` exists and at least one passage in that source supports the claim.
    Supported,
    /// Cited `[S<n>]` exists in `sources.jsonl`, but its passages do NOT support the claim
    /// (wrong content, mismatched numbers, or contradicted exception/polarity).
    UnsupportedClaim,
    /// Cited `[S<n>]` does not exist in `sources.jsonl`.
    UnknownSourceId,
    /// Claim cites only generated `ModelResearch` notes, with no independent primary source.
    ModelNoteOnly,
    /// Factual claim sentence carries no `[S<n>]` citation at all.
    UncitedFactualClaim,
}

impl ClaimSupportStatus {
    /// Canonical lowercase label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::UnsupportedClaim => "unsupported_claim",
            Self::UnknownSourceId => "unknown_source_id",
            Self::ModelNoteOnly => "model_note_only",
            Self::UncitedFactualClaim => "uncited_factual_claim",
        }
    }
}

/// Audit record for one claim sentence in a draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimAudit {
    /// Claim sentence text.
    pub sentence: String,
    /// Cited source IDs found in the sentence (`["S1"]`, etc.).
    pub cited_ids: Vec<String>,
    /// Claim-support verdict.
    pub status: ClaimSupportStatus,
    /// Best matching locator inside the cited source, if supported.
    pub matched_locator: Option<String>,
    /// Human-readable audit rationale.
    pub detail: String,
}

/// Complete ALCE-motivated citation audit separating syntactic citations from true claim support
/// and independent evidence coverage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CitationSupportReport {
    /// Total prose sentences audited.
    pub total_claims: usize,
    /// Sentences carrying at least one syntactically valid `[S<n>]` ID present in `sources.jsonl`.
    pub syntactically_cited_claims: usize,
    /// Cited sentences whose cited source passage actually supports the claim.
    pub supported_claims: usize,
    /// Audit records for supported claims preserving `matched_locator` (Issue #36).
    pub supported_claim_audits: Vec<ClaimAudit>,
    /// Cited sentences where the source ID is valid but attached to an unsupported/wrong claim.
    pub unsupported_claims: Vec<ClaimAudit>,
    /// Sentences citing unknown `[S<n>]` IDs absent from `sources.jsonl`.
    pub unknown_citation_claims: Vec<ClaimAudit>,
    /// Sentences relying solely on `ModelResearch` (never counted as independent web/book evidence).
    pub model_note_only_claims: Vec<ClaimAudit>,
    /// Factual-looking sentences carrying no citation tag.
    pub uncited_claims: Vec<ClaimAudit>,
    /// Distinct independent (non-`ModelResearch`) source IDs genuinely supporting claims.
    pub independent_evidence_cited: Vec<String>,
    /// Distinct independent web evidence IDs (`SavedWebEvidence` or `AuthorizedWebFetch`) cited.
    pub independent_web_evidence_cited: Vec<String>,
    /// Total atomic sub-claims decomposed from all prose sentences (`FActScore`).
    pub total_atomic_claims: usize,
    /// Verifiable atomic sub-claims selected by `VeriScore`-style filtering.
    pub verifiable_atomic_claims: usize,
    /// Cited atomic sub-claims resolved against known `sources.jsonl` entries.
    pub cited_atomic_claims: usize,
    /// Atomic sub-claims genuinely entailed by their cited source passages.
    pub supported_atomic_claims: usize,
}

impl CitationSupportReport {
    /// Returns `true` when every cited claim is grounded in its cited source passage and there
    /// are no unknown citation IDs.
    #[must_use]
    pub fn all_cited_claims_supported(&self) -> bool {
        self.unsupported_claims.is_empty() && self.unknown_citation_claims.is_empty()
    }

    /// Atomic claim precision across all cited atomic sub-claims (`1.0` when none are cited).
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn atomic_precision(&self) -> f64 {
        if self.cited_atomic_claims == 0 {
            1.0
        } else {
            self.supported_atomic_claims as f64 / self.cited_atomic_claims as f64
        }
    }

    /// Atomic citation recall across all verifiable sub-claims (`1.0` when none are verifiable).
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn citation_recall(&self) -> f64 {
        if self.verifiable_atomic_claims == 0 {
            1.0
        } else {
            self.supported_atomic_claims as f64 / self.verifiable_atomic_claims as f64
        }
    }

    /// Converts this full report into a compact cross-surface [`CitationSupportSummary`].
    #[must_use]
    pub fn to_summary(&self) -> CitationSupportSummary {
        let mut issue_lines = Vec::new();
        for c in &self.unknown_citation_claims {
            if issue_lines.len() < 12 {
                issue_lines.push(format!("[unknown] {}", c.detail));
            }
        }
        for c in &self.unsupported_claims {
            if issue_lines.len() < 12 {
                let ids = if c.cited_ids.is_empty() {
                    String::new()
                } else {
                    format!("[{}] ", c.cited_ids.join(", "))
                };
                issue_lines.push(format!("{ids}{}", c.detail));
            }
        }
        for c in &self.model_note_only_claims {
            if issue_lines.len() < 12 {
                issue_lines.push(format!("[model-note-only] {}", c.detail));
            }
        }
        CitationSupportSummary {
            total_claims: self.total_claims,
            syntactically_cited_claims: self.syntactically_cited_claims,
            supported_claims: self.supported_claims,
            unsupported_count: self.unsupported_claims.len(),
            unknown_citation_count: self.unknown_citation_claims.len(),
            model_note_only_count: self.model_note_only_claims.len(),
            all_cited_claims_supported: self.all_cited_claims_supported(),
            issue_lines,
        }
    }
}

/// Compact cross-surface summary of `notes/citation-support.json` shared by CLI, GUI, TUI, and MCP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CitationSupportSummary {
    /// Total prose sentences audited.
    pub total_claims: usize,
    /// Sentences carrying valid `[S<n>]` citation IDs.
    pub syntactically_cited_claims: usize,
    /// Cited sentences whose cited source passage genuinely supports the claim.
    pub supported_claims: usize,
    /// Count of cited sentences not supported by their cited source passage.
    pub unsupported_count: usize,
    /// Count of sentences citing unknown source IDs.
    pub unknown_citation_count: usize,
    /// Count of claims relying solely on generated model research notes.
    pub model_note_only_count: usize,
    /// `true` when zero unsupported or unknown citations were found.
    pub all_cited_claims_supported: bool,
    /// Concise human-readable issue lines (up to 12) for inspection views.
    pub issue_lines: Vec<String>,
}

impl CitationSupportSummary {
    /// Concise single-line status string for headers and dashboards.
    #[must_use]
    pub fn one_line_summary(&self) -> String {
        if self.syntactically_cited_claims == 0 && self.unknown_citation_count == 0 {
            return format!(
                "0 cited claims audited ({} total claims)",
                self.total_claims
            );
        }
        if self.all_cited_claims_supported {
            if self.model_note_only_count > 0 {
                format!(
                    "{}/{} cited claims grounded ({} model-note only)",
                    self.supported_claims,
                    self.syntactically_cited_claims,
                    self.model_note_only_count
                )
            } else {
                format!(
                    "{}/{} cited claims grounded",
                    self.supported_claims, self.syntactically_cited_claims
                )
            }
        } else {
            format!(
                "{}/{} cited claims grounded ({} unsupported, {} unknown IDs)",
                self.supported_claims,
                self.syntactically_cited_claims,
                self.unsupported_count,
                self.unknown_citation_count
            )
        }
    }

    /// Serializes this summary to JSON.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            (
                "total_claims".into(),
                JsonValue::u64(self.total_claims as u64),
            ),
            (
                "syntactically_cited_claims".into(),
                JsonValue::u64(self.syntactically_cited_claims as u64),
            ),
            (
                "supported_claims".into(),
                JsonValue::u64(self.supported_claims as u64),
            ),
            (
                "unsupported_count".into(),
                JsonValue::u64(self.unsupported_count as u64),
            ),
            (
                "unknown_citation_count".into(),
                JsonValue::u64(self.unknown_citation_count as u64),
            ),
            (
                "model_note_only_count".into(),
                JsonValue::u64(self.model_note_only_count as u64),
            ),
            (
                "all_cited_claims_supported".into(),
                JsonValue::Bool(self.all_cited_claims_supported),
            ),
            ("summary".into(), JsonValue::string(self.one_line_summary())),
            (
                "issues".into(),
                JsonValue::Array(self.issue_lines.iter().map(JsonValue::string).collect()),
            ),
        ])
    }
}

/// Reads `work/<job-id>/notes/citation-support.json` into a compact [`CitationSupportSummary`].
#[must_use]
pub fn read_citation_support_summary(layout: &JobLayout) -> Option<CitationSupportSummary> {
    let raw = fs::read_to_string(layout.notes_dir().join("citation-support.json")).ok()?;
    let val = parse_json(&raw).ok()?;
    let obj = val.as_object()?;
    let get_usize = |k: &str| {
        obj.iter()
            .find(|(key, _)| key == k)
            .and_then(|(_, v)| v.as_u64())
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0)
    };
    let get_arr = |k: &str| {
        obj.iter()
            .find(|(key, _)| key == k)
            .and_then(|(_, v)| v.as_array())
            .map_or_default(<[JsonValue]>::to_vec)
    };
    let unsupported = get_arr("unsupported_claims");
    let unknown = get_arr("unknown_citation_claims");
    let model_only = get_arr("model_note_only_claims");
    let all_supported = obj
        .iter()
        .find(|(k, _)| k == "all_cited_claims_supported")
        .and_then(|(_, v)| v.as_bool())
        .unwrap_or(unsupported.is_empty() && unknown.is_empty());

    let mut issue_lines = Vec::new();
    for (tag, list) in [
        ("unknown", &unknown),
        ("unsupported", &unsupported),
        ("model-note-only", &model_only),
    ] {
        for item in list {
            if issue_lines.len() >= 12 {
                break;
            }
            if let Some(detail) = item.get("detail").and_then(JsonValue::as_str) {
                issue_lines.push(format!("[{tag}] {detail}"));
            }
        }
    }

    Some(CitationSupportSummary {
        total_claims: get_usize("total_claims"),
        syntactically_cited_claims: get_usize("syntactically_cited_claims"),
        supported_claims: get_usize("supported_claims"),
        unsupported_count: unsupported.len(),
        unknown_citation_count: unknown.len(),
        model_note_only_count: model_only.len(),
        all_cited_claims_supported: all_supported,
        issue_lines,
    })
}

/// Audits every claim sentence and decomposed atomic sub-claim in `draft` against stored
/// passages of `sources`, separating syntactic `[S<n>]` citation presence from atomic
/// claim entailment, selective `VeriScore` claim filtering, and independent evidence coverage.
#[must_use]
pub fn verify_draft_citation_support(
    work_dir: &Path,
    draft: &str,
    sources: &[SourceRecord],
) -> CitationSupportReport {
    let source_map: HashMap<&str, (&SourceRecord, Vec<IndexedPassage>)> = sources
        .iter()
        .map(|rec| {
            let full = load_source_full_text(work_dir, rec);
            let chunks = split_document_passages(&full, DEFAULT_PASSAGE_CHARS);
            (rec.id.as_str(), (rec, chunks))
        })
        .collect();

    let mut state = SupportAuditState::default();
    for sentence in split_draft_sentences(draft) {
        audit_sentence_claims(sentence, &source_map, &mut state);
    }

    let mut independent_evidence_cited: Vec<String> = state.independent_set.into_iter().collect();
    independent_evidence_cited.sort();
    let mut independent_web_evidence_cited: Vec<String> =
        state.independent_web_set.into_iter().collect();
    independent_web_evidence_cited.sort();

    CitationSupportReport {
        total_claims: state.total,
        syntactically_cited_claims: state.syntactically_cited,
        supported_claims: state.supported,
        supported_claim_audits: state.supported_audits,
        unsupported_claims: state.unsupported,
        unknown_citation_claims: state.unknown_citation,
        model_note_only_claims: state.model_note_only,
        uncited_claims: state.uncited,
        independent_evidence_cited,
        independent_web_evidence_cited,
        total_atomic_claims: state.atomic_total,
        verifiable_atomic_claims: state.atomic_verifiable,
        cited_atomic_claims: state.atomic_cited,
        supported_atomic_claims: state.atomic_supported,
    }
}

#[derive(Default)]
struct SupportAuditState {
    total: usize,
    syntactically_cited: usize,
    supported: usize,
    atomic_total: usize,
    atomic_verifiable: usize,
    atomic_cited: usize,
    atomic_supported: usize,
    supported_audits: Vec<ClaimAudit>,
    unsupported: Vec<ClaimAudit>,
    unknown_citation: Vec<ClaimAudit>,
    model_note_only: Vec<ClaimAudit>,
    uncited: Vec<ClaimAudit>,
    independent_set: HashSet<String>,
    independent_web_set: HashSet<String>,
}

fn audit_sentence_claims(
    sentence: String,
    source_map: &HashMap<&str, (&SourceRecord, Vec<IndexedPassage>)>,
    state: &mut SupportAuditState,
) {
    state.total += 1;
    let atoms = decompose_atomic_claims(&sentence);
    state.atomic_total += atoms.len();
    let cited_ids = extract_cited_source_ids(&sentence);

    if cited_ids.is_empty() {
        let verifiable_n = atoms.iter().filter(|a| is_verifiable_claim(a)).count();
        state.atomic_verifiable += verifiable_n;
        if verifiable_n > 0 && looks_factual_claim(&sentence) {
            state.uncited.push(ClaimAudit {
                sentence,
                cited_ids,
                status: ClaimSupportStatus::UncitedFactualClaim,
                matched_locator: None,
                detail: "Factual claim has no [S<n>] citation.".into(),
            });
        }
        return;
    }

    let unknown: Vec<String> = cited_ids
        .iter()
        .filter(|id| !source_map.contains_key(id.as_str()))
        .cloned()
        .collect();
    if !unknown.is_empty() {
        state.atomic_verifiable += atoms.len();
        state.unknown_citation.push(ClaimAudit {
            sentence,
            cited_ids: unknown.clone(),
            status: ClaimSupportStatus::UnknownSourceId,
            matched_locator: None,
            detail: format!("Unknown source ID(s): {}", unknown.join(", ")),
        });
        return;
    }

    state.syntactically_cited += 1;
    if cited_ids
        .iter()
        .all(|id| source_map[id.as_str()].0.kind == SourceKind::ModelResearch)
    {
        state.model_note_only.push(ClaimAudit {
            sentence: sentence.clone(),
            cited_ids: cited_ids.clone(),
            status: ClaimSupportStatus::ModelNoteOnly,
            matched_locator: None,
            detail:
                "Cites only generated model research notes, not independent primary or web evidence."
                    .into(),
        });
    }

    let mut first_failure: Option<String> = None;
    let mut first_matched: Option<(String, String)> = None;
    for atom in &atoms {
        state.atomic_cited += 1;
        state.atomic_verifiable += 1;
        let own = extract_cited_source_ids(atom);
        let atom_cited = if own.is_empty() { &cited_ids } else { &own };
        let stripped = strip_citation_tags(atom);
        match evaluate_claim_against_sources(&stripped, atom_cited, source_map) {
            Ok((matched_id, locator)) => {
                state.atomic_supported += 1;
                if first_matched.is_none() {
                    first_matched = Some((matched_id.clone(), locator));
                }
                let kind = source_map[matched_id.as_str()].0.kind;
                if kind.is_independent_evidence() {
                    state.independent_set.insert(matched_id.clone());
                }
                if kind.is_independent_web_evidence() {
                    state.independent_web_set.insert(matched_id);
                }
            }
            Err(reason) if first_failure.is_none() => first_failure = Some(reason),
            Err(_) => {}
        }
    }

    if let Some(reason) = first_failure {
        state.unsupported.push(ClaimAudit {
            sentence,
            cited_ids,
            status: ClaimSupportStatus::UnsupportedClaim,
            matched_locator: first_matched.map(|(sid, loc)| format!("[{sid}] {loc}")),
            detail: reason,
        });
    } else {
        state.supported += 1;
        let detail = match &first_matched {
            Some((sid, loc)) => format!("Matched passage in [{sid}] at {loc}."),
            None => "Supported by cited source passage.".into(),
        };
        state.supported_audits.push(ClaimAudit {
            sentence,
            cited_ids,
            status: ClaimSupportStatus::Supported,
            matched_locator: first_matched.map(|(sid, loc)| format!("[{sid}] {loc}")),
            detail,
        });
    }
}

/// One deduplicated row in the human-facing Claim Check Sheet (Issue #36).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimCheckRow {
    /// Claim-support verdict (`supported`, `unsupported_claim`, `unknown_source_id`, etc.).
    pub status: ClaimSupportStatus,
    /// Distinct claim sentence from the draft.
    pub sentence: String,
    /// Cited `[S<n>]` IDs in the sentence.
    pub cited_ids: Vec<String>,
    /// Human-readable source title when resolved.
    pub source_title: Option<String>,
    /// Exact passage locator (`[S1] section:0#p1@bytes:0..240`), if matched.
    pub matched_locator: Option<String>,
    /// Bounded, CJK-safe excerpt of the matched passage (`<= 280` chars), if matched.
    pub matched_excerpt: Option<String>,
    /// Short audit rationale or failure explanation.
    pub detail: String,
    /// Whether the claim contains numeric values (used for verification priority sorting).
    pub has_number: bool,
}

impl ClaimCheckRow {
    /// Serializes to JSON for `notes/citation-support.json` and cross-surface consumers.
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("status".into(), JsonValue::string(self.status.as_str())),
            ("sentence".into(), JsonValue::string(&self.sentence)),
            (
                "cited_ids".into(),
                JsonValue::Array(self.cited_ids.iter().map(JsonValue::string).collect()),
            ),
            (
                "source_title".into(),
                self.source_title
                    .as_deref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
            (
                "matched_locator".into(),
                self.matched_locator
                    .as_deref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
            (
                "matched_excerpt".into(),
                self.matched_excerpt
                    .as_deref()
                    .map_or(JsonValue::Null, JsonValue::string),
            ),
            ("detail".into(), JsonValue::string(&self.detail)),
            ("has_number".into(), JsonValue::Bool(self.has_number)),
        ])
    }

    /// Parses one [`ClaimCheckRow`] from JSON.
    #[must_use]
    pub fn from_json(val: &JsonValue) -> Option<Self> {
        let status = match val.get_str("status")? {
            "supported" => ClaimSupportStatus::Supported,
            "unsupported_claim" => ClaimSupportStatus::UnsupportedClaim,
            "unknown_source_id" => ClaimSupportStatus::UnknownSourceId,
            "model_note_only" => ClaimSupportStatus::ModelNoteOnly,
            "uncited_factual_claim" => ClaimSupportStatus::UncitedFactualClaim,
            _ => return None,
        };
        let sentence = val.get_str("sentence")?.to_owned();
        let cited_ids = val
            .get("cited_ids")
            .and_then(JsonValue::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .filter_map(JsonValue::as_str)
                    .map(str::to_owned)
                    .collect()
            });
        Some(Self {
            status,
            sentence,
            cited_ids,
            source_title: val.get_str("source_title").map(str::to_owned),
            matched_locator: val.get_str("matched_locator").map(str::to_owned),
            matched_excerpt: val.get_str("matched_excerpt").map(str::to_owned),
            detail: val.get_str("detail").unwrap_or("").to_owned(),
            has_number: val.get_bool("has_number").unwrap_or(false),
        })
    }
}

/// Truncates `text` cleanly on Unicode character boundaries (safe for Latin, Japanese, Korean,
/// and other scripts without spaces) while collapsing internal newlines/tabs.
#[must_use]
pub fn bounded_unicode_excerpt(text: &str, max_chars: usize) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = normalized.chars().count();
    if count <= max_chars {
        normalized
    } else {
        let head: String = normalized
            .chars()
            .take(max_chars.saturating_sub(3))
            .collect();
        format!("{head}...")
    }
}

fn resolve_locator_passage(
    locator_tagged: &str,
    source_map: &HashMap<&str, (&SourceRecord, Vec<IndexedPassage>)>,
) -> (Option<String>, Option<String>) {
    let trimmed = locator_tagged.trim();
    let Some(rest) = trimmed.strip_prefix('[') else {
        return (None, None);
    };
    let Some((sid, loc)) = rest.split_once(']') else {
        return (None, None);
    };
    let loc = loc.trim();
    let Some((rec, passages)) = source_map.get(sid) else {
        return (None, None);
    };
    let title = Some(rec.title.clone());
    let excerpt = passages
        .iter()
        .find(|p| p.locator() == loc)
        .map(|p| bounded_unicode_excerpt(&p.text, 280))
        .or_else(|| Some(bounded_unicode_excerpt(&rec.excerpt, 280)));
    (title, excerpt)
}

fn claim_sort_priority(row: &ClaimCheckRow) -> u8 {
    match row.status {
        ClaimSupportStatus::UnsupportedClaim | ClaimSupportStatus::UnknownSourceId => 0,
        ClaimSupportStatus::UncitedFactualClaim => 1,
        ClaimSupportStatus::ModelNoteOnly => 2,
        ClaimSupportStatus::Supported if row.has_number => 3,
        ClaimSupportStatus::Supported => 4,
    }
}

/// Builds a deduplicated, verification-ordered Claim Check Sheet placing each distinct claim
/// sentence beside its matched source title, locator, and bounded excerpt (Issue #36).
#[must_use]
pub fn build_claim_check_sheet(
    work_dir: &Path,
    audit: &CitationSupportReport,
    sources: &[SourceRecord],
) -> Vec<ClaimCheckRow> {
    let source_map: HashMap<&str, (&SourceRecord, Vec<IndexedPassage>)> = sources
        .iter()
        .map(|rec| {
            let full = load_source_full_text(work_dir, rec);
            let chunks = split_document_passages(&full, DEFAULT_PASSAGE_CHARS);
            (rec.id.as_str(), (rec, chunks))
        })
        .collect();

    let mut seen: HashSet<String> = HashSet::new();
    let mut rows = Vec::new();
    let mut push_audit = |item: &ClaimAudit| {
        let key = item
            .sentence
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        if !seen.insert(key) {
            return;
        }
        let (source_title, matched_excerpt) = if let Some(loc) = &item.matched_locator {
            resolve_locator_passage(loc, &source_map)
        } else {
            let title = item
                .cited_ids
                .first()
                .and_then(|id| source_map.get(id.as_str()))
                .map(|(rec, _)| rec.title.clone());
            (title, None)
        };
        let has_number = item.sentence.chars().any(|c| c.is_ascii_digit());
        rows.push(ClaimCheckRow {
            status: item.status,
            sentence: item.sentence.clone(),
            cited_ids: item.cited_ids.clone(),
            source_title,
            matched_locator: item.matched_locator.clone(),
            matched_excerpt,
            detail: item.detail.clone(),
            has_number,
        });
    };

    // Priority insertion so any sentence present in both unsupported & model_note_only keeps its
    // highest-severity verdict cleanly without duplicate rows.
    for item in &audit.unsupported_claims {
        push_audit(item);
    }
    for item in &audit.unknown_citation_claims {
        push_audit(item);
    }
    for item in &audit.uncited_claims {
        push_audit(item);
    }
    for item in &audit.model_note_only_claims {
        push_audit(item);
    }
    for item in &audit.supported_claim_audits {
        push_audit(item);
    }

    rows.sort_by_key(claim_sort_priority);
    rows
}

/// Reads the persisted Claim Check Sheet rows from `work/<job-id>/notes/citation-support.json`.
#[must_use]
pub fn read_claim_check_sheet(layout: &crate::paths::JobLayout) -> Vec<ClaimCheckRow> {
    let path = layout.notes_dir().join("citation-support.json");
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(val) = crate::json::parse(&raw) else {
        return Vec::new();
    };
    val.get("claim_check_sheet")
        .and_then(JsonValue::as_array)
        .map_or_default(|arr| arr.iter().filter_map(ClaimCheckRow::from_json).collect())
}

fn evaluate_claim_against_sources(
    claim_text: &str,
    cited_ids: &[String],
    source_map: &HashMap<&str, (&SourceRecord, Vec<IndexedPassage>)>,
) -> Result<(String, String), String> {
    let claim_tokens = extract_query_tokens(claim_text);
    let mut claim_numbers = extract_numeric_tokens(claim_text);
    for derived_rhs in extract_verified_derived_rhs_numbers(claim_text) {
        claim_numbers.remove(&derived_rhs);
    }
    let claim_quantities = extract_si_quantities(claim_text);
    let claim_lower = claim_text.to_ascii_lowercase();
    let claim_is_universal_positive = contains_universal_positive_cue(&claim_lower)
        && !contains_exception_or_negation_cue(&claim_lower);

    let mut union_cited_nums: HashSet<String> = HashSet::new();
    let mut union_cited_quantities: Vec<(crate::checks::ExactRat, String)> = Vec::new();
    if cited_ids.len() > 1 && !claim_numbers.is_empty() {
        for cid in cited_ids {
            if let Some((_, passages)) = source_map.get(cid.as_str()) {
                for p in passages {
                    union_cited_nums.extend(extract_numeric_tokens(&p.text));
                    for (_, qv, qu) in extract_si_quantities(&p.text) {
                        union_cited_quantities.push((qv, qu));
                    }
                }
            }
        }
    }

    let mut best_reason = String::from("Cited source passage does not support this claim.");
    for cid in cited_ids {
        let Some((_, passages)) = source_map.get(cid.as_str()) else {
            continue;
        };
        let Some((hits, best_p)) = best_matching_passage(passages, &claim_tokens) else {
            continue;
        };
        let min_needed = claim_tokens.len().min(2);
        if hits < min_needed {
            best_reason = format!(
                "Cited [{cid}] lacks lexical support for claim (matched {hits}/{} key terms).",
                claim_tokens.len()
            );
            continue;
        }
        if let Some(reason) = verify_source_numeric_grounding(
            cid,
            &claim_numbers,
            &claim_quantities,
            passages,
            cited_ids,
            &union_cited_nums,
            &union_cited_quantities,
        ) {
            best_reason = reason;
            continue;
        }
        let passage_lower = best_p.text.to_ascii_lowercase();
        let best_sent_lower = best_matching_evidence_sentence(best_p, &claim_tokens, min_needed);
        if let Some(reason) = find_negation_contradiction(
            cid,
            &claim_lower,
            &best_sent_lower,
            best_p,
            passages,
            &claim_tokens,
            min_needed,
        ) {
            best_reason = reason;
            continue;
        }
        if let Some(reason) = find_directional_contradiction(
            cid,
            &claim_lower,
            &best_sent_lower,
            best_p,
            passages,
            &claim_tokens,
            min_needed,
        ) {
            best_reason = reason;
            continue;
        }
        if claim_is_universal_positive
            && let Some(reason) = find_universal_positive_contradiction(
                cid,
                &passage_lower,
                best_p,
                passages,
                &claim_tokens,
                min_needed,
            )
        {
            best_reason = reason;
            continue;
        }
        return Ok((cid.clone(), best_p.locator()));
    }
    Err(best_reason)
}

fn find_universal_positive_contradiction(
    cid: &str,
    passage_lower: &str,
    best_p: &IndexedPassage,
    passages: &[IndexedPassage],
    claim_tokens: &[String],
    min_needed: usize,
) -> Option<String> {
    let contradicted_passage = passages.iter().find(|p| {
        let p_lower = p.text.to_ascii_lowercase();
        if !contains_restriction_cue(&p_lower) {
            return false;
        }
        let p_tokens: HashSet<String> = extract_query_tokens(&p.text)
            .into_iter()
            .chain(extract_query_tokens(&p.section_path))
            .collect();
        claim_tokens
            .iter()
            .filter(|t| p_tokens.contains(*t))
            .count()
            >= min_needed
    });
    if let Some(contra) = contradicted_passage {
        return Some(format!(
            "Claim asserts an unconditional rule, contradicting an explicit exception or restriction in [{cid}] ({}).",
            contra.locator()
        ));
    }
    if contains_restriction_cue(passage_lower) {
        return Some(format!(
            "Claim asserts an unconditional rule, contradicting an explicit exception or restriction in [{cid}] ({}).",
            best_p.locator()
        ));
    }
    None
}

fn find_negation_contradiction(
    cid: &str,
    claim_lower: &str,
    passage_lower: &str,
    best_p: &IndexedPassage,
    passages: &[IndexedPassage],
    claim_tokens: &[String],
    min_needed: usize,
) -> Option<String> {
    let claim_explicit_neg = contains_explicit_negation_finding(claim_lower);
    let claim_has_neg = contains_exception_or_negation_cue(claim_lower) || claim_explicit_neg;
    let passage_has_neg = contains_explicit_negation_finding(passage_lower)
        || contains_exception_or_negation_cue(passage_lower);

    if !claim_has_neg && contains_explicit_negation_finding(passage_lower) {
        let has_non_negated_match = passages.iter().any(|p| {
            matching_evidence_sentences(p, claim_tokens, min_needed)
                .into_iter()
                .any(|s_lower| !contains_explicit_negation_finding(&s_lower))
        });
        if !has_non_negated_match {
            return Some(format!(
                "Claim asserts a positive finding contradicted by negation in [{cid}] ({}).",
                best_p.locator()
            ));
        }
    }

    if claim_explicit_neg && !passage_has_neg {
        let has_negated_match = passages.iter().any(|p| {
            matching_evidence_sentences(p, claim_tokens, min_needed)
                .into_iter()
                .any(|s_lower| {
                    contains_explicit_negation_finding(&s_lower)
                        || contains_exception_or_negation_cue(&s_lower)
                })
        });
        if !has_negated_match {
            return Some(format!(
                "Claim asserts a negative finding contradicted by affirmative evidence in [{cid}] ({}).",
                best_p.locator()
            ));
        }
    }
    None
}

fn sentence_token_hits(sentence: &str, claim_tokens: &[String]) -> usize {
    let s_tokens: HashSet<String> = extract_query_tokens(sentence).into_iter().collect();
    claim_tokens
        .iter()
        .filter(|t| s_tokens.contains(*t))
        .count()
}

fn matching_evidence_sentences(
    p: &IndexedPassage,
    claim_tokens: &[String],
    min_needed: usize,
) -> Vec<String> {
    let mut scored = Vec::new();
    let mut max_hits = 0usize;
    for line in p.text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        for sent in split_sentences_clean(trimmed) {
            let hits = sentence_token_hits(&sent, claim_tokens);
            max_hits = max_hits.max(hits);
            scored.push((hits, sent.to_ascii_lowercase()));
        }
    }
    if max_hits >= min_needed && max_hits > 0 {
        return scored
            .into_iter()
            .filter_map(|(hits, sent)| (hits == max_hits).then_some(sent))
            .collect();
    }
    if passage_token_hits(p, claim_tokens) >= min_needed {
        vec![p.text.to_ascii_lowercase()]
    } else {
        Vec::new()
    }
}

fn best_matching_evidence_sentence(
    p: &IndexedPassage,
    claim_tokens: &[String],
    min_needed: usize,
) -> String {
    matching_evidence_sentences(p, claim_tokens, min_needed)
        .into_iter()
        .next()
        .unwrap_or_else(|| p.text.to_ascii_lowercase())
}

fn passage_token_hits(p: &IndexedPassage, claim_tokens: &[String]) -> usize {
    let p_tokens: HashSet<String> = extract_query_tokens(&p.text)
        .into_iter()
        .chain(extract_query_tokens(&p.section_path))
        .collect();
    claim_tokens
        .iter()
        .filter(|t| p_tokens.contains(*t))
        .count()
}

fn best_matching_passage<'a>(
    passages: &'a [IndexedPassage],
    claim_tokens: &[String],
) -> Option<(usize, &'a IndexedPassage)> {
    let mut best: Option<(usize, &'a IndexedPassage)> = None;
    for p in passages {
        let hits = passage_token_hits(p, claim_tokens);
        if best.is_none_or(|(best_h, _)| hits > best_h) {
            best = Some((hits, p));
        }
    }
    best
}

/// Extracts normalized numeric-plus-SI-unit pairs (`(norm_key, ExactRat, unit)`) from text.
#[must_use]
pub fn extract_si_quantities(text: &str) -> Vec<(String, crate::checks::ExactRat, String)> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut out = Vec::new();
    for pair in tokens.windows(2) {
        let raw_num = pair[0];
        if raw_num.ends_with(['.', ';', '!', '?']) {
            continue;
        }
        let clean_num = raw_num
            .trim_start_matches(['(', '['])
            .trim_end_matches([',', ':', ')']);
        if clean_num.is_empty() || !clean_num.chars().any(|c| c.is_ascii_digit()) {
            continue;
        }
        let clean_unit = trim_unit_punct(pair[1]);
        if clean_unit.is_empty() {
            continue;
        }
        if let Some(val) = crate::checks::ExactRat::parse(clean_num)
            && crate::checks::parse_si_unit(clean_unit).is_some()
        {
            out.push((normalize_num_token(clean_num), val, clean_unit.to_owned()));
        }
    }
    out
}

fn trim_unit_punct(raw: &str) -> &str {
    let mut s = raw
        .trim_start_matches(['(', '['])
        .trim_end_matches(['.', ',', ';', ':', '!', '?', '%', ']']);
    while s.ends_with(')') && s.matches(')').count() > s.matches('(').count() {
        s = &s[..s.len() - 1];
    }
    s
}

fn is_si_unit_grounded(
    num_key: &str,
    claim_quantities: &[(String, crate::checks::ExactRat, String)],
    source_quantities: &[(crate::checks::ExactRat, String)],
    union_quantities: &[(crate::checks::ExactRat, String)],
    allow_union: bool,
) -> bool {
    let candidates = claim_quantities.iter().filter(|(k, _, _)| k == num_key);
    for (_, claim_val, claim_unit) in candidates {
        let matched = source_quantities.iter().any(|(sv, su)| {
            crate::checks::convert_si_quantity(*sv, su, claim_unit) == Some(*claim_val)
        }) || (allow_union
            && union_quantities.iter().any(|(sv, su)| {
                crate::checks::convert_si_quantity(*sv, su, claim_unit) == Some(*claim_val)
            }));
        if matched {
            return true;
        }
    }
    false
}

fn verify_source_numeric_grounding(
    cid: &str,
    claim_numbers: &HashSet<String>,
    claim_quantities: &[(String, crate::checks::ExactRat, String)],
    passages: &[IndexedPassage],
    cited_ids: &[String],
    union_cited_nums: &HashSet<String>,
    union_cited_quantities: &[(crate::checks::ExactRat, String)],
) -> Option<String> {
    if claim_numbers.is_empty() {
        return None;
    }
    let mut source_nums = HashSet::new();
    let mut source_quantities: Vec<(crate::checks::ExactRat, String)> = Vec::new();
    for passage in passages {
        source_nums.extend(extract_numeric_tokens(&passage.text));
        for (_, sv, su) in extract_si_quantities(&passage.text) {
            source_quantities.push((sv, su));
        }
    }
    let allow_union = cited_ids.len() > 1;
    let mut missing: Vec<String> = claim_numbers
        .iter()
        .filter(|n| {
            let direct = source_nums.contains(*n) || (allow_union && union_cited_nums.contains(*n));
            if direct {
                return false;
            }
            !is_si_unit_grounded(
                n,
                claim_quantities,
                &source_quantities,
                union_cited_quantities,
                allow_union,
            )
        })
        .cloned()
        .collect();
    if missing.is_empty() {
        None
    } else {
        missing.sort();
        Some(format!(
            "Cited [{cid}] does not support numeric figure(s): {}.",
            missing.join(", ")
        ))
    }
}

fn find_directional_contradiction(
    cid: &str,
    claim_lower: &str,
    passage_lower: &str,
    best_p: &IndexedPassage,
    passages: &[IndexedPassage],
    claim_tokens: &[String],
    min_needed: usize,
) -> Option<String> {
    const PAIRS: &[(&[&str], &[&str])] = &[
        (
            &[
                "increase",
                "increased",
                "increases",
                "increasing",
                "rose",
                "risen",
                "grew",
                "higher",
                "greater",
            ],
            &[
                "decrease",
                "decreased",
                "decreases",
                "decreasing",
                "fell",
                "fallen",
                "dropped",
                "declined",
                "declining",
                "lower",
                "fewer",
                "reduced",
            ],
        ),
        (
            &["allowed", "allows", "permitted", "permits", "legal"],
            &["prohibited", "prohibits", "banned", "forbidden", "illegal"],
        ),
        (
            &["before", "prior", "preceded", "precedes"],
            &["after", "subsequent"],
        ),
    ];

    if contains_explicit_negation_finding(claim_lower)
        || contains_explicit_negation_finding(passage_lower)
    {
        return None;
    }
    let claim_words: HashSet<&str> = claim_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let best_words: HashSet<&str> = passage_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();

    for (side_a, side_b) in PAIRS {
        let claim_a = side_a.iter().any(|w| claim_words.contains(w));
        let claim_b = side_b.iter().any(|w| claim_words.contains(w));
        let best_a = side_a.iter().any(|w| best_words.contains(w));
        let best_b = side_b.iter().any(|w| best_words.contains(w));

        let (want, opp) = if claim_a && !claim_b && best_b && !best_a {
            (*side_a, *side_b)
        } else if claim_b && !claim_a && best_a && !best_b {
            (*side_b, *side_a)
        } else {
            continue;
        };

        let matching_support = passages.iter().any(|p| {
            matching_evidence_sentences(p, claim_tokens, min_needed)
                .into_iter()
                .any(|s_low| {
                    let words: HashSet<&str> = s_low
                        .split(|c: char| !c.is_alphanumeric())
                        .filter(|w| !w.is_empty())
                        .collect();
                    want.iter().any(|w| words.contains(w)) && !opp.iter().any(|w| words.contains(w))
                })
        });
        if !matching_support {
            return Some(format!(
                "Claim reverses directional or comparative relation relative to [{cid}] ({}).",
                best_p.locator()
            ));
        }
    }
    None
}

fn split_draft_sentences(draft: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_fence: Option<char> = None;
    for line in draft.lines() {
        let trimmed = line.trim();
        if let Some(ch) = in_fence {
            if (ch == '`' && trimmed.starts_with("```"))
                || (ch == '~' && trimmed.starts_with("~~~"))
            {
                in_fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") {
            in_fence = Some('`');
            continue;
        }
        if trimmed.starts_with("~~~") {
            in_fence = Some('~');
            continue;
        }
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("---")
            || trimmed.starts_with('|')
            || trimmed.starts_with("_Note:")
            || trimmed.starts_with("Name:")
            || trimmed.starts_with("Date:")
            || trimmed.starts_with("Course:")
        {
            continue;
        }
        let body = trimmed
            .trim_start_matches("- ")
            .trim_start_matches("* ")
            .trim();
        for sent in split_sentences_clean(body) {
            if sent.split_whitespace().count() >= 4 {
                out.push(sent);
            }
        }
    }
    out
}

fn split_sentences_clean(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if matches!(bytes[i], b'.' | b'!' | b'?') && bytes.get(i + 1) == Some(&b' ') {
            // Do not split mid-ellipsis (`1 + 2 + ... + n`).
            let is_ellipsis = bytes[i] == b'.' && i > 0 && bytes[i - 1] == b'.';
            let candidate = text[start..=i].trim();
            if !is_ellipsis && !candidate.is_empty() && !ends_with_common_abbrev(candidate) {
                out.push(candidate.to_owned());
                start = i + 2;
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    let tail = text[start..].trim();
    if !tail.is_empty() {
        out.push(tail.to_owned());
    }
    out
}

fn ends_with_common_abbrev(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    [
        "dr.", "mr.", "ms.", "mrs.", "u.s.", "e.g.", "i.e.", "et al.", "sec.", "ch.",
    ]
    .iter()
    .any(|abbr| lower.ends_with(abbr))
}

/// Splits a multi-clause sentence into minimal verifiable atomic sub-claims (`FActScore`),
/// re-attaching sentence-level `[S<n>]` citation tags onto split clauses that lack their own.
#[must_use]
pub fn decompose_atomic_claims(sentence: &str) -> Vec<String> {
    let trimmed = sentence.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let sent_cites = extract_cited_source_ids(trimmed);
    let mut cite_suffix = String::new();
    for id in &sent_cites {
        cite_suffix.push('[');
        cite_suffix.push_str(id);
        cite_suffix.push(']');
    }

    let body = trimmed.trim_end_matches(['.', '!', '?']).trim();
    let clauses = split_clause_delimiters(body);
    if clauses.len() <= 1 {
        return vec![trimmed.to_owned()];
    }

    let mut out = Vec::with_capacity(clauses.len());
    for clause in clauses {
        let c = clause.trim_matches(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';'));
        if c.split_whitespace().count() < 3 && !c.chars().any(|ch| ch.is_ascii_digit()) {
            continue;
        }
        if extract_cited_source_ids(c).is_empty() && !cite_suffix.is_empty() {
            out.push(format!("{c} {cite_suffix}."));
        } else {
            out.push(format!("{c}."));
        }
    }
    if out.is_empty() {
        vec![trimmed.to_owned()]
    } else {
        out
    }
}

fn split_clause_delimiters(body: &str) -> Vec<String> {
    const CONJUNCTIONS: &[&str] = &[
        ", whereas ",
        ", while ",
        ", although ",
        ", however, ",
        ", but ",
    ];

    let mut parts = Vec::new();
    let mut current_start = 0usize;
    let bytes = body.as_bytes();
    let lower = body.to_ascii_lowercase();
    let mut in_bracket = false;
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'[' {
            in_bracket = true;
            i += 1;
            continue;
        }
        if bytes[i] == b']' {
            in_bracket = false;
            i += 1;
            continue;
        }
        if !in_bracket && body.is_char_boundary(i) {
            if bytes[i] == b';' {
                parts.push(body[current_start..i].to_owned());
                i += 1;
                current_start = i;
                continue;
            }
            if let Some(delim) = CONJUNCTIONS.iter().find(|d| lower[i..].starts_with(**d)) {
                parts.push(body[current_start..i].to_owned());
                i += delim.len();
                current_start = i;
                continue;
            }
            if lower[i..].starts_with(", and ") && rhs_is_independent_clause(&lower[i + 6..]) {
                parts.push(body[current_start..i].to_owned());
                i += 6;
                current_start = i;
                continue;
            }
        }
        i += 1;
    }
    parts.push(body[current_start..].to_owned());
    parts
}

fn rhs_is_independent_clause(rhs_lower: &str) -> bool {
    const VERB_CUES: &[&str] = &[
        "is",
        "are",
        "was",
        "were",
        "has",
        "have",
        "had",
        "shows",
        "showed",
        "found",
        "increased",
        "decreased",
        "rose",
        "fell",
        "declined",
        "grew",
        "dropped",
        "reached",
        "requires",
        "prohibits",
        "causes",
        "led",
        "discovered",
        "built",
        "wrote",
        "shipped",
        "published",
        "remained",
    ];

    let words: Vec<&str> = rhs_lower.split_whitespace().collect();
    if words.len() < 4 {
        return false;
    }
    if rhs_lower.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    words.iter().any(|w| {
        let clean = w.trim_matches(|c: char| !c.is_alphanumeric());
        VERB_CUES.contains(&clean)
    })
}

/// Returns `true` when `claim` contains an objectively verifiable factual, quantitative,
/// rule/exception, or source-cited proposition (`VeriScore`-style selectivity).
#[must_use]
pub fn is_verifiable_claim(claim: &str) -> bool {
    const META_OPENERS: &[&str] = &[
        "in this section",
        "this essay",
        "this report",
        "this paper",
        "overall,",
        "in summary,",
        "to summarize,",
        "to begin,",
        "in conclusion,",
    ];
    const VERIFIABLE_CUES: &[&str] = &[
        "percent",
        "study",
        "report",
        "experiment",
        "trial",
        "data",
        "evidence",
        "except",
        "prohibited",
        "forbidden",
        "permitted",
        "allowed",
        "requires",
        "required",
        "increased",
        "decreased",
        "rose",
        "fell",
        "declined",
        "dropped",
        "grew",
        "reduced",
        "causes",
        "caused",
        "shows",
        "showed",
        "found",
        "measured",
        "observed",
        "detected",
        "discovered",
        "published",
        "shipped",
        "released",
        "equals",
        "contains",
        "born",
        "founded",
        "unless",
        "only when",
    ];

    let stripped = strip_citation_tags(claim);
    let trimmed = stripped.trim();
    if trimmed.split_whitespace().count() < 3 {
        return false;
    }
    if !extract_cited_source_ids(claim).is_empty() || trimmed.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if META_OPENERS.iter().any(|p| lower.starts_with(p)) {
        return false;
    }
    VERIFIABLE_CUES.iter().any(|cue| lower.contains(cue))
}

fn looks_factual_claim(sentence: &str) -> bool {
    is_verifiable_claim(sentence)
}

fn strip_citation_tags(sentence: &str) -> String {
    let bytes = sentence.as_bytes();
    let mut out = String::with_capacity(sentence.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            let search_end = (i + 1 + 48).min(bytes.len());
            if let Some(end_rel) = bytes[i + 1..search_end].iter().position(|&b| b == b']') {
                let bracket = &sentence[i..=i + 1 + end_rel];
                if !extract_cited_source_ids(bracket).is_empty() {
                    i += 2 + end_rel;
                    continue;
                }
            }
        }
        let ch = sentence[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn extract_query_tokens(text: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "that", "this", "from", "into", "your", "have", "about",
        "are", "was", "were", "been", "being", "will", "would", "could", "should", "their",
        "there", "these", "those", "which", "when", "where", "while", "what", "write", "using",
        "essay", "report", "paper", "section", "explain", "describe", "discuss", "include",
        "based", "also", "such", "than", "then", "they", "them", "only", "more", "most", "some",
        "each", "other", "over", "under", "does", "must",
    ];
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !STOP.contains(&w.as_str()))
        .collect()
}

fn extract_bigrams(tokens: &[String]) -> Vec<(String, String)> {
    tokens
        .windows(2)
        .map(|w| (w[0].clone(), w[1].clone()))
        .collect()
}

fn normalize_num_token(raw: &str) -> String {
    let no_commas = raw.replace(',', "");
    if let Some((whole, frac)) = no_commas.split_once('.') {
        let trimmed_frac = frac.trim_end_matches('0');
        if trimmed_frac.is_empty() {
            whole.to_owned()
        } else {
            format!("{whole}.{trimmed_frac}")
        }
    } else {
        no_commas
    }
}

fn extract_numeric_tokens(text: &str) -> HashSet<String> {
    let mut nums = HashSet::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_ascii_digit() || ((ch == '.' || ch == ',') && !current.is_empty()) {
            current.push(ch);
        } else if !current.is_empty() {
            let clean = current.trim_matches(|c| c == '.' || c == ',');
            if !clean.is_empty() && clean.chars().any(|c| c.is_ascii_digit()) {
                nums.insert(normalize_num_token(clean));
            }
            current.clear();
        }
    }
    if !current.is_empty() {
        let clean = current.trim_matches(|c| c == '.' || c == ',');
        if !clean.is_empty() && clean.chars().any(|c| c.is_ascii_digit()) {
            nums.insert(normalize_num_token(clean));
        }
    }
    nums
}

/// Returns normalized numeric tokens on the RHS of explicit, deterministically verified
/// inline arithmetic equations (`A op B = C` or `A op B ≈ C`) within `claim_text`.
/// The operands `A` and `B` remain in `claim_numbers` so ALCE still requires the input
/// measurements to be grounded in the cited source, while the verified derived result `C`
/// is not falsely flagged as an unsupported figure.
fn extract_verified_derived_rhs_numbers(claim_text: &str) -> HashSet<String> {
    let mut derived = HashSet::new();
    let normalized = claim_text
        .replace('\u{00f7}', "/")
        .replace('\u{00d7}', "*")
        .replace('\u{2248}', "=")
        .replace('`', " ");
    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    let trim_fn = |c: char| matches!(c, '(' | ')' | ',' | '.' | ';' | ':' | '[' | ']');
    let is_unit = |tok: &str| {
        let c = tok.trim_matches(trim_fn);
        !c.is_empty()
            && c.len() <= 12
            && !matches!(c, "+" | "-" | "*" | "/" | "=" | "^")
            && c.chars()
                .next()
                .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '\u{00b0}' || ch == '\u{03bc}')
    };
    for i in 0..tokens.len() {
        if i > 0 && matches!(tokens[i - 1], "+" | "-" | "*" | "/" | "^" | "=" | "(" | "[") {
            continue;
        }
        let lhs_a = tokens[i].trim_matches(trim_fn);
        let mut cursor = i + 1;
        if cursor < tokens.len() && is_unit(tokens[cursor]) {
            cursor += 1;
        }
        if cursor + 3 >= tokens.len() {
            continue;
        }
        let op = tokens[cursor];
        if !matches!(op, "+" | "-" | "*" | "/") {
            continue;
        }
        cursor += 1;
        let lhs_b = tokens[cursor].trim_matches(trim_fn);
        cursor += 1;
        if cursor < tokens.len() && is_unit(tokens[cursor]) {
            cursor += 1;
        }
        if cursor + 1 >= tokens.len() || tokens[cursor] != "=" {
            continue;
        }
        let rhs_idx = cursor + 1;
        if rhs_idx + 1 < tokens.len() && matches!(tokens[rhs_idx + 1], "+" | "-" | "*" | "/" | "^")
        {
            continue;
        }
        let rhs = tokens[rhs_idx].trim_matches(trim_fn);
        let expr = format!("{lhs_a} {op} {lhs_b}");
        let (Some(exact), Some(claimed)) = (
            crate::checks::eval_exact_arithmetic(&expr),
            crate::checks::ExactRat::parse(rhs),
        ) else {
            continue;
        };
        #[allow(clippy::cast_precision_loss)]
        let exact_f = (exact.num as f64) / (exact.den as f64);
        #[allow(clippy::cast_precision_loss)]
        let claimed_f = (claimed.num as f64) / (claimed.den as f64);
        let dec_places = rhs.split_once('.').map_or(0usize, |(_, frac)| frac.len());
        let tol = 0.55_f64 * 10_f64.powi(-i32::try_from(dec_places).unwrap_or(0));
        if (exact_f - claimed_f).abs() <= tol.max(1e-6) {
            derived.insert(normalize_num_token(rhs));
        }
    }
    derived
}

/// Warning emitted when two supposedly independent sources appear to echo the same canonical
/// origin (same normalized URL, DOI, arXiv ID, or high 5-word shingle overlap).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoCorroborationWarning {
    /// First source ID (for example `"S2"`).
    pub source_a: String,
    /// Second source ID (for example `"S3"`).
    pub source_b: String,
    /// Plain-language explanation of the shared origin or text overlap.
    pub reason: String,
}

struct PreparedEchoSource<'a> {
    rec: &'a SourceRecord,
    canon_url: Option<String>,
    paper_id: Option<String>,
    shingles: HashSet<String>,
}

/// Checks independent non-brief sources for echo corroboration (shared canonical URL, DOI,
/// arXiv ID, or high 5-word shingle Jaccard similarity >= 0.50) so duplicated or syndicated
/// articles are not miscounted as independent evidence.
#[must_use]
pub fn detect_echo_corroboration(
    work_dir: &Path,
    sources: &[SourceRecord],
) -> Vec<EchoCorroborationWarning> {
    let candidates: Vec<&SourceRecord> = sources
        .iter()
        .filter(|s| s.kind.is_independent_evidence() && s.route != "assignment-brief")
        .collect();
    if candidates.len() < 2 {
        return Vec::new();
    }

    let prepared: Vec<PreparedEchoSource<'_>> = candidates
        .iter()
        .map(|rec| {
            let full = load_source_full_text(work_dir, rec);
            let canon_url = canonicalize_source_url(&rec.url_or_citation);
            let paper_id =
                extract_doi_or_arxiv(&rec.url_or_citation).or_else(|| extract_doi_or_arxiv(&full));
            let shingles = word_five_shingles(&full);
            PreparedEchoSource {
                rec,
                canon_url,
                paper_id,
                shingles,
            }
        })
        .collect();

    let mut warnings = Vec::new();
    for i in 0..prepared.len() {
        for j in (i + 1)..prepared.len() {
            let a = &prepared[i];
            let b = &prepared[j];
            if let (Some(ua), Some(ub)) = (&a.canon_url, &b.canon_url)
                && ua == ub
            {
                warnings.push(EchoCorroborationWarning {
                    source_a: a.rec.id.clone(),
                    source_b: b.rec.id.clone(),
                    reason: format!("both reference the same canonical URL ({ua})"),
                });
                continue;
            }
            if let (Some(pa), Some(pb)) = (&a.paper_id, &b.paper_id)
                && pa == pb
            {
                warnings.push(EchoCorroborationWarning {
                    source_a: a.rec.id.clone(),
                    source_b: b.rec.id.clone(),
                    reason: format!("both cite the same canonical paper identifier ({pa})"),
                });
                continue;
            }
            if a.shingles.len() >= 12 && b.shingles.len() >= 12 {
                let inter = a.shingles.intersection(&b.shingles).count();
                let union = a.shingles.len() + b.shingles.len() - inter;
                if union > 0 && inter.saturating_mul(100) / union >= 50 {
                    let pct = inter.saturating_mul(100) / union;
                    warnings.push(EchoCorroborationWarning {
                        source_a: a.rec.id.clone(),
                        source_b: b.rec.id.clone(),
                        reason: format!(
                            "{pct}% overlapping 5-word text shingles (likely syndicated or copied origin)"
                        ),
                    });
                }
            }
        }
    }
    warnings
}

/// Deterministically traces which `[P<n>]` paragraphs in `draft` cite any source ID in
/// `changed_source_ids` (retraction-impact blast radius for surgical `retune` updates).
#[must_use]
pub fn trace_source_impact_paragraphs(
    draft: &str,
    changed_source_ids: &[&str],
) -> Vec<(String, String)> {
    if changed_source_ids.is_empty() || draft.trim().is_empty() {
        return Vec::new();
    }
    let wanted: HashSet<&str> = changed_source_ids.iter().copied().collect();
    let indexed = crate::edits::IndexedDocument::parse(draft);
    let mut impacted = Vec::new();
    for (pid, text) in indexed.paragraphs() {
        let cited = extract_cited_source_ids(text);
        if cited.iter().any(|id| wanted.contains(id.as_str())) {
            impacted.push((pid.to_owned(), bounded_unicode_excerpt(text, 120)));
        }
    }
    impacted
}

fn canonicalize_source_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let no_frag = rest.split('#').next().unwrap_or(rest);
    let no_query = no_frag.split('?').next().unwrap_or(no_frag);
    let lowered = no_query.to_ascii_lowercase();
    let no_www = lowered.strip_prefix("www.").unwrap_or(&lowered);
    let clean = no_www.trim_end_matches('/');
    if clean.contains('.') {
        Some(clean.to_owned())
    } else {
        None
    }
}

fn extract_doi_or_arxiv(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    if let Some(pos) = lower.find("10.") {
        let cand: String = lower[pos..]
            .chars()
            .take_while(|c| !c.is_whitespace() && !matches!(c, ')' | ']' | ',' | ';' | '"' | '\''))
            .collect();
        let clean = cand.trim_end_matches('.');
        if clean.contains('/') && clean.len() >= 9 {
            return Some(format!("doi:{clean}"));
        }
    }
    if let Some(pos) = lower.find("arxiv:") {
        let cand: String = lower[pos + 6..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let clean = cand.trim_end_matches('.');
        if clean.contains('.') && clean.len() >= 9 {
            return Some(format!("arxiv:{clean}"));
        }
    }
    None
}

fn word_five_shingles(text: &str) -> HashSet<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_ascii_lowercase)
        .filter(|w| w.len() >= 2)
        .take(800)
        .collect();
    let mut set = HashSet::new();
    for win in words.windows(5) {
        set.insert(win.join(" "));
    }
    set
}

fn contains_explicit_negation_finding(lower: &str) -> bool {
    [
        "not observed",
        "not detected",
        "not found",
        "no effect",
        "no significant",
        "no difference",
        "was not ",
        "were not ",
        "did not ",
        "does not ",
        "do not ",
        "is not ",
        "are not ",
        "failed to",
        "never observed",
        "absent in",
        "absent under",
    ]
    .iter()
    .any(|cue| lower.contains(cue))
}

fn contains_exception_cue(lower: &str) -> bool {
    [
        "exception",
        "except",
        "unless",
        "prohibited",
        "exempt",
        "however",
        "not permitted",
        "not allowed",
        "forbidden",
        "threshold",
        "waiver",
    ]
    .iter()
    .any(|cue| lower.contains(cue))
}

fn contains_restriction_cue(lower: &str) -> bool {
    [
        "prohibited",
        "forbidden",
        "banned",
        "not permitted",
        "not allowed",
        "except ",
        "exception",
        "unless ",
        "exempt",
    ]
    .iter()
    .any(|cue| lower.contains(cue))
}

fn contains_exception_or_negation_cue(lower: &str) -> bool {
    let scrubbed = lower
        .replace("without exception", " ")
        .replace("no exceptions", " ")
        .replace("no exception", " ");
    contains_restriction_cue(&scrubbed)
        || scrubbed.contains(" not ")
        || scrubbed.contains("never ")
        || scrubbed.contains("cannot")
        || scrubbed.contains("restricted")
}

fn contains_universal_positive_cue(lower: &str) -> bool {
    [
        "all zones",
        "all elevations",
        "every zone",
        "every case",
        "always permitted",
        "always allowed",
        "without exception",
        "no exceptions",
        "permitted everywhere",
        "allowed everywhere",
        "universally permitted",
        "universally allowed",
    ]
    .iter()
    .any(|cue| lower.contains(cue))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_standard_fips_180_4_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }
}
