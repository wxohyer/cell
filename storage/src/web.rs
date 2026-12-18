use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use js_sys::{Array, Uint8Array};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, Event, IdbDatabase, IdbKeyRange, IdbRequest, IdbTransaction, IdbTransactionMode,
};

use crate::{
    AsyncStorage, ByteRange, OperationContext, StorageCapabilities, StorageError, StorageFuture,
    StorageLimits, StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};

const STORE_NAME: &str = "files";
const DATABASE_VERSION: u32 = 1;

// Small metadata stays inline. IndexedDB can structured-clone a Blob handle
// and slice it before materializing any bytes for large files.
const MAX_INLINE_BYTES: usize = 64 * 1024;

enum StoredValue {
    Inline(Uint8Array),
    Blob(Blob),
}

impl StoredValue {
    fn for_write(bytes: &[u8]) -> Result<JsValue, StorageError> {
        let view = Uint8Array::from(bytes);
        if bytes.len() <= MAX_INLINE_BYTES {
            return Ok(view.into());
        }
        Blob::new_with_u8_array_sequence(&Array::of1(view.as_ref()))
            .map(Into::into)
            .map_err(|error| js_error("create IndexedDB blob", error))
    }

    fn len(&self) -> u64 {
        match self {
            Self::Inline(view) => u64::from(view.length()),
            Self::Blob(blob) => blob.size() as u64,
        }
    }

    async fn copy_range(
        &self,
        start: u64,
        end: u64,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        let length = end - start;
        context.check(length)?;
        if length == 0 {
            return Ok(Vec::new());
        }
        let view = match self {
            Self::Inline(view) => view.subarray(start as u32, end as u32),
            Self::Blob(blob) => {
                let slice = blob
                    .slice_with_f64_and_f64(start as f64, end as f64)
                    .map_err(|error| js_error("slice IndexedDB blob", error))?;
                let buffer = JsFuture::from(slice.array_buffer())
                    .await
                    .map_err(|error| js_error("read IndexedDB blob range", error))?;
                Uint8Array::new(&buffer)
            }
        };
        context.check(length)?;
        if u64::from(view.length()) != length {
            return Err(StorageError::Io {
                operation: "read IndexedDB range",
                message: "unexpected range length".into(),
            });
        }
        Ok(view.to_vec())
    }
}

pub struct WebStorage {
    database: IdbDatabase,
    limits: StorageLimits,
}

impl WebStorage {
    pub async fn open(name: &str) -> Result<Self, StorageError> {
        Self::open_with_limits(name, StorageLimits::default()).await
    }

    pub async fn open_with_limits(name: &str, limits: StorageLimits) -> Result<Self, StorageError> {
        let window = web_sys::window().ok_or_else(|| StorageError::Io {
            operation: "open IndexedDB",
            message: "browser Window is unavailable".to_owned(),
        })?;
        let factory = window
            .indexed_db()
            .map_err(|error| js_error("open IndexedDB", error))?
            .ok_or_else(|| StorageError::Io {
                operation: "open IndexedDB",
                message: "IndexedDB is unavailable".to_owned(),
            })?;
        let request = factory
            .open_with_u32(name, DATABASE_VERSION)
            .map_err(|error| js_error("open IndexedDB database", error))?;
        let upgrade_request = request.clone();
        let on_upgrade = Closure::<dyn FnMut(Event)>::new(move |_event| {
            if let Ok(value) = upgrade_request.result()
                && let Ok(database) = value.dyn_into::<IdbDatabase>()
                && !database.object_store_names().contains(STORE_NAME)
            {
                let _ = database.create_object_store(STORE_NAME);
            }
        });
        request.set_onupgradeneeded(Some(on_upgrade.as_ref().unchecked_ref()));
        let value = RequestFuture::new(request.clone().unchecked_into()).await?;
        request.set_onupgradeneeded(None);
        drop(on_upgrade);
        let database = value
            .dyn_into::<IdbDatabase>()
            .map_err(|error| js_error("decode IndexedDB database", error))?;
        Ok(Self { database, limits })
    }

