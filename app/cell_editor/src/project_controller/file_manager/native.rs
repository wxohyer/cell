//! OS file-manager adapter. No shell interpolation, saving or project mutation.
use super::LocalRevealTarget;
use cell_project::{ProjectEntryKind, ProjectEntrySnapshot};
#[cfg(any(target_os = "macos", target_os = "linux", test))]
use std::{
    ffi::OsString,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use std::{io::ErrorKind, path::Path};

pub(super) fn label() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some("Show Location in Finder")
    } else if cfg!(target_os = "windows") {
        Some("在文件资源管理器中显示位置")
    } else if cfg!(target_os = "linux") {
        Some("在文件管理器中显示位置")
    } else {
        None
    }
}

pub(super) fn checked_path(
    root: &Path,
    entry: &ProjectEntrySnapshot,
) -> Result<LocalRevealTarget, String> {
    let metadata = root
        .symlink_metadata()
        .map_err(|e| format!("项目目录无法定位：{e}"))?;
    if !metadata.is_dir() {
        return Err("项目路径必须是实际目录".into());
    }
    let root = root
        .canonicalize()
        .map_err(|e| format!("项目目录无法定位：{e}"))?;
    let is_asset = match entry.kind {
        ProjectEntryKind::ProjectRoot => return Ok(LocalRevealTarget::Entry(root)),
        ProjectEntryKind::Folder => false,
        ProjectEntryKind::Asset { .. } => true,
        _ => return Err("当前条目没有可定位的资源文件".into()),
    };
    let relative = entry
        .relative_path
        .as_ref()
        .ok_or("资源没有有效的项目相对路径")?;
    let mut components = std::iter::once("Content")
        .chain(relative.as_str().split('/'))
        .peekable();
    let mut path = root.clone();
    while let Some(component) = components.next() {
        path.push(component);
        let metadata = match path.symlink_metadata() {
            Ok(metadata) => metadata,
            // The authorized asset can exist only in the project. A missing
            // path can use the verified root, but an invalid path cannot.
            Err(error) if is_asset && error.kind() == ErrorKind::NotFound => {
                return Ok(LocalRevealTarget::ContainingProject(root));
            }
            Err(error) => return Err(format!("无法定位本机资源路径：{error}")),
        };
        if metadata.file_type().is_symlink() {
            return Err("不能定位经过符号链接的项目资源".into());
        }
        if components.peek().is_some() && !metadata.is_dir() {
            return Err("资源的本机文件类型与项目条目不一致".into());
        }
    }
    let canonical = path
        .canonicalize()
        .map_err(|e| format!("无法定位本机资源路径：{e}"))?;
    if !canonical.starts_with(root.join("Content")) {
        return Err("资源路径超出项目 Content 目录".into());
    }
    let metadata = canonical
        .metadata()
        .map_err(|e| format!("无法定位本机资源路径：{e}"))?;
    if (is_asset && !metadata.is_file()) || (!is_asset && !metadata.is_dir()) {
        return Err("资源的本机文件类型与项目条目不一致".into());
    }
    Ok(LocalRevealTarget::Entry(canonical))
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn launch(program: &str, arguments: &[OsString]) -> Result<bool, String> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("无法启动系统文件管理器：{e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.success()),
            Ok(None) if start.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("系统文件管理器响应超时".into());
            }
            Err(error) => return Err(format!("无法读取文件管理器启动结果：{error}")),
        }
    }
}

pub(super) fn reveal(path: &Path) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        if !launch(
            "/usr/bin/open",
            &[OsString::from("-R"), path.as_os_str().to_owned()],
        )? {
            return Err("Finder 未接受资源定位请求".into());
        }
        Ok("已在 Finder 中显示".into())
    }
    #[cfg(target_os = "windows")]
    {
        windows::reveal(path)?;
        Ok("已在文件资源管理器中显示".into())
    }
    #[cfg(target_os = "linux")]
    {
        reveal_linux(path, launch)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        let _ = path;
        Err("当前平台不支持文件管理器定位".into())
    }
}

