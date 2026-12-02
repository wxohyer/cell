//! Personal editor preferences shared across projects on this installation.

use cell_storage::{
    DesktopFsStorage, OperationContext, Storage, StorageError, StorageScheme, VirtualPath,
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct GlobalPreferences {
    pub native_accessibility: bool,
    pub show_status_fps: bool,
}

impl Default for GlobalPreferences {
    fn default() -> Self {
        Self {
            native_accessibility: true,
            show_status_fps: false,
        }
    }
}

impl GlobalPreferences {
    fn store() -> anyhow::Result<DesktopFsStorage> {
        let root = cell_project::DesktopProjectStoreProvider::default_user_state_root()
            .ok_or_else(|| anyhow::anyhow!("找不到编辑器用户数据目录"))?;
        Ok(DesktopFsStorage::builder()
            .mount(StorageScheme::User, root)
            .build()?)
    }

    fn path() -> VirtualPath {
        "user://editor/preferences.json"
            .parse()
            .expect("static preferences path")
    }

    pub(crate) fn load() -> anyhow::Result<Self> {
        Self::read(&Self::store()?)
    }

    fn read(store: &dyn Storage) -> anyhow::Result<Self> {
        match store.read(&Self::path(), &OperationContext::default()) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(StorageError::NotFound(_)) => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn save(&self) -> anyhow::Result<()> {
        self.write(&Self::store()?)
    }

    fn write(&self, store: &dyn Storage) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec(self)?;
        Ok(store.write_atomic(&Self::path(), &bytes, &OperationContext::default())?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_and_legacy_preferences_hide_fps() {
        let store = cell_storage::MemoryStorage::default();
        let fresh = GlobalPreferences::read(&store).unwrap();
        assert!(fresh.native_accessibility);
        assert!(!fresh.show_status_fps);

        store
            .write_atomic(
                &GlobalPreferences::path(),
                br#"{"native_accessibility":false}"#,
                &OperationContext::default(),
            )
            .unwrap();
        let legacy = GlobalPreferences::read(&store).unwrap();
        assert!(!legacy.native_accessibility);
        assert!(!legacy.show_status_fps);
    }

    #[test]
    fn fps_and_accessibility_round_trip_independently() {
        let store = cell_storage::MemoryStorage::default();
        for native_accessibility in [false, true] {
            for show_status_fps in [false, true] {
                GlobalPreferences {
                    native_accessibility,
                    show_status_fps,
                }
                .write(&store)
                .unwrap();
                let saved = GlobalPreferences::read(&store).unwrap();
                assert_eq!(saved.native_accessibility, native_accessibility);
                assert_eq!(saved.show_status_fps, show_status_fps);
            }
        }
    }
}
