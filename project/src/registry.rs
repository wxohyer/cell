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
        self.open_with_read_admission(root, access_mode, None).await
    }

    pub async fn open_with_read_admission(
        &self,
        root: impl AsRef<Path>,
        access_mode: ProjectAccessMode,
        admission: Option<crate::ProjectReadAdmissionHandle>,
    ) -> Result<Arc<DesktopProjectSession>, DesktopProjectOpenError> {
        self.open_with_domains(root, access_mode, admission, Vec::new())
            .await
    }
    pub(crate) async fn open_with_domains(
        &self,
        root: impl AsRef<Path>,
        access_mode: ProjectAccessMode,
        admission: Option<crate::ProjectReadAdmissionHandle>,
        domains: Vec<Arc<dyn crate::ProjectDomainAdapter>>,
    ) -> Result<Arc<DesktopProjectSession>, DesktopProjectOpenError> {
        if admission.is_some() && access_mode != ProjectAccessMode::ReadOnly {
            return Err(crate::ProjectReadAdmissionError::Unavailable.into());
        }
        let canonical = root.as_ref().canonicalize()?;
        if let Some(session) = self.current(&canonical) {
            check_admission(&session, admission.as_ref())?;
            return reuse_session(session, access_mode);
        }
        let candidate = DesktopProjectSession::open_with_domains(
            &canonical,
            access_mode,
            admission.clone(),
            domains,
        )
        .await?;
        if let Some(scope) = &admission {
            let known = (std::mem::size_of::<DesktopProjectSession>() as u64)
                .checked_add(4 * std::mem::size_of::<usize>() as u64)
                .and_then(|v| v.checked_add(canonical.capacity() as u64))
                .ok_or(crate::ProjectReadAdmissionError::Overflow)?;
            scope.reserve_known_layout(crate::ProjectReadAdmissionPhase::ProviderControl, known)?;
        }
        let candidate = Arc::new(candidate);
        let mut sessions = self
            .sessions
            .lock()
            .expect("project session registry poisoned");
        if let Some(existing) = sessions.get(&canonical).and_then(Weak::upgrade) {
            drop(sessions);
            check_admission(&existing, admission.as_ref())?;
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

    /// Register the authority already consumed from an exact creation proof.
    /// Never replace a live Session or reopen its HEAD through another path.
    pub(crate) fn adopt_confirmed_creation(
        &self,
        session: DesktopProjectSession,
    ) -> Result<Arc<DesktopProjectSession>, DesktopProjectOpenError> {
        let root = session.root().to_owned();
        let mut sessions = self.sessions.lock().map_err(|_| {
            crate::ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::RecoveryRequired,
                "creation session registry poisoned",
            ))
        })?;
        if sessions.get(&root).and_then(Weak::upgrade).is_some() {
            return Err(crate::ProjectResourceSessionError::Command(
                crate::ProjectCommandError::new(
                    crate::ProjectErrorCode::OperationFailed,
                    "creation recovery Busy: an active Session owns this target",
                ),
            )
            .into());
        }
        let session = Arc::new(session);
        sessions.insert(root, Arc::downgrade(&session));
        sessions.retain(|_, session| session.strong_count() > 0);
        Ok(session)
    }

    #[cfg(test)]
    pub(crate) fn admission_lock_is_free(&self) -> bool {
        self.sessions.try_lock().is_ok()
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

fn check_admission(
    session: &DesktopProjectSession,
    requested: Option<&crate::ProjectReadAdmissionHandle>,
) -> Result<(), DesktopProjectOpenError> {
    if let Some(requested) = requested
        && !session
            .read_admission_handle()
            .is_some_and(|own| own.same_handle(requested))
    {
        return Err(crate::ProjectReadAdmissionError::Unavailable.into());
    }
    Ok(())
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
