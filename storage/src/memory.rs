use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::{
    ByteRange, OperationContext, Storage, StorageCapabilities, StorageError, StorageLimits,
    StorageMetadata, StorageScheme, VirtualPath,
};

pub struct MemoryStorage {
    files: Mutex<BTreeMap<VirtualPath, Vec<u8>>>,
    read_only: BTreeSet<StorageScheme>,
    limits: StorageLimits,
    fail_next_write: AtomicBool,
}

impl Default for MemoryStorage {
    fn default() -> Self {
        Self::new(StorageLimits::default())
    }
}

impl MemoryStorage {
    pub fn new(limits: StorageLimits) -> Self {
        Self {
            files: Mutex::new(BTreeMap::new()),
            read_only: BTreeSet::new(),
            limits,
            fail_next_write: AtomicBool::new(false),
        }
    }

    pub fn with_read_only_scheme(mut self, scheme: StorageScheme) -> Self {
        self.read_only.insert(scheme);
        self
    }

    pub fn inject_next_write_failure(&self) {
        self.fail_next_write.store(true, Ordering::Release);
    }

    pub fn insert_read_only(
        &self,
        path: VirtualPath,
        bytes: impl Into<Vec<u8>>,
    ) -> Result<(), StorageError> {
        let bytes = bytes.into();
        self.check_size(bytes.len() as u64)?;
        self.files()?.insert(path, bytes);
        Ok(())
    }

    fn files(&self) -> Result<MutexGuard<'_, BTreeMap<VirtualPath, Vec<u8>>>, StorageError> {
        self.files.lock().map_err(|_| StorageError::Io {
            operation: "lock memory storage",
            message: "memory storage lock is poisoned".to_owned(),
        })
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

    fn check_writable(&self, path: &VirtualPath) -> Result<(), StorageError> {
        if self.read_only.contains(&path.scheme()) {
            return Err(StorageError::ReadOnly(path.clone()));
        }
        if path.is_root() {
            return Err(StorageError::IsDirectory(path.clone()));
        }
        Ok(())
    }
}

