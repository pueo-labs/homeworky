//! Saves a filled worksheet without ever losing what a person did to an earlier one.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use homeworky::passages::sha256_hex;
use homeworky::paths::{MAX_TEXT_FILE_BYTES, read_bounded_text_file, write_atomic};

use crate::DocError;
use crate::security::{MAX_ARCHIVE_BYTES, read_bounded_bytes};

const KINDS: [&str; 3] = ["filled", "with-answer-pages", "partly-filled"];
const MAX_COPIES: usize = 500;
/// Starts the last line of the notes. It lets the next export see whether a file was changed.
const MARK: &str = "Check code: ";

/// Writes the PDF and its notes, and returns where they are.
pub(super) fn save(
    folder: &Path,
    job_id: &str,
    kind: &str,
    pdf: &[u8],
    summary: &str,
) -> Result<(PathBuf, PathBuf), DocError> {
    std::fs::create_dir_all(folder)?;
    let mut kept: Vec<String> = Vec::new();
    for copy in 1..=MAX_COPIES {
        let ending = if copy == 1 {
            String::new()
        } else {
            format!("-{copy}")
        };
        let name_of = |kind: &str| format!("{job_id}-{kind}{ending}.pdf");
        let notes_path = folder.join(format!("{job_id}-filled-notes{ending}.txt"));
        let earlier: Vec<String> = KINDS
            .iter()
            .map(|k| name_of(k))
            .filter(|n| exists(&folder.join(n)))
            .collect();
        let name = name_of(kind);
        if !earlier.is_empty() || exists(&notes_path) {
            if !untouched(folder, &earlier, &notes_path) {
                kept.extend(earlier);
                continue;
            }
            for old in earlier.iter().filter(|old| **old != name) {
                set_aside(folder, job_id, old)?;
            }
        }
        let mut notes = summary.to_owned();
        if !kept.is_empty() {
            let _ = writeln!(
                notes,
                "\nThis is a newer export. These older files were changed by someone, so they \
                 were left alone: {}",
                kept.join(", ")
            );
        }
        let code = check_code(&name, pdf, &notes);
        let _ = write!(notes, "\n{MARK}{code}\n");
        let path = folder.join(name);
        write_atomic(&path, pdf)?;
        write_atomic(&notes_path, notes.as_bytes())?;
        return Ok((path, notes_path));
    }
    Err(DocError::Format(
        "There are too many earlier copies of this worksheet in the output folder.".into(),
    ))
}

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn check_code(name: &str, pdf: &[u8], notes: &str) -> String {
    let parts = format!("{name}\n{}\n{notes}", sha256_hex(pdf));
    sha256_hex(parts.as_bytes())
}

/// Whether the earlier PDF and its notes are exactly as they were written.
fn untouched(folder: &Path, earlier: &[String], notes_path: &Path) -> bool {
    let [name] = earlier else {
        return false;
    };
    let path = folder.join(name);
    let regular = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
    if !regular(&path) || !regular(notes_path) {
        return false;
    }
    let Ok(notes) = read_bounded_text_file(notes_path, MAX_TEXT_FILE_BYTES) else {
        return false;
    };
    let Ok(pdf) = read_bounded_bytes(&path, MAX_ARCHIVE_BYTES * 2) else {
        return false;
    };
    notes
        .rsplit_once(&format!("\n{MARK}"))
        .is_some_and(|(text, code)| code.trim_end() == check_code(name, &pdf, text))
}

/// Renames an earlier export, so that two different results do not sit side by side.
fn set_aside(folder: &Path, job_id: &str, name: &str) -> io::Result<()> {
    let free = (1..=MAX_COPIES)
        .map(|n| match n {
            1 => folder.join(format!("{job_id}-older-copy.pdf")),
            n => folder.join(format!("{job_id}-older-copy-{n}.pdf")),
        })
        .find(|p| !exists(p))
        .ok_or_else(|| io::Error::other("too many older copies"))?;
    std::fs::rename(folder.join(name), free)
}
