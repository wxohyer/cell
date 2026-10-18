//! Fixed-layout Native helper validation shared by both executables. Expected
//! digests are injected by the trusted build; project/env/PATH values are ignored.
use blueprint::{LibraryCallError, LibraryCallErrorKind};
use cell_blueprint_function_wasm::process::HelperPlan;
use std::path::Path;
#[cfg(target_os = "macos")]
const RELATIVE: &str = "../Helpers/cell-function-runner";
#[cfg(not(target_os = "macos"))]
const RELATIVE: &str = "../libexec/cell-function-runner";
pub const POLICY_VERSION: u16 = 1;
fn failure(kind: LibraryCallErrorKind, code: &str, message: &str) -> LibraryCallError {
    LibraryCallError::new(kind, &format!("cell.library.{code}"), message)
}
pub fn parse_digest(value: &str) -> Option<[u8; 32]> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let mut bytes = [0; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}
pub fn plan_at(
    executable: &Path,
    expected: Option<&str>,
    policy: u16,
) -> Result<HelperPlan, LibraryCallError> {
    let reject = || {
        failure(
            LibraryCallErrorKind::Unavailable,
            "helper_manifest",
            "Native helper missing, modified, or not pinned by this App build",
        )
    };
    if policy != POLICY_VERSION {
        return Err(reject());
    }
    let digest = expected.and_then(parse_digest).ok_or_else(reject)?;
    let parent = executable
        .parent()
        .ok_or_else(reject)?
        .canonicalize()
        .map_err(|_| reject())?;
    let path = parent.join(RELATIVE);
    // Controlled bundle must not redirect a component to another deployment.
    let mut component = path.clone();
    for _ in 0..2 {
        if std::fs::symlink_metadata(&component).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(reject());
        }
        component = component.parent().ok_or_else(reject)?.to_path_buf();
    }
    HelperPlan::new(path, digest, Vec::new()).map_err(|error| {
        LibraryCallError::new(
            LibraryCallErrorKind::Unavailable,
            "cell.library.helper_manifest",
            error.message,
        )
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    #[test]
    fn trusted_manifest_fails_closed_on_missing_modified_or_unpinned_helper() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let executable = bin.join("editor");
        let helper = bin.join(RELATIVE);
        std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
        let hash = format!("{:x}", Sha256::digest(b"trusted helper"));
        assert!(plan_at(&executable, Some(&hash), 1).is_err());
        std::fs::write(&helper, b"trusted helper").unwrap();
        assert!(plan_at(&executable, Some(&hash), 1).is_ok());
        assert!(plan_at(&executable, None, 1).is_err());
        assert!(plan_at(&executable, Some(&hash), 2).is_err());
        std::fs::write(&helper, b"bad helper").unwrap();
        assert!(plan_at(&executable, Some(&hash), 1).is_err());
    }
}
