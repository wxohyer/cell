use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use crate::{
    ByteRange, OperationContext, Storage, StorageCapabilities, StorageError, StorageLimits,
    StorageMetadata, StorageScheme, VirtualPath,
};

const TEMPORARY_CREATE_ATTEMPTS: usize = 16;
static PROCESS_NONCE: OnceLock<Result<u64, String>> = OnceLock::new();
static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(1);
static TRACE_PROJECT_READS: OnceLock<bool> = OnceLock::new();

// Record admitted spans before file I/O, including an attempt that later fails.
// A mixed segment can then be audited by byte range without teaching Storage
// what a document or a page is. No trace of user/cache/temp mounts is emitted.
fn trace_project_read(path: &VirtualPath, offset: u64, length: u64) {
    if path.scheme() == StorageScheme::Project
        && *TRACE_PROJECT_READS.get_or_init(|| {
            std::env::var_os("CELL_TRACE_PROJECT_READS").as_deref() == Some("1".as_ref())
        })
    {
        let _ = writeln!(
            std::io::stderr().lock(),
            "CELL_PROJECT_READ\t{offset}\t{length}\t{}",
            path.path().as_bytes().escape_ascii()
        );
    }
}

#[path = "desktop_mount_lease.rs"]
mod mount_lease;
use mount_lease::MountLease;
pub use mount_lease::{DesktopExclusiveMount, DesktopProjectMountIdentity, DesktopRecordLease};

#[derive(Clone, Debug)]
struct Mount {
    root: PathBuf,
    read_only: bool,
}

#[derive(Default)]
pub struct DesktopFsStorageBuilder {
    mounts: BTreeMap<StorageScheme, (PathBuf, bool)>,
    limits: StorageLimits,
}

impl DesktopFsStorageBuilder {
    pub fn mount(mut self, scheme: StorageScheme, root: impl Into<PathBuf>) -> Self {
        self.mounts.insert(scheme, (root.into(), false));
        self
    }

    pub fn mount_read_only(mut self, scheme: StorageScheme, root: impl Into<PathBuf>) -> Self {
        self.mounts.insert(scheme, (root.into(), true));
        self
    }

    pub fn with_limits(mut self, limits: StorageLimits) -> Self {
        self.limits = limits;
        self
    }

    pub fn build(self) -> Result<DesktopFsStorage, StorageError> {
        let mut mounts = BTreeMap::new();
        for (scheme, (root, read_only)) in self.mounts {
            if !read_only {
                fs::create_dir_all(&root)
                    .map_err(|error| StorageError::io("create mount", error))?;
            }
            let root = root
                .canonicalize()
                .map_err(|error| StorageError::io("canonicalize mount", error))?;
            if !root.is_dir() {
                return Err(StorageError::NotDirectory(VirtualPath::root(scheme)));
            }
            mounts.insert(scheme, Mount { root, read_only });
        }
        let project_lease = match mounts.get(&StorageScheme::Project) {
            Some(mount) => MountLease::try_shared(&mount.root)?,
            None => None,
        };
        DesktopFsStorage::from_mounts(mounts, self.limits, project_lease)
    }
}

pub struct DesktopFsStorage {
    mounts: BTreeMap<StorageScheme, Mount>,
    limits: StorageLimits,
    process_nonce: u64,
    fail_next_replace: AtomicBool,
    _project_lease: Option<MountLease>,
}

impl DesktopFsStorage {
    pub fn builder() -> DesktopFsStorageBuilder {
        DesktopFsStorageBuilder::default()
    }

    /// Pin the identity of this project mount without sharing its active lock.
    pub fn project_mount_identity(
        &self,
    ) -> Result<Option<DesktopProjectMountIdentity>, StorageError> {
        self._project_lease
            .as_ref()
            .map(MountLease::identity)
            .transpose()
    }

    pub fn same_project_mount(&self, identity: &DesktopProjectMountIdentity) -> bool {
        self._project_lease
            .as_ref()
            .is_some_and(|lease| lease.matches(identity))
    }