    fn check_scheme(scheme: StorageScheme) -> Result<(), StorageError> {
        if scheme == StorageScheme::Package {
            Err(StorageError::Unmounted(scheme.to_string()))
        } else {
            Ok(())
        }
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

    async fn read_value(&self, path: &VirtualPath) -> Result<StoredValue, StorageError> {
        Self::check_scheme(path.scheme())?;
        let transaction = self
            .database
            .transaction_with_str_and_mode(STORE_NAME, IdbTransactionMode::Readonly)
            .map_err(|error| js_error("start IndexedDB read transaction", error))?;
        let completion = TransactionFuture::new(transaction.clone());
        let store = transaction
            .object_store(STORE_NAME)
            .map_err(|error| js_error("open IndexedDB object store", error))?;
        let request = store
            .get(&JsValue::from_str(&path.to_string()))
            .map_err(|error| js_error("read IndexedDB value", error))?;
        let value = RequestFuture::new(request).await?;
        completion.await?;
        if value.is_undefined() {
            return Err(StorageError::NotFound(path.clone()));
        }
        if value.is_instance_of::<Blob>() {
            Ok(StoredValue::Blob(value.unchecked_into()))
        } else {
            value
                .dyn_into::<Uint8Array>()
                .map(StoredValue::Inline)
                .map_err(|error| js_error("decode IndexedDB bytes", error))
        }
    }

    async fn write_bytes(
        &self,
        path: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        Self::check_scheme(path.scheme())?;
        if path.is_root() {
            return Err(StorageError::IsDirectory(path.clone()));
        }
        self.check_size(bytes.len() as u64)?;
        context.check(bytes.len() as u64)?;
        let transaction = self
            .database
            .transaction_with_str_and_mode(STORE_NAME, IdbTransactionMode::Readwrite)
            .map_err(|error| js_error("start IndexedDB write transaction", error))?;
        let completion = TransactionFuture::new(transaction.clone());
        let store = transaction
            .object_store(STORE_NAME)
            .map_err(|error| js_error("open IndexedDB object store", error))?;
        let value = StoredValue::for_write(bytes)?;
        let request = store
            .put_with_key(value.as_ref(), &JsValue::from_str(&path.to_string()))
            .map_err(|error| js_error("write IndexedDB value", error))?;
        RequestFuture::new(request).await?;
        completion.await?;
        context.check(bytes.len() as u64)
    }

    async fn remove_value(&self, path: &VirtualPath) -> Result<(), StorageError> {
        self.read_value(path).await?;
        let transaction = self
            .database
            .transaction_with_str_and_mode(STORE_NAME, IdbTransactionMode::Readwrite)
            .map_err(|error| js_error("start IndexedDB delete transaction", error))?;
        let completion = TransactionFuture::new(transaction.clone());
        let store = transaction
            .object_store(STORE_NAME)
            .map_err(|error| js_error("open IndexedDB object store", error))?;
        let request = store
            .delete(&JsValue::from_str(&path.to_string()))
            .map_err(|error| js_error("delete IndexedDB value", error))?;
        RequestFuture::new(request).await?;
        completion.await
    }

    async fn has_descendant(&self, path: &VirtualPath) -> Result<bool, StorageError> {
        let prefix = format!("{path}/");
        let range = IdbKeyRange::lower_bound(&JsValue::from_str(&prefix))
            .map_err(|error| js_error("create IndexedDB prefix range", error))?;
        let transaction = self
            .database
            .transaction_with_str_and_mode(STORE_NAME, IdbTransactionMode::Readonly)
            .map_err(|error| js_error("start IndexedDB directory transaction", error))?;
        let completion = TransactionFuture::new(transaction.clone());
        let store = transaction
            .object_store(STORE_NAME)
            .map_err(|error| js_error("open IndexedDB object store", error))?;
        // Only the first key at/after the prefix is needed to distinguish a
        // directory from an absent file; no full key inventory on CAS misses.
        let request = store
            .get_all_keys_with_key_and_limit(range.as_ref(), 1)
            .map_err(|error| js_error("find IndexedDB directory", error))?;
        let keys = Array::from(&RequestFuture::new(request).await?);
        completion.await?;
        Ok(keys
            .get(0)
            .as_string()
            .is_some_and(|key| key.starts_with(&prefix)))
    }

    // 文件返回本次事务取得的值，目录返回 None，缺失仍报 NotFound。
    // metadata 和条件读取共用此判定；原始 read_value 保留普通读取的错误语义。
    async fn read_file_value(
        &self,
        path: &VirtualPath,
    ) -> Result<Option<StoredValue>, StorageError> {
        Self::check_scheme(path.scheme())?;
        if path.is_root() {
            return Ok(None);
        }
        match self.read_value(path).await {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(StorageError::NotFound(_)) => {}
            Err(error) => return Err(error),
        }
        if self.has_descendant(path).await? {
            Ok(None)
        } else {
            Err(StorageError::NotFound(path.clone()))
        }
    }

    async fn list_values(
        &self,
        directory: &VirtualPath,
    ) -> Result<Vec<StorageMetadata>, StorageError> {
        if self.read_file_value(directory).await?.is_some() {
            return Err(StorageError::NotDirectory(directory.clone()));
        }
        // All keys share one object store. Bound this scan to the directory's
        // descendants so publication journal checks do not enumerate the
        // entire project database after every edit.
        let prefix = if directory.is_root() {
            directory.to_string()
        } else {
            format!("{directory}/")
        };
        let mut upper = prefix.clone();
        upper.pop(); // The final ASCII '/' is the descendant separator.
        upper.push('0'); // '0' is the next ASCII character after '/'.
        let range = IdbKeyRange::bound_with_lower_open_and_upper_open(
            &JsValue::from_str(&prefix),
            &JsValue::from_str(&upper),
            false,
            true,
        )
        .map_err(|error| js_error("create IndexedDB directory range", error))?;
        let transaction = self
            .database
            .transaction_with_str_and_mode(STORE_NAME, IdbTransactionMode::Readonly)
            .map_err(|error| js_error("start IndexedDB directory list", error))?;
        let completion = TransactionFuture::new(transaction.clone());
        let store = transaction
            .object_store(STORE_NAME)
            .map_err(|error| js_error("open IndexedDB object store", error))?;
        let request = store
            .get_all_keys_with_key(range.as_ref())
            .map_err(|error| js_error("list IndexedDB directory keys", error))?;
        let keys = Array::from(&RequestFuture::new(request).await?);
        completion.await?;
        let entries = keys.iter().map(|key| {
            key.as_string()
                .ok_or_else(|| StorageError::Io {
                    operation: "decode IndexedDB key",
                    message: "stored key is not a string".to_owned(),
                })?
                .parse::<VirtualPath>()
        });
        let mut children = BTreeMap::<VirtualPath, StorageMetadata>::new();
        for path in entries {
            let path = path?;
            if !path.starts_with(directory) || &path == directory {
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
                len: if nested {
                    0
                } else {
                    self.read_value(&path).await?.len()
                },
                is_directory: nested,
                read_only: false,
            });
        }
        Ok(children.into_values().collect())
    }
}

