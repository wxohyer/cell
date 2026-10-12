//! A Windows package capability. Every child is opened relative to its parent handle.
use std::{
    ffi::{OsStr, c_void},
    fs::{File, OpenOptions},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
};

const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
const FILE_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_GENERIC_READ: u32 = 0x0012_0089;
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x0000_0020;
const OBJ_CASE_INSENSITIVE: u32 = 0x0000_0040;
const OBJ_DONT_REPARSE: u32 = 0x0000_1000;

// These repr(C) layouts match winternl.h. IO_STATUS_BLOCK's first member is the
// pointer-sized Status/Pointer union; both fields are written only by NtCreateFile.
#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *mut u16,
}
#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root_directory: *mut c_void,
    object_name: *const UnicodeString,
    attributes: u32,
    security_descriptor: *mut c_void,
    security_quality_of_service: *mut c_void,
}
#[repr(C)]
struct IoStatusBlock {
    status_or_pointer: usize,
    information: usize,
}
#[link(name = "ntdll")]
unsafe extern "system" {
    #[link_name = "NtCreateFile"]
    fn nt_create_file(
        file_handle: *mut *mut c_void,
        desired_access: u32,
        object_attributes: *const ObjectAttributes,
        io_status_block: *mut IoStatusBlock,
        allocation_size: *const i64,
        file_attributes: u32,
        share_access: u32,
        create_disposition: u32,
        create_options: u32,
        ea_buffer: *const c_void,
        ea_length: u32,
    ) -> i32;
    #[link_name = "RtlNtStatusToDosError"]
    fn nt_status_to_dos_error(status: i32) -> u32;
}

pub(crate) struct Directory {
    root: File,
}

fn check_entry(file: File, directory: bool) -> Result<File, String> {
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || if directory {
            !metadata.is_dir()
        } else {
            !metadata.is_file()
        }
    {
        return Err("来源不能是重解析点，且必须是普通文件或目录".into());
    }
    Ok(file)
}

fn open_at(parent: &File, name: &OsStr, directory: bool) -> Result<File, String> {
    let mut wide_name: Vec<u16> = name.encode_wide().collect();
    let length = wide_name
        .len()
        .checked_mul(2)
        .and_then(|n| u16::try_from(n).ok())
        .ok_or("来源路径组件过长")?;
    let name = UnicodeString {
        length,
        maximum_length: length,
        buffer: wide_name.as_mut_ptr(),
    };
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: parent.as_raw_handle(),
        object_name: &name,
        attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
        security_descriptor: std::ptr::null_mut(),
        security_quality_of_service: std::ptr::null_mut(),
    };
    let mut handle = std::ptr::null_mut();
    let mut io = IoStatusBlock {
        status_or_pointer: 0,
        information: 0,
    };
    // SAFETY: the parent, UTF-16 backing allocation and repr(C) inputs outlive this synchronous
    // call. The name is one validated component. FILE_OPEN never creates/writes a file;
    // OBJ_DONT_REPARSE refuses reparsing; FILE_OPEN_REPARSE_POINT opens the final component
    // itself for check_entry to reject if the filesystem returns a reparse-point handle.
    // Crucially, RootDirectory avoids re-resolving a string path through mutable ancestors.
    let status = unsafe {
        nt_create_file(
            &mut handle,
            FILE_GENERIC_READ,
            &attributes,
            &mut io,
            std::ptr::null(),
            0,
            FILE_SHARE_READ,
            1, // FILE_OPEN; deny write/delete sharing while a handle is held.
            FILE_OPEN_REPARSE_POINT
                | FILE_SYNCHRONOUS_IO_NONALERT
                | if directory { 1 } else { 0x40 }, // FILE_DIRECTORY_FILE / FILE_NON_DIRECTORY_FILE.
            std::ptr::null(),
            0,
        )
    };
    if status < 0 {
        // SAFETY: this function maps an NTSTATUS value and has no pointer arguments.
        let error = unsafe { nt_status_to_dos_error(status) };
        return Err(format!(
            "读取包内来源失败：{}",
            std::io::Error::from_raw_os_error(error as i32)
        ));
    }
    if handle.is_null() {
        return Err("读取包内来源未取得有效句柄".into());
    }
    // SAFETY: NtCreateFile succeeded and transferred this uniquely owned, synchronous handle.
    check_entry(unsafe { File::from_raw_handle(handle) }, directory)
}

