//! Shared Desktop environment contract for opening a project at process startup.

use std::{ffi::OsStr, path::PathBuf};

use crate::ProjectAccessMode;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DesktopProjectStartup {
    pub path: Option<PathBuf>,
    pub access_mode: ProjectAccessMode,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("CELL_PROJECT_ACCESS must be writable or read-only; received {value:?}")]
pub struct DesktopProjectStartupError {
    value: std::ffi::OsString,
}

impl DesktopProjectStartup {
    pub fn from_environment() -> Result<Self, DesktopProjectStartupError> {
        Self::parse(
            std::env::var_os("CELL_PROJECT_PATH").as_deref(),
            std::env::var_os("CELL_PROJECT_ACCESS").as_deref(),
        )
    }

    /// Parse supplied environment values without reading or mutating process state.
    /// Invalid access values fail even when no startup path is supplied.
    pub fn parse(
        path: Option<&OsStr>,
        access: Option<&OsStr>,
    ) -> Result<Self, DesktopProjectStartupError> {
        let access_mode = match access {
            None => ProjectAccessMode::Writable,
            Some(value) if value == "writable" => ProjectAccessMode::Writable,
            Some(value) if value == "read-only" => ProjectAccessMode::ReadOnly,
            Some(value) => {
                return Err(DesktopProjectStartupError {
                    value: value.into(),
                });
            }
        };
        Ok(Self {
            path: path.map(PathBuf::from),
            access_mode,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_explicit_writable_preserve_startup_path() {
        for access in [None, Some(OsStr::new("writable"))] {
            let startup =
                DesktopProjectStartup::parse(Some(OsStr::new("demo.cell")), access).unwrap();
            assert_eq!(startup.path, Some(PathBuf::from("demo.cell")));
            assert_eq!(startup.access_mode, ProjectAccessMode::Writable);
        }
        assert_eq!(DesktopProjectStartup::parse(None, None).unwrap().path, None);
    }

    #[test]
    fn read_only_environment_value_selects_read_only() {
        let startup = DesktopProjectStartup::parse(
            Some(OsStr::new("demo.cell")),
            Some(OsStr::new("read-only")),
        )
        .unwrap();
        assert_eq!(startup.access_mode, ProjectAccessMode::ReadOnly);
    }

    #[test]
    fn invalid_access_never_falls_back_to_writable() {
        for access in ["", "readonly", "READ-ONLY", " writable", "read-only "] {
            for path in [None, Some(OsStr::new("demo.cell"))] {
                let error =
                    DesktopProjectStartup::parse(path, Some(OsStr::new(access))).unwrap_err();
                assert!(error.to_string().contains("CELL_PROJECT_ACCESS"));
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_unicode_access_is_rejected_without_losing_native_paths() {
        use std::os::unix::ffi::OsStrExt;
        let native = OsStr::from_bytes(b"\xff.cell");
        assert!(DesktopProjectStartup::parse(None, Some(native)).is_err());
        assert_eq!(
            DesktopProjectStartup::parse(Some(native), None)
                .unwrap()
                .path,
            Some(PathBuf::from(native))
        );
    }
}
