//! Process/page startup policy, frozen before any Project preparation. No author state.
pub use cell_blueprint_function_wasm::sync_execution::ReuseMode;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RuntimeOptions {
    /// Experimental certified Number/Errors instance reuse; Fresh remains the default.
    pub sync_instance_reuse: ReuseMode,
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
        })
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
            Self::parse_sync_reuse(value.as_deref())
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
