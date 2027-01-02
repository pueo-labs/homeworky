//! Pure-Rust document intake, form fill-in, DOCX export, and optional local OCR support
//! for `homeworky`, kept isolated from the zero-dependency root `homeworky` crate.

pub mod docx;
pub mod ocr;
pub mod odt;
pub mod omml;
pub mod pdf;
pub mod pdf_form;
pub mod picture;
pub mod security;
pub mod sidecar;

use std::fmt;
use std::io;
use std::path::Path;
use std::time::Duration;

use homeworky::intake::{IntakeSource, MAX_INTAKE_FILE_BYTES, UnreadSourceKind};
use homeworky::paths::{MAX_TEXT_FILE_BYTES, read_bounded_text_file};

use crate::docx::extract_docx;
use crate::ocr::{detect_local_tesseract, ocr_image_local};
use crate::odt::extract_odt;
use crate::pdf::{PdfExtractKind, extract_pdf};
use crate::sidecar::{DEFAULT_SIDECAR_TIMEOUT_SECS, PdfSidecarKind, extract_pdf_with_sidecar};

/// Errors returned by document extraction, form fill-in, export, or local OCR.
#[derive(Debug)]
pub enum DocError {
    /// Filesystem I/O failure.
    Io(io::Error),
    /// Malformed format, unsafe archive entry, or exceeded security limit.
    Format(String),
    /// Local `tesseract` binary is not installed on `PATH`.
    OcrUnavailable,
    /// Configured local `docling` or `marker` PDF sidecar is not installed on `PATH`.
    SidecarUnavailable,
}

impl fmt::Display for DocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "document I/O error: {err}"),
            Self::Format(msg) => write!(f, "{msg}"),
            Self::OcrUnavailable => {
                write!(f, "local OCR unavailable (tesseract not found on PATH)")
            }
            Self::SidecarUnavailable => {
                write!(
                    f,
                    "local PDF sidecar unavailable (docling/marker not found on PATH)"
                )
            }
        }
    }
}

impl std::error::Error for DocError {}

impl From<io::Error> for DocError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

/// One discovered fillable field inside a DOCX, ODT, or PDF form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormField {
    /// Machine field name or tag (for example `w:tag`, `form:name`, or `AcroForm` `/T`).
    pub name: String,
    /// Optional human-readable label (for example `w:alias` or `form:label`).
    pub label: Option<String>,
    /// Current value text already inside the field, if any.
    pub current_value: String,
}

/// Summary returned after filling a DOCX or ODT form package.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FillReport {
    /// Number of form controls updated with supplied answers.
    pub fields_filled: usize,
    /// Control names present in the template that had no matching supplied answer.
    pub unmatched_fields: Vec<String>,
}

/// Format category discovered during unified document extraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentKind {
    /// Plain UTF-8 text or Markdown.
    PlainText,
    /// PDF with an extractable text layer.
    PdfText,
    /// Scanned or image-only PDF with negligible extractable text.
    ScannedPdf,
    /// Microsoft Word OOXML package (`.docx`).
    Docx,
    /// `OpenDocument` Text package (`.odt`).
    Odt,
    /// Raster image (`.png`, `.jpg`, `.webp`, etc.) with optional local OCR.
    Image,
    /// Unrecognized binary format.
    OtherBinary,
}

impl DocumentKind {
    /// Short display label suitable for UI chips.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PlainText => "Text",
            Self::PdfText => "PDF",
            Self::ScannedPdf => "Scanned PDF",
            Self::Docx => "DOCX",
            Self::Odt => "ODT",
            Self::Image => "Image",
            Self::OtherBinary => "File",
        }
    }
}

/// Options governing unified local document extraction.
#[derive(Clone, Debug)]
pub struct ExtractOptions {
    /// When `true` and local `tesseract` is installed on `PATH`, run local OCR on images.
    pub enable_local_ocr: bool,
    /// Language code passed to local `tesseract` (`"eng"` default).
    pub ocr_lang: String,
    /// Optional local layout/formula PDF sidecar (`docling` / `marker`, off by default).
    pub pdf_sidecar: Option<PdfSidecarKind>,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            enable_local_ocr: false,
            ocr_lang: "eng".into(),
            pdf_sidecar: None,
        }
    }
}

/// Result of inspecting and extracting text from any supported local document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractedDocument {
    /// Detected format classification.
    pub kind: DocumentKind,
    /// Extracted UTF-8 text when readable; `None` when unread/binary/scanned.
    pub text: Option<String>,
    /// Page count when known (for example PDFs).
    pub page_count: Option<usize>,
    /// Discovered fillable fields inside DOCX, ODT, or PDF forms.
    pub form_fields: Vec<FormField>,
    /// Optional human-readable warning (for example scanned PDF or unavailable local OCR).
    pub warning: Option<String>,
}

