//! Opt-in strictly local embedding client and Reciprocal Rank Fusion (`RRF`) utilities
//! (`Issue #30`, zero external dependencies).
//!
//! Security and privacy invariants:
//! - Loopback only: `LocalOpenAiEmbeddingAdapter` validates `http://127.0.0.1`, `localhost`, or
//!   `[::1]` via [`LoopbackEndpoint`] and enforces [`BillingPool::Local`] before sending bytes.
//! - Content-addressed disk caching: `<work-dir>/research/embeddings-cache.json` keys vectors by
//!   `model:passage_digest` and bounds entries to `1024` so unchanged chunks avoid re-embedding.
//! - Deterministic fallback: downstream hybrid retrieval cleanly degrades to lexical BM25+ + MMR
//!   when no embedding model is configured or when any transport/protocol error occurs.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use crate::http::{self, HttpError, LoopbackEndpoint};
use crate::json::{self, JsonValue};
use crate::paths::write_atomic;
use crate::routes::{BillingPool, is_safe_model_id};

/// Default Reciprocal Rank Fusion constant (`k = 60`, Cormack et al. 2009).
pub const RRF_DEFAULT_K: f64 = 60.0;

/// Maximum input strings sent in a single `/v1/embeddings` HTTP request.
pub const MAX_EMBED_BATCH: usize = 64;

/// Maximum total inputs (query plus passages) embedded in a single retrieval pass.
pub const MAX_EMBED_INPUTS: usize = 256;

/// Maximum character length sent per text chunk or query to `/v1/embeddings`.
pub const MAX_EMBED_INPUT_CHARS: usize = 2_000;

/// Maximum cached embedding vectors retained on disk per job workspace.
const MAX_CACHE_ENTRIES: usize = 1_024;

/// Maximum embedding cache file size read from disk (16 MiB).
const MAX_CACHE_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Errors returned during strictly local embedding generation or cache persistence.
#[derive(Debug)]
pub enum EmbeddingError {
    /// Rejects non-local model routes before touching any network socket or chunk text.
    HostedRouteDisallowed(String),
    /// Rejects empty or unsafe model identifiers.
    InvalidModel(String),
    /// Loopback HTTP transport or URL validation failure.
    Http(HttpError),
    /// Malformed, non-2xx, dimension-mismatched, or non-finite `/v1/embeddings` payload.
    Protocol(String),
    /// Filesystem I/O failure.
    Io(io::Error),
}

impl fmt::Display for EmbeddingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HostedRouteDisallowed(msg) => {
                write!(f, "local embeddings require a local route: {msg}")
            }
            Self::InvalidModel(m) => write!(f, "invalid embedding model identifier '{m}'"),
            Self::Http(err) => write!(f, "local embeddings HTTP error: {err}"),
            Self::Protocol(msg) => write!(f, "local embeddings protocol error: {msg}"),
            Self::Io(err) => write!(f, "embeddings I/O error: {err}"),
        }
    }
}

impl std::error::Error for EmbeddingError {}

impl From<HttpError> for EmbeddingError {
    fn from(value: HttpError) -> Self {
        Self::Http(value)
    }
}

impl From<io::Error> for EmbeddingError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

/// Dense embedding provider interface restricted to loopback-local or offline test adapters.
pub trait EmbeddingAdapter {
    /// Stable adapter identifier.
    fn id(&self) -> &str;

    /// Billing pool; hybrid retrieval allows ONLY [`BillingPool::Local`].
    fn billing(&self) -> BillingPool;

    /// Generates dense `f64` embeddings for each input text in positional order.
    ///
    /// # Errors
    ///
    /// Returns [`EmbeddingError`] on invalid model ID, transport error, or invalid payload.
    fn embed_texts(&self, model: &str, inputs: &[String]) -> Result<Vec<Vec<f64>>, EmbeddingError>;
}

/// Guaranteed loopback-only OpenAI-compatible embeddings client (`/v1/embeddings`).
#[derive(Clone, Debug)]
pub struct LocalOpenAiEmbeddingAdapter {
    endpoint: LoopbackEndpoint,
    timeout: Duration,
}