#[cfg(any(target_os = "linux", all(test, unix)))]
fn file_uri(path: &Path) -> Result<String, String> {
    use std::os::unix::ffi::OsStrExt;
    if !path.is_absolute() {
        return Err("文件 URI 必须使用绝对路径".into());
    }
    let mut uri = String::from("file://");
    for byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(byte) {
            uri.push(char::from(*byte));
        } else {
            use std::fmt::Write;
            write!(&mut uri, "%{byte:02X}").expect("String formatting");
        }
    }
    Ok(uri)
}

#[cfg(any(target_os = "linux", all(test, unix)))]
fn reveal_linux(
    path: &Path,
    mut launch: impl FnMut(&str, &[OsString]) -> Result<bool, String>,
) -> Result<String, String> {
    let uri = file_uri(path)?;
    let arguments = [
        "--session",
        "--print-reply",
        "--reply-timeout=3000",
        "--dest=org.freedesktop.FileManager1",
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1.ShowItems",
    ]
    .map(OsString::from);
    let mut arguments = arguments.to_vec();
    arguments.push(format!("array:string:{uri}").into());
    arguments.push("string:".into());
    if matches!(launch("dbus-send", &arguments), Ok(true)) {
        return Ok("已在文件管理器中显示".into());
    }
    let parent = path.parent().ok_or("资源没有所在目录")?;
    if !launch("xdg-open", &[parent.as_os_str().to_owned()])? {
        return Err("无法打开资源所在文件夹".into());
    }
    Ok("已打开资源所在文件夹（文件管理器不支持选中定位）".into())
}

