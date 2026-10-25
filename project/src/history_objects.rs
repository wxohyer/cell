//! P3.0a immutable history wire contracts and bounded, storage-free codecs.
//!
//! This module is deliberately unwired: it neither advertises capabilities nor
//! changes the live history, migration, save, recovery, or authorization paths.
//! A successful decode proves local shape and exact byte identity only. A future
//! trusted resolver must check existence, domain semantics, authorization, source
//! provenance, cycles, unique live entries, reachable counts and closure charges.
//! In particular, declared accounting/provenance is never admission credit.
//!
//! Writer encoding is compact UTF-8 JSON in declaration order, without maps,
//! optional omitted fields, floats, or arbitrary JSON values. IDs hash these exact
//! logical bytes, including header role/version/project, before any compression.
//! Decoders accept valid noncanonical JSON but verify its ORIGINAL bytes; encoding
//! a parsed value creates a potentially different object, never its original ID.

use std::collections::BTreeSet;
use std::io::Write;

use cell_permission::PrincipalId;
use db::{AssetId, AssetRevisionId, BlobId, ChangeSetId, ProjectId};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{ProjectCommandId, ProjectEditSessionId};

/// Future capabilities only. These are NOT in the product's supported set.
pub const FUTURE_HISTORY_CAPABILITY: &str = "cell.project.history-roots.v2";
pub const FUTURE_WAL_CAPABILITY: &str = "cell.project.wal.v2";
pub const OBJECT_SCHEMA_VERSION: u32 = 1;
pub const WAL_SCHEMA_VERSION: u32 = 2;
pub const ACCOUNTING_POLICY_VERSION: u32 = 1;
pub const HISTORY_MAX_ENTRIES: u64 = 1_000;
pub const HISTORY_MAX_LOGICAL_BYTES: u64 = 64 * 1024 * 1024;
pub const WAL_CHECKPOINT_FRAMES: u64 = 256;
pub const WAL_CHECKPOINT_NEW_LOGICAL_BYTES: u64 = 8 * 1024 * 1024;
pub const WAL_MAX_UNCOVERED_LOGICAL_BYTES: u64 = 64 * 1024 * 1024;
pub const MATERIALIZE_CACHE_BYTES: u64 = 64 * 1024 * 1024;
pub const STAGING_RESERVATION_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const TERMINAL_DETAIL_ENTRIES: u64 = 4_096;
pub const TERMINAL_DETAIL_BYTES: u64 = 16 * 1024 * 1024;
pub const TERMINAL_DETAIL_MAX_AGE_SECONDS: u64 = 7 * 24 * 60 * 60;
// Pending/Unknown deliberately have NO expiry constant or TTL transition here.

