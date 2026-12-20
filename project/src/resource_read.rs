//! Authorized reads of one immutable revision block from the live project session.

use db::{AssetId, AssetRevisionId, BlobId, ProjectId};
use serde::{Deserialize, Serialize};

use crate::{
    ProjectRevision,
};

const OPERATION: &str = "read resource blob";
const MAX_ROLE_BYTES: usize = 128;
// Head contains fixed-size identities and hashes. Metadata reads have their own small bound;
// request.max_bytes and OperationContext.byte_budget bound the requested payload.
const MAX_HEAD_BYTES: u64 = 4096;

/// An exact immutable block identity. `revision` never falls back to the current revision.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectResourceBlobRequest {
    pub project: ProjectId,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub role: String,
    pub max_bytes: u64,
    /// Fix this for every read in a resource snapshot to reject mixed project generations.
    pub expected_project_revision: Option<ProjectRevision>,
}

/// Verified payload plus the identities against which permissions and integrity were checked.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectResourceBlob {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub role: String,
    pub blob: BlobId,
    pub bytes: Vec<u8>,
}

/// Trusted composition view of the saved metadata root. This is not an
/// execution grant; each selected blob still requires current asset.view.
#[derive(Clone, Debug)]
pub struct ProjectSavedPublicationSnapshot {
    pub project_revision: ProjectRevision,
    pub catalog: db::ResourceCatalog,
    pub entrypoints: std::collections::BTreeMap<String, AssetId>,
}

