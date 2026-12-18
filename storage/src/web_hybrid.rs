//! IndexedDB-authoritative Web storage with an OPFS content mirror.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use js_sys::Uint8Array;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    File, FileSystemDirectoryHandle, FileSystemFileHandle, FileSystemGetDirectoryOptions,
    FileSystemGetFileOptions, FileSystemWritableFileStream,
};

use crate::{
    AsyncStorage, ByteRange, OperationContext, StorageCapabilities, StorageError, StorageFuture,
    StorageMetadata, StorageMutation, StorageRangeCandidate, StorageScheme, VirtualPath,
    WebStorage,
};

const MAX_VERIFIED_MIRROR_CACHE: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WebStorageTier {
    IndexedDbOnly,
    IndexedDbWithOpfsContent,
}

/// Keeps IndexedDB as the atomic authority and mirrors legacy `project://Content/**` into OPFS.
/// Existing V3 segment mirrors are only offered to authenticated range consumers; new V3
/// segments are published to IndexedDB alone. No OPFS operation participates in a V3 commit.
pub struct WebHybridStorage {
    indexed_db: WebStorage,
    opfs: Option<OpfsContentMirror>,
    verified_mirrors: Mutex<HashSet<VirtualPath>>,
    immutable_mirror_quarantined: AtomicBool,
    missing_immutable_mirrors: Mutex<HashSet<VirtualPath>>,
}

impl WebHybridStorage {
    pub async fn open(name: &str) -> Result<Self, StorageError> {
        let indexed_db = WebStorage::open(name).await?;
        let opfs = OpfsContentMirror::open(&sanitize_namespace(name))
            .await
            .ok();
        Ok(Self {
            indexed_db,
            opfs,
            verified_mirrors: Mutex::new(HashSet::new()),
            immutable_mirror_quarantined: AtomicBool::new(false),
            missing_immutable_mirrors: Mutex::new(HashSet::new()),
        })
    }

    pub const fn tier(&self) -> WebStorageTier {
        if self.opfs.is_some() {
            WebStorageTier::IndexedDbWithOpfsContent
        } else {
            WebStorageTier::IndexedDbOnly
        }
    }

    fn mark_mirror_verified(&self, path: &VirtualPath) {
        if let Ok(mut cache) = self.verified_mirrors.lock() {
            if cache.len() >= MAX_VERIFIED_MIRROR_CACHE && !cache.contains(path) {
                cache.clear();
            }
            cache.insert(path.clone());
        }
    }

    fn invalidate_mirror(&self, path: &VirtualPath) {
        if let Ok(mut cache) = self.verified_mirrors.lock() {
            cache.remove(path);
        }
    }

    fn is_mirror_cached(&self, path: &VirtualPath) -> bool {
        self.verified_mirrors
            .lock()
            .is_ok_and(|cache| cache.contains(path))
    }

    fn immutable_mirror_missing(&self, path: &VirtualPath) -> bool {
        self.missing_immutable_mirrors
            .lock()
            .is_ok_and(|cache| cache.contains(path))
    }

    fn mark_immutable_mirror_missing(&self, path: &VirtualPath) {
        if let Ok(mut cache) = self.missing_immutable_mirrors.lock() {
            if cache.len() >= MAX_VERIFIED_MIRROR_CACHE && !cache.contains(path) {
                cache.clear();
            }
            cache.insert(path.clone());
        }
    }

    async fn mirror_write(&self, path: &VirtualPath, bytes: &[u8]) {
        if let Some(opfs) = &self.opfs {
            // V3 segments are already atomically persisted in IndexedDB.
            // Do not consume quota for a second copy or await OPFS on the
            // publication path. Existing V3 mirrors remain readable caches.
            if is_content_path(path)
                && let Ok(stamp_path) = mirror_stamp_path(path)
            {
                let stamp = content_stamp(bytes);
                if opfs.write(path, bytes).await.is_ok()
                    && opfs.write(&stamp_path, &stamp).await.is_ok()
                {
                    self.mark_mirror_verified(path);
                } else {
                    self.invalidate_mirror(path);
                }
            }
        }
    }

    async fn mirror_remove(&self, path: &VirtualPath) {
        self.invalidate_mirror(path);
        if let Some(opfs) = &self.opfs {
            if is_immutable_segment_path(path) {
                let _ = opfs.remove(path).await;
            } else if is_content_path(path) {
                let _ = opfs.remove(path).await;
                if let Ok(stamp_path) = mirror_stamp_path(path) {
                    let _ = opfs.remove(&stamp_path).await;
                }
            }
        }
    }