impl AsyncStorage for WebStorage {
    fn capabilities_async(&self, scheme: StorageScheme) -> StorageFuture<'_, StorageCapabilities> {
        Box::pin(async move {
            Self::check_scheme(scheme)?;
            Ok(StorageCapabilities {
                read_only: false,
                range_read: true,
                atomic_replace: true,
                atomic_batch: true,
                durable_flush: false,
                change_observation: false,
            })
        })
    }

    fn read_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            context.check(0)?;
            let bytes = self.read_value(path).await?;
            self.check_size(bytes.len())?;
            context.check(bytes.len())?;
            bytes.copy_range(0, bytes.len(), context).await
        })
    }

    fn read_if_length_matches_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        expected_length: u64,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Option<Vec<u8>>> {
        Box::pin(async move {
            let Some(bytes) = self.read_file_value(path).await? else {
                return Ok(None);
            };
            // 同一已完成事务的值先核长度，再准入并复制到 WASM，不另开事务取正文。
            let length = bytes.len();
            if length != expected_length {
                return Ok(None);
            }
            context.check(0)?;
            self.check_size(length)?;
            context.check(length)?;
            bytes.copy_range(0, length, context).await.map(Some)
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
            let bytes = self.read_value(path).await?;
            let size = bytes.len();
            let end = range.offset.checked_add(range.length).ok_or_else(|| {
                StorageError::InvalidRange {
                    path: path.clone(),
                    offset: range.offset,
                    length: range.length,
                    size,
                }
            })?;
            if end > size {
                return Err(StorageError::InvalidRange {
                    path: path.clone(),
                    offset: range.offset,
                    length: range.length,
                    size,
                });
            }
            self.check_size(range.length)?;
            context.check(range.length)?;
            bytes.copy_range(range.offset, end, context).await
        })
    }

    fn write_atomic_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        bytes: &'a [u8],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.write_bytes(path, bytes, context).await })
    }

    fn apply_batch_atomic_async<'a>(
        &'a self,
        mutations: &'a [StorageMutation],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let mut seen = BTreeSet::new();
            for mutation in mutations {
                let path = mutation.path();
                Self::check_scheme(path.scheme())?;
                if path.is_root() {
                    return Err(StorageError::IsDirectory(path.clone()));
                }
                if !seen.insert(path.clone()) {
                    return Err(StorageError::InvalidPath(format!(
                        "duplicate atomic batch target {path}"
                    )));
                }
                if let StorageMutation::Write { bytes, .. } = mutation {
                    self.check_size(bytes.len() as u64)?;
                    context.check(bytes.len() as u64)?;
                } else {
                    context.check(0)?;
                }
            }

            let transaction = self
                .database
                .transaction_with_str_and_mode(STORE_NAME, IdbTransactionMode::Readwrite)
                .map_err(|error| js_error("start IndexedDB batch transaction", error))?;
            let completion = TransactionFuture::new(transaction.clone());
            let store = transaction
                .object_store(STORE_NAME)
                .map_err(|error| js_error("open IndexedDB object store", error))?;
            let mut requests = Vec::with_capacity(mutations.len());
            for mutation in mutations {
                let request = match mutation {
                    StorageMutation::Write { path, bytes } => StoredValue::for_write(bytes)
                        .and_then(|value| {
                            store
                                .put_with_key(&value, &JsValue::from_str(&path.to_string()))
                                .map_err(|error| js_error("queue IndexedDB batch write", error))
                        }),
                    StorageMutation::Remove { path } => store
                        .delete(&JsValue::from_str(&path.to_string()))
                        .map_err(|error| js_error("queue IndexedDB batch delete", error)),
                };
                let request = request.inspect_err(|_| {
                    // A synchronous failure must not commit requests already queued.
                    let _ = transaction.abort();
                })?;
                requests.push(request);
            }
            for request in requests {
                RequestFuture::new(request).await?;
            }
            completion.await?;
            Ok(())
        })
    }

    fn metadata_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, StorageMetadata> {
        Box::pin(async move {
            let bytes = self.read_file_value(path).await?;
            Ok(StorageMetadata {
                path: path.clone(),
                len: bytes.as_ref().map_or(0, |bytes| bytes.len()),
                is_directory: bytes.is_none(),
                read_only: false,
            })
        })
    }

    fn list_async<'a>(
        &'a self,
        directory: &'a VirtualPath,
    ) -> StorageFuture<'a, Vec<StorageMetadata>> {
        Box::pin(async move { self.list_values(directory).await })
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
            if source == destination {
                // Match Native: validate source existence, cancellation and read budget.
                self.read_async(source, context).await?;
                return Ok(());
            }
            self.copy_async(source, destination, context).await?;
            self.remove_async(source).await
        })
    }

    fn remove_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.remove_value(path).await })
    }

    fn flush_async(&self, scheme: StorageScheme) -> StorageFuture<'_, ()> {
        Box::pin(async move { Self::check_scheme(scheme) })
    }

    fn flush_parent_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            Self::check_scheme(path.scheme())?;
            if path.is_root() {
                return Err(StorageError::IsDirectory(path.clone()));
            }
            // Directories are virtual key prefixes. A transaction over the
            // authoritative store waits for earlier writes/deletions without
            // recreating the entry or relying on an OPFS cache.
            let transaction = self
                .database
                .transaction_with_str_and_mode(STORE_NAME, IdbTransactionMode::Readwrite)
                .map_err(|error| js_error("start IndexedDB parent durability barrier", error))?;
            let completion = TransactionFuture::new(transaction.clone());
            let store = transaction
                .object_store(STORE_NAME)
                .map_err(|error| js_error("open IndexedDB object store", error))?;
            let request = store
                .count_with_key(&JsValue::from_str(&path.to_string()))
                .map_err(|error| js_error("confirm IndexedDB directory entry", error))?;
            RequestFuture::new(request).await?;
            completion.await
        })
    }
}