/// Extracts readable text and form metadata from a local `.txt`, `.md`, `.pdf`, `.docx`, `.odt`,
/// or image file strictly locally with zero network calls.
///
/// # Errors
///
/// Returns [`DocError`] on I/O, format corruption, or security boundary violations.
pub fn extract_document(
    path: &Path,
    options: &ExtractOptions,
) -> Result<ExtractedDocument, DocError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);

    match ext.as_deref() {
        Some(
            "md" | "markdown" | "txt" | "text" | "csv" | "tsv" | "json" | "yaml" | "yml" | "rst",
        ) => {
            let text = read_bounded_text_file(path, MAX_TEXT_FILE_BYTES)?;
            Ok(ExtractedDocument {
                kind: DocumentKind::PlainText,
                text: Some(text),
                page_count: None,
                form_fields: Vec::new(),
                warning: None,
            })
        }
        Some("pdf") => extract_pdf_document(path, options.pdf_sidecar),
        Some("docx") => {
            let res = extract_docx(path)?;
            Ok(ExtractedDocument {
                kind: DocumentKind::Docx,
                text: if res.text.trim().is_empty() {
                    None
                } else {
                    Some(res.text)
                },
                page_count: None,
                form_fields: res.form_fields,
                warning: None,
            })
        }
        Some("odt") => {
            let res = extract_odt(path)?;
            Ok(ExtractedDocument {
                kind: DocumentKind::Odt,
                text: if res.text.trim().is_empty() {
                    None
                } else {
                    Some(res.text)
                },
                page_count: None,
                form_fields: res.form_fields,
                warning: None,
            })
        }
        Some("png" | "jpg" | "jpeg" | "webp" | "heic" | "bmp" | "gif" | "tif" | "tiff") => {
            extract_image_document(path, options)
        }
        _ => Ok(ExtractedDocument {
            kind: DocumentKind::OtherBinary,
            text: None,
            page_count: None,
            form_fields: Vec::new(),
            warning: Some("Binary file preserved untouched in brief/.".into()),
        }),
    }
}

fn extract_pdf_document(
    path: &Path,
    pdf_sidecar: Option<PdfSidecarKind>,
) -> Result<ExtractedDocument, DocError> {
    let res = extract_pdf(path)?;
    let mut sidecar_warning = None;
    if let Some(kind) = pdf_sidecar {
        match extract_pdf_with_sidecar(
            kind,
            path,
            Duration::from_secs(DEFAULT_SIDECAR_TIMEOUT_SECS),
        ) {
            Ok(sc) if !sc.markdown.trim().is_empty() => {
                return Ok(ExtractedDocument {
                    kind: DocumentKind::PdfText,
                    text: Some(sc.markdown),
                    page_count: Some(res.page_count),
                    form_fields: res.form_fields,
                    warning: Some(format!(
                        "Extracted via local {} sidecar ({} formula(s), {} table(s)).",
                        sc.backend.label(),
                        sc.formula_count,
                        sc.table_count
                    )),
                });
            }
            Ok(_) => {}
            Err(err) => sidecar_warning = Some(err.to_string()),
        }
    }
    match res.kind {
        PdfExtractKind::ReadableText => {
            let gap_warning = if res.unreadable_pages.is_empty() {
                None
            } else {
                let page_list: Vec<String> = res
                    .unreadable_pages
                    .iter()
                    .take(12)
                    .map(u32::to_string)
                    .collect();
                Some(format!(
                    "PDF coverage gap: page(s) {} of {} had no extractable text (likely scanned images; run --vision-model or enable Local OCR to read them).",
                    page_list.join(", "),
                    res.page_count
                ))
            };
            let combined_warning = match (sidecar_warning, gap_warning) {
                (Some(sw), Some(gw)) => Some(format!("{sw} {gw}")),
                (Some(sw), None) => Some(sw),
                (None, Some(gw)) => Some(gw),
                (None, None) => None,
            };
            Ok(ExtractedDocument {
                kind: DocumentKind::PdfText,
                text: Some(res.text),
                page_count: Some(res.page_count),
                form_fields: res.form_fields,
                warning: combined_warning,
            })
        }
        PdfExtractKind::ScannedOrImageOnly => Ok(ExtractedDocument {
            kind: DocumentKind::ScannedPdf,
            text: None,
            page_count: Some(res.page_count),
            form_fields: res.form_fields,
            warning: Some(sidecar_warning.map_or_else(
                || {
                    format!(
                        "PDF has {} page(s) with no readable text layer (appears scanned/image-only); preserved untouched in brief/.",
                        res.page_count
                    )
                },
                |sw| {
                    format!(
                        "PDF has {} page(s) with no readable text layer ({sw}); preserved untouched in brief/.",
                        res.page_count
                    )
                },
            )),
        }),
    }
}

