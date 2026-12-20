//! Explicit, hash-bound reception of external author files. No UI or filesystem assumptions.
#![allow(dead_code)]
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
    pub(crate) command: ProjectCommandId,
    pub(crate) revision: ProjectRevision,
    pub(crate) principal: PrincipalContext,
    pub(crate) head: publication::ProjectHead,
    entries: Vec<ExternalChangeEntry>,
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

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
fn io(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::OperationFailed, error.to_string())
}
pub(crate) fn authorize(
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    capability: &str,
    asset: Option<AssetId>,
) -> Result<(), ProjectCommandError> {
    authorize_catalog(&state.catalog, principal, capability, asset)
}

pub(crate) fn authorize_catalog(
    catalog: &db::ResourceCatalog,
    principal: &PrincipalContext,
    capability: &str,
    asset: Option<AssetId>,
) -> Result<(), ProjectCommandError> {
    let required = match asset {
        Some(asset) => AuthorizationRequirement::asset(catalog, capability, asset),
        None => AuthorizationRequirement::project(catalog, capability),
    };
    if catalog
        .policies
        .authorize(cell_permission::AuthorizationRequest {
            principal,
            capability: &required.capability,
            scope: &required.scope,
        })
        .is_allowed()
    {
        Ok(())
    } else {
        Err(ProjectCommandError::new(
            ProjectErrorCode::PermissionDenied,
            format!("{} at {} is denied", required.capability, required.scope),
        ))
    }
}