    async fn mirror_is_current(&self, path: &VirtualPath) -> bool {
        let Some(opfs) = &self.opfs else {
            return false;
        };
        if self.is_mirror_cached(path) {
            return true;
        }
        let Ok(stamp_path) = mirror_stamp_path(path) else {
            return false;
        };
        let context = OperationContext::default().with_budget(16);
        let Ok(authoritative) = self.indexed_db.read_async(&stamp_path, &context).await else {
            return false;
        };
        let current = opfs
            .read(&stamp_path, &context)
            .await
            .is_ok_and(|mirrored| mirrored == authoritative);
        if current {
            self.mark_mirror_verified(path);
        }
        current
    }

    // 两个整读入口共用 stamp → OPFS → 鲜读 IDB 的顺序；私有 Future 内联，避免再包一层 Box。
    async fn read_bytes(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        context.check(0)?;
        if is_content_path(path)
            && self.mirror_is_current(path).await
            && let Some(opfs) = &self.opfs
        {
            match opfs.read(path, context).await {
                Ok(bytes) => {
                    context.check(bytes.len() as u64)?;
                    return Ok(bytes);
                }
                Err(_) => self.invalidate_mirror(path),
            }
        }
        self.indexed_db.read_async(path, context).await
    }
}

impl AsyncStorage for WebHybridStorage {
    fn capabilities_async(&self, scheme: StorageScheme) -> StorageFuture<'_, StorageCapabilities> {
        self.indexed_db.capabilities_async(scheme)
    }

    fn read_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(self.read_bytes(path, context))
    }

    fn read_if_length_matches_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        expected_length: u64,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Option<Vec<u8>>> {
        if !is_content_path(path) {
            return self
                .indexed_db
                .read_if_length_matches_async(path, expected_length, context);
        }
        Box::pin(async move {
            // IDB 仍是元数据权威；不能把此时的旧值跨 await 用作后面的鲜读回退。
            let metadata = self.indexed_db.metadata_async(path).await?;
            if metadata.is_directory || metadata.len != expected_length {
                return Ok(None);
            }
            self.read_bytes(path, context).await.map(Some)
        })
    }

    fn read_range_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            context.check(range.length)?;
            if is_immutable_segment_path(path) {
                return self.indexed_db.read_range_async(path, range, context).await;
            }
            if is_content_path(path)
                && self.mirror_is_current(path).await
                && let Some(opfs) = &self.opfs
            {
                match opfs.read_range(path, range, context).await {
                    Ok(bytes) => return Ok(bytes),
                    Err(_) => self.invalidate_mirror(path),
                }
            }
            self.indexed_db.read_range_async(path, range, context).await
        })
    }

    fn read_range_candidate_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, StorageRangeCandidate> {
        Box::pin(async move {
            context.check(range.length)?;
            if is_immutable_segment_path(path)
                && !self.immutable_mirror_quarantined.load(Ordering::Relaxed)
                && !self.immutable_mirror_missing(path)
                && let Some(opfs) = &self.opfs
            {
                match opfs.read_range(path, range, context).await {
                    Ok(bytes) => {
                        // Even concurrently read mirrors go through digest
                        // validation, and report actual byte traffic.
                        return Ok(StorageRangeCandidate::Mirror(bytes));
                    }
                    Err(error) => {
                        context.check(range.length)?;
                        if matches!(error, StorageError::InvalidRange { .. }) {
                            self.reject_range_mirror(path);
                        } else {
                            // New segments intentionally have no mirror.
                            // Do not repeat the same OPFS probe per range.
                            self.mark_immutable_mirror_missing(path);
                        }
                    }
                }
            }
            self.indexed_db
                .read_range_async(path, range, context)
                .await
                .map(StorageRangeCandidate::Authoritative)
        })
    }

    fn reject_range_mirror(&self, path: &VirtualPath) {
        if is_immutable_segment_path(path) {
            self.immutable_mirror_quarantined
                .store(true, Ordering::Relaxed);
        }
    }

    fn read_range_authoritative_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        self.indexed_db.read_range_async(path, range, context)
    }

    fn write_atomic_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        bytes: &'a [u8],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            if is_content_path(path) {
                self.invalidate_mirror(path);
                self.indexed_db
                    .apply_batch_atomic_async(
                        &[
                            StorageMutation::Write {
                                path: path.clone(),
                                bytes: bytes.to_vec(),
                            },
                            StorageMutation::Write {
                                path: mirror_stamp_path(path)?,
                                bytes: content_stamp(bytes).to_vec(),
                            },
                        ],
                        context,
                    )
                    .await?;
            } else {
                self.indexed_db
                    .write_atomic_async(path, bytes, context)
                    .await?;
            }
            if is_immutable_segment_path(path) {
                self.mark_immutable_mirror_missing(path);
            } else {
                self.mirror_write(path, bytes).await;
            }
            Ok(())
        })
    }

    fn apply_batch_atomic_async<'a>(
        &'a self,
        mutations: &'a [StorageMutation],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let mut authoritative = Vec::with_capacity(mutations.len() * 2);
            for mutation in mutations {
                authoritative.push(mutation.clone());
                if is_content_path(mutation.path()) {
                    self.invalidate_mirror(mutation.path());
                    authoritative.push(match mutation {
                        StorageMutation::Write { path, bytes } => StorageMutation::Write {
                            path: mirror_stamp_path(path)?,
                            bytes: content_stamp(bytes).to_vec(),
                        },
                        StorageMutation::Remove { path } => StorageMutation::Remove {
                            path: mirror_stamp_path(path)?,
                        },
                    });
                }
            }
            self.indexed_db
                .apply_batch_atomic_async(&authoritative, context)
                .await?;
            for mutation in mutations {
                match mutation {
                    StorageMutation::Write { path, bytes } => {
                        self.mirror_write(path, bytes).await;
                    }
                    StorageMutation::Remove { path } => self.mirror_remove(path).await,
                }
            }
            Ok(())
        })
    }

    fn metadata_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, StorageMetadata> {
        self.indexed_db.metadata_async(path)
    }

    fn list_async<'a>(
        &'a self,
        directory: &'a VirtualPath,
    ) -> StorageFuture<'a, Vec<StorageMetadata>> {
        self.indexed_db.list_async(directory)
    }

    fn copy_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let bytes = self.read_async(source, context).await?;
            self.write_atomic_async(destination, &bytes, context).await
        })
    }

    fn move_path_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let bytes = self.read_async(source, context).await?;
            if source == destination {
                return Ok(());
            }
            self.write_atomic_async(destination, &bytes, context)
                .await?;
            self.remove_async(source).await
        })
    }

    fn remove_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            if is_content_path(path) {
                self.invalidate_mirror(path);
                self.indexed_db
                    .apply_batch_atomic_async(
                        &[
                            StorageMutation::Remove { path: path.clone() },
                            StorageMutation::Remove {
                                path: mirror_stamp_path(path)?,
                            },
                        ],
                        &OperationContext::default(),
                    )
                    .await?;
            } else {
                self.indexed_db.remove_async(path).await?;
            }
            self.mirror_remove(path).await;
            Ok(())
        })
    }

    fn flush_async(&self, scheme: StorageScheme) -> StorageFuture<'_, ()> {
        self.indexed_db.flush_async(scheme)
    }

    fn flush_parent_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        self.indexed_db.flush_parent_async(path)
    }
}

