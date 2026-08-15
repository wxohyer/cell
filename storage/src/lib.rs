mod error;
mod memory;
mod package;
mod path;
mod storage;

#[cfg(not(target_arch = "wasm32"))]
mod desktop;

#[cfg(not(target_arch = "wasm32"))]
pub use desktop::{DesktopFsStorage, DesktopFsStorageBuilder};
pub use error::StorageError;
pub use memory::MemoryStorage;
pub use package::PackageStorage;
pub use path::{StorageScheme, VirtualPath};
pub use storage::{
    ByteRange, CancellationToken, OperationContext, OperationPriority, Storage,
    StorageCapabilities, StorageLimits, StorageMetadata,
};
