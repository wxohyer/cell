use std::path::{Path, PathBuf};

use crate::{StorageError, StorageScheme, VirtualPath};

use super::{DesktopFsStorage, Mount};

const EXCLUSIVE_MOUNT: &str = "exclusive project mount on this filesystem";

/// An open directory identity with no advisory lock. Holding this token keeps
/// the source inode from being recycled while maintenance waits or reopens.
#[derive(Clone)]
pub struct DesktopProjectMountIdentity {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    _directory: std::sync::Arc<std::fs::File>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    device: u64,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    inode: u64,
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    _unsupported: (),
}

impl DesktopProjectMountIdentity {
    pub fn same_mount(&self, other: &Self) -> bool {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            self.device == other.device && self.inode == other.inode
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = other;
            false
        }
    }
}

/// Owns an exclusive project mount, including the storage handle used for
/// inspection. Ordinary project mounts cannot open while this handle lives.
/// The inspection handle is read-only. A scoped publisher borrows this
/// exclusive mount, and removal is relative to the locked directory FD.
pub struct DesktopExclusiveMount {
    root: PathBuf,
    storage: DesktopFsStorage,
    removal_parents: RemovalParents,
}

impl DesktopExclusiveMount {
    pub fn try_acquire(
        root: &Path,
        expected: &DesktopProjectMountIdentity,
    ) -> Result<Self, StorageError> {
        let root = root
            .canonicalize()
            .map_err(|error| StorageError::io("canonicalize exclusive mount", error))?;
        let lease = MountLease::try_acquire(&root, Some(expected))?
            .ok_or(StorageError::Unsupported(EXCLUSIVE_MOUNT))?;
        let storage = DesktopFsStorage::from_mounts(
            [(
                StorageScheme::Project,
                Mount {
                    root: root.clone(),
                    read_only: true,
                },
            )]
            .into(),
            Default::default(),
            Some(lease),
        )?;
        let mount = Self {
            root,
            storage,
            removal_parents: RemovalParents::default(),
        };
        mount.verify_current_root()?;
        Ok(mount)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn storage(&self) -> &DesktopFsStorage {
        &self.storage
    }

    /// Invoke an atomic publisher while this mount continuously holds its
    /// exclusive lock. The temporary writable view cannot outlive the call.
    pub fn with_writable_storage<T>(
        &self,
        publish: impl FnOnce(&DesktopFsStorage) -> T,
    ) -> Result<T, StorageError> {
        self.verify_current_root()?;
        let storage = DesktopFsStorage::from_mounts(
            [(
                StorageScheme::Project,
                Mount {
                    root: self.root.clone(),
                    read_only: false,
                },
            )]
            .into(),
            Default::default(),
            None,
        )?;
        let result = publish(&storage);
        self.verify_current_root()?;
        Ok(result)
    }

    pub fn verify_current_root(&self) -> Result<(), StorageError> {
        self.lease().verify_current_root(&self.root)
    }

    /// Atomically unlink one regular file, and accept an already absent path.
    /// Call `flush_removals` before releasing the exclusive mount to confirm
    /// the durable batch boundary.
    pub fn unlink_file(&mut self, path: &VirtualPath) -> Result<(), StorageError> {
        if path.scheme() != StorageScheme::Project || path.is_root() {
            return Err(StorageError::PathEscape(path.clone()));
        }
        self.verify_current_root()?;
        self.storage
            ._project_lease
            .as_ref()
            .expect("exclusive mount owns its root lease")
            .unlink_file(path, &mut self.removal_parents)?;
        self.verify_current_root()
    }

    /// Synchronize each touched directory through its original FD, even if an
    /// earlier directory sync failed. The attempted unlinks remain visible.
    pub fn flush_removals(&mut self) -> Result<(), StorageError> {
        self.removal_parents.flush()
    }

    fn lease(&self) -> &MountLease {
        self.storage
            ._project_lease
            .as_ref()
            .expect("exclusive mount owns its root lease")
    }
}

#[derive(Default)]
struct RemovalParents {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    directories: std::collections::BTreeMap<(u64, u64), std::fs::File>,
}

impl RemovalParents {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn retain(&mut self, directory: std::fs::File) -> Result<(), StorageError> {
        use std::os::unix::fs::MetadataExt;

        let identity = directory
            .metadata()
            .map_err(|error| StorageError::io("inspect removal parent", error))?;
        self.directories
            .entry((identity.dev(), identity.ino()))
            .or_insert(directory);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), StorageError> {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let mut failed = None;
            for directory in std::mem::take(&mut self.directories).into_values() {
                if let Err(error) = directory.sync_all() {
                    failed.get_or_insert(error);
                }
            }
            if let Some(error) = failed {
                return Err(StorageError::io("sync removed file parent", error));
            }
        }
        Ok(())
    }
}

pub(super) struct MountLease {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    root: std::fs::File,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    device: u64,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    inode: u64,
}