struct OpfsContentMirror {
    root: FileSystemDirectoryHandle,
}

impl OpfsContentMirror {
    async fn open(namespace: &str) -> Result<Self, StorageError> {
        let window =
            web_sys::window().ok_or_else(|| opfs_error("open OPFS", "Window unavailable"))?;
        let root = JsFuture::from(window.navigator().storage().get_directory())
            .await
            .map_err(|error| js_error("open OPFS root", error))?
            .dyn_into::<FileSystemDirectoryHandle>()
            .map_err(|error| js_error("decode OPFS root", error))?;
        let options = FileSystemGetDirectoryOptions::new();
        options.set_create(true);
        let root = JsFuture::from(root.get_directory_handle_with_options(namespace, &options))
            .await
            .map_err(|error| js_error("open OPFS namespace", error))?
            .dyn_into::<FileSystemDirectoryHandle>()
            .map_err(|error| js_error("decode OPFS namespace", error))?;
        Ok(Self { root })
    }

    async fn read(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        let file = self.file(path, false).await?;
        let file = JsFuture::from(file.get_file())
            .await
            .map_err(|error| js_error("read OPFS file", error))?
            .dyn_into::<File>()
            .map_err(|error| js_error("decode OPFS file", error))?;
        context.check(file.size() as u64)?;
        let buffer = JsFuture::from(file.array_buffer())
            .await
            .map_err(|error| js_error("read OPFS bytes", error))?;
        let bytes = Uint8Array::new(&buffer);
        context.check(u64::from(bytes.length()))?;
        Ok(bytes.to_vec())
    }

