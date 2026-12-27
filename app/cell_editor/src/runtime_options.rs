//! Process/page startup policy, frozen before any Project preparation. No author state.
pub use cell_blueprint_function_wasm::sync_execution::ReuseMode;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuntimeOptions {
    /// Experimental certified Number/Errors instance reuse; Fresh remains the default.
    pub sync_instance_reuse: ReuseMode,
    /// Publish widget semantics to the native accessibility adapter.
    pub native_accessibility: bool,
    /// Optional startup override for UI motion preset (`CELL_MOTION_PRESET`).
    pub motion_preset_override: Option<eui::MotionPreset>,
}
impl Default for RuntimeOptions {
    fn default() -> Self {
        Self {
            sync_instance_reuse: ReuseMode::Fresh,
            native_accessibility: true,
            motion_preset_override: None,
        }
    }
}
static OPTIONS: OnceLock<RuntimeOptions> = OnceLock::new();
impl RuntimeOptions {
    pub fn parse_sync_reuse(value: Option<&str>) -> Result<Self, String> {
        let sync_instance_reuse = match value {
            None | Some("fresh") => ReuseMode::Fresh,
            Some("qualified-one-slot") => ReuseMode::QualifiedOneSlot,
            Some(_) => return Err("sync_reuse requires fresh or qualified-one-slot".into()),
        };
        Ok(Self {
            sync_instance_reuse,
            ..Self::default()
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn parse_native_accessibility(value: Option<&str>) -> Result<bool, String> {
        match value {
            None | Some("1") => Ok(true),
            Some("0") => Ok(false),
            Some(_) => Err("CELL_NATIVE_ACCESSIBILITY must be 1 or 0".into()),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn parse_motion_preset_override(
        value: Option<&str>,
    ) -> Result<Option<eui::MotionPreset>, String> {
        match value {
            None | Some("") => Ok(None),
            Some("tool") => Ok(Some(eui::MotionPreset::Tool)),
            Some("expressive") => Ok(Some(eui::MotionPreset::Expressive)),
            Some("reduced") => Ok(Some(eui::MotionPreset::Reduced)),
            Some(_) => Err("CELL_MOTION_PRESET must be tool, expressive, or reduced".into()),
        }
    }

    pub(crate) fn platform() -> Result<Self, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let value =
                std::env::var("CELL_SYNC_REUSE")
                    .map(Some)
                    .or_else(|error| match error {
                        std::env::VarError::NotPresent => Ok(None),
                        _ => Err("CELL_SYNC_REUSE must be UTF-8".to_string()),
                    })?;
            let accessibility = std::env::var("CELL_NATIVE_ACCESSIBILITY")
                .map(Some)
                .or_else(|error| match error {
                    std::env::VarError::NotPresent => Ok(None),
                    _ => Err("CELL_NATIVE_ACCESSIBILITY must be UTF-8".to_string()),
                })?;
            let motion_preset = std::env::var("CELL_MOTION_PRESET")
                .map(Some)
                .or_else(|error| match error {
                    std::env::VarError::NotPresent => Ok(None),
                    _ => Err("CELL_MOTION_PRESET must be UTF-8".to_string()),
                })?;
            let mut options = Self::parse_sync_reuse(value.as_deref())?;
            options.native_accessibility =
                Self::parse_native_accessibility(accessibility.as_deref())?;
            options.motion_preset_override =
                Self::parse_motion_preset_override(motion_preset.as_deref())?;
            Ok(options)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let search = web_sys::window()
                .ok_or("Web startup window unavailable")?
                .location()
                .search()
                .map_err(|_| "Web startup URL unavailable")?;
            let query = web_sys::UrlSearchParams::new_with_str(&search)
                .map_err(|_| "Web startup query invalid")?;
            if query.get_all("sync_reuse").length() > 1 {
                return Err("sync_reuse must occur at most once".into());
            }
            Self::parse_sync_reuse(query.get("sync_reuse").as_deref())
        }
    }
    pub(crate) fn freeze(self) -> Result<(), String> {
        match OPTIONS.set(self) {
            Ok(()) => Ok(()),
            Err(_) if OPTIONS.get() == Some(&self) => Ok(()),
            Err(_) => Err("runtime options are already frozen for this application session".into()),
        }
    }
}
pub(crate) fn frozen() -> RuntimeOptions {
    OPTIONS.get().copied().unwrap_or_default()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn native_accessibility_is_on_by_default_and_can_be_explicitly_disabled() {
        assert!(RuntimeOptions::default().native_accessibility);
        assert!(RuntimeOptions::parse_native_accessibility(None).unwrap());
        assert!(RuntimeOptions::parse_native_accessibility(Some("1")).unwrap());
        assert!(!RuntimeOptions::parse_native_accessibility(Some("0")).unwrap());
        assert!(RuntimeOptions::parse_native_accessibility(Some("off")).is_err());
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn motion_preset_override_parses_known_presets_and_rejects_unknown() {
        assert_eq!(RuntimeOptions::default().motion_preset_override, None);
        assert_eq!(RuntimeOptions::parse_motion_preset_override(None).unwrap(), None);
        assert_eq!(RuntimeOptions::parse_motion_preset_override(Some("")).unwrap(), None);
        assert_eq!(
            RuntimeOptions::parse_motion_preset_override(Some("tool")).unwrap(),
            Some(eui::MotionPreset::Tool)
        );
        assert_eq!(
            RuntimeOptions::parse_motion_preset_override(Some("expressive")).unwrap(),
            Some(eui::MotionPreset::Expressive)
        );
        assert_eq!(
            RuntimeOptions::parse_motion_preset_override(Some("reduced")).unwrap(),
            Some(eui::MotionPreset::Reduced)
        );
        assert!(RuntimeOptions::parse_motion_preset_override(Some("bouncy")).is_err());
    }

    #[test]
    fn startup_reuse_is_explicit_strict_and_fresh_by_default() {
        assert_eq!(
            RuntimeOptions::parse_sync_reuse(None).unwrap(),
            RuntimeOptions::default()
        );
        assert_eq!(
            RuntimeOptions::parse_sync_reuse(Some("fresh")).unwrap(),
            RuntimeOptions::default()
        );
        assert_eq!(
            RuntimeOptions::parse_sync_reuse(Some("qualified-one-slot"))
                .unwrap()
                .sync_instance_reuse,
            ReuseMode::QualifiedOneSlot
        );
        for invalid in ["", "true", "Fresh", "qualified-one-slot ", "task"] {
            assert!(RuntimeOptions::parse_sync_reuse(Some(invalid)).is_err());
        }
    }
}