impl LocalOpenAiEmbeddingAdapter {
    /// Constructs an embeddings adapter restricted strictly to validated loopback URLs.
    ///
    /// # Errors
    ///
    /// Returns [`HttpError`] if `raw_url` is not `http://` targeting a loopback address.
    pub fn from_url(raw_url: &str, timeout: Duration) -> Result<Self, HttpError> {
        let endpoint = LoopbackEndpoint::parse(raw_url)?;
        Ok(Self { endpoint, timeout })
    }

    /// Returns the validated [`LoopbackEndpoint`].
    #[must_use]
    pub fn endpoint(&self) -> &LoopbackEndpoint {
        &self.endpoint
    }
}

impl EmbeddingAdapter for LocalOpenAiEmbeddingAdapter {
    fn id(&self) -> &'static str {
        "local-openai-embeddings"
    }

    fn billing(&self) -> BillingPool {
        BillingPool::Local
    }

    fn embed_texts(&self, model: &str, inputs: &[String]) -> Result<Vec<Vec<f64>>, EmbeddingError> {
        if !is_safe_model_id(model) {
            return Err(EmbeddingError::InvalidModel(model.to_owned()));
        }
        if inputs.is_empty() {
            return Ok(Vec::new());
        }
        if inputs.len() > MAX_EMBED_INPUTS {
            return Err(EmbeddingError::Protocol(format!(
                "embedding request count {} exceeds cap {}",
                inputs.len(),
                MAX_EMBED_INPUTS
            )));
        }

        let mut all_vectors = Vec::with_capacity(inputs.len());
        let mut expected_dim: Option<usize> = None;

        for batch in inputs.chunks(MAX_EMBED_BATCH) {
            let truncated: Vec<JsonValue> = batch
                .iter()
                .map(|s| JsonValue::string(truncate_chars(s, MAX_EMBED_INPUT_CHARS)))
                .collect();
            let body = JsonValue::Object(vec![
                ("model".into(), JsonValue::string(model.trim())),
                ("input".into(), JsonValue::Array(truncated)),
            ]);
            let resp = http::post_json(
                &self.endpoint,
                "/v1/embeddings",
                &body.to_compact_string(),
                self.timeout,
            )?;
            if !(200..300).contains(&resp.status) {
                let preview = truncate_chars(resp.body.trim(), 160);
                return Err(EmbeddingError::Protocol(format!(
                    "/v1/embeddings returned HTTP {}: {}",
                    resp.status, preview
                )));
            }
            let batch_vecs = parse_embeddings_response(&resp.body, batch.len(), expected_dim)?;
            if let Some(first) = batch_vecs.first() {
                expected_dim = Some(first.len());
            }
            all_vectors.extend(batch_vecs);
        }

        Ok(all_vectors)
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn parse_embeddings_response(
    raw_body: &str,
    expected_count: usize,
    prior_dim: Option<usize>,
) -> Result<Vec<Vec<f64>>, EmbeddingError> {
    let val = json::parse(raw_body).map_err(|err| {
        EmbeddingError::Protocol(format!("invalid JSON from /v1/embeddings: {err}"))
    })?;
    let data = val
        .get_array("data")
        .ok_or_else(|| EmbeddingError::Protocol("missing 'data' array in /v1/embeddings".into()))?;
    if data.len() != expected_count {
        return Err(EmbeddingError::Protocol(format!(
            "expected {} embedding rows, got {}",
            expected_count,
            data.len()
        )));
    }

    let mut indexed: Vec<(usize, Vec<f64>)> = Vec::with_capacity(expected_count);
    let mut expected_dim = prior_dim;

    for (fallback_idx, row) in data.iter().enumerate() {
        let idx_u64 = row.get_u64("index").unwrap_or(fallback_idx as u64);
        let idx = usize::try_from(idx_u64)
            .map_err(|_| EmbeddingError::Protocol("embedding row index overflow".into()))?;
        let raw_vec = row
            .get_array("embedding")
            .ok_or_else(|| EmbeddingError::Protocol("missing 'embedding' array in row".into()))?;
        if raw_vec.is_empty() {
            return Err(EmbeddingError::Protocol("empty embedding vector".into()));
        }
        let mut parsed = Vec::with_capacity(raw_vec.len());
        for num in raw_vec {
            let v = num
                .as_f64()
                .ok_or_else(|| EmbeddingError::Protocol("non-numeric embedding value".into()))?;
            if !v.is_finite() {
                return Err(EmbeddingError::Protocol(
                    "non-finite embedding value".into(),
                ));
            }
            parsed.push(v);
        }
        if let Some(dim) = expected_dim {
            if parsed.len() != dim {
                return Err(EmbeddingError::Protocol(format!(
                    "embedding dimension mismatch: expected {dim}, got {}",
                    parsed.len()
                )));
            }
        } else {
            expected_dim = Some(parsed.len());
        }
        indexed.push((idx, parsed));
    }

    indexed.sort_by_key(|(idx, _)| *idx);
    for (pos, (idx, _)) in indexed.iter().enumerate() {
        if *idx != pos {
            return Err(EmbeddingError::Protocol(format!(
                "non-contiguous embedding indices: expected {pos}, got {idx}"
            )));
        }
    }
    Ok(indexed.into_iter().map(|(_, v)| v).collect())
}

/// Computes cosine similarity between two equal-length finite vectors in `[-1.0, 1.0]`.
#[must_use]
pub fn cosine_similarity(a: &[f64], b: &[f64]) -> Option<f64> {
    if a.is_empty() || a.len() != b.len() {
        return None;
    }
    let mut dot = 0.0_f64;
    let mut norm_a = 0.0_f64;
    let mut norm_b = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    if norm_a <= 0.0 || norm_b <= 0.0 || !dot.is_finite() {
        return None;
    }
    let denom = norm_a.sqrt() * norm_b.sqrt();
    if !denom.is_finite() || denom <= 0.0 {
        None
    } else {
        Some((dot / denom).clamp(-1.0, 1.0))
    }
}

/// Combines multiple 0-indexed ranked candidate ID lists using Reciprocal Rank Fusion:
/// `sum_l 1.0 / (k + rank_l(d))` with 1-based ranks, sorted descending by fused score then
/// ascending by candidate ID.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn reciprocal_rank_fusion(rank_lists: &[Vec<usize>], k: f64) -> Vec<(usize, f64)> {
    let k_eff = if k.is_finite() && k >= 1.0 { k } else { 1.0 };
    let mut scores: HashMap<usize, f64> = HashMap::new();

    for list in rank_lists {
        let mut seen = HashSet::new();
        for (rank, &doc_idx) in list.iter().enumerate() {
            if seen.insert(doc_idx) {
                let contrib = 1.0 / (k_eff + (rank + 1) as f64);
                *scores.entry(doc_idx).or_insert(0.0) += contrib;
            }
        }
    }

    let mut ranked: Vec<(usize, f64)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked
}

