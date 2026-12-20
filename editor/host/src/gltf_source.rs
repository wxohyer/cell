//! Source capabilities acquired by the Host; no project or author-state mutation.

use cell_3d_tools::{DependencyRequest, ImportError, ImportFuture, SourceResolver};
use std::sync::Arc;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::{open_directory, read_relative};

pub struct GltfSource {
    pub bytes: Vec<u8>,
    pub name: String,
    pub dependencies: SourceDependencies,
}

impl GltfSource {
    #[cfg(any(test, feature = "test-support", not(any(unix, windows))))]
    pub fn self_contained(bytes: Vec<u8>, name: String) -> Self {
        Self {
            bytes,
            name,
            dependencies: SourceDependencies::None,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_native(path: &std::path::Path) -> Result<Self, String> {
        let path = path
            .canonicalize()
            .map_err(|e| format!("模型来源不可访问：{e}"))?;
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or("模型文件名必须是 UTF-8")?
            .to_owned();
        #[cfg(any(unix, windows))]
        {
            let parent = path.parent().ok_or("模型来源缺少目录")?;
            let directory = open_directory(parent)?;
            let bytes = read_relative(
                &directory,
                &name,
                scene_editor::MAX_SELF_CONTAINED_GLB_BYTES,
            )?;
            Ok(Self {
                bytes,
                name,
                dependencies: SourceDependencies::Directory(directory),
            })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
            if !file.metadata().map_err(|e| e.to_string())?.is_file() {
                return Err("来源不是普通文件".into());
            }
            let bytes = read_file(file, scene_editor::MAX_SELF_CONTAINED_GLB_BYTES)?;
            Ok(Self::self_contained(bytes, name))
        }
    }
}

pub enum SourceDependencies {
    #[cfg(any(test, feature = "test-support", not(any(unix, windows))))]
    None,
    #[cfg(unix)]
    Directory(std::fs::File),
    #[cfg(windows)]
    Directory(windows::Directory),
}

impl SourceResolver for SourceDependencies {
    fn resolve<'a>(&'a mut self, request: &'a DependencyRequest) -> ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async move {
            match self {
                #[cfg(any(test, feature = "test-support", not(any(unix, windows))))]
                Self::None => Err(ImportError::Resolver(format!(
                    "没有授权的外部来源：{}；请选择完整来源包",
                    request.path
                ))),
                #[cfg(any(unix, windows))]
                Self::Directory(root) => read_relative(
                    root,
                    &request.path,
                    request.max_bytes.min(scene_editor::MAX_GLTF_INPUT_BYTES),
                )
                .map(Arc::from)
                .map_err(ImportError::Resolver),
            }
        })
    }
}

#[cfg(unix)]
fn open_at(
    parent: &std::fs::File,
    name: &std::ffi::OsStr,
    directory: bool,
) -> Result<std::fs::File, String> {
    use std::os::{
        fd::{AsRawFd, FromRawFd},
        unix::ffi::OsStrExt,
    };
    let name = std::ffi::CString::new(name.as_bytes()).map_err(|_| "来源路径含空字符")?;
    let flags = libc::O_RDONLY
        | libc::O_CLOEXEC
        | libc::O_NOFOLLOW
        | libc::O_NONBLOCK
        | if directory { libc::O_DIRECTORY } else { 0 };
    // SAFETY: parent is an owned open directory, name is NUL-terminated; the returned fd is
    // exclusively owned below. NOFOLLOW closes symlink races, NONBLOCK prevents FIFO hangs.
    let fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        return Err(format!(
            "读取包内来源失败：{}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(unsafe { std::fs::File::from_raw_fd(fd) })
}

#[cfg(unix)]
fn open_directory(path: &std::path::Path) -> Result<std::fs::File, String> {
    use std::os::{fd::FromRawFd, unix::ffi::OsStrExt};
    let walk = || -> Result<std::fs::File, std::io::Error> {
        let mut directory = std::fs::File::open("/")?;
        for component in path.components() {
            match component {
                std::path::Component::RootDir => {}
                std::path::Component::Normal(name) => {
                    let c_name = std::ffi::CString::new(name.as_bytes()).map_err(|_| {
                        std::io::Error::new(std::io::ErrorKind::InvalidInput, "来源路径含空字符")
                    })?;
                    let flags = libc::O_RDONLY
                        | libc::O_CLOEXEC
                        | libc::O_NOFOLLOW
                        | libc::O_NONBLOCK
                        | libc::O_DIRECTORY;
                    // SAFETY: directory is an owned open fd, c_name is NUL-terminated.
                    let fd = unsafe {
                        libc::openat(
                            std::os::fd::AsRawFd::as_raw_fd(&directory),
                            c_name.as_ptr(),
                            flags,
                        )
                    };
                    if fd < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    directory = unsafe { std::fs::File::from_raw_fd(fd) };
                }
                _ => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "来源目录必须是规范绝对路径",
                    ));
                }
            }
        }
        Ok(directory)
    };
    match walk() {
        Ok(directory) => Ok(directory),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            // In macOS App Sandbox / TCC-restricted directories, ancestor directories
            // may not be readable even when the canonicalized leaf directory is granted.
            let c_path = std::ffi::CString::new(path.as_os_str().as_bytes())
                .map_err(|_| "来源路径含空字符")?;
            let flags = libc::O_RDONLY
                | libc::O_CLOEXEC
                | libc::O_NOFOLLOW
                | libc::O_NONBLOCK
                | libc::O_DIRECTORY;
            // SAFETY: c_path is a canonicalized NUL-terminated path; returned fd is owned below.
            let fd = unsafe { libc::open(c_path.as_ptr(), flags) };
            if fd < 0 {
                return Err(format!(
                    "读取包内来源失败：{}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(unsafe { std::fs::File::from_raw_fd(fd) })
        }
        Err(error) => Err(format!("读取包内来源失败：{error}")),
    }
}

#[cfg(any(unix, windows))]
fn validate_relative(path: &str) -> Result<(), String> {
    if path.is_empty()
        || path.len() > 1024
        || path.starts_with('@')
        || path.contains(['\\', ':', '?', '#', '%'])
        || path.chars().any(char::is_control)
        || path.split('/').count() > 32
        || path
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return Err("外部来源必须是包内相对路径".into());
    }
    Ok(())
}

