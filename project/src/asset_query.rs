//! Authorized metadata enumeration; no author document decoding or working-copy creation.
use super::*;
use db::{AssetId, AssetKind, AssetPath, AssetRevisionId, BlobId, ProjectId};
use serde::{Deserialize, Serialize};
use std::io::Write;

pub const ASSET_QUERY_SCHEMA_VERSION: u32 = 1;
pub const ASSET_QUERY_MAX_BYTES: usize = 2 * 1024 * 1024;
pub const ASSET_QUERY_MAX_LIMIT: u32 = 4096;
pub const ASSET_QUERY_MAX_SCANNED: usize = 100_000;
const MAX_KINDS: usize = 64;
const MAX_CURSOR_BYTES: usize = 1024;
const MAX_POLICY_CHECKS: usize = 4_000_000;
const MAX_POLICY_BYTES: usize = 4 * 1024 * 1024;
const MAX_METADATA_BATCH_ASSETS: usize = 4096;
const MAX_METADATA_BATCH_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAssetQuery {
    pub schema_version: u32,
    pub project: ProjectId,
    pub expected_revision: Option<ProjectRevision>,
    pub kinds: Vec<AssetKind>,
    pub limit: u32,
    pub cursor: Option<String>,
}
impl ProjectAssetQuery {
    pub fn new(project: ProjectId) -> Self {
        Self {
            schema_version: ASSET_QUERY_SCHEMA_VERSION,
            project,
            expected_revision: None,
            kinds: Vec::new(),
            limit: 256,
            cursor: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizedAssetEntry {
    pub asset: AssetId,
    pub kind: AssetKind,
    pub display_name: String,
    pub relative_path: AssetPath,
    pub saved_revision: Option<AssetRevisionId>,
}

/// No total, denied count, PolicySet, tombstones, or raw Catalog is disclosed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectAssetPage {
    pub schema_version: u32,
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub assets: Vec<AuthorizedAssetEntry>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    binding: BlobId,
    after: AssetId,
}

fn error(code: ProjectErrorCode, message: &str) -> ProjectCommandError {
    ProjectCommandError::new(code, message)
}
fn budget() -> ProjectCommandError {
    error(
        ProjectErrorCode::BudgetExceeded,
        "asset query budget exceeded",
    )
}

// Bound before allocation, including JSON escaping of long strings and policy claims.
pub(crate) fn bounded_json<T: Serialize>(
    value: &T,
    maximum: usize,
) -> Result<Vec<u8>, ProjectCommandError> {
    struct Buffer {
        bytes: Vec<u8>,
        maximum: usize,
        exceeded: bool,
    }
    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > self.maximum.saturating_sub(self.bytes.len()) {
                self.exceeded = true;
                return Err(std::io::Error::other("query encoding budget"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut buffer = Buffer {
        bytes: Vec::new(),
        maximum,
        exceeded: false,
    };
    if serde_json::to_writer(&mut buffer, value).is_err() {
        return Err(if buffer.exceeded {
            budget()
        } else {
            error(
                ProjectErrorCode::InvalidRequest,
                "asset query encoding failed",
            )
        });
    }
    Ok(buffer.bytes)
}

