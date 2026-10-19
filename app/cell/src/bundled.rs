//! Fixed macOS bundle location; release decoding and authorization stay in the loader.
use std::path::PathBuf;

/// Prefer an explicit CLI project; otherwise use only the current macOS app's project.
/// A general Cell app without an embedded project keeps its ordinary empty state.
pub fn resolve_project_path(explicit: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    if explicit.is_some() {
        return Ok(explicit);
    }
    #[cfg(target_os = "macos")]
    {
        let executable = std::env::current_exe()
            .map_err(|error| format!("无法定位 Cell 自身可执行文件：{error}"))?;
        select_project_path(None, &executable)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(None)
    }
}

#[cfg(any(target_os = "macos", all(test, not(target_arch = "wasm32"))))]
fn select_project_path(
    explicit: Option<PathBuf>,
    executable: &std::path::Path,
) -> Result<Option<PathBuf>, String> {
    use std::ffi::OsStr;
    use std::path::Component;

    if explicit.is_some() {
        return Ok(explicit);
    }
    if !executable.is_absolute()
        || executable
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        || executable.file_name() != Some(OsStr::new("cell"))
    {
        return Ok(None);
    }
    let Some(macos) = executable
        .parent()
        .filter(|path| path.file_name() == Some(OsStr::new("MacOS")))
    else {
        return Ok(None);
    };
    let Some(contents) = macos
        .parent()
        .filter(|path| path.file_name() == Some(OsStr::new("Contents")))
    else {
        return Ok(None);
    };
    let Some(bundle) = contents
        .parent()
        .filter(|path| path.extension() == Some(OsStr::new("app")))
    else {
        return Ok(None);
    };

    // Inspect each bundle-owned component before touching the next one. In particular,
    // neither Resources nor Project.cellapp may redirect a lookup outside this app.
    for directory in [bundle, contents, macos] {
        require_directory(directory)?;
    }
    let binary = metadata(executable)?;
    if !binary.file_type().is_file() {
        return Err(format!(
            "Cell 应用包可执行文件必须是普通文件，不能是符号链接：{}",
            executable.display()
        ));
    }
    let resources = contents.join("Resources");
    match std::fs::symlink_metadata(&resources) {
        Ok(info) if info.file_type().is_dir() => {}
        Ok(_) => {
            return Err(format!(
                "Cell 应用包 Resources 必须是实际目录，不能是符号链接：{}",
                resources.display()
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "无法检查 Cell 应用包目录 {}：{error}",
                resources.display()
            ));
        }
    }
    let embedded_required = managed_project_declared(&resources)?;
    let project = resources.join("Project.cellapp");
    match std::fs::symlink_metadata(&project) {
        // The existing package loader owns all content checks. Even a corrupt or empty
        // regular file must reach that loader, rather than silently open an empty app.
        Ok(info) if info.file_type().is_file() => Ok(Some(project)),
        Ok(_) => Err(format!(
            "嵌入项目必须是普通文件，不能是目录或符号链接：{}",
            project.display()
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if embedded_required {
                Err(format!(
                    "Cell 应用包已声明嵌入项目，但固定项目文件缺失：{}",
                    project.display()
                ))
            } else {
                Ok(None)
            }
        }
        Err(error) => Err(format!("无法检查嵌入项目 {}：{error}", project.display())),
    }
}

#[cfg(any(target_os = "macos", all(test, not(target_arch = "wasm32"))))]
fn managed_project_declared(resources: &std::path::Path) -> Result<bool, String> {
    use std::io::Read;

    const MAX_RECEIPT_BYTES: u64 = 64 * 1024;
    let receipt = resources.join("cell-dev-build.json");
    let info = match std::fs::symlink_metadata(&receipt) {
        Ok(info) => info,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(format!(
                "无法检查 Cell 打包回执 {}：{error}",
                receipt.display()
            ));
        }
    };
    let file = open_receipt(&receipt, &info, MAX_RECEIPT_BYTES)?;
    let mut bytes = Vec::new();
    file.take(MAX_RECEIPT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("无法读取 Cell 打包回执：{error}"))?;
    let invalid = |error| format!("Cell 打包回执无效：{error}");
    cell_3d::bounded_json::validate(
        &bytes,
        cell_3d::bounded_json::JsonLimits {
            max_bytes: MAX_RECEIPT_BYTES,
            max_depth: 16,
            max_values: 8192,
            max_text_bytes: MAX_RECEIPT_BYTES as usize,
            max_string_bytes: MAX_RECEIPT_BYTES as usize,
            max_object_entries: 1024,
            max_array_entries: 4096,
            named_arrays: &[],
        },
    )
    .map_err(invalid)?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| format!("Cell 打包回执无效：{error}"))?;
    let object = value.as_object().ok_or("Cell 打包回执必须是 JSON 对象")?;
    let Some(embedded) = object.get("embedded_project") else {
        return Ok(false);
    };
    if object.get("managed_by").and_then(|value| value.as_str()) != Some("cell.package_macos_app")
        || object
            .get("schema_version")
            .and_then(|value| value.as_u64())
            != Some(1)
        || object.get("executable").and_then(|value| value.as_str()) != Some("cell")
    {
        return Err("Cell 嵌入项目声明的打包回执身份无效".into());
    }
    let declaration = embedded.as_object().ok_or("Cell 嵌入项目声明必须是对象")?;
    if declaration
        .get("relative_path")
        .and_then(|value| value.as_str())
        != Some("Contents/Resources/Project.cellapp")
        || !declaration
            .get("sha256")
            .and_then(|value| value.as_str())
            .is_some_and(|sha| {
                sha.len() == 64
                    && sha
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            })
        || !declaration
            .get("bytes")
            .and_then(|value| value.as_u64())
            .is_some_and(|bytes| bytes > 0)
    {
        return Err("Cell 嵌入项目声明的固定路径、SHA256 或字节数无效".into());
    }
    // Presence is the only runtime fact this packaging receipt supplies. Do not
    // follow its source_path or use a receipt to authorize or decode the payload.
    // This optional marker cannot replace bundle signature/distribution validation.
    Ok(true)
}