struct FutureState<T> {
    result: Option<Result<T, StorageError>>,
    waker: Option<Waker>,
}

impl<T> Default for FutureState<T> {
    fn default() -> Self {
        Self {
            result: None,
            waker: None,
        }
    }
}

fn finish<T>(state: &Rc<RefCell<FutureState<T>>>, result: Result<T, StorageError>) {
    let mut state = state.borrow_mut();
    state.result = Some(result);
    if let Some(waker) = state.waker.take() {
        waker.wake();
    }
}

struct RequestFuture {
    request: IdbRequest,
    state: Rc<RefCell<FutureState<JsValue>>>,
    _success: Closure<dyn FnMut(Event)>,
    _error: Closure<dyn FnMut(Event)>,
}

impl RequestFuture {
    fn new(request: IdbRequest) -> Self {
        let state = Rc::new(RefCell::new(FutureState::default()));
        let success_state = state.clone();
        let success_request = request.clone();
        let success = Closure::<dyn FnMut(Event)>::new(move |_event| {
            let result = success_request
                .result()
                .map_err(|error| js_error("complete IndexedDB request", error));
            finish(&success_state, result);
        });
        let error_state = state.clone();
        let error_request = request.clone();
        let error = Closure::<dyn FnMut(Event)>::new(move |_event| {
            let failure = match error_request.error() {
                Ok(Some(error)) => js_error("complete IndexedDB request", error.into()),
                Err(error) => js_error("read IndexedDB request error", error),
                Ok(None) => StorageError::Io {
                    operation: "complete IndexedDB request",
                    message: "IndexedDB request failed without an exception".into(),
                },
            };
            finish(&error_state, Err(failure));
        });
        request.set_onsuccess(Some(success.as_ref().unchecked_ref()));
        request.set_onerror(Some(error.as_ref().unchecked_ref()));
        Self {
            request,
            state,
            _success: success,
            _error: error,
        }
    }
}

