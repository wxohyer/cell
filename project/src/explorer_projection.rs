use db::ProjectId;
use serde::{Deserialize, Serialize};

use crate::{ProjectEntryKind, ProjectEntryRef, ProjectEntrySnapshot};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectExplorerSnapshot {
    pub project_id: ProjectId,
    pub generation: u64,
    pub entries: Vec<ProjectEntrySnapshot>,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ProjectBrowserQueryError {
    #[error("browser location was not found: {location:?}")]
    LocationNotFound { location: ProjectEntryRef },
    #[error("browser location must be a project root or folder: {location:?}")]
    InvalidLocation { location: ProjectEntryRef },
}

pub fn project_browser_snapshot_from_explorer_snapshot(
    snapshot: &ProjectExplorerSnapshot,
    location: Option<&ProjectEntryRef>,
) -> Result<ProjectExplorerSnapshot, ProjectBrowserQueryError> {
    let root = ProjectEntryRef::Project {
        id: snapshot.project_id,
    };
    let location = resolve_snapshot_location(snapshot, location, &root)?;
    let entries = snapshot
        .entries
        .iter()
        .filter(|entry| {
            matches!(
                entry.kind,
                ProjectEntryKind::ProjectRoot | ProjectEntryKind::Folder
            ) || entry.parent.as_ref() == Some(&location)
        })
        .cloned()
        .collect();
    Ok(ProjectExplorerSnapshot {
        project_id: snapshot.project_id,
        generation: snapshot.generation,
        entries,
    })
}

fn resolve_snapshot_location(
    snapshot: &ProjectExplorerSnapshot,
    location: Option<&ProjectEntryRef>,
    root: &ProjectEntryRef,
) -> Result<ProjectEntryRef, ProjectBrowserQueryError> {
    match location {
        None => Ok(root.clone()),
        Some(ProjectEntryRef::Project { id }) if *id == snapshot.project_id => Ok(root.clone()),
        Some(location @ ProjectEntryRef::Project { .. }) => {
            Err(ProjectBrowserQueryError::LocationNotFound {
                location: location.clone(),
            })
        }
        Some(location @ ProjectEntryRef::Folder { .. }) => snapshot
            .entries
            .iter()
            .any(|entry| entry.key == *location && entry.kind == ProjectEntryKind::Folder)
            .then(|| location.clone())
            .ok_or_else(|| ProjectBrowserQueryError::LocationNotFound {
                location: location.clone(),
            }),
        Some(location @ ProjectEntryRef::Asset { .. }) => {
            Err(ProjectBrowserQueryError::InvalidLocation {
                location: location.clone(),
            })
        }
    }
}