/// Single-frame envelope: magic[8], payload_length:u64 LE, CRC32:u32 LE,
/// payload. CRC32 covers magic + length + payload (everything except CRC).
/// CRC is corruption detection, not authentication. This differs from CELLRCB1.
pub const WAL_FRAME_MAGIC: [u8; 8] = *b"CELLWAL2";
pub const WAL_FRAME_HEADER_BYTES: usize = 20;
pub const MAX_CODEC_BYTES: u64 = 1024 * 1024;
/// Reference declaration safety ceiling, matching the existing recovery object's
/// 512 MiB byte ceiling. This neither admits that size as an author document nor
/// validates domain capacity. Control DTOs remain <=1 MiB; logical closure quotas
/// and domain limits are separate. Initial Legacy baseline is separately charged.
pub const MAX_LOGICAL_OBJECT_BYTES: u64 = 512 * 1024 * 1024;
const MAX_CODEC_DEPTH: u32 = 64;
const MAX_CODEC_ITEMS: u64 = 100_000;
const MAX_CODEC_REFS: usize = 4_096;
const MAX_CODEC_STRING_BYTES: usize = 4_096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CodecLimits {
    pub bytes: u64,
    pub depth: u32,
    /// Conservative JSON lexical token budget, including keys and punctuation.
    pub items: u64,
    /// One unit per scanned byte plus one per lexical token.
    pub work: u64,
    pub references: usize,
    pub string_bytes: usize,
}
impl Default for CodecLimits {
    fn default() -> Self {
        Self {
            bytes: MAX_CODEC_BYTES,
            depth: 32,
            items: MAX_CODEC_ITEMS,
            work: MAX_CODEC_BYTES + MAX_CODEC_ITEMS,
            references: MAX_CODEC_REFS,
            string_bytes: 1024,
        }
    }
}
impl CodecLimits {
    fn validate(self) -> Result<(), CodecError> {
        require(
            self.bytes > 0 && self.bytes <= MAX_CODEC_BYTES,
            "codec byte limit",
        )?;
        require(
            self.depth > 0 && self.depth <= MAX_CODEC_DEPTH,
            "codec depth limit",
        )?;
        require(
            self.items > 0 && self.items <= MAX_CODEC_ITEMS,
            "codec item limit",
        )?;
        require(
            self.work > 0 && self.work <= MAX_CODEC_BYTES + MAX_CODEC_ITEMS,
            "codec work limit",
        )?;
        require(
            self.references > 0 && self.references <= MAX_CODEC_REFS,
            "codec reference limit",
        )?;
        require(
            self.string_bytes > 0 && self.string_bytes <= MAX_CODEC_STRING_BYTES,
            "codec string limit",
        )
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("history codec budget exceeded: {0}")]
    Budget(&'static str),
    #[error("invalid history object: {0}")]
    Invalid(&'static str),
    #[error("history object byte identity mismatch")]
    Identity,
    #[error("history codec arithmetic overflow")]
    Overflow,
    #[error("invalid history JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid or incomplete WAL v2 envelope")]
    Frame,
}
fn require(ok: bool, message: &'static str) -> Result<(), CodecError> {
    if ok {
        Ok(())
    } else {
        Err(CodecError::Invalid(message))
    }
}
fn add(a: u64, b: u64) -> Result<u64, CodecError> {
    a.checked_add(b).ok_or(CodecError::Overflow)
}
fn text(value: &str, limits: CodecLimits) -> Result<(), CodecError> {
    require(!value.is_empty(), "empty identifier")?;
    if value.len() > limits.string_bytes {
        return Err(CodecError::Budget("string"));
    }
    Ok(())
}
fn fanout(count: usize, limits: CodecLimits) -> Result<(), CodecError> {
    if count > limits.references {
        return Err(CodecError::Budget("references"));
    }
    Ok(())
}
// `deserialize_with` on every nullable field makes the FIELD mandatory, while
// preserving explicit JSON null. Plain Option<T> would silently accept absence.
fn required_option<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(deserializer)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectRole {
    Entry,
    Effect,
    StackNode,
    HistoryRoot,
    AuthorRootSet,
    PublicationContext,
    RootDescriptor,
    WalFrame,
    ForwardEffect,
    ReverseEffect,
    SemanticDiff,
    AuthorizationRequirements,
    CatalogState,
    SessionState,
    SettingsState,
    ResultIndex,
}
impl ObjectRole {
    pub const fn schema_version(self) -> u32 {
        match self {
            Self::WalFrame => WAL_SCHEMA_VERSION,
            _ => OBJECT_SCHEMA_VERSION,
        }
    }
}

/// A data declaration, not a validated closure or authorization token. Some
/// referenced payload families (domain effects, Diff, catalog, result index) have
/// no resolver/writer here; their semantics remain owned by their future codecs.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectRef {
    pub role: ObjectRole,
    pub schema_version: u32,
    pub project: ProjectId,
    pub blob: BlobId,
    pub logical_length: u64,
}
impl ObjectRef {
    pub fn validate(&self, project: ProjectId, role: ObjectRole) -> Result<(), CodecError> {
        require(self.project == project, "reference project")?;
        require(self.role == role, "reference role")?;
        require(
            self.schema_version == role.schema_version(),
            "reference schema",
        )?;
        require(
            self.logical_length > 0 && self.logical_length <= MAX_LOGICAL_OBJECT_BYTES,
            "reference logical length",
        )
    }
    /// Checks original logical bytes only, never recompressed/re-encoded data.
    /// Does not prove that the bytes have the declared role or valid semantics.
    pub fn verify_logical_bytes(
        &self,
        bytes: &[u8],
        logical_byte_budget: u64,
    ) -> Result<(), CodecError> {
        self.validate(self.project, self.role)?;
        verify_payload_identity(bytes, self.blob, self.logical_length, logical_byte_budget)
    }
}

fn verify_payload_identity(
    bytes: &[u8],
    blob: BlobId,
    logical_length: u64,
    byte_budget: u64,
) -> Result<(), CodecError> {
    require(
        byte_budget > 0 && byte_budget <= MAX_LOGICAL_OBJECT_BYTES,
        "logical byte budget",
    )?;
    let length = u64::try_from(bytes.len()).map_err(|_| CodecError::Overflow)?;
    if length > byte_budget {
        return Err(CodecError::Budget("logical bytes"));
    }
    if logical_length != length || blob != BlobId::for_bytes(bytes) {
        return Err(CodecError::Identity);
    }
    Ok(())
}

macro_rules! typed_ref {
    ($name:ident, $role:ident) => {
        #[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(ObjectRef);
        impl $name {
            pub fn new(reference: ObjectRef) -> Result<Self, CodecError> {
                reference.validate(reference.project, ObjectRole::$role)?;
                Ok(Self(reference))
            }
            pub fn object(&self) -> &ObjectRef {
                &self.0
            }
            pub fn validate(&self, project: ProjectId) -> Result<(), CodecError> {
                self.0.validate(project, ObjectRole::$role)
            }
        }
    };
}
typed_ref!(EntryRef, Entry);
typed_ref!(EffectRef, Effect);
typed_ref!(StackNodeRef, StackNode);
typed_ref!(HistoryRootRef, HistoryRoot);
typed_ref!(AuthorRootSetRef, AuthorRootSet);
typed_ref!(PublicationContextRef, PublicationContext);
typed_ref!(RootDescriptorRef, RootDescriptor);

/// Storage identity distinct from logical ChangeSetId/command identity. The
/// value is obtained from an exact encoded entry; never stored inside that entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntryId(BlobId);
impl EntryId {
    pub fn blob(self) -> BlobId {
        self.0
    }
}
impl EntryRef {
    pub fn id(&self) -> EntryId {
        EntryId(self.0.blob)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectHeader {
    pub role: ObjectRole,
    pub schema_version: u32,
    pub project: ProjectId,
}
impl ObjectHeader {
    pub fn new(project: ProjectId, role: ObjectRole) -> Self {
        Self {
            role,
            schema_version: role.schema_version(),
            project,
        }
    }
    fn validate(&self, role: ObjectRole) -> Result<(), CodecError> {
        require(self.role == role, "object role")?;
        require(
            self.schema_version == role.schema_version(),
            "object schema",
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnerIdentity {
    pub project: ProjectId,
    pub asset: AssetId,
}
impl OwnerIdentity {
    fn validate(&self, project: ProjectId) -> Result<(), CodecError> {
        require(self.project == project, "owner project")
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainSchema {
    pub codec: String,
    pub schema_version: u32,
}
impl DomainSchema {
    fn validate(&self, limits: CodecLimits) -> Result<(), CodecError> {
        text(&self.codec, limits)?;
        require(self.schema_version > 0, "domain schema")
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorCursor {
    pub session: ProjectEditSessionId,
    pub seq: u64,
}
impl From<crate::ProjectEditCursor> for AuthorCursor {
    fn from(cursor: crate::ProjectEditCursor) -> Self {
        Self {
            session: cursor.session,
            seq: cursor.seq,
        }
    }
}

/// Existing published Head bytes have their own legacy codec and no new object
/// header. This separate type avoids pretending a legacy Head is a P3 object.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishedBaseline {
    pub project: ProjectId,
    pub head_schema_version: u32,
    pub head_blob: BlobId,
    pub head_logical_length: u64,
    pub generation: u64,
}
impl PublishedBaseline {
    fn validate(&self, project: ProjectId) -> Result<(), CodecError> {
        require(self.project == project, "published project")?;
        require(
            matches!(self.head_schema_version, 1 | 2),
            "published Head schema",
        )?;
        require(
            self.head_logical_length > 0 && self.head_logical_length <= MAX_LOGICAL_OBJECT_BYTES,
            "published Head length",
        )
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BodySourcePosition {
    Published {
        baseline: PublishedBaseline,
        revision: AssetRevisionId,
    },
    Author {
        baseline: PublishedBaseline,
        cursor: AuthorCursor,
    },
}
impl BodySourcePosition {
    fn validate(&self, project: ProjectId) -> Result<(), CodecError> {
        match self {
            Self::Published { baseline, .. } | Self::Author { baseline, .. } => {
                baseline.validate(project)
            }
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DependencyIdentity {
    pub owner: OwnerIdentity,
    pub domain: DomainSchema,
    pub source: BodySourcePosition,
    pub blob: BlobId,
    pub logical_length: u64,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclaredBodySource {
    pub position: BodySourcePosition,
    pub dependencies: Vec<DependencyIdentity>,
}
/// Only the legacy complete immutable body exists in this contract. P4 chunk
/// roots are explicitly rejected, not treated as an opaque extension.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BodyRef {
    LegacyBlob {
        schema_version: u32,
        owner: OwnerIdentity,
        domain: DomainSchema,
        blob: BlobId,
        logical_length: u64,
        declared_source: DeclaredBodySource,
    },
}
impl BodyRef {
    pub fn owner(&self) -> OwnerIdentity {
        match self {
            Self::LegacyBlob { owner, .. } => *owner,
        }
    }
    /// Identity check for exact uncompressed body bytes only. Domain schema,
    /// source, owning asset and authorization still require the trusted resolver.
    pub fn verify_legacy_bytes(
        &self,
        bytes: &[u8],
        logical_byte_budget: u64,
    ) -> Result<(), CodecError> {
        let Self::LegacyBlob {
            blob,
            logical_length,
            ..
        } = self;
        require(
            *logical_length > 0 && *logical_length <= MAX_LOGICAL_OBJECT_BYTES,
            "body logical length",
        )?;
        verify_payload_identity(bytes, *blob, *logical_length, logical_byte_budget)
    }
    pub fn validate(&self, project: ProjectId, limits: CodecLimits) -> Result<(), CodecError> {
        let Self::LegacyBlob {
            schema_version,
            owner,
            domain,
            logical_length,
            declared_source,
            ..
        } = self;
        require(*schema_version == OBJECT_SCHEMA_VERSION, "body ref schema")?;
        owner.validate(project)?;
        domain.validate(limits)?;
        require(
            *logical_length > 0 && *logical_length <= MAX_LOGICAL_OBJECT_BYTES,
            "body logical length",
        )?;
        declared_source.position.validate(project)?;
        fanout(declared_source.dependencies.len(), limits)?;
        let mut seen = BTreeSet::new();
        for dependency in &declared_source.dependencies {
            dependency.owner.validate(project)?;
            dependency.domain.validate(limits)?;
            dependency.source.validate(project)?;
            require(
                dependency.logical_length > 0
                    && dependency.logical_length <= MAX_LOGICAL_OBJECT_BYTES,
                "dependency length",
            )?;
            require(seen.insert(dependency), "duplicate dependency identity")?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryRecord {
    pub header: ObjectHeader,
    pub command_id: ProjectCommandId,
    pub change_set_id: ChangeSetId,
    pub effect: EffectRef,
    /// A rebased publication context creates a NEW entry ID sharing the effect.
    pub publication_context: PublicationContextRef,
    pub affected_owners: Vec<OwnerIdentity>,
}
/// Forward/reverse transitions and complete Diffs are immutable payload objects,
/// never a renamed RecoveryHistoryRecord or embedded full working-copy array.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectRecord {
    pub header: ObjectHeader,
    pub forward_effect: ObjectRef,
    pub reverse_effect: ObjectRef,
    pub forward_diff: ObjectRef,
    pub reverse_diff: ObjectRef,
    pub authorization_requirements: ObjectRef,
    pub bodies: Vec<BodyRef>,
    pub required_objects: Vec<ObjectRef>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StackNode {
    pub header: ObjectHeader,
    pub entry: EntryRef,
    #[serde(deserialize_with = "required_option")]
    pub previous: Option<StackNodeRef>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StackHead {
    /// Head is the next Undo/Redo target. Node linkage is independent of entries.
    #[serde(deserialize_with = "required_option")]
    pub node: Option<StackNodeRef>,
    pub count: u64,
}
impl StackHead {
    fn validate(&self, project: ProjectId) -> Result<(), CodecError> {
        require(self.node.is_none() == (self.count == 0), "stack head/count")?;
        require(self.count <= HISTORY_MAX_ENTRIES, "stack count limit")?;
        if let Some(node) = &self.node {
            node.validate(project)?;
        }
        Ok(())
    }
}
cell_id::define_id!(pub struct HistoryBranchId("historybranch"));
cell_id::define_id!(pub struct RecoveryEpochId("recoveryepoch"));
cell_id::define_id!(pub struct RequestScopeId("requestscope"));

/// Untrusted per-retention-account declaration. Only live baseline sharing may
/// be deducted; cross-account sharing and compressed size give no quota credit.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosureAccounting {
    pub policy_version: u32,
    pub entries: u64,
    pub unique_objects: u64,
    pub closure_logical_bytes: u64,
    pub shared_live_baseline_bytes: u64,
    pub charged_logical_bytes: u64,
}
impl ClosureAccounting {
    fn validate(&self, entries: u64) -> Result<(), CodecError> {
        require(
            self.policy_version == ACCOUNTING_POLICY_VERSION,
            "accounting policy",
        )?;
        require(self.entries == entries, "accounting entries")?;
        let charged = self
            .closure_logical_bytes
            .checked_sub(self.shared_live_baseline_bytes)
            .ok_or(CodecError::Invalid("baseline deduction"))?;
        require(
            charged == self.charged_logical_bytes,
            "accounting arithmetic",
        )?;
        require(
            charged <= HISTORY_MAX_LOGICAL_BYTES,
            "history logical budget",
        )?;
        require(
            self.unique_objects > 0 || self.closure_logical_bytes == 0,
            "accounting objects",
        )
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryRoot {
    pub header: ObjectHeader,
    pub undo: StackHead,
    pub redo: StackHead,
    pub branch: HistoryBranchId,
    pub position: AuthorCursor,
    pub publication_context: PublicationContextRef,
    pub accounting: ClosureAccounting,
}
/// The referenced catalog includes folders, tombstones and all resource metadata;
/// settings/session are explicit. Completeness is established by the resolver,
/// not by this finite list's mere presence.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorRootSet {
    pub header: ObjectHeader,
    pub catalog: ObjectRef,
    pub session_metadata: ObjectRef,
    pub project_settings: ObjectRef,
    pub owners: Vec<BodyRef>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicationContext {
    pub header: ObjectHeader,
    pub published: PublishedBaseline,
    pub saved_through: AuthorCursor,
}
/// All strings/dependencies below are declarations supplied by bytes, never a
/// trusted validation stamp. A trusted resolver must match its own provenance.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationProvenance {
    pub schema_set: BlobId,
    pub validator: String,
    pub validator_version: u32,
    pub policy_version: u32,
    pub dependency_set: BlobId,
    pub dependencies: Vec<ObjectRef>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootDescriptor {
    pub header: ObjectHeader,
    pub published: PublishedBaseline,
    pub author_roots: AuthorRootSetRef,
    pub cursor: AuthorCursor,
    pub saved_through: AuthorCursor,
    pub history: HistoryRootRef,
    pub publication_context: PublicationContextRef,
    pub recovery_epoch: RecoveryEpochId,
    pub covered_sequence: u64,
    pub result_index: ObjectRef,
    pub provenance: ValidationProvenance,
}
/// Actual principal and server-issued scope are declarations to compare with the
/// authenticated session. A digest includes ORIGINAL baseline and parameters.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestBinding {
    pub project: ProjectId,
    pub principal: PrincipalId,
    pub scope: RequestScopeId,
    pub command_id: ProjectCommandId,
    pub operation_schema: DomainSchema,
    pub original_baseline_and_parameters: BlobId,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum WalAction {
    Execute {
        entry: EntryRef,
    },
    Undo {
        entry: EntryRef,
        expected_stack_head: StackNodeRef,
    },
    Redo {
        entry: EntryRef,
        expected_stack_head: StackNodeRef,
    },
    Checkpoint {
        descriptor: RootDescriptorRef,
        covered_sequence: u64,
    },
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WalFrameV2 {
    pub header: ObjectHeader,
    pub epoch: RecoveryEpochId,
    pub sequence: u64,
    pub baseline: PublishedBaseline,
    pub request: RequestBinding,
    pub before: AuthorCursor,
    pub after: AuthorCursor,
    pub history_before: HistoryRootRef,
    pub history_after: HistoryRootRef,
    pub action: WalAction,
    pub new_objects: Vec<ObjectRef>,
    /// Full newly-uncovered logical closure payload, NOT frame/reference size.
    pub declared_new_logical_bytes: u64,
}

mod sealed {
    pub trait Sealed {}
}
/// Implemented only for the closed object families below. No storage effects.
pub trait HistoryObject: sealed::Sealed + Serialize + DeserializeOwned {
    const ROLE: ObjectRole;
    fn header(&self) -> &ObjectHeader;
    fn validate_shape(&self, limits: CodecLimits) -> Result<(), CodecError>;
}
macro_rules! object {
    ($type:ident, $role:ident, $this:ident, $limits:ident, $body:block) => {
        impl sealed::Sealed for $type {}
        impl HistoryObject for $type {
            const ROLE: ObjectRole = ObjectRole::$role;
            fn header(&self) -> &ObjectHeader {
                &self.header
            }
            fn validate_shape(&self, $limits: CodecLimits) -> Result<(), CodecError> {
                $limits.validate()?;
                self.header.validate(Self::ROLE)?;
                let $this = self;
                $body
            }
        }
    };
}
fn references(
    refs: &[ObjectRef],
    project: ProjectId,
    limits: CodecLimits,
) -> Result<(), CodecError> {
    fanout(refs.len(), limits)?;
    let mut seen = BTreeSet::new();
    for reference in refs {
        reference.validate(project, reference.role)?;
        require(seen.insert(reference), "duplicate object reference")?;
    }
    Ok(())
}
fn bodies(refs: &[BodyRef], project: ProjectId, limits: CodecLimits) -> Result<(), CodecError> {
    fanout(refs.len(), limits)?;
    let mut seen = BTreeSet::new();
    for reference in refs {
        reference.validate(project, limits)?;
        require(seen.insert(reference.owner()), "duplicate body owner")?;
    }
    Ok(())
}
fn cursor_order(saved: AuthorCursor, current: AuthorCursor) -> Result<(), CodecError> {
    require(
        saved.session == current.session && saved.seq <= current.seq,
        "saved-through cursor",
    )
}
object!(EntryRecord, Entry, this, limits, {
    let project = this.header.project;
    this.effect.validate(project)?;
    this.publication_context.validate(project)?;
    fanout(this.affected_owners.len(), limits)?;
    let mut owners = BTreeSet::new();
    for owner in &this.affected_owners {
        owner.validate(project)?;
        require(owners.insert(owner), "duplicate affected owner")?;
    }
    Ok(())
});
object!(EffectRecord, Effect, this, limits, {
    let project = this.header.project;
    for (reference, role) in [
        (&this.forward_effect, ObjectRole::ForwardEffect),
        (&this.reverse_effect, ObjectRole::ReverseEffect),
        (&this.forward_diff, ObjectRole::SemanticDiff),
        (&this.reverse_diff, ObjectRole::SemanticDiff),
        (
            &this.authorization_requirements,
            ObjectRole::AuthorizationRequirements,
        ),
    ] {
        reference.validate(project, role)?;
    }
    // Before/after bodies may share an owner. Only the author-root SET requires
    // one current body per owner; effect closure accounting deduplicates later.
    fanout(this.bodies.len(), limits)?;
    for body in &this.bodies {
        body.validate(project, limits)?;
    }
    references(&this.required_objects, project, limits)
});
object!(StackNode, StackNode, this, _limits, {
    this.entry.validate(this.header.project)?;
    if let Some(previous) = &this.previous {
        previous.validate(this.header.project)?;
    }
    Ok(())
});
object!(HistoryRoot, HistoryRoot, this, _limits, {
    this.undo.validate(this.header.project)?;
    this.redo.validate(this.header.project)?;
    let entries = add(this.undo.count, this.redo.count)?;
    require(entries <= HISTORY_MAX_ENTRIES, "combined history count")?;
    if let (Some(undo), Some(redo)) = (&this.undo.node, &this.redo.node) {
        require(undo != redo, "same live stack head")?;
    }
    this.publication_context.validate(this.header.project)?;
    this.accounting.validate(entries)
});
object!(AuthorRootSet, AuthorRootSet, this, limits, {
    let project = this.header.project;
    this.catalog.validate(project, ObjectRole::CatalogState)?;
    this.session_metadata
        .validate(project, ObjectRole::SessionState)?;
    this.project_settings
        .validate(project, ObjectRole::SettingsState)?;
    bodies(&this.owners, project, limits)
});
object!(PublicationContext, PublicationContext, this, _limits, {
    this.published.validate(this.header.project)
});
object!(RootDescriptor, RootDescriptor, this, limits, {
    let project = this.header.project;
    this.published.validate(project)?;
    this.author_roots.validate(project)?;
    this.history.validate(project)?;
    this.publication_context.validate(project)?;
    this.result_index
        .validate(project, ObjectRole::ResultIndex)?;
    cursor_order(this.saved_through, this.cursor)?;
    // WAL sequence and author cursor are independent coordinates.
    text(&this.provenance.validator, limits)?;
    require(this.provenance.validator_version > 0, "validator version")?;
    require(
        this.provenance.policy_version == ACCOUNTING_POLICY_VERSION,
        "provenance policy",
    )?;
    references(&this.provenance.dependencies, project, limits)
});
object!(WalFrameV2, WalFrame, this, limits, {
    let project = this.header.project;
    this.baseline.validate(project)?;
    require(this.request.project == project, "request project")?;
    this.request.operation_schema.validate(limits)?;
    require(this.sequence > 0, "zero WAL sequence")?;
    this.history_before.validate(project)?;
    this.history_after.validate(project)?;
    require(
        this.before.session == this.after.session,
        "WAL cursor session",
    )?;
    match &this.action {
        WalAction::Execute { entry }
        | WalAction::Undo { entry, .. }
        | WalAction::Redo { entry, .. } => {
            entry.validate(project)?;
            require(
                add(this.before.seq, 1)? == this.after.seq,
                "WAL author cursor step",
            )?;
        }
        WalAction::Checkpoint {
            descriptor,
            covered_sequence,
        } => {
            descriptor.validate(project)?;
            require(
                this.before == this.after,
                "checkpoint advances author cursor",
            )?;
            require(
                this.history_before == this.history_after,
                "checkpoint changes history",
            )?;
            require(
                add(*covered_sequence, 1)? == this.sequence,
                "checkpoint covered sequence",
            )?;
        }
    }
    match &this.action {
        WalAction::Undo {
            expected_stack_head,
            ..
        }
        | WalAction::Redo {
            expected_stack_head,
            ..
        } => expected_stack_head.validate(project)?,
        _ => {}
    }
    require(
        this.declared_new_logical_bytes <= WAL_MAX_UNCOVERED_LOGICAL_BYTES,
        "WAL logical budget",
    )?;
    references(&this.new_objects, project, limits)
});

/// Exact original bytes and their external identity. There is no self-ID field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EncodedObject {
    pub reference: ObjectRef,
    pub bytes: Vec<u8>,
}
struct BoundedWriter {
    bytes: Vec<u8>,
    limit: usize,
    exceeded: bool,
}
impl Write for BoundedWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let Some(next) = self.bytes.len().checked_add(bytes.len()) else {
            self.exceeded = true;
            return Err(std::io::Error::other("history writer overflow"));
        };
        if next > self.limit {
            self.exceeded = true;
            return Err(std::io::Error::other("history writer budget"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
pub fn encode<T: HistoryObject>(
    object: &T,
    limits: CodecLimits,
) -> Result<EncodedObject, CodecError> {
    limits.validate()?;
    let mut writer = BoundedWriter {
        bytes: Vec::new(),
        limit: usize::try_from(limits.bytes).map_err(|_| CodecError::Overflow)?,
        exceeded: false,
    };
    let result = serde_json::to_writer(&mut writer, object);
    if writer.exceeded {
        return Err(CodecError::Budget("encoded bytes"));
    }
    result?;
    preflight(&writer.bytes, limits)?;
    object.validate_shape(limits)?;
    let reference = ObjectRef {
        role: T::ROLE,
        schema_version: T::ROLE.schema_version(),
        project: object.header().project,
        blob: BlobId::for_bytes(&writer.bytes),
        logical_length: u64::try_from(writer.bytes.len()).map_err(|_| CodecError::Overflow)?,
    };
    Ok(EncodedObject {
        reference,
        bytes: writer.bytes,
    })
}
/// All decode work (including hashing) follows the byte/work preflight.
pub fn decode<T: HistoryObject>(
    bytes: &[u8],
    expected: &ObjectRef,
    limits: CodecLimits,
) -> Result<T, CodecError> {
    preflight(bytes, limits)?;
    expected.validate(expected.project, T::ROLE)?;
    expected.verify_logical_bytes(bytes, limits.bytes)?;
    let object: T = serde_json::from_slice(bytes)?;
    object.validate_shape(limits)?;
    require(
        object.header().project == expected.project,
        "decoded project",
    )?;
    Ok(object)
}

/// Allocation-free lexical preflight. It is deliberately conservative; full
/// syntax, field/variant, duplicate and mandatory-field checks follow in Serde.
fn preflight(bytes: &[u8], limits: CodecLimits) -> Result<(), CodecError> {
    limits.validate()?;
    let len = u64::try_from(bytes.len()).map_err(|_| CodecError::Overflow)?;
    if len > limits.bytes {
        return Err(CodecError::Budget("bytes"));
    }
    if len > limits.work {
        return Err(CodecError::Budget("work"));
    }
    let (mut depth, mut items, mut index) = (0u32, 0u64, 0usize);
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_whitespace() {
            index += 1;
            continue;
        }
        items = add(items, 1)?;
        if items > limits.items {
            return Err(CodecError::Budget("items"));
        }
        if add(len, items)? > limits.work {
            return Err(CodecError::Budget("work"));
        }
        match byte {
            b'{' | b'[' => {
                depth = depth.checked_add(1).ok_or(CodecError::Overflow)?;
                if depth > limits.depth {
                    return Err(CodecError::Budget("depth"));
                }
                index += 1;
            }
            b'}' | b']' => {
                depth = depth
                    .checked_sub(1)
                    .ok_or(CodecError::Invalid("JSON depth"))?;
                index += 1;
            }
            b'"' => {
                index += 1;
                let start = index;
                let mut closed = false;
                while index < bytes.len() {
                    if index - start > limits.string_bytes {
                        return Err(CodecError::Budget("string"));
                    }
                    match bytes[index] {
                        b'"' => {
                            index += 1;
                            closed = true;
                            break;
                        }
                        b'\\' => {
                            index = index.checked_add(2).ok_or(CodecError::Overflow)?;
                        }
                        _ => index += 1,
                    }
                }
                if !closed {
                    return Err(CodecError::Invalid("unterminated JSON string"));
                }
            }
            b',' | b':' => index += 1,
            _ => {
                index += 1;
                while index < bytes.len()
                    && !matches!(bytes[index], b',' | b':' | b'}' | b']' | b'{' | b'[' | b'"')
                    && !bytes[index].is_ascii_whitespace()
                {
                    index += 1;
                }
            }
        }
    }
    require(depth == 0, "truncated JSON container")
}

pub fn encode_wal_frame(frame: &WalFrameV2, limits: CodecLimits) -> Result<Vec<u8>, CodecError> {
    let logical = encode(frame, limits)?;
    let length = logical.reference.logical_length.to_le_bytes();
    let mut crc = crc32fast::Hasher::new();
    crc.update(&WAL_FRAME_MAGIC);
    crc.update(&length);
    crc.update(&logical.bytes);
    let capacity = WAL_FRAME_HEADER_BYTES
        .checked_add(logical.bytes.len())
        .ok_or(CodecError::Overflow)?;
    let mut bytes = Vec::with_capacity(capacity);
    bytes.extend_from_slice(&WAL_FRAME_MAGIC);
    bytes.extend_from_slice(&length);
    bytes.extend_from_slice(&crc.finalize().to_le_bytes());
    bytes.extend_from_slice(&logical.bytes);
    Ok(bytes)
}
/// Decodes exactly ONE complete frame. No prefix recovery, resynchronization,
/// durability or epoch admission is implemented by this function.
pub fn decode_wal_frame(
    bytes: &[u8],
    project: ProjectId,
    limits: CodecLimits,
) -> Result<WalFrameV2, CodecError> {
    limits.validate()?;
    if bytes.len() < WAL_FRAME_HEADER_BYTES || bytes[..8] != WAL_FRAME_MAGIC {
        return Err(CodecError::Frame);
    }
    let length = u64::from_le_bytes(bytes[8..16].try_into().map_err(|_| CodecError::Frame)?);
    if length > limits.bytes {
        return Err(CodecError::Budget("frame payload bytes"));
    }
    let expected_length = add(WAL_FRAME_HEADER_BYTES as u64, length)?;
    if u64::try_from(bytes.len()).map_err(|_| CodecError::Overflow)? != expected_length {
        return Err(CodecError::Frame);
    }
    let payload = &bytes[WAL_FRAME_HEADER_BYTES..];
    preflight(payload, limits)?;
    let expected_crc = u32::from_le_bytes(bytes[16..20].try_into().map_err(|_| CodecError::Frame)?);
    let mut crc = crc32fast::Hasher::new();
    crc.update(&bytes[..16]);
    crc.update(payload);
    if crc.finalize() != expected_crc {
        return Err(CodecError::Frame);
    }
    let frame: WalFrameV2 = serde_json::from_slice(payload)?;
    frame.validate_shape(limits)?;
    require(frame.header.project == project, "frame project")?;
    Ok(frame)
}
/// Local adjacency only: the resolver still verifies referenced states, exact
/// stack target, request dedup, closure charges and authorization before replay.
pub fn validate_wal_successor(
    previous: &WalFrameV2,
    next: &WalFrameV2,
    limits: CodecLimits,
) -> Result<(), CodecError> {
    previous.validate_shape(limits)?;
    next.validate_shape(limits)?;
    require(
        previous.header.project == next.header.project,
        "WAL project changed",
    )?;
    require(previous.epoch == next.epoch, "WAL epoch changed")?;
    require(previous.baseline == next.baseline, "WAL baseline changed")?;
    require(
        add(previous.sequence, 1)? == next.sequence,
        "WAL sequence gap",
    )?;
    require(previous.after == next.before, "WAL cursor gap")?;
    require(
        previous.history_after == next.history_before,
        "WAL history gap",
    )
}
/// Verifies descriptor/frame coordinates only; does not resolve either closure.
pub fn validate_checkpoint_successor(
    checkpoint: &RootDescriptor,
    frame: &WalFrameV2,
    limits: CodecLimits,
) -> Result<(), CodecError> {
    checkpoint.validate_shape(limits)?;
    frame.validate_shape(limits)?;
    require(
        checkpoint.header.project == frame.header.project,
        "checkpoint project",
    )?;
    require(checkpoint.recovery_epoch == frame.epoch, "checkpoint epoch")?;
    require(
        checkpoint.published == frame.baseline,
        "checkpoint baseline",
    )?;
    require(
        add(checkpoint.covered_sequence, 1)? == frame.sequence,
        "checkpoint sequence gap",
    )?;
    require(checkpoint.cursor == frame.before, "checkpoint cursor gap")?;
    require(
        checkpoint.history == frame.history_before,
        "checkpoint history gap",
    )
}

#[cfg(test)]
#[path = "history_objects_tests.rs"]
mod tests;