impl Storage for MemoryStorage {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        Ok(StorageCapabilities {
            read_only: self.read_only.contains(&scheme),
            range_read: true,
            atomic_replace: true,
            atomic_batch: !self.read_only.contains(&scheme),
            durable_flush: false,
            change_observation: false,
        })
    }

    fn read(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        let files = self.files()?;
        let bytes = files
            .get(path)
            .ok_or_else(|| StorageError::NotFound(path.clone()))?;
        context.check(bytes.len() as u64)?;
        Ok(bytes.clone())
    }

    fn read_range(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        context.check(range.length)?;
        let files = self.files()?;
        let bytes = files
            .get(path)
            .ok_or_else(|| StorageError::NotFound(path.clone()))?;
        let size = bytes.len() as u64;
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
        Ok(bytes[range.offset as usize..end as usize].to_vec())
    }

    fn write_atomic(
        &self,
        path: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.check_writable(path)?;
        self.check_size(bytes.len() as u64)?;
        context.check(bytes.len() as u64)?;
        if self.fail_next_write.swap(false, Ordering::AcqRel) {
            return Err(StorageError::InjectedFailure("atomic write"));
        }
        self.files()?.insert(path.clone(), bytes.to_vec());
        Ok(())
    }

    fn apply_batch_atomic(
        &self,
        mutations: &[crate::StorageMutation],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        let mut seen = BTreeSet::new();
        for mutation in mutations {
            let path = mutation.path();
            self.check_writable(path)?;
            if !seen.insert(path.clone()) {
                return Err(StorageError::InvalidPath(format!(
                    "duplicate atomic batch target {path}"
                )));
            }
            if let crate::StorageMutation::Write { bytes, .. } = mutation {
                self.check_size(bytes.len() as u64)?;
                context.check(bytes.len() as u64)?;
            } else {
                context.check(0)?;
            }
        }
        if self.fail_next_write.swap(false, Ordering::AcqRel) {
            return Err(StorageError::InjectedFailure("atomic batch"));
        }
        let mut files = self.files()?;
        for mutation in mutations {
            match mutation {
                crate::StorageMutation::Write { path, bytes } => {
                    files.insert(path.clone(), bytes.clone());
                }
                crate::StorageMutation::Remove { path } => {
                    files.remove(path);
                }
            }
        }
        Ok(())
    }

    fn metadata(&self, path: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        let files = self.files()?;
        if let Some(bytes) = files.get(path) {
            return Ok(StorageMetadata {
                path: path.clone(),
                len: bytes.len() as u64,
                is_directory: false,
                read_only: self.read_only.contains(&path.scheme()),
            });
        }
        if path.is_root() || files.keys().any(|candidate| candidate.starts_with(path)) {
            return Ok(StorageMetadata {
                path: path.clone(),
                len: 0,
                is_directory: true,
                read_only: self.read_only.contains(&path.scheme()),
            });
        }
        Err(StorageError::NotFound(path.clone()))
    }

    fn list(&self, directory: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        if !self.metadata(directory)?.is_directory {
            return Err(StorageError::NotDirectory(directory.clone()));
        }
        let files = self.files()?;
        let mut children = BTreeMap::<VirtualPath, StorageMetadata>::new();
        for (path, bytes) in files.iter() {
            if !path.starts_with(directory) || path == directory {
                continue;
            }
            let remainder = if directory.path().is_empty() {
                path.path()
            } else {
                &path.path()[directory.path().len() + 1..]
            };
            let (child_name, nested) = remainder
                .split_once('/')
                .map_or((remainder, false), |(name, _)| (name, true));
            let child = directory.join(child_name)?;
            children.entry(child.clone()).or_insert(StorageMetadata {
                path: child,
                len: if nested { 0 } else { bytes.len() as u64 },
                is_directory: nested,
                read_only: self.read_only.contains(&directory.scheme()),
            });
        }
        Ok(children.into_values().collect())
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
        self.check_writable(source)?;
        self.check_writable(destination)?;
        let mut files = self.files()?;
        let bytes = files
            .get(source)
            .ok_or_else(|| StorageError::NotFound(source.clone()))?;
        context.check(bytes.len() as u64)?;
        if self.fail_next_write.swap(false, Ordering::AcqRel) {
            return Err(StorageError::InjectedFailure("atomic move"));
        }
        let bytes = files
            .remove(source)
            .expect("source remains present while memory storage lock is held");
        files.insert(destination.clone(), bytes);
        Ok(())
    }

    fn remove(&self, path: &VirtualPath) -> Result<(), StorageError> {
        self.check_writable(path)?;
        let removed = { self.files()?.remove(path).is_some() };
        if removed {
            Ok(())
        } else if self
            .metadata(path)
            .is_ok_and(|metadata| metadata.is_directory)
        {
            Err(StorageError::IsDirectory(path.clone()))
        } else {
            Err(StorageError::NotFound(path.clone()))
        }
    }

    fn flush(&self, _scheme: StorageScheme) -> Result<(), StorageError> {
        Ok(())
    }

    fn flush_parent(&self, path: &VirtualPath) -> Result<(), StorageError> {
        if path.is_root() {
            return Err(StorageError::IsDirectory(path.clone()));
        }
        // Virtual directories have no separate entries. The same mutex is the
        // authoritative completion boundary for insertion, deletion and reads.
        let _files = self.files()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_entry_parent_confirmation_uses_memory_authority_without_recreating_it() {
        let storage = MemoryStorage::default();
        let path: VirtualPath = "project://nested/receipt.json".parse().unwrap();
        storage
            .write_atomic(&path, b"receipt", &OperationContext::default())
            .unwrap();
        storage.remove(&path).unwrap();
        storage.flush_parent(&path).unwrap();
        assert!(matches!(
            storage.metadata(&path),
            Err(StorageError::NotFound(_))
        ));
        assert!(matches!(
            storage.flush_parent(&VirtualPath::root(StorageScheme::Project)),
            Err(StorageError::IsDirectory(_))
        ));
        let unknown = crate::PackageStorage::from_entries([]).unwrap();
        assert!(
            matches!(
                unknown.flush_parent(&path),
                Err(StorageError::Unsupported(_))
            ),
            "default backends cannot substitute a scheme-root flush"
        );
    }

    fn path(value: &str) -> VirtualPath {
        value.parse().unwrap()
    }

    #[test]
    fn range_budget_cancellation_and_listing_are_deterministic() {
        let storage = MemoryStorage::default();
        let context = OperationContext::default();
        storage
            .write_atomic(&path("project://assets/a.bin"), b"abcdef", &context)
            .unwrap();
        storage
            .write_atomic(&path("project://assets/nested/b.bin"), b"b", &context)
            .unwrap();

        assert_eq!(
            storage
                .read_range(
                    &path("project://assets/a.bin"),
                    ByteRange::new(2, 3),
                    &context
                )
                .unwrap(),
            b"cde"
        );
        assert!(matches!(
            storage.read(
                &path("project://assets/a.bin"),
                &context.clone().with_budget(2)
            ),
            Err(StorageError::BudgetExceeded { .. })
        ));
        let cancelled = OperationContext::default();
        cancelled.cancellation.cancel();
        assert_eq!(
            storage.read(&path("project://assets/a.bin"), &cancelled),
            Err(StorageError::Cancelled)
        );
        let entries = storage.list(&path("project://assets")).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].path, path("project://assets/a.bin"));
        assert!(entries[1].is_directory);
    }

    #[test]
    fn failed_atomic_replacement_preserves_old_bytes() {
        let storage = MemoryStorage::default();
        let path = path("project://manifest.json");
        storage
            .write_atomic(&path, b"old", &OperationContext::default())
            .unwrap();
        storage.inject_next_write_failure();

        assert!(
            storage
                .write_atomic(&path, b"new", &OperationContext::default())
                .is_err()
        );
        assert_eq!(
            storage.read(&path, &OperationContext::default()).unwrap(),
            b"old"
        );
    }

    #[test]
    fn atomic_batch_publishes_all_targets_or_none() {
        let storage = MemoryStorage::default();
        let first = path("project://first");
        let second = path("project://second");
        storage
            .write_atomic(&first, b"old-first", &OperationContext::default())
            .unwrap();
        storage
            .write_atomic(&second, b"old-second", &OperationContext::default())
            .unwrap();
        let mutations = vec![
            crate::StorageMutation::Write {
                path: first.clone(),
                bytes: b"new-first".to_vec(),
            },
            crate::StorageMutation::Remove {
                path: second.clone(),
            },
        ];

        storage.inject_next_write_failure();
        assert!(
            storage
                .apply_batch_atomic(&mutations, &OperationContext::default())
                .is_err()
        );
        assert_eq!(
            storage.read(&first, &OperationContext::default()).unwrap(),
            b"old-first"
        );
        assert_eq!(
            storage.read(&second, &OperationContext::default()).unwrap(),
            b"old-second"
        );

        storage
            .apply_batch_atomic(&mutations, &OperationContext::default())
            .unwrap();
        assert_eq!(
            storage.read(&first, &OperationContext::default()).unwrap(),
            b"new-first"
        );
        assert!(matches!(
            storage.read(&second, &OperationContext::default()),
            Err(StorageError::NotFound(_))
        ));
    }

    #[test]
    fn read_only_mount_rejects_mutation() {
        let storage = MemoryStorage::default().with_read_only_scheme(StorageScheme::Package);
        let path = path("package://lesson.slide");
        storage.insert_read_only(path.clone(), b"lesson").unwrap();

        assert_eq!(
            storage.write_atomic(&path, b"changed", &OperationContext::default()),
            Err(StorageError::ReadOnly(path))
        );
    }
}