/// Content-addressed local disk cache mapping `model:passage_digest` to dense embeddings.
#[derive(Clone, Debug, Default)]
pub struct EmbeddingCache {
    order: Vec<String>,
    vectors: HashMap<String, Vec<f64>>,
}

impl EmbeddingCache {
    /// Builds canonical cache key from model name and passage content digest.
    #[must_use]
    pub fn cache_key(model: &str, passage_digest: &str) -> String {
        format!("{}:{passage_digest}", model.trim())
    }

    /// Loads `<work-dir>/research/embeddings-cache.json`, ignoring missing or corrupt files.
    #[must_use]
    pub fn load(work_dir: &Path) -> Self {
        let path = work_dir.join("research").join("embeddings-cache.json");
        let Ok(meta) = fs::symlink_metadata(&path) else {
            return Self::default();
        };
        if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_CACHE_FILE_BYTES {
            return Self::default();
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        let Ok(val) = json::parse(&raw) else {
            return Self::default();
        };
        let Some(entries) = val.get_array("entries") else {
            return Self::default();
        };

        let mut cache = Self::default();
        for item in entries.iter().take(MAX_CACHE_ENTRIES) {
            let Some(key) = item.get_str("key").map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let Some(arr) = item.get_array("embedding") else {
                continue;
            };
            if arr.is_empty() {
                continue;
            }
            let mut vec = Vec::with_capacity(arr.len());
            let mut valid = true;
            for num in arr {
                match num.as_f64() {
                    Some(v) if v.is_finite() => vec.push(v),
                    _ => {
                        valid = false;
                        break;
                    }
                }
            }
            if valid {
                cache.insert_key(key.to_owned(), vec);
            }
        }
        cache
    }

    /// Persists the cache atomically to `<work-dir>/research/embeddings-cache.json`.
    ///
    /// # Errors
    ///
    /// Returns [`EmbeddingError::Io`] if directory creation or atomic write fails.
    pub fn save(&self, work_dir: &Path) -> Result<(), EmbeddingError> {
        let research_dir = work_dir.join("research");
        fs::create_dir_all(&research_dir)?;
        let entries: Vec<JsonValue> = self
            .order
            .iter()
            .filter_map(|key| {
                let vec = self.vectors.get(key)?;
                let nums = vec.iter().copied().map(JsonValue::f64).collect();
                Some(JsonValue::Object(vec![
                    ("key".into(), JsonValue::string(key)),
                    ("embedding".into(), JsonValue::Array(nums)),
                ]))
            })
            .collect();
        let doc = JsonValue::Object(vec![
            ("schema_version".into(), JsonValue::u64(1)),
            ("entries".into(), JsonValue::Array(entries)),
        ]);
        write_atomic(
            &research_dir.join("embeddings-cache.json"),
            doc.to_compact_string().as_bytes(),
        )?;
        Ok(())
    }

    /// Returns a cached embedding vector for `(model, passage_digest)` if present.
    #[must_use]
    pub fn get(&self, model: &str, passage_digest: &str) -> Option<&[f64]> {
        self.vectors
            .get(&Self::cache_key(model, passage_digest))
            .map(Vec::as_slice)
    }

    /// Inserts or updates a finite non-empty embedding vector, keeping total entries bounded.
    pub fn insert(&mut self, model: &str, passage_digest: &str, vec: Vec<f64>) {
        if vec.is_empty() || !vec.iter().all(|v| v.is_finite()) {
            return;
        }
        self.insert_key(Self::cache_key(model, passage_digest), vec);
    }

    /// Number of cached vectors stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.vectors.len()
    }

