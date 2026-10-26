//! Unwired P3.0b-1a payload codecs and a cold structural verifier.
//!
//! Four closed families only. This module does not alter the older
//! `history_objects` decoder/ref catalogue, produce admitted or edited history
//! roots, validate a complete ledger, or activate persistence capabilities.
//! All decoded origins/accounting/requirements are untrusted declarations.

mod auth;
mod bounded;
mod origin;
mod sequence;

pub use auth::{AuthorizationRequirementsPayloadV1, RequirementV1};
pub use origin::{
    CommandOriginV1, EntryWithOriginV1, LegacyContainerKindV1, LegacyEntryEvidenceV1,
    LegacyEntryLocationV1, LegacyStackV1,
};
pub use sequence::{
    DeclaredHistoryAccountingV1, ExactPayloadSourceV1, ExpectedSequenceHeadsV1,
    HistorySequenceNodeV1, HistorySequenceRootV1, SequenceHeadV1, SequenceNodeBodyV1,
    StructuralEntryFactV1, StructuralUsageV1, StructureError, StructureResolveBudgetV1,
    UnresolvedStrongRootsV1, VerifiedSequenceStructureV1, verify_sequence_structure,
};

use db::{BlobId, ProjectId};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::Write;

pub const PAYLOAD_SCHEMA_VERSION: u32 = 1;
pub const MAX_PAYLOAD_BYTES: u64 = 1024 * 1024;
pub const MAX_ACTIVE_ENTRIES: u64 = 1_000;
pub const DECLARED_HISTORY_LOGICAL_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_LEGACY_CONTAINER_LENGTH: u64 = 512 * 1024 * 1024;
const MAX_DEPTH: u16 = 32;
const MAX_ITEMS: u64 = 100_000;
const MAX_REFS: usize = 4_096;
const MAX_STRING_BYTES: usize = 4_096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PayloadCodecLimitsV1 {
    pub bytes: u64,
    pub depth: u16,
    pub items: u64,
    /// Lexical units: one per original byte plus one per token. This is not CPU time.
    pub work: u64,
    pub references: usize,
    /// Encoded string bytes; decoded scalars are separately checked where needed.
    pub string_bytes: usize,
}
impl Default for PayloadCodecLimitsV1 {
    fn default() -> Self {
        Self {
            bytes: MAX_PAYLOAD_BYTES,
            depth: MAX_DEPTH,
            items: MAX_ITEMS,
            work: MAX_PAYLOAD_BYTES + MAX_ITEMS,
            references: MAX_REFS,
            string_bytes: 1024,
        }
    }
}
impl PayloadCodecLimitsV1 {
    pub(crate) fn validate(self) -> Result<(), PayloadError> {
        require(
            self.bytes > 0 && self.bytes <= MAX_PAYLOAD_BYTES,
            "codec byte profile",
        )?;
        require(
            self.depth > 0 && self.depth <= MAX_DEPTH,
            "codec depth profile",
        )?;
        require(
            self.items > 0 && self.items <= MAX_ITEMS,
            "codec item profile",
        )?;
        require(
            self.work > 0 && self.work <= MAX_PAYLOAD_BYTES + MAX_ITEMS,
            "codec work profile",
        )?;
        require(
            self.references > 0 && self.references <= MAX_REFS,
            "codec reference profile",
        )?;
        require(
            self.string_bytes > 0 && self.string_bytes <= MAX_STRING_BYTES,
            "codec string profile",
        )
    }
}

/// Crate-private shared lexical preflight; no shape/admission or byte identity proof.
/// Keeps one reviewed scanner for standalone payloads and sequence WAL frames.
pub(crate) fn preflight_payload_lexical_work(
    bytes: &[u8],
    limits: PayloadCodecLimitsV1,
) -> Result<u64, PayloadError> {
    bounded::lexical_preflight(bytes, limits).map(|stats| stats.work)
}