impl MountLease {
    pub(super) fn try_shared(root: &Path) -> Result<Option<Self>, StorageError> {
        Self::try_acquire(root, None)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
impl MountLease {
    fn try_acquire(
        _root: &Path,
        _expected: Option<&DesktopProjectMountIdentity>,
    ) -> Result<Option<Self>, StorageError> {
        Ok(None)
    }

    pub(super) fn identity(&self) -> Result<DesktopProjectMountIdentity, StorageError> {
        Err(StorageError::Unsupported(EXCLUSIVE_MOUNT))
    }

    pub(super) fn matches(&self, _identity: &DesktopProjectMountIdentity) -> bool {
        false
    }

    fn verify_current_root(&self, _root: &Path) -> Result<(), StorageError> {
        Err(StorageError::Unsupported(EXCLUSIVE_MOUNT))
    }

    fn unlink_file(
        &self,
        _path: &VirtualPath,
        _parents: &mut RemovalParents,
    ) -> Result<(), StorageError> {
        Err(StorageError::Unsupported(EXCLUSIVE_MOUNT))
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod posix {
    use std::ffi::{CStr, CString};
    use std::fs::{File, OpenOptions, TryLockError};
    use std::io;
    use std::mem::MaybeUninit;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    use std::path::Path;

    use super::{
        DesktopProjectMountIdentity, MountLease, RemovalParents, StorageError, StorageScheme,
        VirtualPath,
    };

    impl MountLease {
        pub(super) fn try_acquire(
            root_path: &Path,
            expected: Option<&DesktopProjectMountIdentity>,
        ) -> Result<Option<Self>, StorageError> {
            let root = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                .open(root_path)
                .map_err(|error| StorageError::io("open project mount directory", error))?;
            if !supports_directory_lock(&root)
                .map_err(|error| StorageError::io("inspect project mount filesystem", error))?
            {
                return Ok(None);
            }
            let identity = root
                .metadata()
                .map_err(|error| StorageError::io("inspect project mount handle", error))?;
            if expected.is_some_and(|expected| {
                expected.device != identity.dev() || expected.inode != identity.ino()
            }) {
                return Err(root_changed());
            }
            let result = if expected.is_some() {
                root.try_lock()
            } else {
                root.try_lock_shared()
            };
            match result {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => {
                    return Err(StorageError::MountBusy(StorageScheme::Project));
                }
                Err(TryLockError::Error(error)) => {
                    return Err(StorageError::io("lock project mount directory", error));
                }
            }
            let lease = Self {
                root,
                device: identity.dev(),
                inode: identity.ino(),
            };
            lease.verify_current_root(root_path)?;
            Ok(Some(lease))
        }

        pub(in crate::desktop) fn identity(
            &self,
        ) -> Result<DesktopProjectMountIdentity, StorageError> {
            // A duplicated FD would keep this lease's flock alive. Open a fresh
            // description of the same directory to hold its identity alone.
            let directory = openat(&self.root, c".", libc::O_DIRECTORY)
                .map_err(|error| StorageError::io("pin project mount identity", error))?;
            Ok(DesktopProjectMountIdentity {
                _directory: std::sync::Arc::new(directory),
                device: self.device,
                inode: self.inode,
            })
        }

        pub(in crate::desktop) fn matches(&self, identity: &DesktopProjectMountIdentity) -> bool {
            self.device == identity.device && self.inode == identity.inode
        }

        pub(super) fn verify_current_root(&self, root: &Path) -> Result<(), StorageError> {
            let named = root
                .symlink_metadata()
                .map_err(|error| StorageError::io("revalidate project mount path", error))?;
            // The open FD keeps this inode alive. A renamed or replaced root
            // can never redirect an unlink to the new pathname occupant.
            if !named.is_dir() || named.dev() != self.device || named.ino() != self.inode {
                return Err(root_changed());
            }
            Ok(())
        }

        pub(super) fn unlink_file(
            &self,
            path: &VirtualPath,
            parents: &mut RemovalParents,
        ) -> Result<(), StorageError> {
            let (ancestors, name) = path.path().rsplit_once('/').unwrap_or(("", path.path()));
            let mut parent = self
                .root
                .try_clone()
                .map_err(|error| StorageError::io("duplicate removal mount", error))?;
            for ancestor in ancestors.split('/').filter(|name| !name.is_empty()) {
                parent = match openat(&parent, &component(ancestor), libc::O_DIRECTORY) {
                    Ok(next) => next,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        return parents.retain(parent);
                    }
                    Err(error) => return Err(StorageError::io("open removal ancestor", error)),
                };
                if parent
                    .metadata()
                    .map_err(|error| StorageError::io("inspect removal ancestor", error))?
                    .dev()
                    != self.device
                {
                    return Err(StorageError::PathEscape(path.clone()));
                }
            }
            let name = component(name);
            let mut candidate = MaybeUninit::<libc::stat>::uninit();
            // SAFETY: parent and name are live. fstatat may initialize candidate.
            if unsafe {
                libc::fstatat(
                    parent.as_raw_fd(),
                    name.as_ptr(),
                    candidate.as_mut_ptr(),
                    libc::AT_SYMLINK_NOFOLLOW,
                )
            } != 0
            {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::NotFound {
                    return parents.retain(parent);
                }
                return Err(StorageError::io("inspect removal candidate", error));
            }
            // SAFETY: successful fstatat initialized candidate.
            let candidate = unsafe { candidate.assume_init() };
            if candidate.st_mode & libc::S_IFMT != libc::S_IFREG
                || candidate.st_dev as u64 != self.device
            {
                return Err(StorageError::PathEscape(path.clone()));
            }
            // SAFETY: parent is a live directory FD and name is a single,
            // NUL-terminated VirtualPath component. Flags forbid removing a directory.
            if unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), 0) } != 0 {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::NotFound {
                    return Err(StorageError::io("remove exclusively mounted file", error));
                }
            }
            parents.retain(parent)
        }
    }

