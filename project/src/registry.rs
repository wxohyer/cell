use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use crate::{DesktopProjectOpenError, DesktopProjectSession, ProjectAccessMode};

#[derive(Default)]
pub struct DesktopProjectSessionRegistry {
    sessions: Mutex<BTreeMap<PathBuf, Weak<DesktopProjectSession>>>,
}

impl DesktopProjectSessionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn open(
        &self,
        root: impl AsRef<Path>,
        access_mode: ProjectAccessMode,
    ) -> Result<Arc<DesktopProjectSession>, DesktopProjectOpenError> {
        let canonical = root.as_ref().canonicalize()?;
        if let Some(session) = self.current(&canonical) {
            return reuse_session(session, access_mode);
        }
        let candidate = Arc::new(DesktopProjectSession::open(&canonical, access_mode).await?);
        let mut sessions = self
            .sessions
            .lock()
            .expect("project session registry poisoned");
        if let Some(existing) = sessions.get(&canonical).and_then(Weak::upgrade) {
            return reuse_session(existing, access_mode);
        }
        sessions.insert(canonical, Arc::downgrade(&candidate));
        sessions.retain(|_, session| session.strong_count() > 0);
        Ok(candidate)
    }

    pub fn current(&self, root: impl AsRef<Path>) -> Option<Arc<DesktopProjectSession>> {
        let canonical = root.as_ref().canonicalize().ok()?;
        self.sessions
            .lock()
            .expect("project session registry poisoned")
            .get(&canonical)
            .and_then(Weak::upgrade)
    }

    pub fn live_session_count(&self) -> usize {
        self.sessions
            .lock()
            .expect("project session registry poisoned")
            .values()
            .filter(|session| session.strong_count() > 0)
            .count()
    }
}

fn reuse_session(
    session: Arc<DesktopProjectSession>,
    requested: ProjectAccessMode,
) -> Result<Arc<DesktopProjectSession>, DesktopProjectOpenError> {
    if session.access_mode() != requested {
        // Keep the existing conflict category; never reinterpret a live authority's mode.
        return Err(DesktopProjectOpenError::ExistingSessionReadOnly);
    }
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectLocator, ProjectStoreProvider,
    };
    #[cfg(feature = "memory-first-authoring")]
    use crate::{
        ProjectCommand, ProjectEntryRef, ProjectRevision, ProjectSessionCommandPort,
        ProjectSessionEditStatus, ProjectSessionQueryPort,
    };
    #[cfg(feature = "memory-first-authoring")]
    use cell_id::IdGeneratorExt;

    fn fixture() -> (tempfile::TempDir, PathBuf, DesktopProjectSessionRegistry) {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("RegistryAccess.cell");
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("user-state"));
        let created = pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "RegistryAccess".into(),
            locator: Some(ProjectLocator::DesktopPath(root.clone())),
        }))
        .unwrap();
        drop(created);
        drop(provider);
        (temporary, root, DesktopProjectSessionRegistry::new())
    }

    #[test]
    fn readonly_request_rejects_live_writable_session() {
        let (_temporary, root, registry) = fixture();
        let original =
            pollster::block_on(registry.open(&root, ProjectAccessMode::Writable)).unwrap();
        let error = match pollster::block_on(registry.open(&root, ProjectAccessMode::ReadOnly)) {
            Ok(_) => panic!("access-mode mismatch must be rejected"),
            Err(error) => error,
        };
        assert!(matches!(
            error,
            DesktopProjectOpenError::ExistingSessionReadOnly
        ));
        assert_eq!(
            error.to_string(),
            "existing session access mode does not match the requested access mode"
        );
        assert_eq!(original.access_mode(), ProjectAccessMode::Writable);
        assert!(Arc::ptr_eq(&registry.current(&root).unwrap(), &original));
        assert_eq!(registry.live_session_count(), 1);
    }

    #[test]
    fn writable_request_rejects_live_readonly_session() {
        let (_temporary, root, registry) = fixture();
        let original =
            pollster::block_on(registry.open(&root, ProjectAccessMode::ReadOnly)).unwrap();
        let error = match pollster::block_on(registry.open(&root, ProjectAccessMode::Writable)) {
            Ok(_) => panic!("access-mode mismatch must be rejected"),
            Err(error) => error,
        };
        assert!(matches!(
            error,
            DesktopProjectOpenError::ExistingSessionReadOnly
        ));
        assert_eq!(
            error.to_string(),
            "existing session access mode does not match the requested access mode"
        );
        assert_eq!(original.access_mode(), ProjectAccessMode::ReadOnly);
        assert!(Arc::ptr_eq(&registry.current(&root).unwrap(), &original));
        assert_eq!(registry.live_session_count(), 1);
    }

    #[test]
    fn matching_access_mode_reuses_existing_identity() {
        for mode in [ProjectAccessMode::ReadOnly, ProjectAccessMode::Writable] {
            let (_temporary, root, registry) = fixture();
            let original = pollster::block_on(registry.open(&root, mode)).unwrap();
            let repeated = pollster::block_on(registry.open(&root, mode)).unwrap();
            assert!(Arc::ptr_eq(&original, &repeated));
            assert_eq!(repeated.access_mode(), mode);
            assert_eq!(registry.live_session_count(), 1);
        }
    }

    #[cfg(feature = "memory-first-authoring")]
    #[test]
    fn mismatched_request_keeps_unpublished_writable_authority() {
        let (_temporary, root, registry) = fixture();
        let original =
            pollster::block_on(registry.open(&root, ProjectAccessMode::Writable)).unwrap();
        let project = original.manifest().project_id;
        let revision = ProjectRevision::new(original.current_explorer_snapshot().generation);
        let accepted = pollster::block_on(original.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: project },
                name: "Unpublished".into(),
            },
            "Unpublished registry regression".into(),
            revision,
            original.edit_cursor().unwrap(),
        ))
        .unwrap();
        assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
        let cursor = original.edit_cursor().unwrap();
        let history = original.history_state();
        assert!(
            !original
                .session_is_fully_published(project, cursor)
                .unwrap()
        );

        assert!(matches!(
            pollster::block_on(registry.open(&root, ProjectAccessMode::ReadOnly)),
            Err(DesktopProjectOpenError::ExistingSessionReadOnly)
        ));
        assert!(Arc::ptr_eq(&registry.current(&root).unwrap(), &original));
        assert_eq!(original.access_mode(), ProjectAccessMode::Writable);
        assert_eq!(original.edit_cursor().unwrap(), cursor);
        assert_eq!(
            original.current_explorer_snapshot().generation,
            revision.value()
        );
        assert_eq!(original.history_state().undo_len, history.undo_len);
        assert_eq!(original.history_state().redo_len, history.redo_len);
        assert!(
            !original
                .session_is_fully_published(project, cursor)
                .unwrap()
        );
    }
}
