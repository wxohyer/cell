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
        if admission.is_some() && access_mode != ProjectAccessMode::ReadOnly {
            return Err(crate::ProjectReadAdmissionError::Unavailable.into());
        }
        let canonical = root.as_ref().canonicalize()?;
        if let Some(session) = self.current(&canonical) {
            check_admission(&session, admission.as_ref())?;
            if access_mode == ProjectAccessMode::Writable
                && session.access_mode() == ProjectAccessMode::ReadOnly
            {
                return Err(DesktopProjectOpenError::ExistingSessionReadOnly);
            }
            return Ok(session);
        }
        let candidate = DesktopProjectSession::open_with_read_admission(
            &canonical,
            access_mode,
            admission.clone(),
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
            if access_mode == ProjectAccessMode::Writable
                && existing.access_mode() == ProjectAccessMode::ReadOnly
            {
                return Err(DesktopProjectOpenError::ExistingSessionReadOnly);
            }
            return Ok(existing);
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

fn check_admission(
    session: &DesktopProjectSession,
    requested: Option<&crate::ProjectReadAdmissionHandle>,
) -> Result<(), DesktopProjectOpenError> {
    if let Some(requested) = requested {
        if !session
            .read_admission_handle()
            .is_some_and(|own| own.same_handle(requested))
        {
            return Err(crate::ProjectReadAdmissionError::Unavailable.into());
        }
    }
    Ok(())
}
