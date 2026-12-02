//! Personal editor preferences shared across projects on this installation.

use cell_storage::{
    DesktopFsStorage, OperationContext, Storage, StorageError, StorageScheme, VirtualPath,
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct GlobalPreferences {
    pub native_accessibility: bool,
}

impl Default for GlobalPreferences {
    fn default() -> Self {
        Self {
            native_accessibility: true,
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
    fn fresh_preferences_enable_accessibility_and_saved_changes_round_trip() {
        let store = cell_storage::MemoryStorage::default();
        assert!(
            GlobalPreferences::read(&store)
                .unwrap()
                .native_accessibility
        );
        for native_accessibility in [false, true] {
            GlobalPreferences {
                native_accessibility,
            }
            .write(&store)
            .unwrap();
            assert_eq!(
                GlobalPreferences::read(&store)
                    .unwrap()
                    .native_accessibility,
                native_accessibility
            );
        }
    }
}
