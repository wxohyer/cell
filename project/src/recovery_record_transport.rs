//! Opaque transport of the formal RecoveryHistoryRecord projection only.
//! No semantic/domain/auth validation, typed-state restoration, author install,
//! WAL, capability or publication ACK. Body labels and object/permission maps
//! remain declarations. All16 operations, including fault-hook data, are inert.
#![allow(dead_code)]
mod codec;
// Shared mechanical native-value audit; no transport/author admission is conferred.
pub(crate) fn audit_native_json<T: serde::Serialize + ?Sized>(
    value: &T,
    cap: u64,
    depth: u16,
    items: u64,
    work: u64,
) -> std::result::Result<u64, crate::ProjectCommandError> {
    codec::audit_work(value, cap, depth, items, work).map_err(|e| {
        crate::ProjectCommandError::new(crate::ProjectErrorCode::BudgetExceeded, e.to_string())
    })
}

mod io;
#[cfg(test)]
mod tests;
use crate::session_recovery::{RecoveryCopyMeta, RecoveryHistoryRecord};
use crate::{
    ProjectChange, ProjectChangeSet, ProjectDocumentBytes, ProjectResourceOperation,
    ProjectWorkingCopy,
};
use cell_storage::OperationContext;
use db::{AssetId, BlobId, ChangeSetId};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap, sync::Mutex};