    /// Returns `true` when the cache holds zero entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.vectors.is_empty()
    }

    fn insert_key(&mut self, key: String, vec: Vec<f64>) {
        if let Some(slot) = self.vectors.get_mut(&key) {
            *slot = vec;
            return;
        }
        while self.order.len() >= MAX_CACHE_ENTRIES {
            let oldest = self.order.remove(0);
            self.vectors.remove(&oldest);
        }
        self.order.push(key.clone());
        self.vectors.insert(key, vec);
    }
}

/// Output of caching dense query and chunk embeddings via [`embed_query_and_chunks_cached`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CachedEmbeddingsBatch {
    /// Dense embedding vector for the query string.
    pub query_vector: Vec<f64>,
    /// Positional dense embedding vectors matching the input `chunks` slice.
    pub chunk_vectors: Vec<Vec<f64>>,
    /// Number of chunk vectors resolved directly from disk cache.
    pub cache_hits: usize,
    /// Number of chunk vectors newly embedded (including re-embedded dimension changes).
    pub cache_misses: usize,
}

/// Embeds `query` and all `(passage_digest, text)` chunks via `adapter`, loading and updating
/// `<work-dir>/research/embeddings-cache.json` so unchanged passages are never re-embedded.
///
/// # Errors
///
/// Returns [`EmbeddingError`] when `adapter.billing()` is not [`BillingPool::Local`], `model`
/// is unsafe, `chunks.len() >= MAX_EMBED_INPUTS`, or `/v1/embeddings` fails validation.
pub fn embed_query_and_chunks_cached(
    work_dir: &Path,
    adapter: &dyn EmbeddingAdapter,
    model: &str,
    query: &str,
    chunks: &[(String, String)],
) -> Result<CachedEmbeddingsBatch, EmbeddingError> {
    if adapter.billing() != BillingPool::Local {
        return Err(EmbeddingError::HostedRouteDisallowed(format!(
            "adapter '{}' does not use BillingPool::Local",
            adapter.id()
        )));
    }
    if !is_safe_model_id(model) {
        return Err(EmbeddingError::InvalidModel(model.to_owned()));
    }
    if chunks.len() >= MAX_EMBED_INPUTS {
        return Err(EmbeddingError::Protocol(format!(
            "chunk count {} reaches or exceeds input cap {}",
            chunks.len(),
            MAX_EMBED_INPUTS
        )));
    }

    let mut cache = EmbeddingCache::load(work_dir);
    let mut missing: Vec<(String, String)> = Vec::new();
    let mut seen_missing = HashSet::new();
    let mut hits = 0usize;

    for (digest, text) in chunks {
        if cache.get(model, digest).is_some() {
            hits += 1;
        } else {
            let key = EmbeddingCache::cache_key(model, digest);
            if seen_missing.insert(key) {
                missing.push((digest.clone(), text.clone()));
            }
        }
    }

    let mut batch_inputs = Vec::with_capacity(1 + missing.len());
    batch_inputs.push(query.to_owned());
    for (_, text) in &missing {
        batch_inputs.push(text.clone());
    }

    let mut embedded = adapter.embed_texts(model, &batch_inputs)?;
    if embedded.len() != batch_inputs.len() {
        return Err(EmbeddingError::Protocol(
            "embedding adapter returned mismatched output count".into(),
        ));
    }
    let query_vec = embedded.remove(0);
    if query_vec.is_empty() {
        return Err(EmbeddingError::Protocol(
            "empty query embedding vector".into(),
        ));
    }

    for ((digest, _), vec) in missing.iter().zip(embedded) {
        if vec.len() != query_vec.len() {
            return Err(EmbeddingError::Protocol(format!(
                "chunk vector dimension {} differs from query dimension {}",
                vec.len(),
                query_vec.len()
            )));
        }
        cache.insert(model, digest, vec);
    }

    let (dim_mismatches, resolved) =
        resolve_or_reembed_chunks(adapter, model, chunks, query_vec.len(), &mut cache)?;

    let total_misses = missing.len().saturating_add(dim_mismatches);
    let adjusted_hits = hits.saturating_sub(dim_mismatches);
    if total_misses > 0 {
        let _ = cache.save(work_dir);
    }

    Ok(CachedEmbeddingsBatch {
        query_vector: query_vec,
        chunk_vectors: resolved,
        cache_hits: adjusted_hits,
        cache_misses: total_misses,
    })
}

