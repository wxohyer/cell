//! ZIP admission checks precede ZipArchive allocation and stream decompression.
use super::*;
use std::io::{Cursor, Read, Write};

const MAX_ARCHIVE_BYTES: usize = MAX_PACKAGE_BYTES + 256 * 1024;
const MAX_DIRECTORY_BYTES: usize = 128 * 1024;

fn invalid(message: impl Into<String>) -> PackageError {
    failure(PackageErrorKind::Malformed, message)
}
fn read16(bytes: &[u8], offset: usize) -> Result<u16, PackageError> {
    Ok(u16::from_le_bytes(
        bytes
            .get(offset..offset + 2)
            .ok_or_else(|| invalid("truncated ZIP"))?
            .try_into()
            .unwrap(),
    ))
}
fn read32(bytes: &[u8], offset: usize) -> Result<u32, PackageError> {
    Ok(u32::from_le_bytes(
        bytes
            .get(offset..offset + 4)
            .ok_or_else(|| invalid("truncated ZIP"))?
            .try_into()
            .unwrap(),
    ))
}
fn no_zip64_extra(bytes: &[u8]) -> Result<(), PackageError> {
    let mut at = 0;
    while at < bytes.len() {
        let kind = read16(bytes, at)?;
        let len = read16(bytes, at + 2)? as usize;
        at = at
            .checked_add(4 + len)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| invalid("bad ZIP extra field"))?;
        if kind == 1 {
            return Err(invalid("ZIP64 is outside the bounded package profile"));
        }
    }
    Ok(())
}
struct Entry {
    path: String,
    compressed: u64,
    expanded: u64,
}

