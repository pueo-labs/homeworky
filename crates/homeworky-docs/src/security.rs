//! Security and trust-boundary guards for archive and document ingestion.
//!
//! Enforces strict size limits, bounded stream reads, entry count caps, and path-traversal
//! rejection to defend against zip bombs and malformed packages.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use zip::ZipArchive;

/// Maximum compressed file size accepted for `.docx`, `.odt`, or `.pdf` inputs (24 MiB).
pub const MAX_ARCHIVE_BYTES: u64 = 24 * 1024 * 1024;
/// Maximum uncompressed size of a single archive XML entry (16 MiB).
pub const MAX_ENTRY_UNCOMPRESSED_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum total uncompressed size across all entries when copying/validating an archive (48 MiB).
pub const MAX_TOTAL_UNCOMPRESSED_BYTES: u64 = 48 * 1024 * 1024;
/// Maximum number of entries allowed in a single ZIP container.
pub const MAX_ARCHIVE_ENTRIES: usize = 512;

/// Validates that `path` is a regular file whose size does not exceed `max_bytes`.
///
/// # Errors
///
/// Returns [`io::Error`] if the path is missing, non-regular, or larger than `max_bytes`.
pub fn open_bounded_file(path: &Path, max_bytes: u64) -> io::Result<File> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("'{}' is not a regular file", path.display()),
        ));
    }
    if meta.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "'{}' exceeds maximum supported size of {max_bytes} bytes",
                path.display()
            ),
        ));
    }
    Ok(file)
}

/// Rejects unsafe ZIP member paths (`..`, leading `/`, backslashes, or NUL bytes).
///
/// # Errors
///
/// Returns [`io::Error`] when an entry name violates safe relative archive naming.
pub fn validate_archive_entry_name(name: &str) -> io::Result<()> {
    if name.is_empty()
        || name.starts_with('/')
        || name.starts_with('\\')
        || name.contains('\\')
        || name.contains('\0')
        || name.split('/').any(|seg| seg == "..")
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsafe archive entry path '{name}'"),
        ));
    }
    Ok(())
}

/// Validates entry count and entry names across a ZIP archive without extracting to disk.
///
/// # Errors
///
/// Returns [`io::Error`] if the archive has too many entries or any unsafe member path.
pub fn validate_zip_archive(archive: &mut ZipArchive<File>) -> io::Result<()> {
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "archive contains {} entries (limit is {MAX_ARCHIVE_ENTRIES})",
                archive.len()
            ),
        ));
    }
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        let name = entry
            .name()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        validate_archive_entry_name(&name)?;
    }
    Ok(())
}

/// Reads a named entry from `archive` as bounded bytes, defeating inflated zip-bomb streams
/// even when header sizes are forged.
///
/// # Errors
///
/// Returns [`io::Error`] if the entry is missing, unsafe, or exceeds `max_bytes`.
pub fn read_bounded_zip_entry(
    archive: &mut ZipArchive<File>,
    entry_name: &str,
    max_bytes: u64,
) -> io::Result<Vec<u8>> {
    validate_archive_entry_name(entry_name)?;
    let entry = archive
        .by_name(entry_name)
        .map_err(|e| io::Error::new(io::ErrorKind::NotFound, format!("{entry_name}: {e}")))?;
    read_bounded_stream(entry, entry_name, max_bytes)
}

/// Reads from `reader` enforcing a strict byte ceiling of `max_bytes`.
///
/// # Errors
///
/// Returns [`io::Error`] on read failure or if stream length exceeds `max_bytes`.
pub fn read_bounded_stream<R: Read>(reader: R, label: &str, max_bytes: u64) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    reader
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("archive entry '{label}' exceeds uncompressed limit of {max_bytes} bytes"),
        ));
    }
    Ok(buf)
}

/// Verifies `path` is a regular readable file and returns its bytes up to `max_bytes`.
///
/// # Errors
///
/// Returns [`io::Error`] if opening or bounded reading fails.
pub fn read_bounded_bytes(path: &Path, max_bytes: u64) -> io::Result<Vec<u8>> {
    let file = open_bounded_file(path, max_bytes)?;
    read_bounded_stream(file, &path.display().to_string(), max_bytes)
}

/// Ensures parent directory exists for a destination output path.
///
/// # Errors
///
/// Returns [`io::Error`] if creating parent directories fails.
pub fn ensure_parent_dir(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}
