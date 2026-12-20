use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::ContentError;

pub const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_FONT_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_ENVIRONMENT_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_THUMBNAIL_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_PACK_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_PROJECT_BYTES: u64 = 512 * 1024 * 1024;

/// 校验清单内的相对路径：拒绝空路径、绝对路径、盘符前缀、`..` 路径穿越及控制字符。
pub fn validate_relative_path(relative: &str) -> Result<PathBuf, ContentError> {
    if relative.is_empty()
        || relative.contains('\\')
        || relative
            .chars()
            .any(|ch| ch.is_control() || ch == '\0' || ch == '\u{0085}')
    {
        return Err(ContentError::InvalidRelativePath(relative.to_owned()));
    }
    let path = Path::new(relative);
    if path.is_absolute() {
        return Err(ContentError::InvalidRelativePath(relative.to_owned()));
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ContentError::InvalidRelativePath(relative.to_owned()));
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(ContentError::InvalidRelativePath(relative.to_owned()));
    }
    Ok(normalized)
}

/// 在挂载根目录内解析并校验目标路径，防止符号链接逃逸到根目录之外。
pub fn resolve_confined_path(root: &Path, relative: &str) -> Result<PathBuf, ContentError> {
    let rel = validate_relative_path(relative)?;
    let canonical_root = fs::canonicalize(root).map_err(|source| ContentError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    let candidate = canonical_root.join(&rel);
    let canonical_target = fs::canonicalize(&candidate).map_err(|source| ContentError::Io {
        path: candidate.clone(),
        source,
    })?;
    if !canonical_target.starts_with(&canonical_root) {
        return Err(ContentError::PathEscape(canonical_target));
    }
    Ok(canonical_target)
}

/// 有界读取文件，拒绝超过 `max_bytes` 的输入。
pub fn read_bounded_file(path: &Path, max_bytes: u64) -> Result<Vec<u8>, ContentError> {
    let metadata = fs::metadata(path).map_err(|source| ContentError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.len() > max_bytes {
        return Err(ContentError::FileTooLarge {
            path: path.to_path_buf(),
            actual: metadata.len(),
            limit: max_bytes,
        });
    }
    let file = fs::File::open(path).map_err(|source| ContentError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    let limit = max_bytes.saturating_add(1);
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|source| ContentError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    if bytes.len() as u64 > max_bytes {
        return Err(ContentError::FileTooLarge {
            path: path.to_path_buf(),
            actual: bytes.len() as u64,
            limit: max_bytes,
        });
    }
    Ok(bytes)
}

/// 在受限挂载目录内读取文件并校验 SHA-256（如提供）。
pub fn read_verified_file(
    root: &Path,
    relative: &str,
    max_bytes: u64,
    expected_sha256: Option<&str>,
) -> Result<Vec<u8>, ContentError> {
    let resolved = resolve_confined_path(root, relative)?;
    let bytes = read_bounded_file(&resolved, max_bytes)?;
    if let Some(expected) = expected_sha256 {
        verify_sha256(&resolved, &bytes, expected)?;
    }
    Ok(bytes)
}

/// 计算字节切片的 32 字节原始 SHA-256 摘要（零堆分配）。
pub fn sha256_digest(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// 计算字节切片的小写十六进制 SHA-256 摘要。
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(sha256_digest(bytes))
}

/// 解析 64 字符十六进制 SHA-256 摘要为固定 32 字节数组。
pub fn decode_sha256_hex(hex_str: &str) -> Result<[u8; 32], ContentError> {
    if hex_str.len() != 64 {
        return Err(ContentError::InvalidSha256(hex_str.to_owned()));
    }
    let decoded =
        hex::decode(hex_str).map_err(|_| ContentError::InvalidSha256(hex_str.to_owned()))?;
    decoded
        .try_into()
        .map_err(|_| ContentError::InvalidSha256(hex_str.to_owned()))
}

/// 校验字节切片与预期 SHA-256 摘要是否一致。
pub fn verify_sha256(path: &Path, bytes: &[u8], expected_hex: &str) -> Result<(), ContentError> {
    let expected = decode_sha256_hex(expected_hex)?;
    let actual = sha256_digest(bytes);
    if actual != expected {
        return Err(ContentError::Sha256Mismatch {
            path: path.to_path_buf(),
            expected: expected_hex.to_ascii_lowercase(),
            actual: hex::encode(actual),
        });
    }
    Ok(())
}