fn extract_image_document(
    path: &Path,
    options: &ExtractOptions,
) -> Result<ExtractedDocument, DocError> {
    if !options.enable_local_ocr {
        let hint = if detect_local_tesseract().is_some() {
            "Image preserved untouched in brief/. Enable local OCR to extract text with tesseract."
        } else {
            "Image preserved untouched in brief/. Install local tesseract or paste text to include its content."
        };
        return Ok(ExtractedDocument {
            kind: DocumentKind::Image,
            text: None,
            page_count: None,
            form_fields: Vec::new(),
            warning: Some(hint.into()),
        });
    }

    match ocr_image_local(path, &options.ocr_lang) {
        Ok(text) if !text.trim().is_empty() => Ok(ExtractedDocument {
            kind: DocumentKind::Image,
            text: Some(text),
            page_count: None,
            form_fields: Vec::new(),
            warning: None,
        }),
        Ok(_) => Ok(ExtractedDocument {
            kind: DocumentKind::Image,
            text: None,
            page_count: None,
            form_fields: Vec::new(),
            warning: Some("Local OCR returned no readable text; image preserved in brief/.".into()),
        }),
        Err(DocError::OcrUnavailable) => Ok(ExtractedDocument {
            kind: DocumentKind::Image,
            text: None,
            page_count: None,
            form_fields: Vec::new(),
            warning: Some(
                "Local tesseract not found on PATH; image preserved untouched in brief/.".into(),
            ),
        }),
        Err(err) => Err(err),
    }
}

/// Converts a local document into one or more [`IntakeSource`] values for `homeworky::intake`.
///
/// For readable `.pdf`, `.docx`, `.odt`, or OCR-extracted images, returns the extracted text
/// as an authoritative (or `PriorExample`) text source cleanly labeled after the original file.
/// A current `.pdf`, `.docx`, or `.odt` assignment is followed by
/// [`IntakeSource::OriginalDocument`], so the file itself stays in `brief/` and can be filled in.
/// For scanned PDFs or images without readable text, returns [`IntakeSource::UnreadFile`] so
/// the unmodified file is preserved in `brief/` and recorded honestly as an open gap.
///
/// # Errors
///
/// Returns [`DocError`] on I/O, format corruption, or security boundary violations.
pub fn intake_sources_from_document(
    path: &Path,
    is_prior_example: bool,
    options: &ExtractOptions,
) -> Result<Vec<IntakeSource>, DocError> {
    let extracted = extract_document(path, options)?;
    let label = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("document.txt")
        .to_owned();

    match extracted.kind {
        DocumentKind::PlainText => {
            if is_prior_example {
                Ok(vec![IntakeSource::PriorExampleFile(path.to_path_buf())])
            } else {
                Ok(vec![IntakeSource::TextFile(path.to_path_buf())])
            }
        }
        DocumentKind::PdfText | DocumentKind::Docx | DocumentKind::Odt | DocumentKind::Image => {
            if let Some(mut content) = extracted.text {
                if is_prior_example {
                    return Ok(vec![IntakeSource::PriorExampleText { label, content }]);
                }
                if extracted.kind == DocumentKind::PdfText && !extracted.form_fields.is_empty() {
                    // The boxes of a fillable PDF are not part of its text, so say they exist.
                    content.push_str("\n\n[This PDF has boxes to type in. Fill out the form.]");
                }
                let mut sources = vec![IntakeSource::PastedText { label, content }];
                if extracted.kind != DocumentKind::Image && can_keep_original(path) {
                    sources.push(IntakeSource::OriginalDocument(path.to_path_buf()));
                }
                Ok(sources)
            } else {
                Ok(vec![IntakeSource::UnreadFile {
                    path: path.to_path_buf(),
                    kind: UnreadSourceKind::from_path(path),
                }])
            }
        }
        DocumentKind::ScannedPdf => Ok(vec![IntakeSource::UnreadFile {
            path: path.to_path_buf(),
            kind: UnreadSourceKind::ScannedPdf,
        }]),
        DocumentKind::OtherBinary => Ok(vec![IntakeSource::UnreadFile {
            path: path.to_path_buf(),
            kind: UnreadSourceKind::from_path(path),
        }]),
    }
}

/// Whether intake accepts a copy of the file at `path` in `brief/`.
fn can_keep_original(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_INTAKE_FILE_BYTES)
}
