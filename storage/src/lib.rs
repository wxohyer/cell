#[cfg(all(test, target_arch = "wasm32"))]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

mod async_storage;
mod error;
mod memory;
mod package;
mod path;
mod storage;

#[cfg(not(target_arch = "wasm32"))]
mod desktop;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
mod web_hybrid;

pub use async_storage::{AsyncStorage, StorageFuture, StorageRangeCandidate};
#[cfg(not(target_arch = "wasm32"))]
pub use desktop::{
    DesktopExclusiveMount, DesktopFsStorage, DesktopFsStorageBuilder, DesktopProjectMountIdentity,
    DesktopRecordLease,
};
pub use error::StorageError;
pub use memory::MemoryStorage;
pub use package::PackageStorage;
pub use path::{StorageScheme, VirtualPath};
pub use storage::{
    ByteRange, CancellationToken, OperationContext, OperationPriority, Storage,
    StorageCapabilities, StorageLimits, StorageMetadata, StorageMutation,
};
#[cfg(target_arch = "wasm32")]
pub use web::WebStorage;
#[cfg(target_arch = "wasm32")]
pub use web_hybrid::{WebHybridStorage, WebStorageTier};
