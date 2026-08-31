use db::{AssetKind, AssetPath, ProjectId};
use serde::{Deserialize, Serialize};

use crate::{PROJECT_SESSION_SCHEMA_VERSION, ProjectEntryRef, ProjectRevision};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSessionState {
    #[default]
    Closed,
    OpeningMetadata,
    ReadOnly,
    Writable,
    Dirty,
    Saving,
    Conflict,
    RecoveryRequired,
    Faulted,
    Closing,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectHistoryState {
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_len: usize,
    pub redo_len: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum ProjectEntryKind {
    ProjectRoot,
    Folder,
    Asset { asset_kind: AssetKind },
    Loading,
    Error,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectEntryState {
    #[default]
    Clean,
    Dirty,
    ReadOnly,
    Missing,
    Conflict,
    Generated,
    Loading,
    Error,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectEntrySnapshot {
    pub key: ProjectEntryRef,
    pub parent: Option<ProjectEntryRef>,
    pub display_name: String,
    pub relative_path: Option<AssetPath>,
    pub kind: ProjectEntryKind,
    pub state: ProjectEntryState,
}

impl ProjectEntrySnapshot {
    fn sort_key(&self) -> (u8, &str, String) {
        let rank = match self.kind {
            ProjectEntryKind::ProjectRoot => 0,
            ProjectEntryKind::Folder => 1,
            ProjectEntryKind::Asset { .. } => 2,
            ProjectEntryKind::Loading => 3,
            ProjectEntryKind::Error => 4,
        };
        (rank, self.display_name.as_str(), format!("{:?}", self.key))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectSnapshot {
    pub schema_version: u32,
    pub project_id: ProjectId,
    pub project_name: String,
    pub revision: ProjectRevision,
    pub state: ProjectSessionState,
    pub history: ProjectHistoryState,
    pub entries: Vec<ProjectEntrySnapshot>,
}

impl ProjectSnapshot {
    pub fn new(
        project_id: ProjectId,
        project_name: impl Into<String>,
        revision: ProjectRevision,
        state: ProjectSessionState,
        history: ProjectHistoryState,
        mut entries: Vec<ProjectEntrySnapshot>,
    ) -> Self {
        entries.sort_by(|left, right| left.sort_key().cmp(&right.sort_key()));
        Self {
            schema_version: PROJECT_SESSION_SCHEMA_VERSION,
            project_id,
            project_name: project_name.into(),
            revision,
            state,
            history,
            entries,
        }
    }
}
