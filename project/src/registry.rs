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
            if access_mode == ProjectAccessMode::Writable
                && session.access_mode() == ProjectAccessMode::ReadOnly
            {
                return Err(DesktopProjectOpenError::ExistingSessionReadOnly);
            }
            return Ok(session);
        }
        let candidate = Arc::new(DesktopProjectSession::open(&canonical, access_mode).await?);
        let mut sessions = self
            .sessions
            .lock()
            .expect("project session registry poisoned");
        if let Some(existing) = sessions.get(&canonical).and_then(Weak::upgrade) {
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

    pub fn live_session_count(&self) -> usize {
        self.sessions
            .lock()
            .expect("project session registry poisoned")
            .values()
            .filter(|session| session.strong_count() > 0)
            .count()
    }
}
