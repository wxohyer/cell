use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use db::{ProjectId, ProjectLayout};
use serde::{Deserialize, Serialize};

cell_id::define_id!(pub struct ProjectLeaseId("projectlease"));

const LEASE_FILE: &str = "session.lock";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectWriteLeaseRecord {
    pub lease_id: ProjectLeaseId,
    pub project_id: ProjectId,
    pub host: String,
    pub process_id: u32,
    pub created_unix_ms: u64,
    pub heartbeat_unix_ms: u64,
}

pub struct ProjectWriteLease {
    path: PathBuf,
    record: ProjectWriteLeaseRecord,
}

impl ProjectWriteLease {
    pub fn acquire(
        layout: &ProjectLayout,
        project_id: ProjectId,
    ) -> Result<Self, ProjectLeaseError> {
        let path = layout.resource_storage_root().join(LEASE_FILE);
        let timestamp = unix_ms()?;
        let mut ids = SystemIdGenerator;
        let record = ProjectWriteLeaseRecord {
            lease_id: ids.generate(),
            project_id,
            host: std::env::var("HOSTNAME").unwrap_or_else(|_| "unknown-host".into()),
            process_id: std::process::id(),
            created_unix_ms: timestamp,
            heartbeat_unix_ms: timestamp,
        };
        let bytes = serde_json::to_vec_pretty(&record)?;
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(&bytes)?;
                file.sync_all()?;
                Ok(Self { path, record })
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let existing = read_record(&path)?;
                Err(ProjectLeaseError::Busy(existing))
            }
            Err(error) => Err(ProjectLeaseError::Io(error)),
        }
    }

    pub fn record(&self) -> &ProjectWriteLeaseRecord {
        &self.record
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ProjectWriteLease {
    fn drop(&mut self) {
        if read_record(&self.path).is_ok_and(|current| current.lease_id == self.record.lease_id) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn read_record(path: &Path) -> Result<ProjectWriteLeaseRecord, ProjectLeaseError> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn unix_ms() -> Result<u64, ProjectLeaseError> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ProjectLeaseError::Clock)?
        .as_millis();
    u64::try_from(millis).map_err(|_| ProjectLeaseError::Clock)
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectLeaseError {
    #[error("project is already held by {0:?}")]
    Busy(ProjectWriteLeaseRecord),
    #[error("project lease I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("project lease JSON failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("system clock cannot represent a project lease timestamp")]
    Clock,
}

#[cfg(test)]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use db::{ProjectManifest, ProjectWorkspace};

    use super::*;

    #[test]
    fn lease_is_exclusive_and_released_by_owner() {
        let temporary = tempfile::tempdir().unwrap();
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let root = temporary.path().join("Demo.cell");
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Demo")).unwrap();

        let lease = ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
        assert!(matches!(
            ProjectWriteLease::acquire(workspace.layout(), project),
            Err(ProjectLeaseError::Busy(_))
        ));
        let path = lease.path().to_owned();
        drop(lease);
        assert!(!path.exists());
        assert!(ProjectWriteLease::acquire(workspace.layout(), project).is_ok());
    }
}