/// Independent archive-data limits. These do not widen any payload/WAL profile.
pub(crate) struct TransportJsonLimits {
    pub(crate) bytes: u64,
    pub(crate) depth: u16,
    pub(crate) items: u64,
    pub(crate) work: u64,
    pub(crate) string_bytes: usize,
}
pub(crate) fn preflight_transport_lexical_work(
    bytes: &[u8],
    limits: TransportJsonLimits,
) -> Result<u64, PayloadError> {
    const MAX_BYTES: u64 = 512 * 1024 * 1024;
    const MAX_ITEMS: u64 = 16_000_000;
    require(
        limits.bytes > 0 && limits.bytes <= MAX_BYTES,
        "transport bytes profile",
    )?;
    require(
        limits.depth > 0 && limits.depth <= 127,
        "transport depth profile",
    )?;
    require(
        limits.items > 0 && limits.items <= MAX_ITEMS,
        "transport items profile",
    )?;
    require(
        limits.work > 0 && limits.work <= MAX_BYTES + MAX_ITEMS,
        "transport work profile",
    )?;
    let strings = u64::try_from(limits.string_bytes).map_err(|_| PayloadError::Overflow)?;
    require(
        strings > 0 && strings <= limits.bytes,
        "transport string profile",
    )?;
    bounded::scan_json_lexically(
        bytes,
        bounded::LexicalBounds {
            bytes: limits.bytes,
            depth: limits.depth,
            items: limits.items,
            work: limits.work,
            string_bytes: limits.string_bytes,
        },
    )
    .map(|stats| stats.work)
}

