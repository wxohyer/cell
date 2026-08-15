use crate::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageScheme, VirtualPath,
};

/// Read-only package backend. Package parsing can populate entries without exposing its format.
pub struct PackageStorage {
    memory: MemoryStorage,
}

impl PackageStorage {
    pub fn from_entries(
        entries: impl IntoIterator<Item = (VirtualPath, Vec<u8>)>,
    ) -> Result<Self, StorageError> {
        let memory = MemoryStorage::default().with_read_only_scheme(StorageScheme::Package);
        for (path, bytes) in entries {
            if path.scheme() != StorageScheme::Package {
                return Err(StorageError::InvalidPath(path.to_string()));
            }
            memory.insert_read_only(path, bytes)?;
        }
        Ok(Self { memory })
    }

    fn check_path(path: &VirtualPath) -> Result<(), StorageError> {
        if path.scheme() == StorageScheme::Package {
            Ok(())
        } else {
            Err(StorageError::Unmounted(path.scheme().to_string()))
        }
    }
}

impl Storage for PackageStorage {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        if scheme != StorageScheme::Package {
            return Err(StorageError::Unmounted(scheme.to_string()));
        }
        self.memory.capabilities(scheme)
    }

    fn read(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        Self::check_path(path)?;
        self.memory.read(path, context)
    }

    fn read_range(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        Self::check_path(path)?;
        self.memory.read_range(path, range, context)
    }

    fn write_atomic(
        &self,
        path: &VirtualPath,
        _bytes: &[u8],
        _context: &OperationContext,
    ) -> Result<(), StorageError> {
        Self::check_path(path)?;
        Err(StorageError::ReadOnly(path.clone()))
    }

    fn metadata(&self, path: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        Self::check_path(path)?;
        self.memory.metadata(path)
    }

    fn list(&self, directory: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        Self::check_path(directory)?;
        self.memory.list(directory)
    }

    fn copy(
        &self,
        _source: &VirtualPath,
        destination: &VirtualPath,
        _context: &OperationContext,
    ) -> Result<(), StorageError> {
        Self::check_path(destination)?;
        Err(StorageError::ReadOnly(destination.clone()))
    }

    fn move_path(
        &self,
        _source: &VirtualPath,
        destination: &VirtualPath,
        _context: &OperationContext,
    ) -> Result<(), StorageError> {
        Self::check_path(destination)?;
        Err(StorageError::ReadOnly(destination.clone()))
    }

    fn remove(&self, path: &VirtualPath) -> Result<(), StorageError> {
        Self::check_path(path)?;
        Err(StorageError::ReadOnly(path.clone()))
    }

    fn flush(&self, scheme: StorageScheme) -> Result<(), StorageError> {
        self.capabilities(scheme).map(|_| ())
    }
}