#[cfg(target_os = "windows")]
mod windows {
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, path::Path, ptr};
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
        fn CoUninitialize();
        fn CoTaskMemFree(memory: *mut c_void);
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHParseDisplayName(
            name: *const u16,
            bind: *mut c_void,
            item: *mut *mut c_void,
            flags: u32,
            attributes: *mut u32,
        ) -> i32;
        fn SHOpenFolderAndSelectItems(
            item: *const c_void,
            count: u32,
            children: *const *const c_void,
            flags: u32,
        ) -> i32;
    }
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    struct Item(*mut c_void);
    impl Drop for Item {
        fn drop(&mut self) {
            unsafe {
                CoTaskMemFree(self.0);
            }
        }
    }
    pub(super) fn reveal(path: &Path) -> Result<(), String> {
        let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // Native task worker: balance S_OK/S_FALSE and free the Shell PIDL on every return.
        let result = unsafe { CoInitializeEx(ptr::null_mut(), 2) };
        if result < 0 {
            return Err(format!("文件资源管理器初始化失败：{result:#x}"));
        }
        let _com = Com;
        let mut item = Item(ptr::null_mut());
        let parsed = unsafe {
            SHParseDisplayName(
                name.as_ptr(),
                ptr::null_mut(),
                &mut item.0,
                0,
                ptr::null_mut(),
            )
        };
        if parsed < 0 || item.0.is_null() {
            return Err(format!("无法定位资源路径：{parsed:#x}"));
        }
        let opened = unsafe { SHOpenFolderAndSelectItems(item.0, 0, ptr::null(), 0) };
        if opened < 0 {
            return Err(format!("文件资源管理器未接受定位请求：{opened:#x}"));
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectEntryRef, ProjectEntryState};

    fn entry(path: &str, folder: bool) -> ProjectEntrySnapshot {
        let mut ids = SequenceIdGenerator::default();
        ProjectEntrySnapshot {
            key: if folder {
                ProjectEntryRef::Folder {
                    path: db::AssetPath::new(path).unwrap(),
                }
            } else {
                ProjectEntryRef::Asset { id: ids.generate() }
            },
            parent: None,
            display_name: "display label is not a path".into(),
            relative_path: Some(db::AssetPath::new(path).unwrap()),
            kind: if folder {
                ProjectEntryKind::Folder
            } else {
                ProjectEntryKind::Asset {
                    asset_kind: db::AssetKind::Binary,
                }
            },
            state: ProjectEntryState::ReadOnly,
        }
    }

    #[test]
    fn file_manager_paths_preserve_spaces_unicode_and_readonly_root_folder_asset() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("项目 空格.cell");
        std::fs::create_dir_all(root.join("Content/资源, 文件夹")).unwrap();
        let name = "资源, 文件夹/声音 ' clip.wav";
        std::fs::write(root.join("Content").join(name), b"audio").unwrap();
        assert_eq!(
            checked_path(&root, &entry(name, false)).unwrap(),
            LocalRevealTarget::Entry(root.join("Content").join(name).canonicalize().unwrap())
        );
        assert_eq!(
            checked_path(&root, &entry("资源, 文件夹", true)).unwrap(),
            LocalRevealTarget::Entry(root.join("Content/资源, 文件夹").canonicalize().unwrap())
        );
        let mut project = entry("unused", true);
        project.kind = ProjectEntryKind::ProjectRoot;
        project.relative_path = None;
        assert_eq!(
            checked_path(&root, &project).unwrap(),
            LocalRevealTarget::Entry(root.canonicalize().unwrap())
        );
        for missing in ["Main.eui", "Missing/Main.eui"] {
            assert_eq!(
                checked_path(&root, &entry(missing, false)).unwrap(),
                LocalRevealTarget::ContainingProject(root.canonicalize().unwrap())
            );
        }
        assert!(checked_path(&root, &entry("missing", true)).is_err());
        assert!(checked_path(&root, &entry(name, true)).is_err());
        assert!(checked_path(&root, &entry("资源, 文件夹", false)).is_err());
        assert!(checked_path(&root, &entry(&format!("{name}/missing"), false)).is_err());
        assert!(checked_path(&root.join("missing.cell"), &entry("Main.eui", false)).is_err());
        assert!(db::AssetPath::new("../outside").is_err());
    }

    #[test]
    fn file_manager_rejects_content_intermediate_and_leaf_symlinks() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Test.cell");
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(root.join("Content")).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("file"), b"x").unwrap();
        symlink(&outside, root.join("Content/link")).unwrap();
        assert!(checked_path(&root, &entry("link/file", false)).is_err());
        symlink(outside.join("file"), root.join("Content/leaf")).unwrap();
        assert!(checked_path(&root, &entry("leaf", false)).is_err());
        symlink(outside.join("missing"), root.join("Content/dangling")).unwrap();
        assert!(checked_path(&root, &entry("dangling", false)).is_err());
        std::fs::remove_file(root.join("Content/dangling")).unwrap();
        std::fs::remove_file(root.join("Content/link")).unwrap();
        std::fs::remove_file(root.join("Content/leaf")).unwrap();
        std::fs::remove_dir(root.join("Content")).unwrap();
        symlink(&outside, root.join("Content")).unwrap();
        assert!(checked_path(&root, &entry("file", false)).is_err());
    }

    #[test]
    fn linux_show_items_uses_one_encoded_uri_and_fallback_only_opens_parent() {
        let path = Path::new("/tmp/中文 空格,引号'/clip.wav");
        let mut calls = Vec::new();
        let status = reveal_linux(path, |program, args| {
            calls.push((program.to_owned(), args.to_vec()));
            Ok(true)
        })
        .unwrap();
        assert_eq!(calls.len(), 1);
        assert!(status.contains("显示"));
        let uri = calls[0].1[6].to_str().unwrap();
        assert!(uri.starts_with("array:string:file:///tmp/"));
        assert!(uri.contains("%2C"));
        assert!(uri.contains("%27"));
        assert!(!uri.contains(' '));
        calls.clear();
        let status = reveal_linux(path, |program, args| {
            calls.push((program.to_owned(), args.to_vec()));
            Ok(program == "xdg-open")
        })
        .unwrap();
        assert_eq!(
            calls[1],
            (
                "xdg-open".into(),
                vec![path.parent().unwrap().as_os_str().to_owned()]
            )
        );
        assert!(status.contains("不支持选中"));
        assert!(reveal_linux(path, |_, _| Ok(false)).is_err());
        assert!(file_uri(Path::new("relative")).is_err());
    }

    #[test]
    fn native_launcher_reports_missing_program_and_nonzero_exit() {
        assert!(!launch("/usr/bin/false", &[]).unwrap());
        assert!(launch("/cell-file-manager-test-missing", &[]).is_err());
    }
}