    fn from_mounts(
        mounts: BTreeMap<StorageScheme, Mount>,
        limits: StorageLimits,
        project_lease: Option<MountLease>,
    ) -> Result<Self, StorageError> {
        Ok(Self {
            mounts,
            limits,
            process_nonce: process_nonce()?,
            fail_next_replace: AtomicBool::new(false),
            _project_lease: project_lease,
        })
    }

    pub fn inject_next_replace_failure(&self) {
        self.fail_next_replace.store(true, Ordering::Release);
    }

    fn mount(&self, path: &VirtualPath) -> Result<&Mount, StorageError> {
        self.mounts
            .get(&path.scheme())
            .ok_or_else(|| StorageError::Unmounted(path.scheme().to_string()))
    }

    pub fn list_bounded(
        &self,
        directory: &VirtualPath,
        max_entries: usize,
    ) -> Result<Vec<StorageMetadata>, StorageError> {
        let mount = self.mount(directory)?;
        let native = self.resolve_existing(directory)?;
        if !native.is_dir() {
            return Err(StorageError::NotDirectory(directory.clone()));
        }
        let mut entries = Vec::new();
        for entry in fs::read_dir(&native).map_err(|error| StorageError::io("list", error))? {
            if entries.len() == max_entries {
                return Err(StorageError::BudgetExceeded {
                    requested: max_entries as u64 + 1,
                    budget: max_entries as u64,
                });
            }
            let entry = entry.map_err(|error| StorageError::io("list entry", error))?;
            let entry_path = entry.path();
            // Ancestors up to `native` were already validated by `resolve_existing(directory)`.
            // Inspect only the direct child with a single `symlink_metadata` call instead of
            // re-walking the entire path from `mount.root` twice per entry.
            let metadata = fs::symlink_metadata(&entry_path)
                .map_err(|error| map_not_found(directory, "list metadata", error))?;
            if metadata.file_type().is_symlink() {
                return Err(StorageError::PathEscape(directory.clone()));
            }
            let path = self.path_from_native(directory.scheme(), &mount.root, &entry_path)?;
            entries.push(StorageMetadata {
                path,
                len: if metadata.is_file() {
                    metadata.len()
                } else {
                    0
                },
                is_directory: metadata.is_dir(),
                read_only: mount.read_only,
            });
        }
        entries.sort_by(|left, right| left.path.cmp(&right.path));
        Ok(entries)
    }

    fn resolve_existing(&self, path: &VirtualPath) -> Result<PathBuf, StorageError> {
        let mount = self.mount(path)?;
        let resolved = join_virtual(&mount.root, path);
        reject_symlink_components(&mount.root, &resolved, path, true)?;
        Ok(resolved)
    }