    async fn read_range(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        let file = self.file(path, false).await?;
        let file = JsFuture::from(file.get_file())
            .await
            .map_err(|error| js_error("read OPFS file", error))?
            .dyn_into::<File>()
            .map_err(|error| js_error("decode OPFS file", error))?;
        let size = file.size() as u64;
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
        let slice = file
            .slice_with_f64_and_f64(range.offset as f64, end as f64)
            .map_err(|error| js_error("slice OPFS file", error))?;
        context.check(range.length)?;
        let buffer = JsFuture::from(slice.array_buffer())
            .await
            .map_err(|error| js_error("read OPFS range", error))?;
        let bytes = Uint8Array::new(&buffer);
        context.check(u64::from(bytes.length()))?;
        Ok(bytes.to_vec())
    }

    async fn write(&self, path: &VirtualPath, bytes: &[u8]) -> Result<(), StorageError> {
        let file = self.file(path, true).await?;
        let stream = JsFuture::from(file.create_writable())
            .await
            .map_err(|error| js_error("create OPFS writer", error))?
            .dyn_into::<FileSystemWritableFileStream>()
            .map_err(|error| js_error("decode OPFS writer", error))?;
        JsFuture::from(
            stream
                .write_with_u8_array(bytes)
                .map_err(|error| js_error("write OPFS bytes", error))?,
        )
        .await
        .map_err(|error| js_error("complete OPFS write", error))?;
        JsFuture::from(stream.close())
            .await
            .map_err(|error| js_error("close OPFS writer", error))?;
        Ok(())
    }

    async fn remove(&self, path: &VirtualPath) -> Result<(), StorageError> {
        let (directory, name) = self.parent(path, false).await?;
        JsFuture::from(directory.remove_entry(&name))
            .await
            .map_err(|error| js_error("remove OPFS file", error))?;
        Ok(())
    }

    async fn file(
        &self,
        path: &VirtualPath,
        create: bool,
    ) -> Result<FileSystemFileHandle, StorageError> {
        let (directory, name) = self.parent(path, create).await?;
        let options = FileSystemGetFileOptions::new();
        options.set_create(create);
        JsFuture::from(directory.get_file_handle_with_options(&name, &options))
            .await
            .map_err(|error| js_error("open OPFS file", error))?
            .dyn_into::<FileSystemFileHandle>()
            .map_err(|error| js_error("decode OPFS file handle", error))
    }

    async fn parent(
        &self,
        path: &VirtualPath,
        create: bool,
    ) -> Result<(FileSystemDirectoryHandle, String), StorageError> {
        // 取出末端文件名，剩余父目录按原顺序遍历，不跨 await 留存组件 Vec。
        let mut components = path.path().split('/');
        let name = components
            .next_back()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| StorageError::IsDirectory(path.clone()))?
            .to_owned();
        let options = FileSystemGetDirectoryOptions::new();
        options.set_create(create);
        let mut directory = self.root.clone();
        for component in components {
            directory =
                JsFuture::from(directory.get_directory_handle_with_options(component, &options))
                    .await
                    .map_err(|error| js_error("open OPFS directory", error))?
                    .dyn_into::<FileSystemDirectoryHandle>()
                    .map_err(|error| js_error("decode OPFS directory", error))?;
        }
        Ok((directory, name))
    }
}

fn is_content_path(path: &VirtualPath) -> bool {
    path.scheme() == StorageScheme::Project
        && (path.path() == "Content" || path.path().starts_with("Content/"))
}

fn is_immutable_segment_path(path: &VirtualPath) -> bool {
    path.scheme() == StorageScheme::Project
        && path.path().starts_with(".cell/document-storage/segments/")
        && path.path().ends_with(".dat")
}

fn mirror_stamp_path(path: &VirtualPath) -> Result<VirtualPath, StorageError> {
    VirtualPath::new(
        StorageScheme::Project,
        &format!(".cell/opfs-mirror/{}.stamp", path.path()),
    )
}

fn content_stamp(bytes: &[u8]) -> [u8; 16] {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let mut stamp = [0_u8; 16];
    stamp[..8].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
    stamp[8..].copy_from_slice(&hash.to_le_bytes());
    stamp
}