#[cfg(unix)]
fn read_relative(directory: &std::fs::File, path: &str, maximum: u64) -> Result<Vec<u8>, String> {
    validate_relative(path)?;
    let mut current = directory.try_clone().map_err(|e| e.to_string())?;
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        current = open_at(&current, std::ffi::OsStr::new(part), parts.peek().is_some())?;
    }
    read_file(current, maximum)
}

#[cfg(not(target_arch = "wasm32"))]
fn read_file(file: std::fs::File, maximum: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > maximum {
        return Err("来源不是普通文件或超过读取预算".into());
    }
    let mut bytes = Vec::new();
    file.take(maximum.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > maximum {
        return Err("来源超过读取预算".into());
    }
    Ok(bytes)
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;

    #[test]
    fn package_capability_reads_only_bounded_regular_descendants() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("model.gltf"), b"{}").unwrap();
        std::fs::create_dir(directory.path().join("textures")).unwrap();
        std::fs::write(directory.path().join("textures/a.bin"), b"1234").unwrap();
        let mut source = GltfSource::read_native(&directory.path().join("model.gltf")).unwrap();
        for (path, maximum, accepted) in [
            ("textures/a.bin", 4, true),
            ("textures/a.bin", 3, false),
            ("../model.gltf", 100, false),
            ("/etc/passwd", 100, false),
            ("file:model.gltf", 100, false),
            ("textures/missing", 100, false),
            ("textures", 100, false),
            ("textures//a.bin", 100, false),
        ] {
            let result = pollster::block_on(source.dependencies.resolve(&DependencyRequest {
                path: path.into(),
                max_bytes: maximum,
            }));
            assert_eq!(result.is_ok(), accepted, "{path}: {result:?}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("a.bin", directory.path().join("textures/link.bin"))
                .unwrap();
            assert!(
                pollster::block_on(source.dependencies.resolve(&DependencyRequest {
                    path: "textures/link.bin".into(),
                    max_bytes: 100,
                }))
                .is_err()
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn opened_package_identity_survives_rename_and_rejects_special_files() {
        use std::os::unix::ffi::OsStrExt;
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("package");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("model.gltf"), b"{}").unwrap();
        std::fs::write(root.join("data.bin"), b"original").unwrap();
        let mut source = GltfSource::read_native(&root.join("model.gltf")).unwrap();
        let saved = directory.path().join("saved");
        std::fs::rename(&root, &saved).unwrap();
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("data.bin"), b"wrong source").unwrap();
        let bytes = pollster::block_on(source.dependencies.resolve(&DependencyRequest {
            path: "data.bin".into(),
            max_bytes: 100,
        }))
        .unwrap();
        assert_eq!(&*bytes, b"original");
        std::os::unix::fs::symlink(&root, saved.join("outside")).unwrap();
        assert!(
            pollster::block_on(source.dependencies.resolve(&DependencyRequest {
                path: "outside/data.bin".into(),
                max_bytes: 100,
            }))
            .is_err()
        );
        let fifo = saved.join("pipe.gltf");
        let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(GltfSource::read_native(&fifo).is_err());
        assert!(
            pollster::block_on(source.dependencies.resolve(&DependencyRequest {
                path: "pipe.gltf".into(),
                max_bytes: 100,
            }))
            .is_err()
        );
    }
}