    fn resolve_write(&self, path: &VirtualPath) -> Result<PathBuf, StorageError> {
        let mount = self.ensure_writable(path)?;
        if path.is_root() {
            return Err(StorageError::IsDirectory(path.clone()));
        }
        let resolved = join_virtual(&mount.root, path);
        let parent = resolved
            .parent()
            .ok_or_else(|| StorageError::PathEscape(path.clone()))?;
        let (parent_meta, parent_complete) =
            inspect_path_components_with_status(&mount.root, parent, path, false)?;
        let parent_ready = parent_complete
            && (parent == mount.root || parent_meta.as_ref().is_some_and(fs::Metadata::is_dir));
        if !parent_ready {
            fs::create_dir_all(parent)
                .map_err(|error| StorageError::io("create parent directories", error))?;
            reject_symlink_components(&mount.root, parent, path, true)?;
        }
        // `parent` is verified symlink-free; inspect only the leaf entry once.
        match fs::symlink_metadata(&resolved) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(StorageError::PathEscape(path.clone()));
            }
            Ok(metadata) if metadata.is_dir() => {
                return Err(StorageError::IsDirectory(path.clone()));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(StorageError::io("inspect path", error)),
        }
        Ok(resolved)
    }

    fn ensure_writable(&self, path: &VirtualPath) -> Result<&Mount, StorageError> {
        let mount = self.mount(path)?;
        if mount.read_only {
            return Err(StorageError::ReadOnly(path.clone()));
        }
        Ok(mount)
    }

    fn check_size(&self, requested: u64) -> Result<(), StorageError> {
        if requested > self.limits.max_file_size {
            return Err(StorageError::SizeLimitExceeded {
                requested,
                limit: self.limits.max_file_size,
            });
        }
        Ok(())
    }

    fn path_from_native(
        &self,
        scheme: StorageScheme,
        root: &Path,
        path: &Path,
    ) -> Result<VirtualPath, StorageError> {
        let relative = path
            .strip_prefix(root)
            .map_err(|_| StorageError::PathEscape(VirtualPath::root(scheme)))?;
        let components = relative
            .components()
            .map(|component| {
                component
                    .as_os_str()
                    .to_str()
                    .ok_or_else(|| StorageError::InvalidPath("non-UTF-8 desktop path".to_owned()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        VirtualPath::new(scheme, components.join("/"))
    }

    fn next_temporary_path(&self, parent: &Path) -> PathBuf {
        let sequence = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
        parent.join(format!(
            ".cell-tmp-{}-{:016x}-{sequence}",
            std::process::id(),
            self.process_nonce
        ))
    }

    fn create_temporary_file(&self, parent: &Path) -> Result<(PathBuf, File), StorageError> {
        for _ in 0..TEMPORARY_CREATE_ATTEMPTS {
            let temporary = self.next_temporary_path(parent);
            match OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temporary)
            {
                Ok(file) => return Ok((temporary, file)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(StorageError::io("create temporary file", error));
                }
            }
        }
        Err(StorageError::Io {
            operation: "create temporary file",
            message: format!(
                "could not allocate a unique name after {TEMPORARY_CREATE_ATTEMPTS} attempts"
            ),
        })
    }
}

fn open_with_metadata(
    native: &Path,
    path: &VirtualPath,
) -> Result<(File, fs::Metadata), StorageError> {
    let file = File::open(native).map_err(|error| {
        // Windows 打开目录会直接失败；普通整读与条件整读保留同一错误映射。
        if native.is_dir() {
            StorageError::IsDirectory(path.clone())
        } else {
            map_not_found(path, "open", error)
        }
    })?;
    let metadata = file
        .metadata()
        .map_err(|error| StorageError::io("metadata", error))?;
    Ok((file, metadata))
}

// 按已打开 FD 的声明长度准入并固定分配，再检查 EOF；文件增长不能触发 Vec 扩容。
fn read_sized(
    file: &mut File,
    path: &VirtualPath,
    size: u64,
    context: &OperationContext,
) -> Result<Vec<u8>, StorageError> {
    context.check(size)?;
    let len = usize::try_from(size).map_err(|_| StorageError::SizeLimitExceeded {
        requested: size,
        limit: usize::MAX as u64,
    })?;
    let mut bytes = vec![0; len];
    trace_project_read(path, 0, size);
    file.read_exact(&mut bytes)
        .map_err(|error| StorageError::io("read", error))?;
    if file
        .read(&mut [0_u8; 1])
        .map_err(|error| StorageError::io("read", error))?
        != 0
    {
        context.check(size.saturating_add(1))?;
        return Err(StorageError::Io {
            operation: "read",
            message: "file grew during read".to_owned(),
        });
    }
    context.check(size)?;
    Ok(bytes)
}

impl Storage for DesktopFsStorage {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        let mount = self
            .mounts
            .get(&scheme)
            .ok_or_else(|| StorageError::Unmounted(scheme.to_string()))?;
        Ok(StorageCapabilities {
            read_only: mount.read_only,
            range_read: true,
            atomic_replace: true,
            atomic_batch: false,
            durable_flush: cfg!(unix),
            change_observation: false,
        })
    }

    fn read(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        context.check(0)?;
        let native = self.resolve_existing(path)?;
        let (mut file, metadata) = open_with_metadata(&native, path)?;
        if metadata.is_dir() {
            return Err(StorageError::IsDirectory(path.clone()));
        }
        self.check_size(metadata.len())?;
        read_sized(&mut file, path, metadata.len(), context)
    }

    fn read_if_length_matches(
        &self,
        path: &VirtualPath,
        expected_length: u64,
        context: &OperationContext,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        let mount = self.mount(path)?;
        let native = join_virtual(&mount.root, path);
        // 路径检查已取得末端 metadata，直接复用；挂载根没有末端组件时单独查询。
        let observed = match inspect_path_components(&mount.root, &native, path, true)? {
            Some(metadata) => metadata,
            None => {
                fs::metadata(&native).map_err(|error| map_not_found(path, "metadata", error))?
            }
        };
        // 先拒绝目录和 FIFO 等特殊文件，避免把它们作为普通字节文件打开。
        if !observed.is_file() || observed.len() != expected_length {
            return Ok(None);
        }
        context.check(0)?;
        #[cfg(test)]
        conditional_read_tests::after_path_metadata(&native);
        let (mut file, metadata) = open_with_metadata(&native, path)?;
        // 路径可能在 open 前被替换，须按同一 FD 的类型与长度重新决定是否读取。
        if !metadata.is_file() || metadata.len() != expected_length {
            return Ok(None);
        }
        self.check_size(metadata.len())?;
        #[cfg(test)]
        conditional_read_tests::after_file_metadata(&native);
        read_sized(&mut file, path, expected_length, context).map(Some)
    }

    fn read_range(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        context.check(range.length)?;
        self.check_size(range.length)?;
        let native = self.resolve_existing(path)?;
        let mut file = File::open(&native).map_err(|error| map_not_found(path, "open", error))?;
        let size = file
            .metadata()
            .map_err(|error| StorageError::io("metadata", error))?
            .len();
        let end =
            range
                .offset
                .checked_add(range.length)
                .ok_or_else(|| StorageError::InvalidRange {
                    path: path.clone(),
                    offset: range.offset,
                    length: range.length,
                    size,
                })?;
        if end > size {
            return Err(StorageError::InvalidRange {
                path: path.clone(),
                offset: range.offset,
                length: range.length,
                size,
            });
        }
        let length =
            usize::try_from(range.length).map_err(|_| StorageError::SizeLimitExceeded {
                requested: range.length,
                limit: usize::MAX as u64,
            })?;
        let mut bytes = vec![0; length];
        file.seek(SeekFrom::Start(range.offset))
            .map_err(|error| StorageError::io("seek", error))?;
        trace_project_read(path, range.offset, range.length);
        file.read_exact(&mut bytes)
            .map_err(|error| StorageError::io("read range", error))?;
        Ok(bytes)
    }

    fn write_atomic(
        &self,
        path: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.check_size(bytes.len() as u64)?;
        context.check(bytes.len() as u64)?;
        let destination = self.resolve_write(path)?;
        let parent = destination
            .parent()
            .expect("validated storage destination has a parent");
        let (temporary, mut file) = self.create_temporary_file(parent)?;
        let result = (|| {
            for chunk in bytes.chunks(64 * 1024) {
                context.check(bytes.len() as u64)?;
                file.write_all(chunk)
                    .map_err(|error| StorageError::io("write temporary file", error))?;
            }
            file.sync_all()
                .map_err(|error| StorageError::io("flush temporary file", error))?;
            drop(file);
            if self.fail_next_replace.swap(false, Ordering::AcqRel) {
                return Err(StorageError::InjectedFailure("desktop atomic replace"));
            }
            fs::rename(&temporary, &destination)
                .map_err(|error| StorageError::io("atomic replace", error))?;
            // Every ancestor entry must be durable too: create_dir_all may
            // have introduced several levels, or a prior sync may have failed
            // after making a directory visible. Reconfirm this path on retry.
            sync_directory_ancestors(parent, &self.mount(path)?.root, sync_directory)
                .map_err(|error| StorageError::io("flush parent directory", error))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    fn metadata(&self, path: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        let mount = self.mount(path)?;
        let native = self.resolve_existing(path)?;
        let metadata =
            fs::metadata(native).map_err(|error| map_not_found(path, "metadata", error))?;
        Ok(StorageMetadata {
            path: path.clone(),
            len: if metadata.is_file() {
                metadata.len()
            } else {
                0
            },
            is_directory: metadata.is_dir(),
            read_only: mount.read_only,
        })
    }

    fn list(&self, directory: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.list_bounded(directory, usize::MAX)
    }

    fn copy(
        &self,
        source: &VirtualPath,
        destination: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        let bytes = self.read(source, context)?;
        self.write_atomic(destination, &bytes, context)
    }

    fn move_path(
        &self,
        source: &VirtualPath,
        destination: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        let source_mount = self.ensure_writable(source)?;
        let destination_mount = self.ensure_writable(destination)?;
        context.check(0)?;
        let src_native = self.resolve_existing(source)?;
        let src_meta = fs::metadata(&src_native)
            .map_err(|error| map_not_found(source, "metadata", error))?;
        if src_meta.is_dir() {
            return Err(StorageError::IsDirectory(source.clone()));
        }
        let len = src_meta.len();
        self.check_size(len)?;
        context.check(len)?;
        if source == destination {
            // Source existence, type, size limit, cancellation, and budget are validated
            // without reading the entire payload into memory.
            return Ok(());
        }
        if source.scheme() == destination.scheme() {
            let dst_native = self.resolve_write(destination)?;
            if self.fail_next_replace.swap(false, Ordering::AcqRel) {
                return Err(StorageError::InjectedFailure("desktop atomic replace"));
            }
            match fs::rename(&src_native, &dst_native) {
                Ok(()) => {
                    let dst_parent = dst_native
                        .parent()
                        .expect("validated storage destination has a parent");
                    sync_directory_ancestors(dst_parent, &destination_mount.root, sync_directory)
                        .map_err(|error| StorageError::io("flush destination directory", error))?;
                    if let Some(src_parent) = src_native.parent()
                        && src_parent != dst_parent
                    {
                        sync_directory_ancestors(src_parent, &source_mount.root, sync_directory)
                            .map_err(|error| StorageError::io("flush source directory", error))?;
                    }
                    return Ok(());
                }
                Err(error) if is_cross_device_link(&error) => {
                    // Fall through to copy + remove across filesystems.
                }
                Err(error) => return Err(StorageError::io("move path", error)),
            }
        }
        self.copy(source, destination, context)?;
        self.remove(source)
    }

    fn remove(&self, path: &VirtualPath) -> Result<(), StorageError> {
        self.ensure_writable(path)?;
        let native = self.resolve_existing(path)?;
        if native.is_dir() {
            return Err(StorageError::IsDirectory(path.clone()));
        }
        remove_file_with_parent_sync(&native, sync_directory)
    }

    fn flush(&self, scheme: StorageScheme) -> Result<(), StorageError> {
        let mount = self
            .mounts
            .get(&scheme)
            .ok_or_else(|| StorageError::Unmounted(scheme.to_string()))?;
        sync_directory(&mount.root).map_err(|error| StorageError::io("flush mount", error))
    }

    fn flush_parent(&self, path: &VirtualPath) -> Result<(), StorageError> {
        let mount = self.mount(path)?;
        if path.is_root() {
            return Err(StorageError::IsDirectory(path.clone()));
        }
        let native = join_virtual(&mount.root, path);
        // The entry itself may be absent. Every parent must already exist and
        // remain within the original no-symlink mount boundary.
        reject_symlink_components(&mount.root, &native, path, false)?;
        let parent = native
            .parent()
            .ok_or_else(|| StorageError::PathEscape(path.clone()))?;
        reject_symlink_components(&mount.root, parent, path, true)?;
        sync_directory_ancestors(parent, &mount.root, sync_directory)
            .map_err(|error| StorageError::io("flush path parent", error))
    }
}

fn sync_directory_ancestors(
    directory: &Path,
    mount_root: &Path,
    mut sync: impl FnMut(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    if !directory.starts_with(mount_root) {
        return Err(std::io::Error::other(
            "directory is outside its storage mount",
        ));
    }
    let mut current = directory;
    loop {
        sync(current)?;
        if current == mount_root {
            return Ok(());
        }
        current = current
            .parent()
            .ok_or_else(|| std::io::Error::other("storage mount ancestor missing"))?;
    }
}

fn remove_file_with_parent_sync(
    native: &Path,
    sync_parent: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<(), StorageError> {
    fs::remove_file(native).map_err(|error| StorageError::io("remove", error))?;
    if let Some(parent) = native.parent() {
        sync_parent(parent).map_err(|error| StorageError::io("sync removed file parent", error))?;
    }
    Ok(())
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> std::io::Result<()> {
    File::open(path)?.sync_all()
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) -> std::io::Result<()> {
    // File data is flushed before replacement. std does not provide a portable
    // directory flush on Windows; opening a directory as a file fails there.
    Ok(())
}

fn process_nonce() -> Result<u64, StorageError> {
    match PROCESS_NONCE.get_or_init(|| getrandom::u64().map_err(|error| error.to_string())) {
        Ok(nonce) => Ok(*nonce),
        Err(message) => Err(StorageError::Io {
            operation: "generate temporary file nonce",
            message: message.clone(),
        }),
    }
}

fn join_virtual(root: &Path, path: &VirtualPath) -> PathBuf {
    let mut native = root.to_owned();
    for segment in path.segments() {
        native.push(segment);
    }
    native
}

fn reject_symlink_components(
    root: &Path,
    target: &Path,
    virtual_path: &VirtualPath,
    require_all: bool,
) -> Result<(), StorageError> {
    inspect_path_components(root, target, virtual_path, require_all).map(|_| ())
}

fn is_cross_device_link(error: &std::io::Error) -> bool {
    #[cfg(unix)]
    {
        error.raw_os_error() == Some(libc::EXDEV)
    }
    #[cfg(not(unix))]
    {
        let _ = error;
        false
    }
}

fn inspect_path_components(
    root: &Path,
    target: &Path,
    virtual_path: &VirtualPath,
    require_all: bool,
) -> Result<Option<fs::Metadata>, StorageError> {
    inspect_path_components_with_status(root, target, virtual_path, require_all)
        .map(|(metadata, _)| metadata)
}

fn inspect_path_components_with_status(
    root: &Path,
    target: &Path,
    virtual_path: &VirtualPath,
    require_all: bool,
) -> Result<(Option<fs::Metadata>, bool), StorageError> {
    #[cfg(test)]
    conditional_read_tests::record_path_inspection();
    let relative = target
        .strip_prefix(root)
        .map_err(|_| StorageError::PathEscape(virtual_path.clone()))?;
    let mut current = root.to_owned();
    let mut last = None;
    let mut all_existed = true;
    for component in relative.components() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(StorageError::PathEscape(virtual_path.clone()));
            }
            Ok(metadata) => last = Some(metadata),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !require_all => {
                all_existed = false;
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(StorageError::NotFound(virtual_path.clone()));
            }
            Err(error) => return Err(StorageError::io("inspect path", error)),
        }
    }
    Ok((last, all_existed))
}

#[cfg(test)]
#[path = "desktop_conditional_read_tests.rs"]
mod conditional_read_tests;

fn map_not_found(
    path: &VirtualPath,
    operation: &'static str,
    error: std::io::Error,
) -> StorageError {
    if error.kind() == std::io::ErrorKind::NotFound {
        StorageError::NotFound(path.clone())
    } else {
        StorageError::io(operation, error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(value: &str) -> VirtualPath {
        value.parse().unwrap()
    }

    #[test]
    fn write_directory_chain_sync_reconfirms_every_ancestor_after_an_uncertain_failure() {
        let directory = tempfile::tempdir().unwrap();
        let parent = directory.path().join("migration/attempts/command");
        fs::create_dir_all(&parent).unwrap();
        let expected = vec![
            parent.clone(),
            directory.path().join("migration/attempts"),
            directory.path().join("migration"),
            directory.path().to_path_buf(),
        ];
        let mut visited = Vec::new();
        assert!(
            sync_directory_ancestors(&parent, directory.path(), |actual| {
                visited.push(actual.to_path_buf());
                if visited.len() == 2 {
                    Err(std::io::Error::other("injected ancestor sync failure"))
                } else {
                    Ok(())
                }
            })
            .is_err()
        );
        assert_eq!(visited, expected[..2]);
        visited.clear();
        sync_directory_ancestors(&parent, directory.path(), |actual| {
            visited.push(actual.to_path_buf());
            sync_directory(actual)
        })
        .unwrap();
        assert_eq!(
            visited, expected,
            "already visible directories cannot skip retry confirmation"
        );
        assert!(
            sync_directory_ancestors(directory.path(), &parent, |_| {
                panic!("an unrelated mount must be rejected before sync")
            })
            .is_err()
        );
    }

    #[test]
    fn nested_remove_syncs_its_actual_parent_and_reports_uncertain_sync_failure() {
        let directory = tempfile::tempdir().unwrap();
        let parent = directory.path().join("nested/journal");
        fs::create_dir_all(&parent).unwrap();
        let file = parent.join("receipt.json");
        fs::write(&file, b"receipt").unwrap();
        let error = remove_file_with_parent_sync(&file, |actual| {
            assert_eq!(actual, parent);
            assert!(
                !file.exists(),
                "unlink precedes its directory durability boundary"
            );
            Err(std::io::Error::other("injected parent sync failure"))
        })
        .unwrap_err();
        assert!(matches!(
            error,
            StorageError::Io {
                operation: "sync removed file parent",
                ..
            }
        ));
        assert!(
            !file.exists(),
            "an uncertain remove must never recreate the file"
        );
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        let absent = path("project://nested/journal/receipt.json");
        storage.flush_parent(&absent).unwrap();
        assert!(!file.exists(), "parent confirmation must preserve absence");
        assert!(
            storage
                .list(&path("project://nested/journal"))
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            storage.flush_parent(&path("project://")),
            Err(StorageError::IsDirectory(_))
        ));
        assert!(matches!(
            storage.flush_parent(&path("project://missing/receipt.json")),
            Err(StorageError::NotFound(_))
        ));
        fs::write(&file, b"receipt").unwrap();
        remove_file_with_parent_sync(&file, |actual| {
            assert_eq!(actual, parent);
            sync_directory(actual)
        })
        .unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn desktop_contract_covers_atomic_range_list_copy_move_and_remove() {
        let directory = tempfile::tempdir().unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        let context = OperationContext::default();
        let source = path("project://assets/a.bin");
        storage.write_atomic(&source, b"abcdef", &context).unwrap();
        assert_eq!(
            storage
                .read_range(&source, ByteRange::new(1, 3), &context)
                .unwrap(),
            b"bcd"
        );
        assert_eq!(storage.list(&path("project://assets")).unwrap().len(), 1);

        let copied = path("project://assets/copied.bin");
        storage.copy(&source, &copied, &context).unwrap();
        let moved = path("project://moved.bin");
        storage.move_path(&copied, &moved, &context).unwrap();
        assert_eq!(storage.read(&moved, &context).unwrap(), b"abcdef");
        storage.remove(&moved).unwrap();
        assert!(matches!(
            storage.read(&moved, &context),
            Err(StorageError::NotFound(_))
        ));
    }

    #[test]
    fn failed_desktop_replace_keeps_last_valid_file() {
        let directory = tempfile::tempdir().unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        let path = path("project://manifest.bin");
        let context = OperationContext::default();
        storage.write_atomic(&path, b"old", &context).unwrap();
        storage.inject_next_replace_failure();

        assert!(storage.write_atomic(&path, b"new", &context).is_err());
        assert_eq!(storage.read(&path, &context).unwrap(), b"old");
    }

    #[test]
    fn failed_atomic_write_cleans_temporary_file() {
        let directory = tempfile::tempdir().unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        storage.inject_next_replace_failure();

        assert!(
            storage
                .write_atomic(
                    &path("project://manifest.bin"),
                    b"new",
                    &OperationContext::default(),
                )
                .is_err()
        );
        assert!(fs::read_dir(directory.path()).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".cell-tmp-")
        }));
    }

    #[test]
    fn fresh_storage_instances_do_not_collide_on_temp_file() {
        let directory = tempfile::tempdir().unwrap();
        let first = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        let second = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();

        assert_ne!(
            first.next_temporary_path(directory.path()),
            second.next_temporary_path(directory.path())
        );
    }

    #[test]
    fn concurrent_atomic_writes_from_multiple_instances_do_not_share_temp_path() {
        use std::sync::{Arc, Barrier};

        const WRITERS: usize = 8;
        let directory = tempfile::tempdir().unwrap();
        let barrier = Arc::new(Barrier::new(WRITERS));
        let writers = (0..WRITERS)
            .map(|index| {
                let storage = DesktopFsStorage::builder()
                    .mount(StorageScheme::Project, directory.path())
                    .build()
                    .unwrap();
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    let bytes = vec![index as u8; 512 * 1024];
                    let target = path(&format!("project://concurrent/{index}.bin"));
                    storage
                        .write_atomic(&target, &bytes, &OperationContext::default())
                        .unwrap();
                    assert_eq!(
                        storage.read(&target, &OperationContext::default()).unwrap(),
                        bytes
                    );
                })
            })
            .collect::<Vec<_>>();

        for writer in writers {
            writer.join().unwrap();
        }
        assert!(
            fs::read_dir(directory.path().join("concurrent"))
                .unwrap()
                .all(|entry| !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".cell-tmp-"))
        );
    }

    #[test]
    fn reading_a_directory_preserves_the_directory_error() {
        let directory = tempfile::tempdir().unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        let root = path("project://");
        assert_eq!(
            storage.read(&root, &OperationContext::default()),
            Err(StorageError::IsDirectory(root))
        );
    }

    #[test]
    fn sized_read_rejects_growth_and_shrink_after_metadata() {
        let mut file = tempfile::tempfile().unwrap();
        let source = path("project://source");
        file.write_all(b"small").unwrap();
        let size = file.metadata().unwrap().len();
        file.write_all(&[1; 8192]).unwrap();
        file.rewind().unwrap();
        assert_eq!(
            read_sized(
                &mut file,
                &source,
                size,
                &OperationContext::default().with_budget(size)
            ),
            Err(StorageError::BudgetExceeded {
                requested: size + 1,
                budget: size
            })
        );
        file.set_len(2).unwrap();
        file.rewind().unwrap();
        assert!(matches!(
            read_sized(&mut file, &source, size, &OperationContext::default()),
            Err(StorageError::Io { .. })
        ));
        file.rewind().unwrap();
        assert_eq!(
            read_sized(&mut file, &source, 2, &OperationContext::default()).unwrap(),
            b"sm"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_components_cannot_escape_the_mount() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), directory.path().join("escape")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        let path = path("project://escape/secret.bin");

        assert_eq!(
            storage.write_atomic(&path, b"secret", &OperationContext::default()),
            Err(StorageError::PathEscape(path))
        );
    }
}
