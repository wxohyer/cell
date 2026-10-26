use super::*;
use cell_storage::{AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath};
use db::{BlobId, ProjectId};
use serde::{Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, io::Write, sync::Arc};

/// Independent axes; usage is charged before each read/parse/hash/write pass.
/// This models controlled work and storage, not allocator RSS or CPU cycles.
pub(crate) struct Budget {
    visits: u64,
    logical_io: u64,
    work: u64,
    staged: u64,
    resident: u64,
}
impl Budget {
    pub fn cold() -> Self {
        Self {
            visits: 1_000_000,
            logical_io: 2 << 30,
            work: 16 << 30,
            staged: 2 << 30,
            resident: 256 << 20,
        }
    }
    pub fn hot() -> Self {
        Self {
            visits: 256,
            logical_io: 64 << 20,
            work: 256 << 20,
            staged: 64 << 20,
            resident: 64 << 20,
        }
    }
    fn take(axis: &mut u64, n: u64, label: &str) -> Result<()> {
        *axis = axis.checked_sub(n).ok_or_else(|| budget(label))?;
        Ok(())
    }
    pub fn visit(&mut self) -> Result<()> {
        Self::take(&mut self.visits, 1, "object visits / NeedsCold")
    }
    pub fn io(&mut self, n: u64) -> Result<()> {
        Self::take(&mut self.logical_io, n, "logical IO")
    }
    pub fn work(&mut self, n: u64) -> Result<()> {
        Self::take(&mut self.work, n, "object pass work")
    }
    pub fn stage(&mut self, n: u64) -> Result<()> {
        Self::take(&mut self.staged, n, "staging")
    }
    pub fn resident(&mut self, n: u64) -> Result<()> {
        Self::take(&mut self.resident, n, "decoded resident")
    }
}
struct Count {
    count: u64,
    cap: u64,
}
impl Write for Count {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.count = self
            .count
            .checked_add(data.len() as u64)
            .filter(|n| *n <= self.cap)
            .ok_or_else(|| std::io::Error::other("bounded JSON bytes"))?;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
struct Buffer {
    bytes: Vec<u8>,
    cap: usize,
}
impl Write for Buffer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() > self.cap.saturating_sub(self.bytes.len()) {
            return Err(std::io::Error::other("bounded JSON changed"));
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
struct Compare<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl Write for Compare<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let end = self
            .at
            .checked_add(data.len())
            .ok_or_else(|| std::io::Error::other("JSON comparison"))?;
        if self.bytes.get(self.at..end) != Some(data) {
            return Err(std::io::Error::other("noncanonical object bytes"));
        }
        self.at = end;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn profile(role: Role) -> (u16, u64, usize) {
    if role.cap() == CONTROL_BYTES {
        (32, 100_000, 4096)
    } else {
        (96, 16_000_000, role.cap() as usize)
    }
}
pub(crate) fn encode<T: Serialize + ?Sized>(
    value: &T,
    cap: u64,
    b: &mut Budget,
) -> Result<Vec<u8>> {
    require(cap > 0 && cap <= 512 << 20, "JSON encode cap")?;
    let (depth, items) = if cap == CONTROL_BYTES {
        (32, 100_000)
    } else {
        (96, 16_000_000)
    };
    let audit_work =
        crate::recovery_record_transport::audit_native_json(value, cap, depth, items, b.work)?;
    b.work(audit_work)?;
    let mut count = Count {
        count: 0,
        cap: cap.min(b.work),
    };
    serde_json::to_writer(&mut count, value).map_err(io)?;
    b.work(count.count)?;
    b.stage(count.count)?;
    b.work(count.count)?;
    let len = usize::try_from(count.count).map_err(|_| budget("allocation length"))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| budget("JSON allocation"))?;
    let mut output = Buffer { bytes, cap: len };
    serde_json::to_writer(&mut output, value).map_err(io)?;
    require(output.bytes.len() == len, "unstable JSON serializer")?;
    let lexical_work = crate::history_payloads::preflight_transport_lexical_work(
        &output.bytes,
        crate::history_payloads::TransportJsonLimits {
            bytes: cap,
            depth,
            items,
            work: b.work.min(cap.saturating_add(items)),
            string_bytes: if cap == CONTROL_BYTES {
                4096
            } else {
                cap as usize
            },
        },
    )
    .map_err(io)?;
    b.work(lexical_work)?;
    Ok(output.bytes)
}
pub(crate) fn decode<T: DeserializeOwned + Serialize>(
    bytes: &[u8],
    role: Role,
    b: &mut Budget,
) -> Result<T> {
    let (depth, items, string_bytes) = profile(role);
    let lexical = crate::history_payloads::preflight_transport_lexical_work(
        bytes,
        crate::history_payloads::TransportJsonLimits {
            bytes: role.cap(),
            depth,
            items,
            work: b.work.min(role.cap().saturating_add(items)),
            string_bytes,
        },
    )
    .map_err(io)?;
    b.work(lexical)?;
    // Reserve each complete pass BEFORE typed parsing or comparison can
    // allocate/traverse. Lexical admission has already charged its own work.
    let parse_and_compare = (bytes.len() as u64)
        .checked_mul(2)
        .ok_or_else(|| budget("decode pass overflow"))?;
    b.work(parse_and_compare)?;
    b.resident(bytes.len() as u64)?;
    let value: T = serde_json::from_slice(bytes).map_err(io)?;
    let mut compare = Compare { bytes, at: 0 };
    serde_json::to_writer(&mut compare, &value).map_err(io)?;
    require(compare.at == bytes.len(), "noncanonical object suffix")?;
    Ok(value)
}
#[derive(Clone, Default)]
pub(crate) struct ObjectBatch {
    pub objects: BTreeMap<BlobId, Arc<[u8]>>,
    pub refs: BTreeMap<(Role, BlobId), ObjectRef>,
    pub(super) index_nodes: Vec<(std::sync::Weak<super::index::Node>, ObjectRef)>,
    pub(super) history_nodes: Vec<(
        Arc<
            std::sync::Mutex<
                std::collections::HashMap<
                    db::operation_history::WeakHistoryNode<crate::ProjectChangeSet>,
                    ObjectRef,
                >,
            >,
        >,
        db::operation_history::WeakHistoryNode<crate::ProjectChangeSet>,
        ObjectRef,
    )>,
}
impl ObjectBatch {
    pub fn raw(
        &mut self,
        project: ProjectId,
        bytes: Arc<[u8]>,
        b: &mut Budget,
    ) -> Result<ObjectRef> {
        require(
            !bytes.is_empty() && bytes.len() as u64 <= Role::RawBody.cap(),
            "raw body size",
        )?;
        b.work(bytes.len() as u64)?;
        let digest = BlobId::for_bytes(&bytes);
        if !self.objects.contains_key(&digest) {
            b.stage(bytes.len() as u64)?;
        }
        let length = bytes.len() as u64;
        self.objects.entry(digest).or_insert(bytes);
        let reference = ObjectRef {
            role: Role::RawBody,
            version: VERSION,
            project,
            digest,
            length,
        };
        self.refs
            .insert((reference.role, reference.digest), reference.clone());
        Ok(reference)
    }
    pub fn put<T: Serialize>(
        &mut self,
        project: ProjectId,
        role: Role,
        value: &T,
        b: &mut Budget,
    ) -> Result<ObjectRef> {
        require(role != Role::RawBody, "raw body needs byte path")?;
        let envelope = Envelope {
            role,
            version: VERSION,
            project,
            payload: value,
        };
        let bytes = encode(&envelope, role.cap(), b)?;
        b.work(bytes.len() as u64)?;
        let reference = ObjectRef {
            role,
            version: VERSION,
            project,
            digest: BlobId::for_bytes(&bytes),
            length: bytes.len() as u64,
        };
        self.objects
            .entry(reference.digest)
            .or_insert_with(|| Arc::from(bytes));
        self.refs
            .insert((reference.role, reference.digest), reference.clone());
        Ok(reference)
    }
    pub async fn persist<S: AsyncStorage>(&self, storage: &S, b: &mut Budget) -> Result<()> {
        let publisher =
            crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
        for (digest, bytes) in &self.objects {
            b.visit()?;
            // Hash + existing-object verification/write + explicit readback.
            for _ in 0..3 {
                b.work(bytes.len() as u64)?;
            }
            b.io((bytes.len() as u64)
                .checked_mul(3)
                .ok_or_else(|| budget("write IO"))?)?;
            let context = OperationContext::default().with_budget(bytes.len() as u64);
            require(
                publisher
                    .store_resource_object_bounded(bytes, &context)
                    .await
                    .map_err(io)?
                    == *digest,
                "stored object digest",
            )?;
            let path = crate::publication::resource_object_path(*digest).map_err(io)?;
            let actual = storage.read_async(&path, &context).await.map_err(io)?;
            require(actual.as_slice() == bytes.as_ref(), "object readback")?;
        }
        for (cache, node, reference) in &self.history_nodes {
            cache
                .lock()
                .map_err(|_| invalid("history projection cache poisoned"))?
                .insert(node.clone(), reference.clone());
        }
        for (node, reference) in &self.index_nodes {
            if let Some(node) = node.upgrade() {
                node.confirm(reference.clone());
            }
        }
        Ok(())
    }
}
pub(crate) async fn read_raw<S: AsyncStorage>(
    storage: &S,
    reference: &ObjectRef,
    project: ProjectId,
    role: Role,
    b: &mut Budget,
) -> Result<Vec<u8>> {
    reference.check(project, role)?;
    b.visit()?;
    b.io(reference.length)?;
    b.stage(reference.length)?;
    b.work(reference.length)?;
    let path = crate::publication::resource_object_path(reference.digest).map_err(io)?;
    let metadata = storage.metadata_async(&path).await.map_err(io)?;
    require(
        !metadata.is_directory && metadata.len == reference.length,
        "CAS logical length",
    )?;
    let bytes = storage
        .read_async(
            &path,
            &OperationContext::default().with_budget(reference.length),
        )
        .await
        .map_err(io)?;
    require(
        bytes.len() as u64 == reference.length && BlobId::for_bytes(&bytes) == reference.digest,
        "CAS original byte identity",
    )?;
    Ok(bytes)
}
pub(crate) async fn read<S: AsyncStorage, T: DeserializeOwned + Serialize>(
    storage: &S,
    reference: &ObjectRef,
    project: ProjectId,
    role: Role,
    b: &mut Budget,
) -> Result<T> {
    require(
        role != Role::RawBody,
        "raw body cannot be decoded as typed envelope",
    )?;
    let bytes = read_raw(storage, reference, project, role, b).await?;
    let envelope: Envelope<T> = decode(&bytes, role, b)?;
    require(
        envelope.role == role && envelope.version == VERSION && envelope.project == project,
        "object envelope identity",
    )?;
    Ok(envelope.payload)
}
pub(super) async fn head_bytes<S: AsyncStorage>(storage: &S) -> Result<Option<Vec<u8>>> {
    let path = VirtualPath::new(
        StorageScheme::Project,
        crate::publication::PROJECT_HEAD_PATH,
    )
    .map_err(io)?;
    match storage.metadata_async(&path).await {
        Err(StorageError::NotFound(_)) => Ok(None),
        Err(e) => Err(io(e)),
        Ok(m) => {
            require(!m.is_directory && m.len <= CONTROL_BYTES, "HEAD size")?;
            Ok(Some(
                storage
                    .read_async(
                        &path,
                        &OperationContext::default().with_budget(CONTROL_BYTES),
                    )
                    .await
                    .map_err(io)?,
            ))
        }
    }
}

const require: fn(bool, &str) -> Result<()> = |_, _| Ok(());
