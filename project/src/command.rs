use cell_permission::PrincipalContext;
use cell_semantics::SemanticActionRequest;
use db::{AssetId, AssetKind, ProjectCheckpointId};
use serde::{Deserialize, Serialize};

use crate::{
    ProjectDiagnostic, ProjectDiff, ProjectEntryRef, ProjectHistoryState, ProjectRevision,
};

cell_id::define_id!(pub struct ProjectCommandId("projectcmd"));

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "command")]
pub enum ProjectCommand {
    /// One reversible publication for project information and its main entrypoint.
    UpdateProjectSettings {
        settings: db::ProjectSettings,
        expected_manifest: db::BlobId,
    },
    /// Explicitly accept the exact external project.json image into the project authority.
    RefreshProjectSettings {
        expected_manifest: db::BlobId,
    },
    CreateFolder {
        parent: ProjectEntryRef,
        name: String,
    },
    CreateAsset {
        parent: ProjectEntryRef,
        name: String,
        kind: AssetKind,
    },
    RenameEntry {
        target: ProjectEntryRef,
        name: String,
    },
    MoveEntries {
        targets: Vec<ProjectEntryRef>,
        destination: ProjectEntryRef,
    },
    DuplicateAssets {
        assets: Vec<AssetId>,
        destination: ProjectEntryRef,
    },
    DeleteEntries {
        targets: Vec<ProjectEntryRef>,
    },
    RestoreEntries {
        targets: Vec<ProjectEntryRef>,
    },
    /// Requires an opaque sealed graph through prepare_import_graph; ordinary execute rejects it.
    ImportResourceGraph {
        destination: ProjectEntryRef,
    },
    ImportFiles {
        destination: ProjectEntryRef,
        files: Vec<ProjectImportFile>,
    },
    ReplaceAssetContent {
        asset: AssetId,
        role: String,
        bytes: Vec<u8>,
    },
    SetEntrypoint {
        role: String,
        asset: Option<AssetId>,
    },
    ApplySemanticAction {
        asset: AssetId,
        request: SemanticActionRequest,
    },
    /// Atomically create a domain artifact and update its source author document.
    /// The domain owns both candidate bodies; callers never supply raw artifact bytes.
    ExtractDomainArtifact {
        asset: AssetId,
        request: SemanticActionRequest,
        destination: ProjectEntryRef,
        name: String,
        pin_new_reference: bool,
    },
    CommitWorkingCopy {
        asset: AssetId,
        message: String,
    },
    Undo,
    Redo,
    CreateCheckpoint {
        message: String,
    },
    RestoreCheckpoint {
        checkpoint: ProjectCheckpointId,
    },
    /// Atomically commit all dirty author WorkingCopies as one reversible publication.
    /// Memory-first sessions with unpublished edits require their separate edit-cursor API.
    SaveAll,
    /// Publish project settings/main only through the cursor-bound save API.
    /// Ordinary durable execution must not publish an unpublished author root.
    SaveSettings,
    /// Explicit project-wide author discard; requires the exact edit-cursor port.
    /// Successful publication clears author Undo/Redo and starts a fresh edit session.
    DiscardAllSessionEdits,
    ReloadExternalChanges,
    CloseProject,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectImportFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectCommandRequest {
    pub command_id: ProjectCommandId,
    pub expected_revision: ProjectRevision,
    pub principal: PrincipalContext,
    pub label: String,
    pub merge_key: Option<String>,
    pub dry_run: bool,
    pub command: ProjectCommand,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectCommandStatus {
    Validated,
    Applied,
    Rejected,
    Conflict,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectCommandResult {
    pub command_id: ProjectCommandId,
    pub status: ProjectCommandStatus,
    pub revision: ProjectRevision,
    pub diff: ProjectDiff,
    pub history: ProjectHistoryState,
    pub diagnostics: Vec<ProjectDiagnostic>,
}