fn preflight(bytes: &[u8]) -> Result<Vec<Entry>, PackageError> {
    if bytes.len() > MAX_ARCHIVE_BYTES || bytes.len() < 22 {
        return Err(failure(
            PackageErrorKind::Budget,
            "archive byte budget or minimum length violated",
        ));
    }
    let start = bytes.len().saturating_sub(22 + u16::MAX as usize);
    let end = (start..=bytes.len() - 22)
        .rev()
        .find(|&offset| {
            bytes.get(offset..offset + 4) == Some(b"PK\x05\x06")
                && read16(bytes, offset + 20)
                    .is_ok_and(|len| offset + 22 + len as usize == bytes.len())
        })
        .ok_or_else(|| invalid("ZIP end record is absent or has trailing bytes"))?;
    let count = read16(bytes, end + 10)? as usize;
    if read16(bytes, end + 4)? != 0
        || read16(bytes, end + 6)? != 0
        || read16(bytes, end + 8)? as usize != count
    {
        return Err(invalid("multi-disk ZIP is unsupported"));
    }
    if count == 0 || count > MAX_PACKAGE_FILES {
        return Err(failure(
            PackageErrorKind::Budget,
            "ZIP entry count outside 1..=128",
        ));
    }
    let size = read32(bytes, end + 12)? as usize;
    let offset = read32(bytes, end + 16)? as usize;
    if size > MAX_DIRECTORY_BYTES || offset.checked_add(size) != Some(end) {
        return Err(invalid("ZIP64, oversized or misplaced central directory"));
    }
    let mut cursor = offset;
    let mut entries = Vec::with_capacity(count);
    let mut names = std::collections::BTreeSet::new();
    let mut spans = Vec::new();
    let mut total = 0u64;
    for _ in 0..count {
        if bytes.get(cursor..cursor + 4) != Some(b"PK\x01\x02") {
            return Err(invalid("invalid central directory entry"));
        }
        let flags = read16(bytes, cursor + 8)?;
        let method = read16(bytes, cursor + 10)?;
        let crc = read32(bytes, cursor + 16)?;
        let compressed = read32(bytes, cursor + 20)? as u64;
        let expanded = read32(bytes, cursor + 24)? as u64;
        let name_len = read16(bytes, cursor + 28)? as usize;
        let extra_len = read16(bytes, cursor + 30)? as usize;
        let comment_len = read16(bytes, cursor + 32)? as usize;
        let disk = read16(bytes, cursor + 34)?;
        let attrs = read32(bytes, cursor + 38)?;
        let local = read32(bytes, cursor + 42)? as usize;
        let next = cursor
            .checked_add(46 + name_len + extra_len + comment_len)
            .filter(|next| *next <= end)
            .ok_or_else(|| invalid("central directory entry exceeds bounds"))?;
        let name_bytes = &bytes[cursor + 46..cursor + 46 + name_len];
        let path = std::str::from_utf8(name_bytes).map_err(|_| invalid("ZIP name is not ASCII"))?;
        validate_path(path)?;
        if !names.insert(path.to_owned()) {
            return Err(failure(PackageErrorKind::Path, "duplicate ZIP filename"));
        }
        // Unix types may be absent, or regular files. No directory/link/device.
        let unix_type = (attrs >> 16) & 0o170000;
        if !matches!(unix_type, 0 | 0o100000) || attrs & 0x10 != 0 {
            return Err(failure(
                PackageErrorKind::Path,
                "ZIP entry is not a regular file",
            ));
        }
        if flags & !(0x0800 | 0x0008 | 0x0006) != 0 || !matches!(method, 0 | 8) || disk != 0 {
            return Err(invalid(
                "encrypted, unknown compression or multi-disk ZIP entry",
            ));
        }
        if expanded > path_limit(path) as u64
            || compressed == u32::MAX as u64
            || expanded == u32::MAX as u64
            || expanded > compressed.saturating_mul(MAX_COMPRESSION_RATIO)
        {
            return Err(failure(
                PackageErrorKind::Budget,
                "ZIP entry size or 100:1 ratio exceeds limit",
            ));
        }
        total = total
            .checked_add(expanded)
            .filter(|total| *total <= MAX_PACKAGE_BYTES as u64)
            .ok_or_else(|| {
                failure(
                    PackageErrorKind::Budget,
                    "ZIP expanded total exceeds 16 MiB",
                )
            })?;
        no_zip64_extra(&bytes[cursor + 46 + name_len..cursor + 46 + name_len + extra_len])?;
        if local.checked_add(30).is_none_or(|end| end > offset)
            || bytes.get(local..local + 4) != Some(b"PK\x03\x04")
            || read16(bytes, local + 6)? != flags
            || read16(bytes, local + 8)? != method
        {
            return Err(invalid("local and central headers disagree"));
        }
        let local_name_len = read16(bytes, local + 26)? as usize;
        let local_extra_len = read16(bytes, local + 28)? as usize;
        let data_start = local
            .checked_add(30 + local_name_len + local_extra_len)
            .filter(|start| *start <= offset)
            .ok_or_else(|| invalid("local header exceeds data region"))?;
        if bytes.get(local + 30..local + 30 + local_name_len) != Some(name_bytes) {
            return Err(invalid("local/central filename mismatch"));
        }
        no_zip64_extra(&bytes[local + 30 + local_name_len..data_start])?;
        let data_end = data_start
            .checked_add(compressed as usize)
            .filter(|end| *end <= offset)
            .ok_or_else(|| invalid("ZIP data range overlaps directory"))?;
        let span_end = if flags & 8 == 0 {
            if read32(bytes, local + 14)? != crc
                || read32(bytes, local + 18)? as u64 != compressed
                || read32(bytes, local + 22)? as u64 != expanded
            {
                return Err(invalid("local sizes/CRC disagree"));
            }
            data_end
        } else {
            let desc = data_end
                + if bytes.get(data_end..data_end + 4) == Some(b"PK\x07\x08") {
                    4
                } else {
                    0
                };
            if desc + 12 > offset
                || read32(bytes, desc)? != crc
                || read32(bytes, desc + 4)? as u64 != compressed
                || read32(bytes, desc + 8)? as u64 != expanded
            {
                return Err(invalid("data descriptor differs from directory"));
            }
            desc + 12
        };
        spans.push((local, span_end));
        entries.push(Entry {
            path: path.into(),
            compressed,
            expanded,
        });
        cursor = next;
    }
    if cursor != end {
        return Err(invalid("central directory count/size mismatch"));
    }
    spans.sort_unstable();
    if spans.first().is_none_or(|span| span.0 != 0)
        || spans.windows(2).any(|pair| pair[0].1 != pair[1].0)
        || spans.last().is_none_or(|span| span.1 != offset)
    {
        return Err(invalid(
            "ZIP file regions overlap or contain unindexed bytes",
        ));
    }
    Ok(entries)
}

