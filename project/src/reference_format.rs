//! The sole reference-state project format. Persistent declarations are not
//! semantic proof: the owning Session validates domain endpoints before install.
pub(crate) mod closure;
mod codec;
mod declared;
pub(crate) mod native_allocation;
pub(crate) use declared::{ByteVerifiedCache, VerifiedDeclared, verify_declared};
#[cfg(test)]
mod closure_integrity_tests;
mod control_reservation;
#[cfg(test)]
mod declared_integrity_tests;
#[cfg(test)]
mod object_batch_integrity_tests;
pub(crate) use control_reservation::ControlReservation;
mod creation;
#[cfg(target_arch = "wasm32")]
pub(crate) use creation::RegisteredTemplate;
pub(crate) use creation::{CreationRegistry, populate as populate_template};
mod flush;
mod history;
mod history_ledger;
mod live_source;
mod read_lineage;
pub(crate) use flush::{FrozenFlush, PreparedFlush, notify_lane, read_mixed};
pub(crate) use history_ledger::{HistoryLedger, reserve_reuse_tree_insert};
pub(crate) use live_source::{LiveSource, ProjectionSource};
pub(crate) use read_lineage::{PhysicalReadCapture, PhysicalReadObservation};
mod index;
mod load;
pub(crate) use load::{CleanSavedEntrypointSource, verify_resource_archive_context};
#[cfg(test)]
pub(crate) use load::{
    cold_ready_final_reads_active, cold_ready_final_receipt, cold_ready_moved_reads_active,
    expect_ready_final_source_receipt, take_cold_ready_moved_verified,
};
#[cfg(test)]
pub(crate) use load::{
    cold_reuse_probe, reset_cold_reuse_probe, reset_saved_image_reuse_probe,
    saved_image_reuse_probe,
};
pub(crate) mod open_preview;
mod pack_store;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use pack_store::collectible_path_digest;
#[cfg(feature = "packed-object-test-support")]
pub use pack_store::stage_packed_records_for_test;
mod publication;
mod quota_set;
pub(crate) use quota_set::QuotaSet;
mod result_budget;
#[cfg(test)]
mod result_budget_tests;
mod retained_reservation;
pub(crate) mod retention;
mod runtime;
mod wal_budget;
mod wal_projection;
mod wal_reservation;
pub(crate) mod warm_image_lookup;
pub(crate) use load::open as load;
pub(crate) use load::{Loaded as ReferenceLoaded, open_with_budget};
pub(crate) use result_budget::{admit as admit_result_details, admit_facts as admit_result_facts};
pub(crate) use wal_budget::admit as admit_wal_refs;
pub(crate) use wal_projection::{
    FrozenPrefixProjection, PrefixProjectionCarrier, ProjectionBudgets, ProjectionStep,
    ReferenceProjectionCompletion, WalProjectionJob,
};
pub(crate) use wal_reservation::{PendingReservations, ProjectedEvent, WalReservation};
mod resource_archive;
mod save_replay;
mod save_witness;
pub(crate) use resource_archive::read_mixed_raw;
pub(crate) use save_witness::{
    VerifiedResourceSource, verify_full_source_publication, verify_resource_source,
};
mod saved_anchor;
pub(crate) use save_replay::{
    AssetPathsReplay, SaveReplayKind, interpret_effect as interpret_save_effect,
    step as replay_save_step,
};
pub(crate) use saved_anchor::{
    canonical_author_content, saved_content_reference, verify_auxiliary, verify_saved_image,
};
mod schema;

#[cfg(any(test, feature = "packed-object-test-support"))]
pub use codec::inspect_packed_object_for_test;
pub(crate) use codec::{
    Budget, BudgetAllowance, ObjectBatch, RegularEventProjectionCommitment, RegularWalShape,
    VisitPhase, decode, encode, measure_payload_for_role, read_packed_resource,
};
#[cfg(test)]
pub(crate) use codec::{
    decode_object_for_test, encode_object, encode_object_for_test, inspect_object,
};
pub(crate) use flush::Lane as PublicationLane;
pub(crate) use history::{HistoryProjection, StoredEntry};
pub(crate) use index::{Index, IndexProjectionStepper};
pub(crate) use publication::CreationPublicationPlan;
pub(crate) use publication::{ConfirmedHead, PreparedPublication, PublicationFence};
pub use publication::{ProjectExclusiveBackendWriter, ProjectReferenceWriterGuard};
pub(crate) use runtime::{
    AcceptedEventFacts, DomainFullSource, DomainStage, HistoryAdmissionTask, PreparedEvent,
    Runtime, adapter, descriptor, stage_domain_full,
};
pub(crate) use schema::*;

