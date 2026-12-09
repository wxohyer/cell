//! 该设备上的编辑器偏好，共用用户存储，独立于作品和项目会话。

#[cfg(not(target_arch = "wasm32"))]
use cell_storage::{
    DesktopFsStorage, OperationContext, Storage, StorageError, StorageScheme, VirtualPath,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(crate) struct GlobalPreferences {
    pub native_accessibility: bool,
    pub show_status_fps: bool,
    pub ui_realtime_rendering: bool,
    pub scene_realtime_rendering: bool,
    pub ui_offscreen_rendering: bool,
    pub model_preview_ray_tracing: bool,
    pub mcp_enabled: bool,
    pub mcp_allow_write: bool,
}

impl Default for GlobalPreferences {
    fn default() -> Self {
        Self {
            native_accessibility: true,
            show_status_fps: false,
            ui_realtime_rendering: false,
            scene_realtime_rendering: false,
            ui_offscreen_rendering: false,
            model_preview_ray_tracing: false,
            mcp_enabled: true,
            mcp_allow_write: false,
        }
    }
}

impl GlobalPreferences {
    /// 性能诊断可在单次启动覆盖偏好，保留成对对照直绘与离屏的入口（桌面与 Web 共用）。
    pub(crate) fn ui_surface_cache_enabled(&self, startup_override: Option<&str>) -> bool {
        match startup_override {
            Some("1") => true,
            Some("0") => false,
            _ => self.ui_offscreen_rendering,
        }
    }

}

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(target_arch = "wasm32")]
impl GlobalPreferences {
    const STORAGE_KEY: &str = "cell.editor.preferences";

    fn storage() -> anyhow::Result<web_sys::Storage> {
        web_sys::window()
            .ok_or_else(|| anyhow::anyhow!("找不到编辑器窗口"))?
            .local_storage()
            .map_err(|error| anyhow::anyhow!("无法访问浏览器偏好存储：{error:?}"))?
            .ok_or_else(|| anyhow::anyhow!("浏览器偏好存储不可用"))
    }

    pub(crate) fn load() -> anyhow::Result<Self> {
        let value = Self::storage()?
            .get_item(Self::STORAGE_KEY)
            .map_err(|error| anyhow::anyhow!("无法读取浏览器偏好：{error:?}"))?;
        match value {
            Some(value) => Ok(serde_json::from_str(&value)?),
            None => Ok(Self::default()),
        }
    }

    pub(crate) fn save(&self) -> anyhow::Result<()> {
        let value = serde_json::to_string(self)?;
        Self::storage()?
            .set_item(Self::STORAGE_KEY, &value)
            .map_err(|error| anyhow::anyhow!("无法写入浏览器偏好：{error:?}"))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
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
        assert_eq!(
            legacy,
            GlobalPreferences {
                native_accessibility: false,
                ..GlobalPreferences::default()
            }
        );
    }

    #[test]
    fn fps_and_accessibility_round_trip_independently() {
        let store = cell_storage::MemoryStorage::default();
        for native_accessibility in [false, true] {
            for show_status_fps in [false, true] {
                GlobalPreferences {
                    native_accessibility,
                    show_status_fps,
                    ..GlobalPreferences::default()
                }
                .write(&store)
                .unwrap();
                let saved = GlobalPreferences::read(&store).unwrap();
                assert_eq!(saved.native_accessibility, native_accessibility);
                assert_eq!(saved.show_status_fps, show_status_fps);
            }
        }
    }

    #[test]
    fn rendering_preferences_round_trip_independently() {
        let store = cell_storage::MemoryStorage::default();
        for bits in 0u8..16 {
            let preferences = GlobalPreferences {
                ui_realtime_rendering: bits & 1 != 0,
                scene_realtime_rendering: bits & 2 != 0,
                ui_offscreen_rendering: bits & 4 != 0,
                model_preview_ray_tracing: bits & 8 != 0,
                ..Default::default()
            };
            preferences.write(&store).unwrap();
            assert_eq!(GlobalPreferences::read(&store).unwrap(), preferences);
        }
    }

    #[test]
    fn explicit_offscreen_diagnostic_override_has_priority() {
        let preferences = GlobalPreferences {
            ui_offscreen_rendering: true,
            ..Default::default()
        };
        assert!(preferences.ui_surface_cache_enabled(None));
        assert!(preferences.ui_surface_cache_enabled(Some("unknown")));
        assert!(!preferences.ui_surface_cache_enabled(Some("0")));
        assert!(GlobalPreferences::default().ui_surface_cache_enabled(Some("1")));
    }

    #[test]
    fn mcp_preferences_round_trip_independently() {
        let store = cell_storage::MemoryStorage::default();
        for mcp_enabled in [false, true] {
            for mcp_allow_write in [false, true] {
                let preferences = GlobalPreferences {
                    mcp_enabled,
                    mcp_allow_write,
                    ..Default::default()
                };
                preferences.write(&store).unwrap();
                let saved = GlobalPreferences::read(&store).unwrap();
                assert_eq!(saved.mcp_enabled, mcp_enabled);
                assert_eq!(saved.mcp_allow_write, mcp_allow_write);
            }
        }
    }
}