#[cfg(any(target_os = "macos", all(test, not(target_arch = "wasm32"))))]
fn open_receipt(
    receipt: &std::path::Path,
    info: &std::fs::Metadata,
    max_bytes: u64,
) -> Result<std::fs::File, String> {
    if !info.file_type().is_file() {
        return Err(format!(
            "Cell 打包回执必须是普通文件，不能是目录或符号链接：{}",
            receipt.display()
        ));
    }
    if info.len() > max_bytes {
        return Err("Cell 打包回执超过 64 KiB 上限".into());
    }
    #[cfg(unix)]
    let opened_file = {
        use std::os::unix::fs::OpenOptionsExt;
        // lstat is only an observation: replacement by a FIFO must not block
        // startup, and replacement by a symlink must not open its target.
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(receipt)
    };
    #[cfg(not(unix))]
    let opened_file = std::fs::File::open(receipt);
    let file = opened_file
        .map_err(|error| format!("无法读取 Cell 打包回执 {}：{error}", receipt.display()))?;
    let opened = file
        .metadata()
        .map_err(|error| format!("无法检查已打开的 Cell 打包回执：{error}"))?;
    if !opened.file_type().is_file() || opened.len() > max_bytes {
        return Err("Cell 打包回执读取期间类型或大小发生变化".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if info.dev() != opened.dev() || info.ino() != opened.ino() {
            return Err("Cell 打包回执读取期间文件身份发生变化".into());
        }
    }
    Ok(file)
}

#[cfg(any(target_os = "macos", all(test, not(target_arch = "wasm32"))))]
fn metadata(path: &std::path::Path) -> Result<std::fs::Metadata, String> {
    std::fs::symlink_metadata(path)
        .map_err(|error| format!("无法检查 Cell 应用包路径 {}：{error}", path.display()))
}

#[cfg(any(target_os = "macos", all(test, not(target_arch = "wasm32"))))]
fn require_directory(path: &std::path::Path) -> Result<(), String> {
    if metadata(path)?.file_type().is_dir() {
        Ok(())
    } else {
        Err(format!(
            "Cell 应用包路径必须是实际目录，不能是符号链接：{}",
            path.display()
        ))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "cell-bundled-{}-{}",
                std::process::id(),
                NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&root).unwrap();
            Self(root)
        }
        fn bundle(&self, name: &str) -> PathBuf {
            let bundle = self.0.join(name);
            std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
            std::fs::write(bundle.join("Contents/MacOS/cell"), b"fixture executable").unwrap();
            bundle
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn project_path(bundle: &Path) -> PathBuf {
        bundle.join("Contents/Resources/Project.cellapp")
    }
    fn write_project(bundle: &Path, bytes: &[u8]) -> PathBuf {
        let path = project_path(bundle);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }
    fn discover(bundle: &Path) -> Result<Option<PathBuf>, String> {
        select_project_path(None, &bundle.join("Contents/MacOS/cell"))
    }
    fn declaration() -> serde_json::Value {
        serde_json::json!({
            "managed_by": "cell.package_macos_app",
            "schema_version": 1,
            "executable": "cell",
            "source_path": "/a/source/path/that/must/never/be/opened",
            "embedded_project": {
                "relative_path": "Contents/Resources/Project.cellapp",
                "sha256": "a".repeat(64),
                "bytes": 123,
            },
        })
    }
    fn write_receipt(bundle: &Path, value: &serde_json::Value) -> PathBuf {
        let path = bundle.join("Contents/Resources/cell-dev-build.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
        path
    }

    #[test]
    fn own_bundle_project_survives_move_and_unicode_rename() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Cell.app");
        let expected = write_project(&bundle, b"same immutable project bytes");
        assert_eq!(discover(&bundle).unwrap(), Some(expected));
        let destination = fixture.0.join("another location");
        std::fs::create_dir(&destination).unwrap();
        let renamed = destination.join("内燃机 课件.app");
        std::fs::rename(&bundle, &renamed).unwrap();
        let found = discover(&renamed).unwrap().unwrap();
        assert_eq!(found, project_path(&renamed));
        assert_eq!(
            std::fs::read(found).unwrap(),
            b"same immutable project bytes"
        );
    }

    #[test]
    fn unrelated_executable_and_neighbor_projects_are_never_defaults() {
        let fixture = Fixture::new();
        std::fs::write(fixture.0.join("cell"), b"unbundled executable").unwrap();
        std::fs::write(
            fixture.0.join("Project.cellapp"),
            b"cwd or executable neighbor decoy",
        )
        .unwrap();
        std::fs::create_dir(fixture.0.join("Resources")).unwrap();
        std::fs::write(
            fixture.0.join("Resources/Project.cellapp"),
            b"neighbor resources decoy",
        )
        .unwrap();
        assert_eq!(
            select_project_path(None, &fixture.0.join("cell")).unwrap(),
            None
        );
        let bundle = fixture.bundle("Cell.app");
        write_project(&bundle, b"own project");
        for executable in [
            bundle.join("Contents/Helpers/cell"),
            bundle.join("Contents/MacOS/cell_editor"),
            fixture.0.join("Cell.app/Contents/MacOS/../MacOS/cell"),
            PathBuf::from("Cell.app/Contents/MacOS/cell"),
        ] {
            assert_eq!(select_project_path(None, &executable).unwrap(), None);
        }
        let non_app = fixture.bundle("not-an-app");
        write_project(&non_app, b"decoy");
        assert_eq!(discover(&non_app).unwrap(), None);
    }

    #[test]
    fn generic_cell_without_embedded_project_keeps_no_default() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Generic Cell.app");
        assert_eq!(discover(&bundle).unwrap(), None);
        std::fs::create_dir(bundle.join("Contents/Resources")).unwrap();
        assert_eq!(discover(&bundle).unwrap(), None);
    }

    #[test]
    fn directory_project_is_an_error_instead_of_an_empty_app() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Cell.app");
        std::fs::create_dir_all(project_path(&bundle)).unwrap();
        assert!(
            discover(&bundle)
                .unwrap_err()
                .contains("嵌入项目必须是普通文件")
        );
    }

    #[test]
    fn corrupt_regular_project_still_reaches_the_existing_loader_and_fails() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Cell.app");
        let project = write_project(&bundle, b"this is not a release package");
        let found = discover(&bundle).unwrap().unwrap();
        assert_eq!(found, project);
        assert!(crate::package::open_file(&found, "", &crate::native::capabilities()).is_err());
        std::fs::write(&found, b"").unwrap();
        assert_eq!(discover(&bundle).unwrap(), Some(project));
        assert!(crate::package::open_file(&found, "", &crate::native::capabilities()).is_err());
    }

    #[test]
    fn explicit_cli_path_wins_even_when_bundle_project_is_invalid() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Cell.app");
        std::fs::create_dir_all(project_path(&bundle)).unwrap();
        let explicit = fixture.0.join("chosen project.cellapp");
        std::fs::write(&explicit, b"explicit project").unwrap();
        assert_eq!(
            select_project_path(Some(explicit.clone()), &bundle.join("Contents/MacOS/cell"))
                .unwrap(),
            Some(explicit.clone())
        );
        assert_eq!(
            resolve_project_path(Some(explicit.clone())).unwrap(),
            Some(explicit)
        );
    }

    #[cfg(unix)]
    #[test]
    fn embedded_project_symlinks_including_broken_links_are_rejected() {
        use std::os::unix::fs::symlink;
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Cell.app");
        let project = project_path(&bundle);
        std::fs::create_dir_all(project.parent().unwrap()).unwrap();
        let outside = fixture.0.join("outside.cellapp");
        std::fs::write(&outside, b"must never be read as the embedded project").unwrap();
        symlink(&outside, &project).unwrap();
        assert!(discover(&bundle).unwrap_err().contains("符号链接"));
        std::fs::remove_file(outside).unwrap();
        assert!(discover(&bundle).unwrap_err().contains("符号链接"));
    }

    #[cfg(unix)]
    #[test]
    fn resources_directory_and_bundle_executable_cannot_redirect_to_another_location() {
        use std::os::unix::fs::symlink;
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Cell.app");
        let outside = fixture.0.join("outside resources");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("Project.cellapp"), b"outside project").unwrap();
        symlink(&outside, bundle.join("Contents/Resources")).unwrap();
        assert!(
            discover(&bundle)
                .unwrap_err()
                .contains("Resources 必须是实际目录")
        );
        std::fs::remove_file(bundle.join("Contents/Resources")).unwrap();
        write_project(&bundle, b"own project");
        let executable = bundle.join("Contents/MacOS/cell");
        std::fs::remove_file(&executable).unwrap();
        let other_binary = fixture.0.join("other cell");
        std::fs::write(&other_binary, b"outside executable").unwrap();
        symlink(other_binary, executable).unwrap();
        assert!(
            discover(&bundle)
                .unwrap_err()
                .contains("可执行文件必须是普通文件")
        );
    }

    #[test]
    fn managed_embedded_declaration_requires_fixed_project_without_using_source_path() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Course.app");
        let external = fixture.0.join("external.cellapp");
        std::fs::write(&external, b"cannot be a fallback").unwrap();
        let mut marker = declaration();
        marker["source_path"] = serde_json::json!(external);
        write_receipt(&bundle, &marker);
        assert!(
            discover(&bundle)
                .unwrap_err()
                .contains("已声明嵌入项目，但固定项目文件缺失")
        );
        let project = write_project(&bundle, b"corrupt regular bytes still go to the loader");
        assert_eq!(discover(&bundle).unwrap(), Some(project));
    }

    #[test]
    fn generic_managed_receipt_without_declaration_does_not_require_a_project() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Generic Cell.app");
        let mut marker = declaration();
        marker.as_object_mut().unwrap().remove("embedded_project");
        write_receipt(&bundle, &marker);
        assert_eq!(discover(&bundle).unwrap(), None);
        let project = write_project(&bundle, b"fixed project without a declaration");
        assert_eq!(discover(&bundle).unwrap(), Some(project));
    }

    #[test]
    fn malformed_declaration_identity_and_fields_are_errors_even_with_a_fixed_project() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Course.app");
        write_project(&bundle, b"must not hide a malformed declaration");
        for (field, value) in [
            ("managed_by", serde_json::json!("another.manager")),
            ("schema_version", serde_json::json!(2)),
            ("executable", serde_json::json!("cell_editor")),
        ] {
            let mut marker = declaration();
            marker[field] = value;
            write_receipt(&bundle, &marker);
            assert!(
                discover(&bundle).is_err(),
                "invalid receipt identity: {field}"
            );
        }
        for malformed in [
            serde_json::Value::Null,
            serde_json::json!(true),
            serde_json::json!([]),
            serde_json::json!("a path"),
        ] {
            let mut marker = declaration();
            marker["embedded_project"] = malformed;
            write_receipt(&bundle, &marker);
            assert!(discover(&bundle).is_err());
        }
        for (field, value) in [
            ("relative_path", serde_json::json!("../outside.cellapp")),
            ("relative_path", serde_json::json!("/tmp/Project.cellapp")),
            ("sha256", serde_json::json!("A".repeat(64))),
            ("sha256", serde_json::json!("a".repeat(63))),
            ("sha256", serde_json::json!("g".repeat(64))),
            ("bytes", serde_json::json!(-1)),
            ("bytes", serde_json::json!(0)),
            ("bytes", serde_json::json!(1.5)),
            ("bytes", serde_json::json!("123")),
            ("bytes", serde_json::Value::Null),
        ] {
            let mut marker = declaration();
            marker["embedded_project"][field] = value;
            write_receipt(&bundle, &marker);
            assert!(discover(&bundle).is_err(), "invalid declaration: {field}");
        }
    }

    #[test]
    fn receipt_json_is_bounded_and_duplicate_keys_are_rejected() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Cell.app");
        let receipt = write_receipt(&bundle, &serde_json::json!({}));
        let mut exact_limit = b"{}".to_vec();
        exact_limit.resize(64 * 1024, b' ');
        std::fs::write(&receipt, &exact_limit).unwrap();
        assert_eq!(discover(&bundle).unwrap(), None);
        exact_limit.push(b' ');
        std::fs::write(&receipt, &exact_limit).unwrap();
        assert!(discover(&bundle).unwrap_err().contains("64 KiB"));
        for malformed in [
            br#"{"embedded_project":{},"embedded_project":null}"#.as_slice(),
            b"{not valid JSON}",
            b"[]",
        ] {
            std::fs::write(&receipt, malformed).unwrap();
            assert!(discover(&bundle).is_err());
        }
    }

    #[test]
    fn explicit_cli_project_does_not_read_invalid_or_oversized_receipt() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Course.app");
        let explicit = fixture.0.join("external.cellapp");
        std::fs::write(&explicit, b"explicit selection").unwrap();
        let receipt = write_receipt(&bundle, &declaration());
        for invalid in [b"invalid JSON".to_vec(), vec![b' '; 64 * 1024 + 1]] {
            std::fs::write(&receipt, invalid).unwrap();
            assert_eq!(
                select_project_path(Some(explicit.clone()), &bundle.join("Contents/MacOS/cell"))
                    .unwrap(),
                Some(explicit.clone())
            );
        }
        std::fs::remove_file(&receipt).unwrap();
        std::fs::create_dir(&receipt).unwrap();
        assert_eq!(
            select_project_path(Some(explicit.clone()), &bundle.join("Contents/MacOS/cell"))
                .unwrap(),
            Some(explicit.clone())
        );
        assert_eq!(
            resolve_project_path(Some(explicit.clone())).unwrap(),
            Some(explicit)
        );
    }

    #[cfg(unix)]
    #[test]
    fn receipt_symlink_broken_link_and_directory_are_errors() {
        use std::os::unix::fs::symlink;
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Cell.app");
        let receipt = write_receipt(&bundle, &declaration());
        std::fs::remove_file(&receipt).unwrap();
        let outside = fixture.0.join("outside-receipt.json");
        std::fs::write(&outside, b"target contents must not be parsed").unwrap();
        symlink(&outside, &receipt).unwrap();
        assert!(
            discover(&bundle)
                .unwrap_err()
                .contains("回执必须是普通文件")
        );
        let explicit = fixture.0.join("explicit.cellapp");
        assert_eq!(
            select_project_path(Some(explicit.clone()), &bundle.join("Contents/MacOS/cell"))
                .unwrap(),
            Some(explicit)
        );
        std::fs::remove_file(&outside).unwrap();
        assert!(
            discover(&bundle)
                .unwrap_err()
                .contains("回执必须是普通文件")
        );
        std::fs::remove_file(&receipt).unwrap();
        std::fs::create_dir(&receipt).unwrap();
        assert!(
            discover(&bundle)
                .unwrap_err()
                .contains("回执必须是普通文件")
        );
    }

    #[cfg(unix)]
    fn receipt_open_error_without_blocking(path: PathBuf, before: std::fs::Metadata) -> String {
        let (sender, receiver) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let result = open_receipt(&path, &before, 64 * 1024);
            let _ = sender.send(result);
        });
        let result = receiver
            .recv_timeout(std::time::Duration::from_secs(3))
            .expect("the production receipt opener must not block after a file replacement");
        worker.join().unwrap();
        result.expect_err("replacement must not pass the ordinary receipt file gate")
    }

    #[cfg(unix)]
    #[test]
    fn prefetched_regular_receipt_replaced_by_fifo_is_rejected_without_waiting_for_a_writer() {
        use std::os::unix::ffi::OsStrExt;
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Cell.app");
        let receipt = write_receipt(&bundle, &declaration());
        let before = std::fs::symlink_metadata(&receipt).unwrap();
        std::fs::remove_file(&receipt).unwrap();
        let path = std::ffi::CString::new(receipt.as_os_str().as_bytes()).unwrap();
        // SAFETY: the CString is NUL terminated and remains live for this synchronous call.
        let result = unsafe { libc::mkfifo(path.as_ptr(), 0o600) };
        assert_eq!(result, 0, "mkfifo: {}", std::io::Error::last_os_error());
        let error = receipt_open_error_without_blocking(receipt, before);
        assert!(error.contains("读取期间类型或大小发生变化"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn prefetched_regular_receipt_replaced_by_symlink_is_rejected_before_opening_its_target() {
        use std::os::unix::fs::symlink;
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Cell.app");
        let receipt = write_receipt(&bundle, &declaration());
        let before = std::fs::symlink_metadata(&receipt).unwrap();
        std::fs::remove_file(&receipt).unwrap();
        let outside = fixture.0.join("outside-receipt.json");
        std::fs::write(&outside, b"must not be opened through the replaced receipt").unwrap();
        symlink(&outside, &receipt).unwrap();
        let error = receipt_open_error_without_blocking(receipt, before);
        assert!(error.contains("无法读取 Cell 打包回执"), "{error}");
        assert_eq!(
            std::fs::read(outside).unwrap(),
            b"must not be opened through the replaced receipt"
        );
    }
}