use crate::{ProjectCommandError, ProjectErrorCode};
type Result<T> = std::result::Result<T, ProjectCommandError>;
pub(crate) fn invalid(text: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, text)
}
pub(crate) fn budget(text: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, text)
}
pub(crate) fn io(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::OperationFailed, error.to_string())
}
pub(crate) fn require(ok: bool, text: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(invalid(text)) }
}

pub(crate) fn descriptor_matches(actual: &CodecIdentity, expected: &CodecIdentity) -> Result<()> {
    require(actual == expected, "registered persistent codec mismatch")
}

/// Domain-separated logical IDs bind original input and an actual source image.
/// They never prove payload/authorization; the resolver still validates both.
pub(crate) fn author_binding(
    request: &crate::ProjectSessionEditRequest,
    b: &mut Budget,
) -> Result<db::BlobId> {
    let bytes = encode(
        &RequestDataBorrowed::Author { value: request },
        Role::Request.cap(),
        b,
    )?;
    b.work(bytes.len() as u64)?;
    Ok(db::BlobId::for_bytes(&bytes))
}
/// Full 分配 nonce 是独立 SHA-256 域；原 Image/Change 的 UUIDv5 派生保持不变。
pub(crate) fn derive_domain_allocation(
    project: db::ProjectId,
    request: &crate::ProjectCommandRequest,
    binding: db::BlobId,
    owner: db::AssetId,
    before: ImageId,
) -> cell_id::CellId {
    let domain = b"cell.project.domain-full-allocation.v1\0";
    let mut input = Vec::with_capacity(domain.len() + 96);
    input.extend_from_slice(domain);
    input.extend_from_slice(project.as_raw().as_bytes());
    input.extend_from_slice(request.command_id.as_raw().as_bytes());
    input.extend_from_slice(binding.as_bytes());
    input.extend_from_slice(owner.as_raw().as_bytes());
    input.extend_from_slice(before.as_raw().as_bytes());
    let digest = db::BlobId::for_bytes(&input);
    let mut raw = [0u8; 16];
    raw.copy_from_slice(&digest.as_bytes()[..16]);
    raw[6] = (raw[6] & 0x0f) | 0x80;
    raw[8] = (raw[8] & 0x3f) | 0x80;
    cell_id::CellId::from_bytes(raw).expect("UUIDv8 nonce is never nil")
}

pub(crate) fn derive_image(
    project: db::ProjectId,
    request: &crate::ProjectCommandRequest,
    binding: db::BlobId,
    owner: db::AssetId,
    before: ImageId,
) -> ImageId {
    cell_id::NamespacedIdGenerator::new(project.into_raw()).derive(format!(
        "reference-image/1/{}/{}/{}/{}",
        request.command_id, binding, owner, before
    ))
}
pub(crate) fn derive_change(
    project: db::ProjectId,
    request: &crate::ProjectCommandRequest,
    binding: db::BlobId,
    owner: db::AssetId,
    before: ImageId,
) -> db::ChangeSetId {
    cell_id::NamespacedIdGenerator::new(project.into_raw()).derive(format!(
        "reference-change/1/{}/{}/{}/{}",
        request.command_id, binding, owner, before
    ))
}

pub(crate) fn save_binding(
    request: &crate::ProjectCommandRequest,
    expected: crate::ProjectEditCursor,
    history: SavePolicy,
    b: &mut Budget,
) -> Result<db::BlobId> {
    let bytes = encode(
        &RequestDataBorrowed::Save {
            value: request,
            expected,
            history,
        },
        Role::Request.cap(),
        b,
    )?;
    b.work(bytes.len() as u64)?;
    Ok(db::BlobId::for_bytes(&bytes))
}

/// A source-bound Save identity, distinct from the input-only result dedup key.
pub(crate) fn frozen_save_binding(
    input: db::BlobId,
    source: &ObjectRef,
    owners: &[db::AssetId],
    b: &mut Budget,
) -> Result<db::BlobId> {
    source.check(source.project, Role::StateRoot)?;
    require(
        owners.len() <= MAX_ACTIVE_AUTHORS && owners.windows(2).all(|w| w[0] < w[1]),
        "frozen Save K",
    )?;
    let bytes = encode(&("frozen-save/1", input, source, owners), CONTROL_BYTES, b)?;
    b.work(bytes.len() as u64)?;
    Ok(db::BlobId::for_bytes(&bytes))
}

#[cfg(test)]
mod result_fact_budget_tests;