pub(super) fn open_directory(path: &Path) -> Result<Directory, String> {
    if !path.is_absolute() {
        return Err("来源目录必须是规范绝对路径".into());
    }
    let mut prefix = PathBuf::new();
    let mut current = None;
    for component in path.components() {
        match component {
            Component::Prefix(value)
                if matches!(
                    value.kind(),
                    Prefix::Disk(_)
                        | Prefix::VerbatimDisk(_)
                        | Prefix::UNC(_, _)
                        | Prefix::VerbatimUNC(_, _)
                ) =>
            {
                prefix.push(value.as_os_str())
            }
            Component::RootDir => {
                prefix.push(component.as_os_str());
                let root = OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ)
                    .custom_flags(FILE_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
                    .open(&prefix)
                    .map_err(|e| format!("打开来源根目录失败：{e}"))?;
                current = Some(check_entry(root, true)?);
            }
            Component::Normal(name) => {
                let parent = current.as_ref().ok_or("来源目录缺少根目录")?;
                current = Some(open_at(parent, name, true)?);
            }
            _ => return Err("来源目录必须是规范磁盘或共享目录".into()),
        }
    }
    Ok(Directory {
        root: current.ok_or("来源目录缺少根目录")?,
    })
}

fn validate_relative(path: &str) -> Result<(), String> {
    super::validate_relative(path)?;
    for component in path.split('/') {
        let name = component
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        let device = matches!(
            name.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || name
            .strip_prefix("COM")
            .or_else(|| name.strip_prefix("LPT"))
            .is_some_and(|number| {
                matches!(
                    number,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
        if device
            || component.ends_with([' ', '.'])
            || component.contains(['<', '>', '"', '|', '*'])
        {
            return Err("外部来源不能使用 Windows 设备名或路径别名".into());
        }
    }
    Ok(())
}

pub(super) fn read_relative(
    directory: &Directory,
    path: &str,
    maximum: u64,
) -> Result<Vec<u8>, String> {
    validate_relative(path)?;
    let mut current = directory.root.try_clone().map_err(|e| e.to_string())?;
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        current = open_at(&current, OsStr::new(part), parts.peek().is_some())?;
    }
    super::read_file(current, maximum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gltf_source::GltfSource;
    use cell_3d_tools::{DependencyRequest, SourceResolver};

    #[test]
    fn package_paths_reject_devices_streams_absolute_and_parent_aliases() {
        for path in [
            "NUL",
            "nul.bin",
            "CON",
            "COM1.bin",
            "LPT9",
            "COM¹",
            "CONIN$",
            "CONOUT$",
            "data.bin:secret",
            "C:/outside.bin",
            "C:outside.bin",
            "\\\\.\\NUL",
            "\\\\server\\share\\outside.bin",
            "../outside.bin",
            "textures/../data.bin",
            "textures\\data.bin",
            "/outside.bin",
            "textures/./data.bin",
            "textures//data.bin",
            "textures /data.bin",
            "textures./data.bin",
            "data.bin.",
            "data.bin ",
        ] {
            assert!(validate_relative(path).is_err(), "{path}");
        }
        assert!(validate_relative("textures/albedo.bin").is_ok());
    }

    #[test]
    fn package_capability_pins_path_identity_until_release() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("package");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("model.gltf"), b"{}").unwrap();
        std::fs::write(root.join("data.bin"), b"original").unwrap();
        let mut source = GltfSource::read_native(&root.join("model.gltf")).unwrap();
        let saved = directory.path().join("saved");
        assert!(std::fs::rename(&root, &saved).is_err());
        let bytes = pollster::block_on(source.dependencies.resolve(&DependencyRequest {
            path: "data.bin".into(),
            max_bytes: 8,
        }))
        .unwrap();
        assert_eq!(&*bytes, b"original");
        drop(source);
        std::fs::rename(&root, &saved).unwrap();
    }

    #[test]
    fn package_capability_rejects_file_and_directory_reparse_points() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("package");
        let outside = directory.path().join("outside");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(root.join("model.gltf"), b"{}").unwrap();
        std::fs::write(outside.join("data.bin"), b"unauthorized").unwrap();
        std::os::windows::fs::symlink_file(outside.join("data.bin"), root.join("file.bin"))
            .unwrap();
        std::os::windows::fs::symlink_dir(&outside, root.join("directory")).unwrap();
        let mut source = GltfSource::read_native(&root.join("model.gltf")).unwrap();
        for path in ["file.bin", "directory/data.bin"] {
            assert!(
                pollster::block_on(source.dependencies.resolve(&DependencyRequest {
                    path: path.into(),
                    max_bytes: 100,
                }))
                .is_err(),
                "{path}"
            );
        }
    }
}