#[derive(Debug, thiserror::Error)]
pub enum PayloadError {
    #[error("invalid payload: {0}")]
    Invalid(&'static str),
    #[error("payload budget exceeded: {0}")]
    Budget(&'static str),
    #[error("payload original-byte identity mismatch")]
    Identity,
    #[error("payload arithmetic overflow")]
    Overflow,
    #[error("payload JSON rejected: {0}")]
    Json(#[from] serde_json::Error),
    #[error("payload source unavailable: {0}")]
    Source(&'static str),
}
fn require(condition: bool, why: &'static str) -> Result<(), PayloadError> {
    if condition {
        Ok(())
    } else {
        Err(PayloadError::Invalid(why))
    }
}
fn add(a: u64, b: u64) -> Result<u64, PayloadError> {
    a.checked_add(b).ok_or(PayloadError::Overflow)
}
fn fanout(length: usize, limits: PayloadCodecLimitsV1) -> Result<(), PayloadError> {
    if length > limits.references {
        return Err(PayloadError::Budget("reference fanout"));
    }
    Ok(())
}
fn required_option<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

/// Separate role vocabulary: new entry/sequence roles cannot enter old typed refs.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayloadRoleV1 {
    EntryWithOrigin,
    HistorySequenceNode,
    HistorySequenceRoot,
    AuthorizationRequirements,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PayloadHeaderV1 {
    pub role: PayloadRoleV1,
    pub schema_version: u32,
    pub project: ProjectId,
}
impl PayloadHeaderV1 {
    pub fn new(project: ProjectId, role: PayloadRoleV1) -> Self {
        Self {
            role,
            schema_version: PAYLOAD_SCHEMA_VERSION,
            project,
        }
    }
    fn validate(&self, role: PayloadRoleV1) -> Result<(), PayloadError> {
        require(self.role == role, "payload role")?;
        require(
            self.schema_version == PAYLOAD_SCHEMA_VERSION,
            "payload schema",
        )
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PayloadObjectRefV1 {
    pub role: PayloadRoleV1,
    pub schema_version: u32,
    pub project: ProjectId,
    pub blob: BlobId,
    pub logical_length: u64,
}
impl PayloadObjectRefV1 {
    pub fn validate(&self, project: ProjectId, role: PayloadRoleV1) -> Result<(), PayloadError> {
        require(self.project == project, "reference project")?;
        require(self.role == role, "reference role")?;
        require(
            self.schema_version == PAYLOAD_SCHEMA_VERSION,
            "reference schema",
        )?;
        require(
            self.logical_length > 0 && self.logical_length <= MAX_PAYLOAD_BYTES,
            "reference length",
        )
    }
    fn verify(&self, bytes: &[u8]) -> Result<(), PayloadError> {
        if u64::try_from(bytes.len()).map_err(|_| PayloadError::Overflow)? != self.logical_length
            || BlobId::for_bytes(bytes) != self.blob
        {
            return Err(PayloadError::Identity);
        }
        Ok(())
    }
}
macro_rules! typed_ref {
    ($name:ident, $role:ident) => {
        #[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(PayloadObjectRefV1);
        impl $name {
            pub fn new(reference: PayloadObjectRefV1) -> Result<Self, PayloadError> {
                reference.validate(reference.project, PayloadRoleV1::$role)?;
                Ok(Self(reference))
            }
            pub fn object(&self) -> &PayloadObjectRefV1 {
                &self.0
            }
            pub fn validate(&self, project: ProjectId) -> Result<(), PayloadError> {
                self.0.validate(project, PayloadRoleV1::$role)
            }
        }
    };
}
typed_ref!(EntryWithOriginRefV1, EntryWithOrigin);
typed_ref!(HistorySequenceNodeRefV1, HistorySequenceNode);
typed_ref!(HistorySequenceRootRefV1, HistorySequenceRoot);
typed_ref!(AuthorizationRequirementsRefV1, AuthorizationRequirements);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntryWithOriginIdV1(BlobId);
impl EntryWithOriginIdV1 {
    pub fn blob(self) -> BlobId {
        self.0
    }
}
impl EntryWithOriginRefV1 {
    pub fn id(&self) -> EntryWithOriginIdV1 {
        EntryWithOriginIdV1(self.0.blob)
    }
}
impl AuthorizationRequirementsRefV1 {
    /// Exact already-declared v1 role only; this is NOT resolution or authorization.
    pub fn as_existing_declaration(
        &self,
    ) -> Result<crate::history_objects::ObjectRef, PayloadError> {
        self.validate(self.0.project)?;
        Ok(crate::history_objects::ObjectRef {
            role: crate::history_objects::ObjectRole::AuthorizationRequirements,
            schema_version: 1,
            project: self.0.project,
            blob: self.0.blob,
            logical_length: self.0.logical_length,
        })
    }
}
mod sealed {
    pub trait Sealed {}
}
pub trait PayloadObjectV1: sealed::Sealed + Serialize + DeserializeOwned {
    const ROLE: PayloadRoleV1;
    fn header(&self) -> &PayloadHeaderV1;
    /// Local shape only. Full byte/depth/items/work/duplicate checks are encode/decode work.
    fn validate_local(&self, limits: PayloadCodecLimitsV1) -> Result<(), PayloadError>;
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EncodedPayloadV1 {
    pub reference: PayloadObjectRefV1,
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
            return Err(std::io::Error::other("payload writer overflow"));
        };
        if next > self.limit {
            self.exceeded = true;
            return Err(std::io::Error::other("payload writer limit"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
pub fn encode_payload<T: PayloadObjectV1>(
    value: &T,
    limits: PayloadCodecLimitsV1,
) -> Result<EncodedPayloadV1, PayloadError> {
    limits.validate()?;
    let mut writer = BoundedWriter {
        bytes: Vec::new(),
        limit: usize::try_from(limits.bytes).map_err(|_| PayloadError::Overflow)?,
        exceeded: false,
    };
    let encoded = serde_json::to_writer(&mut writer, value);
    if writer.exceeded {
        return Err(PayloadError::Budget("encoded bytes"));
    }
    encoded?;
    bounded::lexical_preflight(&writer.bytes, limits)?;
    value.validate_local(limits)?;
    Ok(EncodedPayloadV1 {
        reference: PayloadObjectRefV1 {
            role: T::ROLE,
            schema_version: 1,
            project: value.header().project,
            blob: BlobId::for_bytes(&writer.bytes),
            logical_length: writer.bytes.len() as u64,
        },
        bytes: writer.bytes,
    })
}
pub fn decode_payload<T: PayloadObjectV1>(
    bytes: &[u8],
    expected: &PayloadObjectRefV1,
    limits: PayloadCodecLimitsV1,
) -> Result<T, PayloadError> {
    bounded::lexical_preflight(bytes, limits)?;
    decode_preflighted(bytes, expected, limits)
}
fn decode_preflighted<T: PayloadObjectV1>(
    bytes: &[u8],
    expected: &PayloadObjectRefV1,
    limits: PayloadCodecLimitsV1,
) -> Result<T, PayloadError> {
    expected.validate(expected.project, T::ROLE)?;
    expected.verify(bytes)?; // exact original bytes, before allocation-heavy field parsing
    bounded::strict_object_preflight(bytes, limits)?;
    let value: T = serde_json::from_slice(bytes)?;
    value.validate_local(limits)?;
    require(
        value.header().project == expected.project,
        "decoded project",
    )?;
    Ok(value)
}
