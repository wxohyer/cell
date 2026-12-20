//! Authorized metadata enumeration; no author document decoding or working-copy creation.
use super::*;
use db::{AssetId, AssetKind, AssetPath, AssetRevisionId, ProjectId};
use serde::{Deserialize, Serialize};

pub const ASSET_QUERY_SCHEMA_VERSION: u32 = 1;
pub const ASSET_QUERY_MAX_BYTES: usize = 2 * 1024 * 1024;
pub const ASSET_QUERY_MAX_LIMIT: u32 = 4096;
pub const ASSET_QUERY_MAX_SCANNED: usize = 100_000;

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


#[allow(dead_code)]
pub(crate) fn bounded_json<T: serde::Serialize>(
    value: &T,
    limit: usize,
) -> Result<Vec<u8>, crate::ProjectCommandError> {
    let bytes = serde_json::to_vec(value)
        .map_err(|e| crate::ProjectCommandError::new(crate::ProjectErrorCode::InvalidRequest, e.to_string()))?;
    if bytes.len() > limit {
        return Err(crate::ProjectCommandError::new(
            crate::ProjectErrorCode::BudgetExceeded,
            "query response exceeds byte budget",
        ));
    }
    Ok(bytes)
}