pub fn read_zip(bytes: &[u8]) -> Result<ValidatedPackage, PackageError> {
    let entries = preflight(bytes)?;
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|error| invalid(error.to_string()))?;
    if archive.len() != entries.len() {
        return Err(invalid("ZIP directory interpretation differs"));
    }
    let mut files = Vec::with_capacity(entries.len());
    let mut total = 0usize;
    for (index, entry) in entries.into_iter().enumerate() {
        let mut file = archive
            .by_index(index)
            .map_err(|error| invalid(error.to_string()))?;
        if file.name_raw() != entry.path.as_bytes()
            || file.size() != entry.expanded
            || file.compressed_size() != entry.compressed
            || file.is_symlink()
            || file.is_dir()
            || file.encrypted()
        {
            return Err(invalid("ZIP entry interpretation differs"));
        }
        let mut output = Vec::with_capacity((entry.expanded as usize).min(64 * 1024));
        let mut chunk = [0u8; 8192];
        loop {
            let read = file
                .read(&mut chunk)
                .map_err(|error| invalid(error.to_string()))?;
            if read == 0 {
                break;
            }
            let length = output
                .len()
                .checked_add(read)
                .filter(|len| {
                    *len <= path_limit(&entry.path)
                        && *len as u64 <= entry.expanded
                        && *len as u64 <= entry.compressed.saturating_mul(MAX_COMPRESSION_RATIO)
                })
                .ok_or_else(|| {
                    failure(
                        PackageErrorKind::Budget,
                        "stream exceeded per-file expansion budget",
                    )
                })?;
            total = total
                .checked_add(read)
                .filter(|total| *total <= MAX_PACKAGE_BYTES)
                .ok_or_else(|| {
                    failure(
                        PackageErrorKind::Budget,
                        "stream exceeded package expansion budget",
                    )
                })?;
            output.extend_from_slice(&chunk[..read]);
            debug_assert_eq!(output.len(), length);
        }
        if output.len() as u64 != entry.expanded {
            return Err(invalid("decompressed size differs"));
        }
        files.push(PackageFile::new(entry.path, output));
    }
    ValidatedPackage::validate(files)
}

pub fn write_zip(package: &ValidatedPackage) -> Result<Vec<u8>, PackageError> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes) in package.files() {
        // Highly repetitive files are stored so our own archive cannot violate
        // the receiver's ratio bound. The encoding choice never changes digest.
        let mut probe =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        probe
            .write_all(bytes)
            .map_err(|error| invalid(error.to_string()))?;
        let compressed = probe.finish().map_err(|error| invalid(error.to_string()))?;
        let method = if bytes.len() as u64
            > (compressed.len() as u64).saturating_mul(MAX_COMPRESSION_RATIO)
        {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(method)
            .compression_level((method == zip::CompressionMethod::Deflated).then_some(6))
            .unix_permissions(0o644);
        archive
            .start_file(path, options)
            .map_err(|error| invalid(error.to_string()))?;
        archive
            .write_all(bytes)
            .map_err(|error| invalid(error.to_string()))?;
    }
    let bytes = archive
        .finish()
        .map_err(|error| invalid(error.to_string()))?
        .into_inner();
    preflight(&bytes)?;
    Ok(bytes)
}