impl Future for RequestFuture {
    type Output = Result<JsValue, StorageError>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self.state.borrow_mut();
        if let Some(result) = state.result.take() {
            Poll::Ready(result)
        } else {
            state.waker = Some(context.waker().clone());
            Poll::Pending
        }
    }
}

impl Drop for RequestFuture {
    fn drop(&mut self) {
        self.request.set_onsuccess(None);
        self.request.set_onerror(None);
    }
}

struct TransactionFuture {
    transaction: IdbTransaction,
    state: Rc<RefCell<FutureState<()>>>,
    _complete: Closure<dyn FnMut(Event)>,
    _error: Closure<dyn FnMut(Event)>,
    _abort: Closure<dyn FnMut(Event)>,
}

impl TransactionFuture {
    fn new(transaction: IdbTransaction) -> Self {
        let state = Rc::new(RefCell::new(FutureState::default()));
        let complete_state = state.clone();
        let complete = Closure::<dyn FnMut(Event)>::new(move |_event| {
            finish(&complete_state, Ok(()));
        });
        // Abort is the terminal signal. A request error can bubble before
        // transaction.error is populated; do not replace a known quota error
        // with a generic intermediate event.
        let error = Closure::<dyn FnMut(Event)>::new(move |_event| {});
        let abort_state = state.clone();
        let abort_transaction = transaction.clone();
        let abort = Closure::<dyn FnMut(Event)>::new(move |_event| {
            let failure = abort_transaction.error().map_or_else(
                || StorageError::Io {
                    operation: "commit IndexedDB transaction",
                    message: "IndexedDB transaction was aborted without an exception".into(),
                },
                |error| js_error("commit IndexedDB transaction", error.into()),
            );
            finish(&abort_state, Err(failure));
        });
        transaction.set_oncomplete(Some(complete.as_ref().unchecked_ref()));
        transaction.set_onerror(Some(error.as_ref().unchecked_ref()));
        transaction.set_onabort(Some(abort.as_ref().unchecked_ref()));
        Self {
            transaction,
            state,
            _complete: complete,
            _error: error,
            _abort: abort,
        }
    }
}

impl Future for TransactionFuture {
    type Output = Result<(), StorageError>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self.state.borrow_mut();
        if let Some(result) = state.result.take() {
            Poll::Ready(result)
        } else {
            state.waker = Some(context.waker().clone());
            Poll::Pending
        }
    }
}

impl Drop for TransactionFuture {
    fn drop(&mut self) {
        self.transaction.set_oncomplete(None);
        self.transaction.set_onerror(None);
        self.transaction.set_onabort(None);
    }
}

fn js_error(operation: &'static str, value: JsValue) -> StorageError {
    let property = |name| {
        js_sys::Reflect::get(&value, &JsValue::from_str(name))
            .ok()
            .and_then(|value| value.as_string())
    };
    let name = property("name");
    if name.as_deref() == Some("QuotaExceededError") {
        return StorageError::QuotaExceeded { operation };
    }
    let message = match (name, property("message"), value.as_string()) {
        (Some(name), Some(message), _) => format!("{name}: {message}"),
        (_, _, Some(message)) => message,
        _ => format!("{value:?}"),
    };
    StorageError::Io { operation, message }
}

#[cfg(test)]
mod error_tests {
    use super::*;
    use wasm_bindgen_test::wasm_bindgen_test;
    wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

    #[wasm_bindgen_test]
    fn quota_exhaustion_is_distinct_from_other_browser_abort() {
        let quota =
            web_sys::DomException::new_with_message_and_name("no room", "QuotaExceededError")
                .unwrap();
        assert_eq!(
            js_error("write", quota.into()),
            StorageError::QuotaExceeded { operation: "write" }
        );
        let abort =
            web_sys::DomException::new_with_message_and_name("interrupted", "AbortError").unwrap();
        assert!(
            matches!(js_error("write", abort.into()), StorageError::Io { message, .. }
            if message.contains("AbortError") && message.contains("interrupted"))
        );
    }
}