fn sanitize_namespace(name: &str) -> String {
    name.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '-'
            }
        })
        .collect()
}

fn opfs_error(operation: &'static str, message: impl Into<String>) -> StorageError {
    StorageError::Io {
        operation,
        message: message.into(),
    }
}

fn js_error(operation: &'static str, value: wasm_bindgen::JsValue) -> StorageError {
    opfs_error(
        operation,
        value.as_string().unwrap_or_else(|| format!("{value:?}")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_project_content_is_eligible_for_opfs_mirroring() {
        assert!(is_content_path(
            &"project://Content/Scenes/Main.scene".parse().unwrap()
        ));
        assert!(!is_content_path(
            &"project://.cell/catalog.json".parse().unwrap()
        ));
        assert!(!is_content_path(
            &"user://projects/index.json".parse().unwrap()
        ));
    }

    #[test]
    fn namespace_is_safe_for_an_opfs_directory_name() {
        assert_eq!(
            sanitize_namespace("cell-project-project:123"),
            "cell-project-project-123"
        );
    }

    #[test]
    fn content_stamp_changes_with_length_or_bytes() {
        assert_ne!(content_stamp(b"abc"), content_stamp(b"abd"));
        assert_ne!(content_stamp(b"abc"), content_stamp(b"abc\0"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasm_bindgen_test::*;

    wasm_bindgen_test_configure!(run_in_browser);

    #[wasm_bindgen_test(async)]
    async fn v3_publication_is_idb_only_and_a_rejected_opfs_candidate_cannot_poison_exact_reads() {
        let name = format!(
            "cell-v3-mirror-{}-{}",
            js_sys::Date::now(),
            js_sys::Math::random()
        );
        let storage = WebHybridStorage::open(&name).await.unwrap();
        let ctx = OperationContext::default();
        let new_segment: VirtualPath = "project://.cell/document-storage/segments/new.dat"
            .parse()
            .unwrap();
        storage
            .write_atomic_async(&new_segment, b"new", &ctx)
            .await
            .unwrap();
        let batch_segment: VirtualPath = "project://.cell/document-storage/segments/batch.dat"
            .parse()
            .unwrap();
        storage
            .apply_batch_atomic_async(
                &[StorageMutation::Write {
                    path: batch_segment.clone(),
                    bytes: b"batch".to_vec(),
                }],
                &ctx,
            )
            .await
            .unwrap();

        // A separate IDB connection sees both authoritative writes.
        let indexed_db = WebStorage::open(&name).await.unwrap();
        assert_eq!(
            indexed_db.read_async(&new_segment, &ctx).await.unwrap(),
            b"new"
        );
        assert_eq!(
            indexed_db.read_async(&batch_segment, &ctx).await.unwrap(),
            b"batch"
        );

        let mirror = storage
            .opfs
            .as_ref()
            .expect("OPFS browser acceptance requires OPFS");
        assert!(mirror.file(&new_segment, false).await.is_err());
        assert!(mirror.file(&batch_segment, false).await.is_err());

        let old_segment: VirtualPath = "project://.cell/document-storage/segments/old.dat"
            .parse()
            .unwrap();
        indexed_db
            .write_atomic_async(&old_segment, b"auth", &ctx)
            .await
            .unwrap();
        mirror.write(&old_segment, b"fake").await.unwrap();
        let range = ByteRange::new(0, 4);
        assert_eq!(
            storage.read_async(&old_segment, &ctx).await.unwrap(),
            b"auth"
        );
        assert_eq!(
            storage
                .read_range_async(&old_segment, range, &ctx)
                .await
                .unwrap(),
            b"auth"
        );
        assert!(matches!(
            storage.read_range_candidate_async(&old_segment, range, &ctx).await.unwrap(),
            StorageRangeCandidate::Mirror(bytes) if bytes == b"fake"
        ));
        storage.reject_range_mirror(&old_segment);
        assert_eq!(
            storage
                .read_range_authoritative_async(&old_segment, range, &ctx)
                .await
                .unwrap(),
            b"auth"
        );
        assert!(matches!(
            storage.read_range_candidate_async(&old_segment, range, &ctx).await.unwrap(),
            StorageRangeCandidate::Authoritative(bytes) if bytes == b"auth"
        ));
        // Quarantine never mutates either copy; an offline cache sweep owns eviction.
        assert_eq!(mirror.read(&old_segment, &ctx).await.unwrap(), b"fake");
    }
}