    fn root_changed() -> StorageError {
        StorageError::PathEscape(VirtualPath::root(StorageScheme::Project))
    }

    fn component(name: &str) -> CString {
        CString::new(name).expect("VirtualPath forbids NUL bytes")
    }

    fn openat(parent: &File, name: &CStr, flags: libc::c_int) -> io::Result<File> {
        // SAFETY: parent and name are live. O_CREAT is absent, and a successful
        // POSIX openat gives this call a new owned FD.
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                name.as_ptr(),
                flags | libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    fn supports_directory_lock(root: &File) -> io::Result<bool> {
        let mut status = MaybeUninit::<libc::statfs>::uninit();
        // SAFETY: root is a live open FD and status points to writable storage.
        if unsafe { libc::fstatfs(root.as_raw_fd(), status.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: successful fstatfs initialized status.
        let status = unsafe { status.assume_init() };
        #[cfg(target_os = "macos")]
        {
            // SAFETY: the kernel f_fstypename field is a NUL-terminated name.
            let name = unsafe { CStr::from_ptr(status.f_fstypename.as_ptr()) }.to_bytes();
            Ok(status.f_flags & libc::MNT_LOCAL as u32 != 0 && matches!(name, b"apfs" | b"hfs"))
        }
        #[cfg(target_os = "linux")]
        {
            // ext, XFS, Btrfs and tmpfs have local inode flock semantics.
            Ok(matches!(
                status.f_type as u32,
                0xEF53 | 0x58465342 | 0x9123683E | 0x01021994
            ))
        }
    }
}

/// An advisory lock on a regular record in the same pinned Native mount.
/// The owner of the upper-level generation protocol controls record lifetime.
pub struct DesktopRecordLease {
    _file: std::fs::File,
}

impl DesktopFsStorage {
    pub fn try_lock_project_record(
        &self,
        path: &VirtualPath,
        exclusive: bool,
    ) -> Result<Option<DesktopRecordLease>, StorageError> {
        use std::fs::TryLockError;
        if path.scheme() != StorageScheme::Project || path.is_root() {
            return Err(StorageError::PathEscape(path.clone()));
        }
        let mount = self
            ._project_lease
            .as_ref()
            .ok_or(StorageError::Unsupported(EXCLUSIVE_MOUNT))?;
        let root = &self.mount(path)?.root;
        mount.verify_current_root(root)?;
        let native = self.resolve_existing(path)?;
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW);
        }
        let file = options
            .open(&native)
            .map_err(|e| super::map_not_found(path, "open generation record", e))?;
        if !file
            .metadata()
            .map_err(|e| StorageError::io("inspect generation record", e))?
            .is_file()
        {
            return Err(StorageError::PathEscape(path.clone()));
        }
        let lock = if exclusive {
            file.try_lock()
        } else {
            file.try_lock_shared()
        };
        match lock {
            Ok(()) => {
                mount.verify_current_root(root)?;
                Ok(Some(DesktopRecordLease { _file: file }))
            }
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(StorageError::io("lock generation record", e)),
        }
    }

    /// Remove a bounded batch of regular files relative to the pinned root FD
    /// and synchronize the affected parent directories. The caller is responsible
    /// for authorization, liveness and exclusion of all relevant readers.
    pub fn unlink_project_records(&self, paths: &[VirtualPath]) -> Result<(), StorageError> {
        let mount = self
            ._project_lease
            .as_ref()
            .ok_or(StorageError::Unsupported(EXCLUSIVE_MOUNT))?;
        let mut parents = RemovalParents::default();
        let removal = (|| {
            for path in paths {
                if path.scheme() != StorageScheme::Project || path.is_root() {
                    return Err(StorageError::PathEscape(path.clone()));
                }
                let root = &self.ensure_writable(path)?.root;
                mount.verify_current_root(root)?;
                mount.unlink_file(path, &mut parents)?;
            }
            Ok(())
        })();
        let synced = parents.flush();
        removal.and(synced)
    }
}