type Result<T> = std::result::Result<T, TransportError>;
#[derive(Debug, thiserror::Error)]
enum TransportError {
    #[error("transport limit: {0}")]
    Budget(&'static str),
    #[error("invalid unclassified transport: {0}")]
    Invalid(&'static str),
    #[error("transport arithmetic overflow")]
    Overflow,
    #[error("transport codec rejected input")]
    Codec,
    #[error("transport backend operation failed; planned objects may exist: {0}")]
    Io(#[from] crate::ProjectCommitError),
    #[error("transport storage operation failed; planned objects may exist: {0}")]
    Storage(#[from] cell_storage::StorageError),
}
fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(TransportError::Overflow)
}
fn mul(a: u64, b: u64) -> Result<u64> {
    a.checked_mul(b).ok_or(TransportError::Overflow)
}
fn ensure(ok: bool, why: &'static str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(TransportError::Invalid(why))
    }
}
fn bounded(ok: bool, why: &'static str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(TransportError::Budget(why))
    }
}
const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;
const MANIFEST_VERSION: u32 = 1;
const DATA_VERSION: u32 = 1;
#[derive(Clone, Copy, Debug)]
struct TransportLimits {
    metadata_bytes: u64,
    operations_bytes: u64,
    changes_bytes: u64,
    body_bytes: u64,
    unique_bytes: u64,
    unique_objects: u64,
    operations: u64,
    copies: u64,
    staging: u64,
    work: u64,
    depth: u16,
    items: u64,
}
impl Default for TransportLimits {
    fn default() -> Self {
        Self {
            metadata_bytes: 16 * MIB,
            operations_bytes: 64 * MIB,
            changes_bytes: 64 * MIB,
            body_bytes: 64 * MIB,
            unique_bytes: 256 * MIB,
            unique_objects: 4096,
            operations: 100000,
            copies: 1000000,
            staging: 2 * GIB,
            work: 16 * GIB,
            depth: 96,
            items: 1000000,
        }
    }
}
impl TransportLimits {
    fn validate(self) -> Result<()> {
        for value in [
            self.metadata_bytes,
            self.operations_bytes,
            self.changes_bytes,
            self.body_bytes,
        ] {
            bounded(value > 0 && value <= 512 * MIB, "role bytes")?;
        }
        bounded(
            self.unique_bytes > 0
                && self.unique_bytes <= 2 * GIB
                && self.unique_objects > 0
                && self.unique_objects <= 4096,
            "unique objects/bytes",
        )?;
        bounded(
            self.operations > 0
                && self.operations <= 100000
                && self.copies > 0
                && self.copies <= 1000000,
            "occurrences",
        )?;
        bounded(
            self.staging > 0 && self.staging <= 2 * GIB && self.work > 0 && self.work <= 256 * GIB,
            "staging/work",
        )?;
        bounded(
            self.depth > 0 && self.depth <= 127 && self.items > 0 && self.items <= 16000000,
            "JSON depth/items",
        )
    }
    fn data_bytes(self, kind: DataKind) -> u64 {
        match kind {
            DataKind::Metadata => self.metadata_bytes,
            DataKind::Operations => self.operations_bytes,
            _ => self.changes_bytes,
        }
    }
}
#[derive(Clone, Copy, Debug, Default)]
struct Usage {
    charged_work: u64,
    escrow_work: u64,
    planned_work: u64,
    unique_bytes: u64,
    unique_objects: u64,
    staging_peak: u64,
    operations: u64,
    copies: u64,
}
#[derive(Debug)]
struct Budget {
    limits: TransportLimits,
    usage: Usage,
}
impl Budget {
    fn new(limits: TransportLimits) -> Result<Self> {
        limits.validate()?;
        Ok(Self {
            limits,
            usage: Usage::default(),
        })
    }
    fn work(&mut self, n: u64) -> Result<()> {
        bounded(
            add(add(self.usage.charged_work, self.usage.escrow_work)?, n)? <= self.limits.work,
            "work",
        )?;
        self.usage.charged_work = add(self.usage.charged_work, n)?;
        Ok(())
    }
    fn escrow(&mut self, n: u64) -> Result<()> {
        bounded(
            add(add(self.usage.charged_work, self.usage.escrow_work)?, n)? <= self.limits.work,
            "work escrow",
        )?;
        self.usage.escrow_work = add(self.usage.escrow_work, n)?;
        self.usage.planned_work = add(self.usage.planned_work, n)?;
        Ok(())
    }
    fn charge_escrow(&mut self, n: u64) -> Result<()> {
        ensure(n <= self.usage.escrow_work, "work escrow exhausted")?;
        self.usage.escrow_work -= n;
        self.usage.charged_work = add(self.usage.charged_work, n)?;
        Ok(())
    }
    fn staging(&mut self, u: u64, l: u64, j: u64) -> Result<()> {
        let need = add(add(add(u, mul(4, l)?)?, mul(2, j)?)?, 65536)?;
        bounded(need <= self.limits.staging, "logical staging")?;
        self.usage.staging_peak = self.usage.staging_peak.max(need);
        Ok(())
    }
    fn operation(&mut self) -> Result<()> {
        bounded(
            self.usage.operations < self.limits.operations,
            "operation count",
        )?;
        self.usage.operations += 1;
        Ok(())
    }
    fn copy(&mut self) -> Result<()> {
        bounded(self.usage.copies < self.limits.copies, "copy occurrences")?;
        self.usage.copies += 1;
        Ok(())
    }
}
#[derive(Clone)]
pub(crate) struct FrozenRecoveryProjectionV1(ProjectChangeSet);
impl FrozenRecoveryProjectionV1 {
    pub(crate) fn new(change: ProjectChangeSet) -> Self {
        Self(change)
    }
    fn parts(&self) -> RecoveryProjectionPartsV1<'_> {
        self.0.recovery_projection_parts()
    }
}
pub(crate) struct RecoveryProjectionPartsV1<'a> {
    pub(crate) id: ChangeSetId,
    pub(crate) label: &'a str,
    pub(crate) merge_key: Option<&'a str>,
    pub(crate) affected: &'a [AssetId],
    pub(crate) operations: &'a [ProjectResourceOperation],
    pub(crate) forward: &'a [ProjectChange],
    pub(crate) reverse: &'a [ProjectChange],
    pub(crate) capability: &'a str,
    pub(crate) forward_requirements: &'a [crate::AuthorizationRequirement],
    pub(crate) reverse_requirements: &'a [crate::AuthorizationRequirement],
    pub(crate) staged: &'a BTreeMap<BlobId, u64>,
    pub(crate) new_objects: &'a BTreeMap<BlobId, Vec<u8>>,
    pub(crate) relation: &'a BTreeMap<BlobId, u64>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Namespace {
    PublicationCas,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ManifestRole {
    RecoveryRecordManifest,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DataRole {
    RecoveryRecordData,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Profile {
    CanonicalRecoveryProjectionV1,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DataKind {
    Metadata,
    Operations,
    ForwardChanges,
    ReverseChanges,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransportBytesRefV1 {
    reference_version: u32,
    namespace: Namespace,
    blob: BlobId,
    logical_length: u64,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransportDataRefV1 {
    namespace: Namespace,
    role: DataRole,
    schema_version: u32,
    project: db::ProjectId,
    profile: Profile,
    kind: DataKind,
    blob: BlobId,
    logical_length: u64,
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct RecoveryTransportManifestRefV1 {
    project: db::ProjectId,
    blob: BlobId,
    logical_length: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecoveryRecordTransportManifestV1 {
    role: ManifestRole,
    schema_version: u32,
    project: db::ProjectId,
    profile: Profile,
    metadata: TransportDataRefV1,
    operations: TransportDataRefV1,
    forward_changes: TransportDataRefV1,
    reverse_changes: TransportDataRefV1,
    bodies: Vec<TransportBytesRefV1>,
}
impl RecoveryRecordTransportManifestV1 {
    fn data_refs(&self) -> [&TransportDataRefV1; 4] {
        [
            &self.metadata,
            &self.operations,
            &self.forward_changes,
            &self.reverse_changes,
        ]
    }
    fn inventory(
        &self,
        root: &RecoveryTransportManifestRefV1,
        limits: TransportLimits,
    ) -> Result<Inventory> {
        ensure(
            self.schema_version == 1 && self.project == root.project,
            "manifest version/project",
        )?;
        bounded(
            add(self.bodies.len() as u64, 5)? <= 4096,
            "manifest references",
        )?;
        let mut inv = Inventory::default();
        inv.insert(root.blob, root.logical_length, true, limits)?;
        for (r, kind) in self.data_refs().into_iter().zip([
            DataKind::Metadata,
            DataKind::Operations,
            DataKind::ForwardChanges,
            DataKind::ReverseChanges,
        ]) {
            ensure(
                r.project == root.project && r.schema_version == 1 && r.kind == kind,
                "data ref binding",
            )?;
            bounded(
                r.logical_length > 0 && r.logical_length <= limits.data_bytes(kind),
                "data role bytes",
            )?;
            inv.insert(r.blob, r.logical_length, true, limits)?;
        }
        let mut bodies = BTreeMap::new();
        for r in &self.bodies {
            ensure(r.reference_version == 1, "body ref")?;
            bounded(r.logical_length <= limits.body_bytes, "body role bytes")?;
            ensure(
                bodies.insert(r.blob, r.logical_length).is_none(),
                "duplicate body table",
            )?;
            inv.insert(r.blob, r.logical_length, false, limits)?;
        }
        Ok(inv)
    }
}
#[derive(Default)]
struct Inventory {
    objects: BTreeMap<BlobId, u64>,
    json: BTreeMap<BlobId, u64>,
    u: u64,
    l: u64,
    j: u64,
}
impl Inventory {
    fn insert(
        &mut self,
        hash: BlobId,
        len: u64,
        json: bool,
        limits: TransportLimits,
    ) -> Result<()> {
        if let Some(old) = self.objects.get(&hash) {
            ensure(*old == len, "conflicting object length")?;
        } else {
            bounded(
                (self.objects.len() as u64) < limits.unique_objects,
                "unique objects",
            )?;
            let u = add(self.u, len)?;
            bounded(u <= limits.unique_bytes, "unique bytes")?;
            self.u = u;
            self.l = self.l.max(len);
            self.objects.insert(hash, len);
        }
        if json && self.json.insert(hash, len).is_none() {
            self.j = add(self.j, len)?;
        }
        Ok(())
    }
}
fn required_option<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    Option::deserialize(d)
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransportCopyV1<'a> {
    domain: Cow<'a, str>,
    revision: u64,
    dirty: bool,
    body_index: u32,
    #[serde(deserialize_with = "required_option")]
    observed_working_schema: Option<Cow<'a, str>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransportTombstoneV1<'a> {
    target: Cow<'a, crate::ProjectEntryRef>,
    folders: Cow<'a, [db::AssetPath]>,
    assets: Cow<'a, [AssetId]>,
    dependencies: Cow<'a, [db::DependencyEdge]>,
    entrypoints: Cow<'a, BTreeMap<String, AssetId>>,
    working_copies: BTreeMap<AssetId, TransportCopyV1<'a>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransportResourceTopologyV1<'a> {
    catalog: Cow<'a, db::ResourceCatalog>,
    folders: Cow<'a, std::collections::BTreeSet<db::AssetPath>>,
    tombstones: Vec<TransportTombstoneV1<'a>>,
    entrypoints: Cow<'a, BTreeMap<String, AssetId>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransportResourceBodyTransitionV1<'a> {
    owner: AssetId,
    #[serde(deserialize_with = "required_option")]
    before: Option<TransportCopyV1<'a>>,
    #[serde(deserialize_with = "required_option")]
    after: Option<TransportCopyV1<'a>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum TransportOperationV1<'a> {
    ApplyResourceTopology {
        before: TransportResourceTopologyV1<'a>,
        after: TransportResourceTopologyV1<'a>,
        bodies: Vec<TransportResourceBodyTransitionV1<'a>>,
    },
    SetCheckpoint {
        id: db::ProjectCheckpointId,
        #[serde(deserialize_with = "required_option")]
        before: Option<Cow<'a, db::ProjectCheckpoint>>,
        #[serde(deserialize_with = "required_option")]
        after: Option<Cow<'a, db::ProjectCheckpoint>>,
    },
    SetProjectMetadata {
        before_name: Cow<'a, str>,
        after_name: Cow<'a, str>,
        #[serde(deserialize_with = "required_option")]
        before: Option<Cow<'a, db::ProjectSettingsMetadata>>,
        #[serde(deserialize_with = "required_option")]
        after: Option<Cow<'a, db::ProjectSettingsMetadata>>,
    },
    SetFolder {
        path: Cow<'a, db::AssetPath>,
        before: bool,
        after: bool,
    },
    SetFolderAssetPath {
        id: AssetId,
        before_root: Cow<'a, db::AssetPath>,
        after_root: Cow<'a, db::AssetPath>,
        before_path: Cow<'a, db::AssetPath>,
        after_path: Cow<'a, db::AssetPath>,
    },
    SetAssetPath {
        id: AssetId,
        before_path: Cow<'a, db::AssetPath>,
        after_path: Cow<'a, db::AssetPath>,
        before_display_name: Cow<'a, str>,
        after_display_name: Cow<'a, str>,
    },
    SetAsset {
        id: AssetId,
        #[serde(deserialize_with = "required_option")]
        before: Option<Cow<'a, db::AssetRecord>>,
        #[serde(deserialize_with = "required_option")]
        after: Option<Cow<'a, db::AssetRecord>>,
    },
    SetRetiredAsset {
        id: AssetId,
        #[serde(deserialize_with = "required_option")]
        before: Option<Cow<'a, db::AssetRecord>>,
        #[serde(deserialize_with = "required_option")]
        after: Option<Cow<'a, db::AssetRecord>>,
    },
    SetDependencies {
        before: Cow<'a, [db::DependencyEdge]>,
        after: Cow<'a, [db::DependencyEdge]>,
    },
    SetTombstone {
        target: Cow<'a, crate::ProjectEntryRef>,
        #[serde(deserialize_with = "required_option")]
        before: Option<TransportTombstoneV1<'a>>,
        #[serde(deserialize_with = "required_option")]
        after: Option<TransportTombstoneV1<'a>>,
    },
    SetEntrypoint {
        role: Cow<'a, str>,
        #[serde(deserialize_with = "required_option")]
        before: Option<AssetId>,
        #[serde(deserialize_with = "required_option")]
        after: Option<AssetId>,
    },
    SetCatalogUpdatedAt {
        before: chrono::DateTime<chrono::Utc>,
        after: chrono::DateTime<chrono::Utc>,
    },
    SetWorkingCopy {
        asset: AssetId,
        #[serde(deserialize_with = "required_option")]
        before: Option<TransportCopyV1<'a>>,
        #[serde(deserialize_with = "required_option")]
        after: Option<TransportCopyV1<'a>>,
    },
    ApplyDomainDelta {
        asset: AssetId,
        schema: Cow<'a, str>,
        before: Cow<'a, RecoveryCopyMeta>,
        after: Cow<'a, RecoveryCopyMeta>,
        delta: Cow<'a, serde_json::Value>,
        reversed: bool,
    },
    SetRevisionRecord {
        id: db::AssetRevisionId,
        #[serde(deserialize_with = "required_option")]
        before: Option<Cow<'a, db::AssetRevision>>,
        #[serde(deserialize_with = "required_option")]
        after: Option<Cow<'a, db::AssetRevision>>,
    },
    InjectedFailure {
        message: Cow<'a, str>,
    },
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum RecoveryRecordDataV1<'a> {
    Metadata {
        id: ChangeSetId,
        label: Cow<'a, str>,
        #[serde(deserialize_with = "required_option")]
        merge_key: Option<Cow<'a, str>>,
        affected_assets: Cow<'a, [AssetId]>,
        capability: Cow<'a, str>,
        forward_requirements: Cow<'a, [crate::AuthorizationRequirement]>,
        reverse_requirements: Cow<'a, [crate::AuthorizationRequirement]>,
        objects: Cow<'a, BTreeMap<BlobId, u64>>,
    },
    Operations {
        operations: Vec<TransportOperationV1<'a>>,
    },
    ForwardChanges {
        changes: Cow<'a, [ProjectChange]>,
    },
    ReverseChanges {
        changes: Cow<'a, [ProjectChange]>,
    },
}
impl RecoveryRecordDataV1<'_> {
    fn kind(&self) -> DataKind {
        match self {
            Self::Metadata { .. } => DataKind::Metadata,
            Self::Operations { .. } => DataKind::Operations,
            Self::ForwardChanges { .. } => DataKind::ForwardChanges,
            Self::ReverseChanges { .. } => DataKind::ReverseChanges,
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecoveryRecordDataObjectV1<'a> {
    role: DataRole,
    schema_version: u32,
    project: db::ProjectId,
    profile: Profile,
    data: RecoveryRecordDataV1<'a>,
}
#[derive(Debug)]
struct PlannedObject {
    hash: BlobId,
    len: u64,
    bytes: PlannedBytes,
}
#[derive(Debug)]
enum PlannedBytes {
    Body(ProjectDocumentBytes),
    Json(Vec<u8>),
}
impl PlannedObject {
    fn bytes(&self) -> Result<&[u8]> {
        match &self.bytes {
            PlannedBytes::Body(b) => b
                .materialize(usize::try_from(self.len).map_err(|_| TransportError::Overflow)?)
                .map_err(|_| TransportError::Budget("body projection")),
            PlannedBytes::Json(b) => Ok(b),
        }
    }
}
#[derive(Debug)]
struct PreparedRecoveryTransportV1 {
    root: RecoveryTransportManifestRefV1,
    manifest: RecoveryRecordTransportManifestV1,
    objects: BTreeMap<BlobId, PlannedObject>,
    budget: Mutex<Budget>,
}
#[derive(Debug)]
struct ResolvedRecoveryTransportV1 {
    record: RecoveryHistoryRecord,
    observed_working_schemas: Vec<Option<String>>,
    usage: Usage,
}
#[derive(Clone, Copy, Default)]
struct PersistOptions {
    parent_barrier: bool,
}
#[derive(Debug)]
struct RecoveryTransportReceiptV1 {
    root: RecoveryTransportManifestRefV1,
    parent_barrier_completed: bool,
    durable_flush: bool,
    usage: Usage,
}

struct Builder {
    project: db::ProjectId,
    b: Budget,
    inv: Inventory,
    objects: BTreeMap<BlobId, PlannedObject>,
    bodies: Vec<TransportBytesRefV1>,
    by_hash: BTreeMap<BlobId, u32>,
    by_root: BTreeMap<crate::ProjectDocumentRootId, u32>,
}
impl Builder {
    fn insert(&mut self, bytes: PlannedBytes, json: bool) -> Result<(BlobId, u64)> {
        let raw = match &bytes {
            PlannedBytes::Body(b) => b
                .materialize(
                    usize::try_from(self.b.limits.body_bytes)
                        .map_err(|_| TransportError::Overflow)?,
                )
                .map_err(|_| TransportError::Budget("body materialize"))?,
            PlannedBytes::Json(b) => b,
        };
        let len = u64::try_from(raw.len()).map_err(|_| TransportError::Overflow)?;
        self.b.work(len)?;
        let hash = BlobId::for_bytes(raw);
        if let Some(old) = self.objects.get(&hash) {
            ensure(old.len == len, "hash length conflict")?;
            self.b.work(len)?;
            ensure(old.bytes()? == raw, "hash content conflict")?;
        } else {
            self.inv.insert(hash, len, json, self.b.limits)?;
            self.objects
                .insert(hash, PlannedObject { hash, len, bytes });
        }
        if json && !self.inv.json.contains_key(&hash) {
            self.inv.json.insert(hash, len);
            self.inv.j = add(self.inv.j, len)?;
        }
        self.b.staging(self.inv.u, self.inv.l, self.inv.j)?;
        Ok((hash, len))
    }
    fn copy<'a>(&mut self, c: &'a ProjectWorkingCopy) -> Result<TransportCopyV1<'a>> {
        self.b.copy()?;
        self.b.work(1)?;
        let index = if let Some(index) = self.by_root.get(&c.bytes.root_identity()) {
            *index
        } else {
            let upper =
                u64::try_from(c.bytes.size_upper_bound()).map_err(|_| TransportError::Overflow)?;
            bounded(upper <= self.b.limits.body_bytes, "body upper bound")?;
            self.b
                .staging(add(self.inv.u, upper)?, self.inv.l.max(upper), self.inv.j)?;
            self.b.work(upper)?;
            let (hash, len) = self.insert(PlannedBytes::Body(c.bytes.clone()), false)?;
            let index = if let Some(i) = self.by_hash.get(&hash) {
                *i
            } else {
                bounded(self.bodies.len() < 4091, "body table count")?;
                let i = u32::try_from(self.bodies.len()).map_err(|_| TransportError::Overflow)?;
                self.bodies.push(TransportBytesRefV1 {
                    reference_version: 1,
                    namespace: Namespace::PublicationCas,
                    blob: hash,
                    logical_length: len,
                });
                self.by_hash.insert(hash, i);
                i
            };
            self.by_root.insert(c.bytes.root_identity(), index);
            index
        };
        Ok(TransportCopyV1 {
            domain: Cow::Borrowed(&c.domain),
            revision: c.revision,
            dirty: c.dirty,
            body_index: index,
            observed_working_schema: c.bytes.working_state().map(|s| Cow::Borrowed(s.schema())),
        })
    }
    fn tombstone<'a>(
        &mut self,
        t: &'a crate::ProjectResourceTombstone,
    ) -> Result<TransportTombstoneV1<'a>> {
        let mut copies = BTreeMap::new();
        for (id, copy) in &t.working_copies {
            copies.insert(*id, self.copy(copy)?);
        }
        Ok(TransportTombstoneV1 {
            target: Cow::Borrowed(&t.target),
            folders: Cow::Borrowed(&t.folders),
            assets: Cow::Borrowed(&t.assets),
            dependencies: Cow::Borrowed(&t.dependencies),
            entrypoints: Cow::Borrowed(&t.entrypoints),
            working_copies: copies,
        })
    }
    fn topology<'a>(
        &mut self,
        source: &'a crate::ProjectResourceTopologyState,
    ) -> Result<TransportResourceTopologyV1<'a>> {
        let mut tombstones = Vec::with_capacity(source.tombstones.len());
        for entry in &source.tombstones {
            tombstones.push(self.tombstone(entry)?);
        }
        Ok(TransportResourceTopologyV1 {
            catalog: Cow::Borrowed(&source.catalog),
            folders: Cow::Borrowed(&source.folders),
            tombstones,
            entrypoints: Cow::Borrowed(&source.entrypoints),
        })
    }
    fn op<'a>(&mut self, o: &'a ProjectResourceOperation) -> Result<TransportOperationV1<'a>> {
        self.b.operation()?;
        self.b.work(1)?;
        use ProjectResourceOperation as P;
        use TransportOperationV1 as W;
        Ok(match o {
            P::ApplyResourceTopology {
                before,
                after,
                bodies,
            } => {
                let metadata = add(
                    mul(
                        add(
                            before.tombstones.len() as u64,
                            after.tombstones.len() as u64,
                        )?,
                        std::mem::size_of::<TransportTombstoneV1<'_>>() as u64,
                    )?,
                    mul(
                        bodies.len() as u64,
                        std::mem::size_of::<TransportResourceBodyTransitionV1<'_>>() as u64,
                    )?,
                )?;
                self.b.work(metadata)?;
                self.b.staging(
                    add(self.inv.u, metadata)?,
                    self.inv.l.max(metadata),
                    self.inv.j,
                )?;
                let before = self.topology(before)?;
                let after = self.topology(after)?;
                let mut transitions = Vec::with_capacity(bodies.len());
                for body in bodies {
                    transitions.push(TransportResourceBodyTransitionV1 {
                        owner: body.owner,
                        before: body
                            .before
                            .as_ref()
                            .map(|copy| self.copy(copy))
                            .transpose()?,
                        after: body
                            .after
                            .as_ref()
                            .map(|copy| self.copy(copy))
                            .transpose()?,
                    });
                }
                W::ApplyResourceTopology {
                    before,
                    after,
                    bodies: transitions,
                }
            }
            P::SetCheckpoint { id, before, after } => W::SetCheckpoint {
                id: *id,
                before: before.as_deref().map(Cow::Borrowed),
                after: after.as_deref().map(Cow::Borrowed),
            },
            P::SetProjectMetadata {
                before_name,
                after_name,
                before,
                after,
            } => W::SetProjectMetadata {
                before_name: Cow::Borrowed(before_name),
                after_name: Cow::Borrowed(after_name),
                before: before.as_ref().map(Cow::Borrowed),
                after: after.as_ref().map(Cow::Borrowed),
            },
            P::SetFolder {
                path,
                before,
                after,
            } => W::SetFolder {
                path: Cow::Borrowed(path),
                before: *before,
                after: *after,
            },
            P::SetFolderAssetPath {
                id,
                before_root,
                after_root,
                before_path,
                after_path,
            } => W::SetFolderAssetPath {
                id: *id,
                before_root: Cow::Borrowed(before_root),
                after_root: Cow::Borrowed(after_root),
                before_path: Cow::Borrowed(before_path),
                after_path: Cow::Borrowed(after_path),
            },
            P::SetAssetPath {
                id,
                before_path,
                after_path,
                before_display_name,
                after_display_name,
            } => W::SetAssetPath {
                id: *id,
                before_path: Cow::Borrowed(before_path),
                after_path: Cow::Borrowed(after_path),
                before_display_name: Cow::Borrowed(before_display_name),
                after_display_name: Cow::Borrowed(after_display_name),
            },
            P::SetAsset { id, before, after } => W::SetAsset {
                id: *id,
                before: before.as_deref().map(Cow::Borrowed),
                after: after.as_deref().map(Cow::Borrowed),
            },
            P::SetRetiredAsset { id, before, after } => W::SetRetiredAsset {
                id: *id,
                before: before.as_deref().map(Cow::Borrowed),
                after: after.as_deref().map(Cow::Borrowed),
            },
            P::SetDependencies { before, after } => W::SetDependencies {
                before: Cow::Borrowed(before),
                after: Cow::Borrowed(after),
            },
            P::SetTombstone {
                target,
                before,
                after,
            } => W::SetTombstone {
                target: Cow::Borrowed(target),
                before: before.as_deref().map(|t| self.tombstone(t)).transpose()?,
                after: after.as_deref().map(|t| self.tombstone(t)).transpose()?,
            },
            P::SetEntrypoint {
                role,
                before,
                after,
            } => W::SetEntrypoint {
                role: Cow::Borrowed(role),
                before: *before,
                after: *after,
            },
            P::SetCatalogUpdatedAt { before, after } => W::SetCatalogUpdatedAt {
                before: *before,
                after: *after,
            },
            P::SetWorkingCopy {
                asset,
                before,
                after,
            } => W::SetWorkingCopy {
                asset: *asset,
                before: before.as_deref().map(|c| self.copy(c)).transpose()?,
                after: after.as_deref().map(|c| self.copy(c)).transpose()?,
            },
            P::ApplyDomainDelta {
                asset,
                schema,
                before,
                after,
                delta,
                reversed,
            } => W::ApplyDomainDelta {
                asset: *asset,
                schema: Cow::Borrowed(schema),
                before: Cow::Borrowed(before),
                after: Cow::Borrowed(after),
                delta: Cow::Borrowed(delta),
                reversed: *reversed,
            },
            P::SetRevisionRecord { id, before, after } => W::SetRevisionRecord {
                id: *id,
                before: before.as_deref().map(Cow::Borrowed),
                after: after.as_deref().map(Cow::Borrowed),
            },
            P::InjectedFailure { message } => W::InjectedFailure {
                message: Cow::Borrowed(message),
            },
        })
    }
    fn data(&mut self, data: RecoveryRecordDataV1<'_>) -> Result<TransportDataRefV1> {
        let kind = data.kind();
        let object = RecoveryRecordDataObjectV1 {
            role: DataRole::RecoveryRecordData,
            schema_version: DATA_VERSION,
            project: self.project,
            profile: Profile::CanonicalRecoveryProjectionV1,
            data,
        };
        let bytes = codec::encode(
            &object,
            self.b.limits.data_bytes(kind),
            false,
            &mut self.b,
            &self.inv,
        )?;
        let (hash, len) = self.insert(PlannedBytes::Json(bytes), true)?;
        Ok(TransportDataRefV1 {
            namespace: Namespace::PublicationCas,
            role: DataRole::RecoveryRecordData,
            schema_version: 1,
            project: self.project,
            profile: Profile::CanonicalRecoveryProjectionV1,
            kind,
            blob: hash,
            logical_length: len,
        })
    }
}
// The source maps are borrowed until declaration admission has completed.
// Their order implements EXACT existing recovery_record precedence, with no
// resource reads and no temporary merged allocation during the counting pass.
struct DeclarationUnion<'a> {
    staged: &'a BTreeMap<BlobId, u64>,
    new_objects: &'a BTreeMap<BlobId, Vec<u8>>,
    relation: &'a BTreeMap<BlobId, u64>,
}
struct DeclarationIter<'a> {
    staged: std::iter::Peekable<std::collections::btree_map::Iter<'a, BlobId, u64>>,
    new_objects: std::iter::Peekable<std::collections::btree_map::Iter<'a, BlobId, Vec<u8>>>,
    relation: std::iter::Peekable<std::collections::btree_map::Iter<'a, BlobId, u64>>,
}
impl DeclarationUnion<'_> {
    fn iter(&self) -> DeclarationIter<'_> {
        DeclarationIter {
            staged: self.staged.iter().peekable(),
            new_objects: self.new_objects.iter().peekable(),
            relation: self.relation.iter().peekable(),
        }
    }
}
impl Iterator for DeclarationIter<'_> {
    type Item = Result<(BlobId, u64)>;
    fn next(&mut self) -> Option<Self::Item> {
        let key = [
            self.staged.peek().map(|(h, _)| **h),
            self.new_objects.peek().map(|(h, _)| **h),
            self.relation.peek().map(|(h, _)| **h),
        ]
        .into_iter()
        .flatten()
        .min()?;
        let mut value = None;
        if self.staged.peek().is_some_and(|(h, _)| **h == key) {
            value = Some(*self.staged.next()?.1);
        }
        if self.new_objects.peek().is_some_and(|(h, _)| **h == key) {
            let bytes = self.new_objects.next()?.1;
            value = Some(match u64::try_from(bytes.len()) {
                Ok(n) => n,
                Err(_) => return Some(Err(TransportError::Overflow)),
            });
        }
        if self.relation.peek().is_some_and(|(h, _)| **h == key) {
            value = Some(*self.relation.next()?.1);
        }
        Some(
            value
                .map(|n| (key, n))
                .ok_or(TransportError::Invalid("declaration iterator")),
        )
    }
}
impl Serialize for DeclarationUnion<'_> {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap as _;
        let mut map = serializer.serialize_map(None)?;
        for item in self.iter() {
            let (hash, len) = item.map_err(serde::ser::Error::custom)?;
            map.serialize_entry(&hash, &len)?;
        }
        map.end()
    }
}
#[cfg(test)]
std::thread_local! { static UNION_CONSTRUCTION_ENTRIES:std::cell::Cell<u64>=const {std::cell::Cell::new(0)}; }
#[cfg(test)]
fn reset_union_construction_probe() {
    UNION_CONSTRUCTION_ENTRIES.with(|n| n.set(0));
}
#[cfg(test)]
fn union_constructed_entries() -> u64 {
    UNION_CONSTRUCTION_ENTRIES.with(std::cell::Cell::get)
}
fn admitted_declarations(
    p: &RecoveryProjectionPartsV1<'_>,
    b: &mut Budget,
    inv: &Inventory,
) -> Result<BTreeMap<BlobId, u64>> {
    let count = |n: usize| u64::try_from(n).map_err(|_| TransportError::Overflow);
    let occurrences = add(
        add(count(p.staged.len())?, count(p.new_objects.len())?)?,
        count(p.relation.len())?,
    )?;
    bounded(occurrences <= b.limits.items, "declaration occurrences")?;
    // Two actual source traversals: borrowed counting merge, then construction.
    // Reserve both and the output-count pass BEFORE any traversal/allocation.
    b.work(add(mul(occurrences, 2)?, b.limits.metadata_bytes)?)?;
    let borrowed = DeclarationUnion {
        staged: p.staged,
        new_objects: p.new_objects,
        relation: p.relation,
    };
    let encoded = codec::declaration_encoded_len(&borrowed, b.limits.metadata_bytes)?;
    b.staging(
        add(inv.u, encoded)?,
        inv.l.max(encoded),
        add(inv.j, encoded)?,
    )?;
    #[cfg(test)]
    UNION_CONSTRUCTION_ENTRIES
        .with(|n| n.set(n.get().checked_add(occurrences).unwrap_or(u64::MAX)));
    let mut objects = p.staged.clone();
    for (hash, bytes) in p.new_objects {
        objects.insert(
            *hash,
            u64::try_from(bytes.len()).map_err(|_| TransportError::Overflow)?,
        );
    }
    objects.extend(p.relation.iter().map(|(h, n)| (*h, *n)));
    Ok(objects)
}
fn prepare_recovery_transport(
    frozen: &FrozenRecoveryProjectionV1,
    project: db::ProjectId,
    limits: TransportLimits,
) -> Result<PreparedRecoveryTransportV1> {
    let p = frozen.parts();
    ensure(
        p.label.len() <= 4096
            && p.capability.len() <= 128
            && p.merge_key.is_none_or(|s| s.len() <= 4096),
        "archive field bounds",
    )?;
    bounded(
        p.operations.len() as u64 <= limits.operations,
        "operation count",
    )?;
    let mut builder = Builder {
        project,
        b: Budget::new(limits)?,
        inv: Inventory::default(),
        objects: BTreeMap::new(),
        bodies: vec![],
        by_hash: BTreeMap::new(),
        by_root: BTreeMap::new(),
    };
    let objects = admitted_declarations(&p, &mut builder.b, &builder.inv)?;
    let mut operations = Vec::new();
    for op in p.operations {
        operations.push(builder.op(op)?);
    }
    let metadata = builder.data(RecoveryRecordDataV1::Metadata {
        id: p.id,
        label: Cow::Borrowed(p.label),
        merge_key: p.merge_key.map(Cow::Borrowed),
        affected_assets: Cow::Borrowed(p.affected),
        capability: Cow::Borrowed(p.capability),
        forward_requirements: Cow::Borrowed(p.forward_requirements),
        reverse_requirements: Cow::Borrowed(p.reverse_requirements),
        objects: Cow::Owned(objects),
    })?;
    let operations = builder.data(RecoveryRecordDataV1::Operations { operations })?;
    let forward_changes = builder.data(RecoveryRecordDataV1::ForwardChanges {
        changes: Cow::Borrowed(p.forward),
    })?;
    let reverse_changes = builder.data(RecoveryRecordDataV1::ReverseChanges {
        changes: Cow::Borrowed(p.reverse),
    })?;
    let manifest = RecoveryRecordTransportManifestV1 {
        role: ManifestRole::RecoveryRecordManifest,
        schema_version: MANIFEST_VERSION,
        project,
        profile: Profile::CanonicalRecoveryProjectionV1,
        metadata,
        operations,
        forward_changes,
        reverse_changes,
        bodies: std::mem::take(&mut builder.bodies),
    };
    let bytes = codec::encode(&manifest, MIB, true, &mut builder.b, &builder.inv)?;
    let (hash, len) = builder.insert(PlannedBytes::Json(bytes), true)?;
    let root = RecoveryTransportManifestRefV1 {
        project,
        blob: hash,
        logical_length: len,
    };
    let inv = manifest.inventory(&root, limits)?;
    builder.b.staging(inv.u, inv.l, inv.j)?;
    builder.b.usage.unique_bytes = inv.u;
    builder.b.usage.unique_objects = inv.objects.len() as u64;
    Ok(PreparedRecoveryTransportV1 {
        root,
        manifest,
        objects: builder.objects,
        budget: Mutex::new(builder.b),
    })
}
impl TransportCopyV1<'_> {
    fn hydrate(
        self,
        bodies: &[ProjectDocumentBytes],
        labels: &mut Vec<Option<String>>,
    ) -> Result<ProjectWorkingCopy> {
        let body = bodies
            .get(self.body_index as usize)
            .ok_or(TransportError::Invalid("body index"))?;
        labels.push(self.observed_working_schema.map(Cow::into_owned));
        Ok(ProjectWorkingCopy {
            domain: self.domain.into_owned(),
            revision: self.revision,
            dirty: self.dirty,
            bytes: body.clone(),
        })
    }
}
impl TransportTombstoneV1<'_> {
    fn hydrate(
        self,
        bodies: &[ProjectDocumentBytes],
        labels: &mut Vec<Option<String>>,
    ) -> Result<crate::ProjectResourceTombstone> {
        let mut copies = BTreeMap::new();
        for (id, copy) in self.working_copies {
            copies.insert(id, copy.hydrate(bodies, labels)?);
        }
        Ok(crate::ProjectResourceTombstone {
            target: self.target.into_owned(),
            folders: self.folders.into_owned(),
            assets: self.assets.into_owned(),
            dependencies: self.dependencies.into_owned(),
            entrypoints: self.entrypoints.into_owned(),
            working_copies: copies,
        })
    }
}
impl TransportResourceTopologyV1<'_> {
    fn hydrate(
        self,
        bodies: &[ProjectDocumentBytes],
        labels: &mut Vec<Option<String>>,
    ) -> Result<crate::ProjectResourceTopologyState> {
        let mut tombstones = Vec::with_capacity(self.tombstones.len());
        for entry in self.tombstones {
            tombstones.push(entry.hydrate(bodies, labels)?);
        }
        Ok(crate::ProjectResourceTopologyState {
            catalog: self.catalog.into_owned(),
            folders: self.folders.into_owned(),
            tombstones,
            entrypoints: self.entrypoints.into_owned(),
        })
    }
}
impl TransportOperationV1<'_> {
    fn hydrate(
        self,
        bodies: &[ProjectDocumentBytes],
        labels: &mut Vec<Option<String>>,
    ) -> Result<ProjectResourceOperation> {
        use ProjectResourceOperation as P;
        use TransportOperationV1 as W;
        Ok(match self {
            W::ApplyResourceTopology {
                before,
                after,
                bodies: transitions,
            } => {
                let before = Box::new(before.hydrate(bodies, labels)?);
                let after = Box::new(after.hydrate(bodies, labels)?);
                let mut hydrated = Vec::with_capacity(transitions.len());
                for transition in transitions {
                    hydrated.push(crate::ProjectResourceBodyTransition {
                        owner: transition.owner,
                        before: transition
                            .before
                            .map(|copy| copy.hydrate(bodies, labels))
                            .transpose()?,
                        after: transition
                            .after
                            .map(|copy| copy.hydrate(bodies, labels))
                            .transpose()?,
                    });
                }
                P::ApplyResourceTopology {
                    before,
                    after,
                    bodies: hydrated,
                }
            }
            W::SetCheckpoint { id, before, after } => P::SetCheckpoint {
                id,
                before: before.map(|v| Box::new(v.into_owned())),
                after: after.map(|v| Box::new(v.into_owned())),
            },
            W::SetProjectMetadata {
                before_name,
                after_name,
                before,
                after,
            } => P::SetProjectMetadata {
                before_name: before_name.into_owned(),
                after_name: after_name.into_owned(),
                before: before.map(Cow::into_owned),
                after: after.map(Cow::into_owned),
            },
            W::SetFolder {
                path,
                before,
                after,
            } => P::SetFolder {
                path: path.into_owned(),
                before,
                after,
            },
            W::SetFolderAssetPath {
                id,
                before_root,
                after_root,
                before_path,
                after_path,
            } => P::SetFolderAssetPath {
                id,
                before_root: before_root.into_owned(),
                after_root: after_root.into_owned(),
                before_path: before_path.into_owned(),
                after_path: after_path.into_owned(),
            },
            W::SetAssetPath {
                id,
                before_path,
                after_path,
                before_display_name,
                after_display_name,
            } => P::SetAssetPath {
                id,
                before_path: before_path.into_owned(),
                after_path: after_path.into_owned(),
                before_display_name: before_display_name.into_owned(),
                after_display_name: after_display_name.into_owned(),
            },
            W::SetAsset { id, before, after } => P::SetAsset {
                id,
                before: before.map(|v| Box::new(v.into_owned())),
                after: after.map(|v| Box::new(v.into_owned())),
            },
            W::SetRetiredAsset { id, before, after } => P::SetRetiredAsset {
                id,
                before: before.map(|v| Box::new(v.into_owned())),
                after: after.map(|v| Box::new(v.into_owned())),
            },
            W::SetDependencies { before, after } => P::SetDependencies {
                before: before.into_owned(),
                after: after.into_owned(),
            },
            W::SetTombstone {
                target,
                before,
                after,
            } => P::SetTombstone {
                target: target.into_owned(),
                before: before
                    .map(|t| t.hydrate(bodies, labels).map(Box::new))
                    .transpose()?,
                after: after
                    .map(|t| t.hydrate(bodies, labels).map(Box::new))
                    .transpose()?,
            },
            W::SetEntrypoint {
                role,
                before,
                after,
            } => P::SetEntrypoint {
                role: role.into_owned(),
                before,
                after,
            },
            W::SetCatalogUpdatedAt { before, after } => P::SetCatalogUpdatedAt { before, after },
            W::SetWorkingCopy {
                asset,
                before,
                after,
            } => P::SetWorkingCopy {
                asset,
                before: before
                    .map(|c| c.hydrate(bodies, labels).map(Box::new))
                    .transpose()?,
                after: after
                    .map(|c| c.hydrate(bodies, labels).map(Box::new))
                    .transpose()?,
            },
            W::ApplyDomainDelta {
                asset,
                schema,
                before,
                after,
                delta,
                reversed,
            } => P::ApplyDomainDelta {
                asset,
                schema: schema.into_owned(),
                before: before.into_owned(),
                after: after.into_owned(),
                delta: delta.into_owned(),
                reversed,
            },
            W::SetRevisionRecord { id, before, after } => P::SetRevisionRecord {
                id,
                before: before.map(|v| Box::new(v.into_owned())),
                after: after.map(|v| Box::new(v.into_owned())),
            },
            W::InjectedFailure { message } => P::InjectedFailure {
                message: message.into_owned(),
            },
        })
    }
}
