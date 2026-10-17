#![cfg(not(target_arch = "wasm32"))]
use cell_blueprint_function_wasm::{cli::read_package_directory, package::PackageErrorKind};
use std::{fs, path::PathBuf};

struct TestDirectory(PathBuf);
impl TestDirectory {
    fn new(label: &str) -> Self {
        // Local acceptance sets CARGO_TARGET_DIR to the task's /Volumes/App/codex
        // build cache; CI may choose its own build-output directory.
        let root = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"))
            .join("test-artifacts")
            .join("function-library-package");
        fs::create_dir_all(&root).unwrap();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = root.join(format!("{label}-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn one_hundred_twenty_nine_empty_directories_exceed_the_package_discovery_budget() {
    let root = TestDirectory::new("empty-directory-budget");
    for index in 0..129 {
        fs::create_dir(root.0.join(format!("d{index:03}"))).unwrap();
    }
    let error = read_package_directory(&root.0).unwrap_err();
    assert_eq!(error.kind, PackageErrorKind::Budget);
}

#[test]
fn directory_fanout_budget_precedes_descendant_parsing() {
    let root = TestDirectory::new("discovery-before-traversal");
    for index in 0..129 {
        let path = root.0.join(format!("d{index:03}"));
        fs::create_dir(&path).unwrap();
        // Any descendant visit would reject this uppercase name as Path. The
        // discovery limit must fire first, without filling the entire queue.
        fs::write(path.join("BAD.txt"), []).unwrap();
    }
    let error = read_package_directory(&root.0).unwrap_err();
    assert_eq!(
        error.kind,
        PackageErrorKind::Budget,
        "the previous pop-only limit visited a descendant before rejecting wide fanout"
    );
}
