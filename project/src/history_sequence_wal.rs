//! Codec-only sequence WAL prefix facts. No storage, semantic replay, resolver,
//! author admission, durable checkpoint, writer or capability is installed here.
//! One supplied byte slice is one CID window; separately anchored calls do not
//! carry dedup knowledge. Structural fences never authorize retirement.
use crate::ProjectCommandId;
use crate::history_objects::{
    self as old, AuthorCursor, ObjectRef, PublishedBaseline, RecoveryEpochId, RequestBinding,
    WAL_FRAME_HEADER_BYTES, WAL_FRAME_MAGIC,
};
use crate::history_payloads::{
    self as payloads, EntryWithOriginRefV1, HistorySequenceNodeRefV1, HistorySequenceRootRefV1,
    PayloadCodecLimitsV1, PayloadObjectRefV1,
};
use db::{BlobId, ProjectId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const SEQUENCE_WAL_SCHEMA_VERSION: u32 = 1;
pub const MAX_PREFIX_FRAMES: u32 = 4096;
pub const MAX_PREFIX_PAYLOAD_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_PREFIX_PHYSICAL_BYTES: u64 = MAX_PREFIX_PAYLOAD_BYTES + 20 * 4096;
pub const MAX_PREFIX_REFERENCES: u64 = 65536;
pub const MAX_PREFIX_WORK: u64 = 36 * 4096 + 6 * MAX_PREFIX_PAYLOAD_BYTES + MAX_PREFIX_REFERENCES;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SequenceWalRoleV1 {
    SequenceWalFrame,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SequenceWalProfileV1 {
    SequenceRefsV1,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SequenceWalFrameIdV1(pub BlobId);
fn required_option<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SequenceWalPayloadV1 {
    pub role: SequenceWalRoleV1,
    pub schema_version: u32,
    pub project: ProjectId,
    pub profile: SequenceWalProfileV1,
    pub epoch: RecoveryEpochId,
    pub sequence: u64,
    #[serde(deserialize_with = "required_option")]
    pub previous: Option<SequenceWalFrameIdV1>,
    pub baseline: PublishedBaseline,
    #[serde(deserialize_with = "required_option")]
    pub request: Option<RequestBinding>,
    pub before: AuthorCursor,
    pub after: AuthorCursor,
    pub history_before: HistorySequenceRootRefV1,
    pub history_after: HistorySequenceRootRefV1,
    pub action: SequenceWalActionV1,
    pub new_objects: Vec<SequenceWalStrongRefV1>,
    /// An untrusted declaration, not actual transitive closure/accounting credit.
    pub declared_new_logical_bytes: u64,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SequenceWalActionV1 {
    Execute {
        entry: EntryWithOriginRefV1,
    },
    /// Selected head is the WHOLE undo tree declaration, not a rightmost-leaf proof.
    Undo {
        entry: EntryWithOriginRefV1,
        expected_selected_head: HistorySequenceNodeRefV1,
    },
    /// Selected head is the WHOLE redo tree declaration, not a rightmost-leaf proof.
    Redo {
        entry: EntryWithOriginRefV1,
        expected_selected_head: HistorySequenceNodeRefV1,
    },
    /// Structural coverage assertion only. No descriptor/author snapshot implied.
    Checkpoint {
        covered_sequence: u64,
    },
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SequenceWalStrongRefV1 {
    SequencePayload { reference: PayloadObjectRefV1 },
    LegacyObject { reference: ObjectRef },
}
impl SequenceWalStrongRefV1 {
    fn validate(&self, project: ProjectId) -> Result<(), SequenceWalDecodeErrorV1> {
        match self {
            Self::SequencePayload { reference } => reference
                .validate(project, reference.role)
                .map_err(|_| SequenceWalDecodeErrorV1::ReferenceShape),
            Self::LegacyObject { reference } => reference
                .validate(project, reference.role)
                .map_err(|_| SequenceWalDecodeErrorV1::ReferenceShape),
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SequenceWalFrameLimitsV1 {
    pub payload: PayloadCodecLimitsV1,
}
impl Default for SequenceWalFrameLimitsV1 {
    fn default() -> Self {
        Self {
            payload: PayloadCodecLimitsV1::default(),
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WalPrefixLimitsV1 {
    pub frame: SequenceWalFrameLimitsV1,
    pub max_frames: u32,
    pub max_total_payload_bytes: u64,
    pub max_physical_bytes: u64,
    pub max_reference_occurrences: u64,
    pub max_work: u64,
}
impl Default for WalPrefixLimitsV1 {
    fn default() -> Self {
        Self {
            frame: SequenceWalFrameLimitsV1::default(),
            max_frames: MAX_PREFIX_FRAMES,
            max_total_payload_bytes: MAX_PREFIX_PAYLOAD_BYTES,
            max_physical_bytes: MAX_PREFIX_PHYSICAL_BYTES,
            max_reference_occurrences: MAX_PREFIX_REFERENCES,
            max_work: MAX_PREFIX_WORK,
        }
    }
}
impl WalPrefixLimitsV1 {
    fn validate(self) -> bool {
        self.frame.payload.validate().is_ok()
            && self.max_frames > 0
            && self.max_frames <= MAX_PREFIX_FRAMES
            && self.max_total_payload_bytes > 0
            && self.max_total_payload_bytes <= MAX_PREFIX_PAYLOAD_BYTES
            && self.max_physical_bytes > 0
            && self.max_physical_bytes <= MAX_PREFIX_PHYSICAL_BYTES
            && self.max_reference_occurrences > 0
            && self.max_reference_occurrences <= MAX_PREFIX_REFERENCES
            && self.max_work > 0
            && self.max_work <= MAX_PREFIX_WORK
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BudgetKindV1 {
    FrameBytes,
    Frames,
    TotalPayloadBytes,
    PhysicalBytes,
    Depth,
    Items,
    StringBytes,
    FrameReferences,
    TotalReferences,
    Work,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoordinateKindV1 {
    Project,
    Profile,
    Epoch,
    Baseline,
    Sequence,
    Previous,
    Cursor,
    History,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SequenceWalDecodeErrorV1 {
    FrameExtent,
    InvalidMagic,
    Checksum,
    Budget(BudgetKindV1),
    Overflow,
    JsonOrShape,
    ProfileOrSchema,
    ReferenceShape,
    LocalCoordinates,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WalPrefixSetupErrorV1 {
    InvalidLimits,
    InvalidAnchorShape,
    InputPhysicalBudget,
}
impl std::fmt::Display for SequenceWalDecodeErrorV1 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "sequence WAL decode: {self:?}")
    }
}
impl std::error::Error for SequenceWalDecodeErrorV1 {}
impl std::fmt::Display for WalPrefixSetupErrorV1 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "sequence WAL setup: {self:?}")
    }
}
impl std::error::Error for WalPrefixSetupErrorV1 {}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WalPrefixStopV1 {
    CleanEof,
    TornHeader {
        offset: u64,
        available: u64,
    },
    TornPayload {
        offset: u64,
        declared_extent: u64,
        available: u64,
    },
    InvalidMagic {
        offset: u64,
    },
    ChecksumMismatch {
        offset: u64,
        declared_extent: u64,
        at_final_extent: bool,
    },
    PayloadProfileOrSchema {
        offset: u64,
    },
    InvalidJsonOrShape {
        offset: u64,
    },
    ReferenceShape {
        offset: u64,
    },
    CoordinateMismatch {
        offset: u64,
        kind: CoordinateKindV1,
    },
    DuplicateCommand {
        offset: u64,
        command: ProjectCommandId,
    },
    Budget {
        offset: u64,
        kind: BudgetKindV1,
    },
    ArithmeticOverflow {
        offset: u64,
    },
}
#[derive(Clone, Debug)]
pub struct DecodedSequenceWalFrameV1 {
    pub payload_id: SequenceWalFrameIdV1,
    pub physical_length: u64,
    pub payload: SequenceWalPayloadV1,
}
#[derive(Clone, Debug)]
pub struct SequenceWalFrameFactV1 {
    pub offset: u64,
    pub physical_length: u64,
    pub payload_id: SequenceWalFrameIdV1,
    pub payload: SequenceWalPayloadV1,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PendingRootFieldV1 {
    HistoryBefore,
    HistoryAfter,
    ActionEntry,
    SelectedHead,
    NewObject { index: u32 },
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingSequenceWalRootV1 {
    pub reference: SequenceWalStrongRefV1,
    pub source_frame_sequence: u64,
    pub source_field: PendingRootFieldV1,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WalPrefixAnchorV1 {
    pub project: ProjectId,
    pub profile: SequenceWalProfileV1,
    pub epoch: RecoveryEpochId,
    pub baseline: PublishedBaseline,
    pub last_sequence: u64,
    pub last_frame_id: Option<SequenceWalFrameIdV1>,
    pub cursor: AuthorCursor,
    pub history: HistorySequenceRootRefV1,
}
/// Conditional byte-prefix facts, never an install/authorization/closure token.
/// No public unchecked constructor, Default or Deserialize exists.
/// ```compile_fail
/// use cell_project::history_sequence_wal::SequenceWalPrefixFactsV1;
/// fn needs<T: serde::de::DeserializeOwned>() {}
/// needs::<SequenceWalPrefixFactsV1>();
/// ```
#[derive(Debug)]
pub struct SequenceWalPrefixFactsV1 {
    anchor: WalPrefixAnchorV1,
    last_sequence: u64,
    last_frame_id: Option<SequenceWalFrameIdV1>,
    cursor: AuthorCursor,
    history: HistorySequenceRootRefV1,
    consumed_bytes: u64,
    frames: Vec<SequenceWalFrameFactV1>,
    pending_roots: Vec<PendingSequenceWalRootV1>,
    prefix_command_ids: BTreeSet<ProjectCommandId>,
}
impl SequenceWalPrefixFactsV1 {
    pub fn anchor(&self) -> &WalPrefixAnchorV1 {
        &self.anchor
    }
    pub fn last_sequence(&self) -> u64 {
        self.last_sequence
    }
    pub fn last_frame_id(&self) -> Option<SequenceWalFrameIdV1> {
        self.last_frame_id
    }
    pub fn cursor(&self) -> AuthorCursor {
        self.cursor
    }
    pub fn history(&self) -> &HistorySequenceRootRefV1 {
        &self.history
    }
    pub fn consumed_bytes(&self) -> u64 {
        self.consumed_bytes
    }
    pub fn frames(&self) -> &[SequenceWalFrameFactV1] {
        &self.frames
    }
    pub fn pending_roots(&self) -> &[PendingSequenceWalRootV1] {
        &self.pending_roots
    }
    pub fn prefix_command_ids(&self) -> &BTreeSet<ProjectCommandId> {
        &self.prefix_command_ids
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WalPrefixUsageV1 {
    pub accepted_frames: u32,
    pub consumed_physical_bytes: u64,
    pub accepted_payload_bytes: u64,
    pub accepted_reference_occurrences: u64,
    pub attempted_header_bytes: u64,
    pub reserved_pass_work: u64,
    pub attempted_reference_occurrences: u64,
}
impl WalPrefixUsageV1 {
    pub fn charged_work(&self) -> Result<u64, SequenceWalDecodeErrorV1> {
        checked(
            checked(self.attempted_header_bytes, self.reserved_pass_work)?,
            self.attempted_reference_occurrences,
        )
    }

    fn reserve(
        &mut self,
        amount: u64,
        maximum: u64,
        header: bool,
    ) -> Result<(), SequenceWalDecodeErrorV1> {
        let total = checked(self.charged_work()?, amount)?;
        if total > maximum {
            return Err(SequenceWalDecodeErrorV1::Budget(BudgetKindV1::Work));
        }
        if header {
            self.attempted_header_bytes = checked(self.attempted_header_bytes, amount)?;
        } else {
            self.reserved_pass_work = checked(self.reserved_pass_work, amount)?;
        }
        Ok(())
    }
}
#[derive(Debug)]
pub struct WalPrefixScanOutcomeV1<'a> {
    pub facts: SequenceWalPrefixFactsV1,
    pub stop: WalPrefixStopV1,
    pub remainder: &'a [u8],
    pub usage: WalPrefixUsageV1,
}
fn checked(a: u64, b: u64) -> Result<u64, SequenceWalDecodeErrorV1> {
    a.checked_add(b).ok_or(SequenceWalDecodeErrorV1::Overflow)
}
fn baseline_shape(b: &PublishedBaseline, project: ProjectId) -> bool {
    b.project == project
        && matches!(b.head_schema_version, 1 | 2)
        && b.head_logical_length > 0
        && b.head_logical_length <= old::MAX_LOGICAL_OBJECT_BYTES
}
fn anchor_shape(a: &WalPrefixAnchorV1) -> bool {
    (a.last_sequence == 0) == a.last_frame_id.is_none()
        && baseline_shape(&a.baseline, a.project)
        && a.history.validate(a.project).is_ok()
}
// Preserve precise coordinate stop kinds without repeating any parse pass.
#[derive(Clone, Copy)]
enum FrameIssue {
    Decode(SequenceWalDecodeErrorV1),
    Coordinate(CoordinateKindV1),
}
impl From<SequenceWalDecodeErrorV1> for FrameIssue {
    fn from(e: SequenceWalDecodeErrorV1) -> Self {
        Self::Decode(e)
    }
}
impl FrameIssue {
    fn decode(self) -> SequenceWalDecodeErrorV1 {
        match self {
            Self::Decode(e) => e,
            Self::Coordinate(_) => SequenceWalDecodeErrorV1::LocalCoordinates,
        }
    }
}
impl SequenceWalPayloadV1 {
    fn local_shape(&self, limits: SequenceWalFrameLimitsV1) -> Result<(), FrameIssue> {
        use SequenceWalDecodeErrorV1 as E;
        if self.schema_version != SEQUENCE_WAL_SCHEMA_VERSION {
            return Err(E::ProfileOrSchema.into());
        }
        if !baseline_shape(&self.baseline, self.project) {
            return Err(E::ReferenceShape.into());
        }
        if self.sequence == 0 {
            return Err(FrameIssue::Coordinate(CoordinateKindV1::Sequence));
        }
        if (self.sequence == 1) != self.previous.is_none() {
            return Err(FrameIssue::Coordinate(CoordinateKindV1::Previous));
        }
        if self.before.session != self.after.session {
            return Err(FrameIssue::Coordinate(CoordinateKindV1::Cursor));
        }
        if self.declared_new_logical_bytes > MAX_PREFIX_PAYLOAD_BYTES {
            return Err(E::ReferenceShape.into());
        }
        self.history_before
            .validate(self.project)
            .map_err(|_| E::ReferenceShape)?;
        self.history_after
            .validate(self.project)
            .map_err(|_| E::ReferenceShape)?;
        match &self.action {
            SequenceWalActionV1::Checkpoint { covered_sequence } => {
                if checked(*covered_sequence, 1)? != self.sequence {
                    return Err(FrameIssue::Coordinate(CoordinateKindV1::Sequence));
                }
                if self.request.is_some() {
                    return Err(E::LocalCoordinates.into());
                }
                if self.before != self.after {
                    return Err(FrameIssue::Coordinate(CoordinateKindV1::Cursor));
                }
                if self.history_before != self.history_after {
                    return Err(FrameIssue::Coordinate(CoordinateKindV1::History));
                }
            }
            action => {
                let request = self.request.as_ref().ok_or(E::LocalCoordinates)?;
                if request.project != self.project
                    || request.operation_schema.codec.is_empty()
                    || request.operation_schema.codec.len() > limits.payload.string_bytes
                    || request.operation_schema.schema_version == 0
                {
                    return Err(E::ReferenceShape.into());
                }
                if checked(self.before.seq, 1)? != self.after.seq {
                    return Err(FrameIssue::Coordinate(CoordinateKindV1::Cursor));
                }
                match action {
                    SequenceWalActionV1::Execute { entry } => entry
                        .validate(self.project)
                        .map_err(|_| E::ReferenceShape)?,
                    SequenceWalActionV1::Undo {
                        entry,
                        expected_selected_head,
                    }
                    | SequenceWalActionV1::Redo {
                        entry,
                        expected_selected_head,
                    } => {
                        entry
                            .validate(self.project)
                            .map_err(|_| E::ReferenceShape)?;
                        expected_selected_head
                            .validate(self.project)
                            .map_err(|_| E::ReferenceShape)?;
                    }
                    _ => unreachable!(),
                }
            }
        }
        let mut seen = BTreeSet::new();
        for reference in &self.new_objects {
            reference.validate(self.project)?;
            if !seen.insert(reference) {
                return Err(E::ReferenceShape.into());
            }
        }
        Ok(())
    }
    fn roots(&self) -> Result<Vec<PendingSequenceWalRootV1>, SequenceWalDecodeErrorV1> {
        let mut roots = Vec::new();
        let mut push = |reference, source_field| {
            roots.push(PendingSequenceWalRootV1 {
                reference,
                source_frame_sequence: self.sequence,
                source_field,
            })
        };
        push(
            SequenceWalStrongRefV1::SequencePayload {
                reference: self.history_before.object().clone(),
            },
            PendingRootFieldV1::HistoryBefore,
        );
        push(
            SequenceWalStrongRefV1::SequencePayload {
                reference: self.history_after.object().clone(),
            },
            PendingRootFieldV1::HistoryAfter,
        );
        match &self.action {
            SequenceWalActionV1::Execute { entry } => push(
                SequenceWalStrongRefV1::SequencePayload {
                    reference: entry.object().clone(),
                },
                PendingRootFieldV1::ActionEntry,
            ),
            SequenceWalActionV1::Undo {
                entry,
                expected_selected_head,
            }
            | SequenceWalActionV1::Redo {
                entry,
                expected_selected_head,
            } => {
                push(
                    SequenceWalStrongRefV1::SequencePayload {
                        reference: entry.object().clone(),
                    },
                    PendingRootFieldV1::ActionEntry,
                );
                push(
                    SequenceWalStrongRefV1::SequencePayload {
                        reference: expected_selected_head.object().clone(),
                    },
                    PendingRootFieldV1::SelectedHead,
                );
            }
            SequenceWalActionV1::Checkpoint { .. } => {}
        }
        for (index, reference) in self.new_objects.iter().enumerate() {
            push(
                reference.clone(),
                PendingRootFieldV1::NewObject {
                    index: u32::try_from(index).map_err(|_| SequenceWalDecodeErrorV1::Overflow)?,
                },
            );
        }
        Ok(roots)
    }
}

// A frame-specific discovery pass. It does not deserialize DTO vectors, and
// only the TOP-LEVEL new_objects field permits an array. Fixed refs are counted
// at their actual positions, regardless of key order/action kind ordering.
mod shape {
    use super::*;
    use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        Root,
        Action,
        Object,
        NullableObject,
        Value,
        NewObjects,
    }
    struct State<'a> {
        usage: &'a mut WalPrefixUsageV1,
        max_work: u64,
        frame_refs: u64,
        total_refs: u64,
        refs: u64,
        error: Option<SequenceWalDecodeErrorV1>,
    }
    impl State<'_> {
        fn fail<E: Error>(&mut self, error: SequenceWalDecodeErrorV1) -> E {
            self.error = Some(error);
            E::custom("sequence WAL preflight")
        }
        fn reference<E: Error>(&mut self) -> Result<(), E> {
            let next = self
                .refs
                .checked_add(1)
                .ok_or_else(|| self.fail::<E>(SequenceWalDecodeErrorV1::Overflow))?;
            if next > self.frame_refs {
                return Err(self.fail::<E>(SequenceWalDecodeErrorV1::Budget(
                    BudgetKindV1::FrameReferences,
                )));
            }
            if next > self.total_refs {
                return Err(self.fail::<E>(SequenceWalDecodeErrorV1::Budget(
                    BudgetKindV1::TotalReferences,
                )));
            }
            let work = checked(self.usage.charged_work().map_err(|e| self.fail::<E>(e))?, 1)
                .map_err(|e| self.fail::<E>(e))?;
            if work > self.max_work {
                return Err(self.fail::<E>(SequenceWalDecodeErrorV1::Budget(BudgetKindV1::Work)));
            }
            self.usage.attempted_reference_occurrences =
                checked(self.usage.attempted_reference_occurrences, 1)
                    .map_err(|e| self.fail::<E>(e))?;
            self.refs = next;
            Ok(())
        }
    }
    struct Check<'a, 'b> {
        mode: Mode,
        state: &'a mut State<'b>,
        count_reference: bool,
    }
    impl<'de> DeserializeSeed<'de> for Check<'_, '_> {
        type Value = ();
        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
            if self.count_reference {
                self.state.reference::<D::Error>()?;
            }
            d.deserialize_any(self)
        }
    }
    impl Check<'_, '_> {
        fn scalar<E: Error>(&mut self) -> Result<(), E> {
            if self.mode == Mode::Value {
                Ok(())
            } else {
                Err(E::custom("object required"))
            }
        }
    }
    impl<'de> Visitor<'de> for Check<'_, '_> {
        type Value = ();
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("unique-key sequence WAL objects")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            if self.mode == Mode::NewObjects {
                return Err(A::Error::custom("array required"));
            }
            let mut keys = BTreeSet::new();
            while let Some(key) = map.next_key::<String>()? {
                if !keys.insert(key.clone()) {
                    return Err(A::Error::custom("duplicate key"));
                }
                if self.mode == Mode::Root {
                    if key == "role" || key == "profile" {
                        let value = map.next_value::<String>()?;
                        let expected = if key == "role" {
                            "sequence_wal_frame"
                        } else {
                            "sequence_refs_v1"
                        };
                        if value != expected {
                            return Err(self.state.fail(SequenceWalDecodeErrorV1::ProfileOrSchema));
                        }
                        continue;
                    }
                    if key == "schema_version" {
                        if map.next_value::<u64>()? != u64::from(SEQUENCE_WAL_SCHEMA_VERSION) {
                            return Err(self.state.fail(SequenceWalDecodeErrorV1::ProfileOrSchema));
                        }
                        continue;
                    }
                }
                let (mode, count_reference) = match (self.mode, key.as_str()) {
                    (Mode::Root, "new_objects") => (Mode::NewObjects, false),
                    (Mode::Root, "history_before" | "history_after") => (Mode::Object, true),
                    (Mode::Root, "action") => (Mode::Action, false),
                    (Mode::Root, "baseline" | "before" | "after") => (Mode::Object, false),
                    (Mode::Root, "request") => (Mode::NullableObject, false),
                    (Mode::Action, "entry" | "expected_selected_head") => (Mode::Object, true),
                    _ => (Mode::Value, false),
                };
                map.next_value_seed(Check {
                    mode,
                    state: &mut *self.state,
                    count_reference,
                })?;
            }
            Ok(())
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
            if self.mode != Mode::NewObjects {
                return Err(A::Error::custom("DTO arrays forbidden"));
            }
            while seq
                .next_element_seed(Check {
                    mode: Mode::Object,
                    state: &mut *self.state,
                    count_reference: true,
                })?
                .is_some()
            {}
            Ok(())
        }
        fn visit_bool<E: Error>(mut self, _: bool) -> Result<(), E> {
            self.scalar()
        }
        fn visit_i64<E: Error>(mut self, _: i64) -> Result<(), E> {
            self.scalar()
        }
        fn visit_u64<E: Error>(mut self, _: u64) -> Result<(), E> {
            self.scalar()
        }
        fn visit_f64<E: Error>(mut self, _: f64) -> Result<(), E> {
            self.scalar()
        }
        fn visit_str<E: Error>(mut self, _: &str) -> Result<(), E> {
            self.scalar()
        }
        fn visit_string<E: Error>(mut self, _: String) -> Result<(), E> {
            self.scalar()
        }
        fn visit_unit<E: Error>(mut self) -> Result<(), E> {
            if self.mode == Mode::NullableObject {
                Ok(())
            } else {
                self.scalar()
            }
        }
    }
    pub(super) fn preflight(
        bytes: &[u8],
        limits: SequenceWalFrameLimitsV1,
        remaining_refs: u64,
        usage: &mut WalPrefixUsageV1,
        max_work: u64,
    ) -> Result<u64, SequenceWalDecodeErrorV1> {
        let mut state = State {
            usage,
            max_work,
            frame_refs: u64::try_from(limits.payload.references)
                .map_err(|_| SequenceWalDecodeErrorV1::Overflow)?,
            total_refs: remaining_refs,
            refs: 0,
            error: None,
        };
        let mut d = serde_json::Deserializer::from_slice(bytes);
        let result = Check {
            mode: Mode::Root,
            state: &mut state,
            count_reference: false,
        }
        .deserialize(&mut d)
        .and_then(|()| d.end());
        match result {
            Ok(()) => Ok(state.refs),
            Err(_) => Err(state.error.unwrap_or(SequenceWalDecodeErrorV1::JsonOrShape)),
        }
    }
}
fn lexical_error(e: payloads::PayloadError) -> SequenceWalDecodeErrorV1 {
    use SequenceWalDecodeErrorV1 as E;
    match e {
        payloads::PayloadError::Overflow => E::Overflow,
        payloads::PayloadError::Budget(s) => E::Budget(match s {
            "bytes" => BudgetKindV1::FrameBytes,
            "depth" => BudgetKindV1::Depth,
            "items" => BudgetKindV1::Items,
            "string" => BudgetKindV1::StringBytes,
            _ => BudgetKindV1::Work,
        }),
        _ => E::JsonOrShape,
    }
}
fn extent(
    bytes: &[u8],
    limits: SequenceWalFrameLimitsV1,
) -> Result<(u64, u64), SequenceWalDecodeErrorV1> {
    use SequenceWalDecodeErrorV1 as E;
    if bytes.len() < WAL_FRAME_HEADER_BYTES {
        return Err(E::FrameExtent);
    }
    if bytes[..8] != WAL_FRAME_MAGIC {
        return Err(E::InvalidMagic);
    }
    let length = u64::from_le_bytes(bytes[8..16].try_into().map_err(|_| E::FrameExtent)?);
    let physical = checked(WAL_FRAME_HEADER_BYTES as u64, length)?;
    if length == 0 {
        return Err(E::FrameExtent);
    }
    if length > limits.payload.bytes {
        return Err(E::Budget(BudgetKindV1::FrameBytes));
    }
    Ok((length, physical))
}
fn decode_complete(
    bytes: &[u8],
    length: u64,
    limits: SequenceWalFrameLimitsV1,
    remaining_refs: u64,
    usage: &mut WalPrefixUsageV1,
    max_work: u64,
) -> Result<(DecodedSequenceWalFrameV1, u64), FrameIssue> {
    // Reserve all five actual passes before CRC/hash/lexer/visitor/typed parse.
    let passes = checked(
        checked(
            16,
            length
                .checked_mul(5)
                .ok_or(SequenceWalDecodeErrorV1::Overflow)?,
        )?,
        length.min(limits.payload.items),
    )?;
    usage.reserve(passes, max_work, false)?;
    let raw = &bytes[WAL_FRAME_HEADER_BYTES..];
    let mut crc = crc32fast::Hasher::new();
    crc.update(&bytes[..16]);
    crc.update(raw);
    let expected = u32::from_le_bytes(
        bytes[16..20]
            .try_into()
            .map_err(|_| SequenceWalDecodeErrorV1::FrameExtent)?,
    );
    if crc.finalize() != expected {
        return Err(SequenceWalDecodeErrorV1::Checksum.into());
    }
    // Lexical work is covered by the conservative L+min(L,items) reservation.
    // Successful scans do not refund the unused token upper bound.
    let _lexical_work =
        payloads::preflight_payload_lexical_work(raw, limits.payload).map_err(lexical_error)?;
    let payload_id = SequenceWalFrameIdV1(BlobId::for_bytes(raw));
    let references = shape::preflight(raw, limits, remaining_refs, usage, max_work)?;
    let payload: SequenceWalPayloadV1 =
        serde_json::from_slice(raw).map_err(|_| SequenceWalDecodeErrorV1::JsonOrShape)?;
    payload.local_shape(limits)?;
    Ok((
        DecodedSequenceWalFrameV1 {
            payload_id,
            physical_length: checked(WAL_FRAME_HEADER_BYTES as u64, length)?,
            payload,
        },
        references,
    ))
}
/// Exact one-frame decode, same already-budgeted internal path as the scanner.
pub fn decode_sequence_wal_frame(
    bytes: &[u8],
    expected_project: ProjectId,
    limits: SequenceWalFrameLimitsV1,
) -> Result<DecodedSequenceWalFrameV1, SequenceWalDecodeErrorV1> {
    limits
        .payload
        .validate()
        .map_err(|_| SequenceWalDecodeErrorV1::Budget(BudgetKindV1::FrameBytes))?;
    let (length, physical) = extent(bytes, limits)?;
    if u64::try_from(bytes.len()).map_err(|_| SequenceWalDecodeErrorV1::Overflow)? != physical {
        return Err(SequenceWalDecodeErrorV1::FrameExtent);
    }
    let mut usage = WalPrefixUsageV1::default();
    usage.reserve(WAL_FRAME_HEADER_BYTES as u64, MAX_PREFIX_WORK, true)?;
    let (frame, _) = decode_complete(
        bytes,
        length,
        limits,
        u64::try_from(limits.payload.references).map_err(|_| SequenceWalDecodeErrorV1::Overflow)?,
        &mut usage,
        MAX_PREFIX_WORK,
    )
    .map_err(FrameIssue::decode)?;
    if frame.payload.project != expected_project {
        return Err(SequenceWalDecodeErrorV1::LocalCoordinates);
    }
    Ok(frame)
}
fn decode_stop(
    error: SequenceWalDecodeErrorV1,
    offset: u64,
    physical: u64,
    available: u64,
) -> WalPrefixStopV1 {
    use SequenceWalDecodeErrorV1 as E;
    match error {
        E::InvalidMagic => WalPrefixStopV1::InvalidMagic { offset },
        E::Checksum => WalPrefixStopV1::ChecksumMismatch {
            offset,
            declared_extent: physical,
            at_final_extent: physical == available,
        },
        E::Budget(kind) => WalPrefixStopV1::Budget { offset, kind },
        E::Overflow => WalPrefixStopV1::ArithmeticOverflow { offset },
        E::ProfileOrSchema => WalPrefixStopV1::PayloadProfileOrSchema { offset },
        E::ReferenceShape => WalPrefixStopV1::ReferenceShape { offset },
        E::FrameExtent | E::JsonOrShape | E::LocalCoordinates => {
            WalPrefixStopV1::InvalidJsonOrShape { offset }
        }
    }
}
fn link(
    facts: &SequenceWalPrefixFactsV1,
    p: &SequenceWalPayloadV1,
    expected_sequence: u64,
) -> Result<(), CoordinateKindV1> {
    if p.project != facts.anchor.project {
        return Err(CoordinateKindV1::Project);
    }
    if p.profile != facts.anchor.profile {
        return Err(CoordinateKindV1::Profile);
    }
    if p.epoch != facts.anchor.epoch {
        return Err(CoordinateKindV1::Epoch);
    }
    if p.baseline != facts.anchor.baseline {
        return Err(CoordinateKindV1::Baseline);
    }
    // Overflow is handled separately before this call.
    if p.sequence != expected_sequence {
        return Err(CoordinateKindV1::Sequence);
    }
    if p.previous != facts.last_frame_id {
        return Err(CoordinateKindV1::Previous);
    }
    if p.before != facts.cursor {
        return Err(CoordinateKindV1::Cursor);
    }
    if p.history_before != facts.history {
        return Err(CoordinateKindV1::History);
    }
    Ok(())
}
/// Stops at the first unaccepted frame and retains its complete borrowed suffix.
/// Baseline/roots/request provenance and structural fences are declarations only.
pub fn scan_sequence_wal_prefix<'a>(
    bytes: &'a [u8],
    anchor: &WalPrefixAnchorV1,
    limits: WalPrefixLimitsV1,
) -> Result<WalPrefixScanOutcomeV1<'a>, WalPrefixSetupErrorV1> {
    if !limits.validate() {
        return Err(WalPrefixSetupErrorV1::InvalidLimits);
    }
    if !anchor_shape(anchor) {
        return Err(WalPrefixSetupErrorV1::InvalidAnchorShape);
    }
    let input_length =
        u64::try_from(bytes.len()).map_err(|_| WalPrefixSetupErrorV1::InputPhysicalBudget)?;
    if input_length > limits.max_physical_bytes {
        return Err(WalPrefixSetupErrorV1::InputPhysicalBudget);
    }
    let mut facts = SequenceWalPrefixFactsV1 {
        anchor: anchor.clone(),
        last_sequence: anchor.last_sequence,
        last_frame_id: anchor.last_frame_id,
        cursor: anchor.cursor,
        history: anchor.history.clone(),
        consumed_bytes: 0,
        frames: vec![],
        pending_roots: vec![],
        prefix_command_ids: BTreeSet::new(),
    };
    let mut usage = WalPrefixUsageV1::default();
    let mut offset = 0usize;
    let stop = loop {
        let tail = &bytes[offset..];
        let at = facts.consumed_bytes;
        let Some(available) = input_length.checked_sub(at) else {
            break WalPrefixStopV1::ArithmeticOverflow { offset: at };
        };
        if tail.is_empty() {
            break WalPrefixStopV1::CleanEof;
        }
        if usage.accepted_frames == limits.max_frames {
            break WalPrefixStopV1::Budget {
                offset: at,
                kind: BudgetKindV1::Frames,
            };
        }
        if let Err(e) = usage.reserve(
            available.min(WAL_FRAME_HEADER_BYTES as u64),
            limits.max_work,
            true,
        ) {
            break decode_stop(e, at, 0, available);
        }
        let magic_len = tail.len().min(WAL_FRAME_MAGIC.len());
        if tail[..magic_len] != WAL_FRAME_MAGIC[..magic_len] {
            break WalPrefixStopV1::InvalidMagic { offset: at };
        }
        if tail.len() < WAL_FRAME_HEADER_BYTES {
            break WalPrefixStopV1::TornHeader {
                offset: at,
                available,
            };
        }
        let (length, physical) = match extent(tail, limits.frame) {
            Ok(value) => value,
            Err(e) => break decode_stop(e, at, 0, available),
        };
        let payload_total = match checked(usage.accepted_payload_bytes, length) {
            Ok(n) => n,
            Err(e) => break decode_stop(e, at, physical, available),
        };
        if payload_total > limits.max_total_payload_bytes {
            break WalPrefixStopV1::Budget {
                offset: at,
                kind: BudgetKindV1::TotalPayloadBytes,
            };
        }
        let end = match checked(at, physical) {
            Ok(n) => n,
            Err(e) => break decode_stop(e, at, physical, available),
        };
        if end > limits.max_physical_bytes {
            break WalPrefixStopV1::Budget {
                offset: at,
                kind: BudgetKindV1::PhysicalBytes,
            };
        }
        if physical > available {
            break WalPrefixStopV1::TornPayload {
                offset: at,
                declared_extent: physical,
                available,
            };
        }
        let end_u64 = end;
        let end = match usize::try_from(end_u64) {
            Ok(n) => n,
            Err(_) => break WalPrefixStopV1::ArithmeticOverflow { offset: at },
        };
        let remaining_refs =
            limits.max_reference_occurrences - usage.accepted_reference_occurrences;
        let (decoded, references) = match decode_complete(
            &bytes[offset..end],
            length,
            limits.frame,
            remaining_refs,
            &mut usage,
            limits.max_work,
        ) {
            Ok(value) => value,
            Err(FrameIssue::Decode(e)) => break decode_stop(e, at, physical, available),
            Err(FrameIssue::Coordinate(kind)) => {
                break WalPrefixStopV1::CoordinateMismatch { offset: at, kind };
            }
        };
        let Some(expected_sequence) = facts.last_sequence.checked_add(1) else {
            break WalPrefixStopV1::ArithmeticOverflow { offset: at };
        };
        if let Err(kind) = link(&facts, &decoded.payload, expected_sequence) {
            break WalPrefixStopV1::CoordinateMismatch { offset: at, kind };
        }
        if let Some(request) = &decoded.payload.request {
            if facts.prefix_command_ids.contains(&request.command_id) {
                break WalPrefixStopV1::DuplicateCommand {
                    offset: at,
                    command: request.command_id,
                };
            }
        }
        let total_refs = match checked(usage.accepted_reference_occurrences, references) {
            Ok(n) => n,
            Err(e) => break decode_stop(e, at, physical, available),
        };
        let Some(next_frames) = usage.accepted_frames.checked_add(1) else {
            break WalPrefixStopV1::ArithmeticOverflow { offset: at };
        };
        // No accepted-state mutation until every fallible/count/coordinate check completes.
        let roots = match decoded.payload.roots() {
            Ok(roots) => roots,
            Err(e) => break decode_stop(e, at, physical, available),
        };
        let root_count = match u64::try_from(roots.len()) {
            Ok(n) => n,
            Err(_) => break WalPrefixStopV1::ArithmeticOverflow { offset: at },
        };
        if root_count != references {
            break WalPrefixStopV1::InvalidJsonOrShape { offset: at };
        }
        if let Some(request) = &decoded.payload.request {
            facts.prefix_command_ids.insert(request.command_id);
        }
        facts.pending_roots.extend(roots);
        facts.last_sequence = decoded.payload.sequence;
        facts.last_frame_id = Some(decoded.payload_id);
        facts.cursor = decoded.payload.after;
        facts.history = decoded.payload.history_after.clone();
        facts.consumed_bytes = end_u64;
        facts.frames.push(SequenceWalFrameFactV1 {
            offset: at,
            physical_length: physical,
            payload_id: decoded.payload_id,
            payload: decoded.payload,
        });
        usage.accepted_frames = next_frames;
        usage.consumed_physical_bytes = end_u64;
        usage.accepted_payload_bytes = payload_total;
        usage.accepted_reference_occurrences = total_refs;
        offset = end;
    };
    Ok(WalPrefixScanOutcomeV1 {
        facts,
        stop,
        remainder: &bytes[offset..],
        usage,
    })
}
