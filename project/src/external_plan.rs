//! Explicit, hash-bound reception of external author files. No UI or filesystem assumptions.
use crate::*;
use cell_permission::PrincipalContext;
use db::{
    AssetId, BlobId,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalChangeKind {
    Updated,
    Added,
    Deleted,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ExternalChangeEntry {
    pub path: String,
    pub asset: Option<AssetId>,
    pub kind: ExternalChangeKind,
    pub hash: Option<BlobId>,
    pub dirty: bool,
    pub suspected_move_from: Vec<AssetId>,
    pub diagnostic: Option<String>,
}

/// Bytes and expected generation are private; callers cannot change a reviewed plan in place.
#[derive(Debug)]
pub struct ExternalChangePlan {
    #[allow(dead_code)]
    pub(crate) command: ProjectCommandId,
    pub(crate) revision: ProjectRevision,
    #[allow(dead_code)]
    pub(crate) principal: PrincipalContext,
    #[allow(dead_code)]
    pub(crate) head: publication::ProjectHead,
    entries: Vec<ExternalChangeEntry>,
    #[allow(dead_code)]
    bytes: BTreeMap<String, Option<Vec<u8>>>,
}
impl ExternalChangePlan {
    pub fn entries(&self) -> &[ExternalChangeEntry] {
        &self.entries
    }
    pub fn expected_revision(&self) -> ProjectRevision {
        self.revision
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExternalChangeResolution {
    AcceptExternal,
    /// Publishes the current local draft (or saved image) as a new saved revision.
    KeepLocal,
    /// Preserves the local saved/draft images under a new identity, then accepts external bytes.
    SaveLocalCopy {
        destination: ProjectEntryRef,
    },
}

