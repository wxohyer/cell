use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::{
    ByteRange, OperationContext, Storage, StorageCapabilities, StorageError, StorageLimits,
    StorageMetadata, StorageScheme, VirtualPath,
};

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
        Ok(DesktopFsStorage {
            mounts,
            limits: self.limits,
            next_temporary: AtomicU64::new(1),
            fail_next_replace: AtomicBool::new(false),
        })
    }
}

pub struct DesktopFsStorage {
    mounts: BTreeMap<StorageScheme, Mount>,
    limits: StorageLimits,
    next_temporary: AtomicU64,
    fail_next_replace: AtomicBool,
}

impl DesktopFsStorage {
    pub fn builder() -> DesktopFsStorageBuilder {
        DesktopFsStorageBuilder::default()
    }

    pub fn inject_next_replace_failure(&self) {
        self.fail_next_replace.store(true, Ordering::Release);
    }

    fn mount(&self, path: &VirtualPath) -> Result<&Mount, StorageError> {
        self.mounts
            .get(&path.scheme())
            .ok_or_else(|| StorageError::Unmounted(path.scheme().to_string()))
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
        reject_symlink_components(&mount.root, parent, path, false)?;
        fs::create_dir_all(parent)
            .map_err(|error| StorageError::io("create parent directories", error))?;
        reject_symlink_components(&mount.root, parent, path, true)?;
        if resolved.exists() {
            reject_symlink_components(&mount.root, &resolved, path, true)?;
            if resolved.is_dir() {
                return Err(StorageError::IsDirectory(path.clone()));
            }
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
            durable_flush: true,
            change_observation: false,
        })
    }

    fn read(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        let native = self.resolve_existing(path)?;
        let metadata =
            fs::metadata(&native).map_err(|error| map_not_found(path, "metadata", error))?;
        if metadata.is_dir() {
            return Err(StorageError::IsDirectory(path.clone()));
        }
        self.check_size(metadata.len())?;
        context.check(metadata.len())?;
        fs::read(native).map_err(|error| StorageError::io("read", error))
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
        let sequence = self.next_temporary.fetch_add(1, Ordering::Relaxed);
        let temporary = parent.join(format!(".cell-tmp-{}-{sequence}", std::process::id()));
        let result = (|| {
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temporary)
                .map_err(|error| StorageError::io("create temporary file", error))?;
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
            File::open(parent)
                .and_then(|directory| directory.sync_all())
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
        let mount = self.mount(directory)?;
        let native = self.resolve_existing(directory)?;
        if !native.is_dir() {
            return Err(StorageError::NotDirectory(directory.clone()));
        }
        let mut entries = Vec::new();
        for entry in fs::read_dir(&native).map_err(|error| StorageError::io("list", error))? {
            let entry = entry.map_err(|error| StorageError::io("list entry", error))?;
            let entry_path = entry.path();
            reject_symlink_components(&mount.root, &entry_path, directory, true)?;
            let path = self.path_from_native(directory.scheme(), &mount.root, &entry_path)?;
            entries.push(self.metadata(&path)?);
        }
        entries.sort_by(|left, right| left.path.cmp(&right.path));
        Ok(entries)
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
        self.ensure_writable(source)?;
        self.ensure_writable(destination)?;
        self.copy(source, destination, context)?;
        self.remove(source)
    }

    fn remove(&self, path: &VirtualPath) -> Result<(), StorageError> {
        self.ensure_writable(path)?;
        let native = self.resolve_existing(path)?;
        if native.is_dir() {
            return Err(StorageError::IsDirectory(path.clone()));
        }
        fs::remove_file(native).map_err(|error| StorageError::io("remove", error))
    }

    fn flush(&self, scheme: StorageScheme) -> Result<(), StorageError> {
        let mount = self
            .mounts
            .get(&scheme)
            .ok_or_else(|| StorageError::Unmounted(scheme.to_string()))?;
        File::open(&mount.root)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| StorageError::io("flush mount", error))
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
    let relative = target
        .strip_prefix(root)
        .map_err(|_| StorageError::PathEscape(virtual_path.clone()))?;
    let mut current = root.to_owned();
    for component in relative.components() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(StorageError::PathEscape(virtual_path.clone()));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !require_all => break,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(StorageError::NotFound(virtual_path.clone()));
            }
            Err(error) => return Err(StorageError::io("inspect path", error)),
        }
    }
    Ok(())
}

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
