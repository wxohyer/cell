//! Native automation source acquisition, independent of Project author storage.
use super::super::protocol::BridgeError;
use std::{
    fs::File,
    io::Read,
    path::{Component, Path},
};
const MAX_BYTES: u64 = 16 * 1024 * 1024;
fn invalid(message: impl Into<String>) -> BridgeError {
    BridgeError::new("invalid_input", message)
}
fn open_at(parent: &File, name: &std::ffi::OsStr, directory: bool) -> Result<File, BridgeError> {
    use std::os::{
        fd::{AsRawFd, FromRawFd},
        unix::ffi::OsStrExt,
    };
    let name =
        std::ffi::CString::new(name.as_bytes()).map_err(|_| invalid("source contains NUL"))?;
    let flags = libc::O_RDONLY
        | libc::O_CLOEXEC
        | libc::O_NOFOLLOW
        | libc::O_NONBLOCK
        | if directory { libc::O_DIRECTORY } else { 0 };
    // SAFETY: parent owns a valid directory fd, name is NUL-terminated, and a successful
    // returned fd is transferred exactly once into an owned File below.
    let fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        return Err(invalid(
            "function package source is unavailable or not a regular no-symlink path",
        ));
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}
pub(super) fn read_native(path: &str) -> Result<Vec<u8>, BridgeError> {
    read_bounded(path, MAX_BYTES)
}
pub(super) fn read_resource_package(path: &str) -> Result<Vec<u8>, BridgeError> {
    read_bounded(path, cell_project::RESOURCE_PACKAGE_MAX_BYTES)
}
fn read_bounded(path: &str, maximum: u64) -> Result<Vec<u8>, BridgeError> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err(invalid("source requires an absolute path"));
    }
    let mut current = File::open("/").map_err(|_| invalid("source root unavailable"))?;
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        match part {
            Component::RootDir => {}
            Component::Normal(name) => current = open_at(&current, name, parts.peek().is_some())?,
            _ => return Err(invalid("source requires normalized absolute path")),
        }
    }
    read_fd(current, maximum)
}
fn read_fd(mut file: File, maximum: u64) -> Result<Vec<u8>, BridgeError> {
    let metadata = file
        .metadata()
        .map_err(|_| invalid("source metadata unavailable"))?;
    if !metadata.is_file() {
        return Err(invalid("function package source must be a regular file"));
    }
    if metadata.len() == 0 || metadata.len() > maximum {
        return Err(BridgeError::new(
            "budget_exceeded",
            "import source exceeds its declared byte budget",
        ));
    }
    let expected = metadata.len() as usize;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(expected)
        .map_err(|_| BridgeError::new("budget_exceeded", "function source allocation rejected"))?;
    let mut chunk = [0u8; 64 * 1024];
    loop {
        let limit = chunk.len().min(expected.saturating_sub(bytes.len()) + 1);
        let read = file
            .read(&mut chunk[..limit])
            .map_err(|_| invalid("function source read failed"))?;
        if read == 0 {
            break;
        }
        if bytes.len() + read > expected {
            return Err(invalid("function source grew while reading"));
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
    if bytes.len() != expected {
        return Err(invalid("function source truncated while reading"));
    }
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_fd_budget_and_symlink_guards_precede_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.cellfn");
        std::fs::write(&path, b"archive").unwrap();
        // /tmp may itself be a symlink on macOS; the caller's source path must be normalized.
        let path = path.canonicalize().unwrap();
        assert_eq!(read_native(path.to_str().unwrap()).unwrap(), b"archive");
        let alias = path.with_file_name("alias.cellfn");
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        assert!(read_native(alias.to_str().unwrap()).is_err());
        let fifo = path.with_file_name("pipe.cellfn");
        use std::os::unix::ffi::OsStrExt;
        let raw = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: this test-owned NUL-terminated path remains live for the syscall.
        assert_eq!(unsafe { libc::mkfifo(raw.as_ptr(), 0o600) }, 0);
        assert!(
            read_native(fifo.to_str().unwrap()).is_err(),
            "NONBLOCK must prevent waiting for a FIFO writer"
        );
        assert!(read_native("relative.cellfn").is_err());
        assert!(read_native(path.parent().unwrap().to_str().unwrap()).is_err());
        File::create(&path).unwrap().set_len(MAX_BYTES + 1).unwrap();
        assert_eq!(
            read_native(path.to_str().unwrap()).unwrap_err().code,
            "budget_exceeded"
        );
    }
}
