use std::collections::{BTreeMap, BTreeSet};

use cell_permission::{PolicySet, PrincipalId};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{AssetId, AssetRevisionId, BlobId, ProjectCheckpointId, ProjectId, ResourceError};

pub const CATALOG_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Document,
    Blueprint,
    Scene,
    Prefab,
    Model,
    Material,
    Texture,
    Animation,
    Audio,
    Font,
    Image,
    Presentation,
    Binary,
    Custom(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetImport {
    pub id: AssetId,
    pub kind: AssetKind,
    pub path: AssetPath,
    pub display_name: String,
    pub tags: BTreeSet<String>,
    pub message: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct AssetPath(String);

impl<'de> Deserialize<'de> for AssetPath {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

impl AssetPath {
    pub fn new(value: impl Into<String>) -> Result<Self, ResourceError> {
        let value = value.into();
        if value.is_empty()
            || value.len() > 1_024
            || value.starts_with('/')
            || value.ends_with('/')
            || value.contains(':')
            || value.contains(['\\', '\0'])
            || value
                .split('/')
                .any(|segment| segment.is_empty() || matches!(segment, "." | ".."))
        {
            return Err(ResourceError::InvalidAssetPath(value));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetRecord {
    pub id: AssetId,
    pub kind: AssetKind,
    pub path: AssetPath,
    pub display_name: String,
    #[serde(default)]
    pub tags: BTreeSet<String>,
    pub current_revision: Option<AssetRevisionId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobReference {
    pub role: String,
    pub blob: BlobId,
    pub len: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetRevision {
    pub id: AssetRevisionId,
    pub asset_id: AssetId,
    pub parent: Option<AssetRevisionId>,
    pub author: PrincipalId,
    pub created_at: DateTime<Utc>,
    pub message: String,
    pub blobs: Vec<BlobReference>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyEdge {
    pub source: AssetId,
    pub target: AssetId,
    pub pinned_revision: Option<AssetRevisionId>,
    pub role: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCheckpoint {
    pub id: ProjectCheckpointId,
    pub created_at: DateTime<Utc>,
    pub author: PrincipalId,
    pub message: String,
    pub revisions: BTreeMap<AssetId, AssetRevisionId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceCatalog {
    pub format_generation: String,
    pub schema_version: u32,
    pub project_id: ProjectId,
    pub project_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_metadata: Option<crate::ProjectSettingsMetadata>,
    /// Exact accepted project.json image. Only the project publication kernel updates it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_manifest_hash: Option<crate::BlobId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub assets: BTreeMap<AssetId, AssetRecord>,
    #[serde(default)]
    pub retired_assets: BTreeMap<AssetId, AssetRecord>,
    #[serde(default)]
    pub revisions: BTreeMap<AssetRevisionId, AssetRevision>,
    #[serde(default)]
    pub dependencies: Vec<DependencyEdge>,
    #[serde(default)]
    pub checkpoints: BTreeMap<ProjectCheckpointId, ProjectCheckpoint>,
    #[serde(default)]
    pub policies: PolicySet,
}

impl ResourceCatalog {
    pub fn new(project_id: ProjectId, name: impl Into<String>) -> Self {
        let now = Utc::now();
        Self {
            format_generation: crate::CELL_FORMAT_GENERATION.to_owned(),
            schema_version: CATALOG_SCHEMA_VERSION,
            project_id,
            project_name: name.into(),
            project_metadata: None,
            project_manifest_hash: None,
            created_at: now,
            updated_at: now,
            assets: BTreeMap::new(),
            retired_assets: BTreeMap::new(),
            revisions: BTreeMap::new(),
            dependencies: Vec::new(),
            checkpoints: BTreeMap::new(),
            policies: PolicySet::new(),
        }
    }

    pub fn asset_by_path(&self, path: &AssetPath) -> Option<&AssetRecord> {
        self.assets.values().find(|asset| &asset.path == path)
    }

    pub fn current_revision(&self, asset: AssetId) -> Option<&AssetRevision> {
        let revision = self.assets.get(&asset)?.current_revision?;
        self.revisions.get(&revision)
    }
}