fn resolve_or_reembed_chunks(
    adapter: &dyn EmbeddingAdapter,
    model: &str,
    chunks: &[(String, String)],
    target_dim: usize,
    cache: &mut EmbeddingCache,
) -> Result<(usize, Vec<Vec<f64>>), EmbeddingError> {
    let mut stale: Vec<(String, String)> = Vec::new();
    let mut seen_stale = HashSet::new();
    for (digest, text) in chunks {
        if let Some(vec) = cache.get(model, digest)
            && vec.len() != target_dim
            && seen_stale.insert(digest.clone())
        {
            stale.push((digest.clone(), text.clone()));
        }
    }

    if !stale.is_empty() {
        let stale_inputs: Vec<String> = stale.iter().map(|(_, t)| t.clone()).collect();
        let fresh = adapter.embed_texts(model, &stale_inputs)?;
        for ((digest, _), vec) in stale.iter().zip(fresh) {
            if vec.len() != target_dim {
                return Err(EmbeddingError::Protocol(format!(
                    "re-embedded dimension {} differs from query dimension {target_dim}",
                    vec.len()
                )));
            }
            cache.insert(model, digest, vec);
        }
    }

    let mut out = Vec::with_capacity(chunks.len());
    for (digest, _) in chunks {
        let vec = cache.get(model, digest).ok_or_else(|| {
            EmbeddingError::Protocol("missing chunk vector after embedding".into())
        })?;
        out.push(vec.to_vec());
    }
    Ok((stale.len(), out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_and_rrf_math_handle_exact_and_edge_cases() {
        assert_eq!(cosine_similarity(&[], &[]), None);
        assert_eq!(cosine_similarity(&[1.0, 0.0], &[1.0]), None);
        assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 0.0]), None);
        assert_eq!(cosine_similarity(&[f64::NAN, 1.0], &[1.0, 1.0]), None);
        let c = cosine_similarity(&[3.0, 4.0], &[6.0, 8.0]).expect("collinear");
        assert!((c - 1.0).abs() < 1e-12);

        let fused = reciprocal_rank_fusion(&[vec![2, 0, 1], vec![0, 2, 1]], RRF_DEFAULT_K);
        assert_eq!(fused.len(), 3);
        // Candidates 0 and 2 tie on (1/61 + 1/62); deterministic tie-break orders smaller ID first.
        assert_eq!(fused[0].0, 0);
        assert_eq!(fused[1].0, 2);
        assert_eq!(fused[2].0, 1);
    }
}
