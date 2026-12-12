//! 冷加载与有界闭包验证入口模块：磁盘 ImageId 仅作查找键，不作为语义等价证明，所有端点均由已注册领域 Reducer 重建。
//!
//! 子模块职责划分：
//! - `image_resolution`：镜像解析、Exact/Saved 内容解包、基线共享与资源归档验证；
//! - `entry_validation`：普通历史条目（Domain/Folders/AssetPaths/Settings）的重放与校验；
//! - `topology_and_saved_entry`：ResourceTopology 与 SavedSelection 历史条目的完整来源验证；
//! - `history_and_endpoints`：历史树遍历、目录读取、权限校验与栈端点一致性检查；
//! - `frame_verification`：WAL 帧状态转移校验；
//! - `open_flow`：冷打开主流程（Bootstrap/HEAD/Checkpoint/WAL 重放与运行态组装）。
use super::closure::{RequiredCollector, VerifiedCoverage, VerifiedRequired};
use super::*;
#[path = "cold_catalog.rs"]
pub(super) mod cold_catalog;
#[path = "load_diff_loan.rs"]
mod diff_loan;
#[path = "load_domain_full.rs"]
mod domain_full;
#[path = "load_entry_reuse.rs"]
mod entry_reuse;
#[path = "load_full_open.rs"]
mod full_open;
#[path = "load_history_walk.rs"]
mod history_walk;
#[path = "load_image_record.rs"]
mod image_record;
#[path = "load_ready_audit.rs"]
mod ready_audit;
#[path = "load_saved_baseline.rs"]
mod saved_baseline;
#[path = "load_saved_entrypoint.rs"]
mod saved_entrypoint;
pub(crate) use saved_entrypoint::CleanSavedEntrypointSource;
#[path = "load_state.rs"]
mod state_validation;
use state_validation::{
    state, state_for_checkpoint_save_proof, state_for_save_diff_loan, state_with_prior,
};
#[path = "load_transition_reuse.rs"]
mod transition_reuse;
#[cfg(test)]
pub(crate) fn cold_ready_final_reads_active() -> bool {
    ready_audit::final_reads_active()
}
#[cfg(test)]
pub(crate) fn cold_ready_final_receipt() -> ([u64; 6], bool) {
    ready_audit::final_receipt()
}
#[cfg(test)]
pub(crate) fn expect_ready_final_source_receipt(source: BlobId, entry: BlobId) {
    ready_audit::expect_source_receipt(source, entry);
}
#[cfg(test)]
pub(crate) fn cold_ready_moved_reads_active() -> bool {
    ready_audit::moved_reads_active()
}
#[cfg(test)]
pub(crate) fn take_cold_ready_moved_verified() -> u64 {
    ready_audit::take_moved_verified()
}
#[cfg(test)]
pub(crate) fn cold_reuse_probe() -> (u64, u64, u64) {
    entry_reuse::probe()
}
#[cfg(test)]
pub(crate) fn reset_cold_reuse_probe() {
    entry_reuse::reset_probe();
}
#[cfg(test)]
pub(crate) fn saved_image_reuse_probe() -> u64 {
    entry_reuse::saved_image_probe()
}
#[cfg(test)]
pub(crate) fn reset_saved_image_reuse_probe() {
    entry_reuse::reset_saved_image_probe();
}
#[cfg(test)]
#[path = "load_future_budget_tests.rs"]
mod future_budget_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "load_image_inventory_tests.rs"]
mod image_inventory_tests;
mod reanchored_identities;
mod results_delta;
#[path = "load_save.rs"]
mod save;
use crate::{
    ProjectDocumentBytes, ProjectDomainAdapter, ProjectDomainFullImageOpenKind,
    ProjectDomainFullImageOpening, ProjectResourceState,
};
use cell_storage::AsyncStorage;
use db::{AssetId, BlobId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

fn exact_context(
    mut error: crate::ProjectCommandError,
    context: &'static str,
) -> crate::ProjectCommandError {
    error.message.insert_str(0, context);
    error
}

#[derive(Clone)]
struct ResolvedImage {
    record: Arc<Image>,
    body: ProjectDocumentBytes,
    canonical_len: Option<u64>,
    opened_by: Option<Arc<dyn ProjectDomainAdapter>>,
    transition_proof: Option<Arc<transition_reuse::VerifiedDeltaTransition>>,
}
// 只留已完整验证exact表示的opening元数据；不延长独立typed payload生命周期。
struct ExactImageProfile {
    reference: ObjectRef,
    record: Arc<Image>,
    body_upper: u64,
    canonical_len: Option<u64>,
}
#[derive(Clone)]
struct ResolvedSaved {
    selection: SavedOwner,
    reference: ObjectRef,
    body: ProjectDocumentBytes,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExactCanonicalUse {
    Discard,
    SavedActedProof,
}
struct ExactImageOutcome {
    image: ResolvedImage,
    canonical: Option<SavedCanonicalHandoff>,
}
// Move-only, local to one acted Saved proof. The already paid Vec is never
// cloned or installed in an Image/state cache. Arc clones retain only the exact
// immutable identities that produced these canonical bytes.
struct SavedCanonicalHandoff {
    original: ObjectRef,
    current: ObjectRef,
    body: ProjectDocumentBytes,
    record: Arc<Image>,
    adapter: Arc<dyn ProjectDomainAdapter>,
    bytes: Vec<u8>,
}
// Only the current owned resource-source witness opts into this local capture.
// Every ordinary/cold Images initializer leaves it None.
struct ResourcePinCapture {
    request: crate::history::reference_domain_resource::ResourcePinsRequest,
    value: Option<(
        Vec<crate::ProjectDomainAssetReference>,
        crate::history::reference_pin_closure::PinnedClosure,
    )>,
}
struct Images<'a, S> {
    storage: &'a S,
    project: db::ProjectId,
    state: &'a ProjectResourceState,
    domains: &'a [Arc<dyn ProjectDomainAdapter>],
    index: Option<&'a Index>,
    // 暖查找和Cold整Index/entry reuse互斥；pending仍是本次已捕获对象批。
    warm_images: Option<(
        Box<super::warm_image_lookup::WarmImageLookup>,
        &'a ObjectBatch,
    )>,
    catalogs: Option<cold_catalog::ColdCatalogs>,
    resolved: BTreeMap<ImageId, ResolvedImage>,
    exact: BTreeMap<BlobId, (ObjectRef, ResolvedImage)>,
    saved: BTreeMap<(AssetId, db::AssetRevisionId), ResolvedSaved>,
    ledger: ObjectBatch,
    retained_images: BTreeMap<ImageId, (ObjectRef, u64)>,
    retained_canonical_bytes: u64,
    causes: entry_reuse::RetainedCauses,
    entry_reuse: Option<entry_reuse::EntryReuse<'a>>,
    // 仅独立Save N借同job已验证M的Diff数据；不参与EntryReuse或作者准入。
    diff_source: Option<&'a ValidatedState>,
    pin_capture: Option<ResourcePinCapture>,
    descriptor_roots: crate::history::reference_pin_closure::DescriptorRoots,
    // Lazily prepaid, process-local scope; never borrowed from a prior state.
    transition_scope: Option<Arc<transition_reuse::TransitionScope>>,
}

enum EntryDeltaProof<'a> {
    Local(&'a transition_reuse::VerifiedDeltaTransition),
    Frozen(&'a transition_reuse::VerifiedDeltaTransition),
    Checkpoint(&'a transition_reuse::VerifiedDeltaTransition),
}


// 核心拆分模块
mod entry_validation;
mod frame_verification;
mod history_and_endpoints;
mod image_resolution;
mod open_flow;
mod topology_and_saved_entry;

pub(crate) use image_resolution::verify_resource_archive_context;
pub(crate) use open_flow::{open, open_with_budget};
pub(super) use history_and_endpoints::read_folders;

// 子模块共享内部辅助函数
use frame_verification::verify_frame;
use history_and_endpoints::{
    authorize_entry, authorize_entry_catalog, boxed_cold_state_future, charge_settings_candidate,
    history_entry_ids, load_history, read_folders_with_pending, same_index, same_owner, same_saved,
    selected_resource_catalog, selected_settings, validate_stack_endpoints,
    verify_settings_catalog_source,
};
#[cfg(test)]
use image_resolution::{open_verified_baseline, reserve_shared_baseline};

#[cfg(test)]
#[path = "load_shared_bytes_tests.rs"]
mod shared_bytes_tests;


pub(crate) struct Loaded {
    pub state: ProjectResourceState,
    pub published: ProjectResourceState,
    pub revision: crate::ProjectRevision,
    pub settings: db::ProjectSettings,
    pub cursor: crate::ProjectEditCursor,
    pub saved_through: crate::ProjectEditCursor,
    pub history: db::OperationHistory<crate::ProjectChangeSet>,
    pub runtime: Runtime,
    pub receipts: Vec<(
        crate::ProjectSessionEditRequest,
        crate::ProjectSessionEditResult,
    )>,
}


type AuthorReceipt = (
    crate::ProjectSessionEditRequest,
    crate::ProjectSessionEditResult,
);
type SavedReceipts = BTreeMap<crate::ProjectCommandId, (BlobId, SavedReceipt)>;
struct ValidatedState {
    required: VerifiedRequired,
    coverage: Option<VerifiedCoverage>,
    // 同一次cold open内的验证来源；不是新的作者revision或持久事实。
    reference: ObjectRef,
    publication: ObjectRef,
    generation: u64,
    root: StateRoot,
    // Exact decoded raw Catalog bound to root.catalog, before logical Saved pin
    // interpretation. This cache is never an independent author source.
    catalog_value: Arc<db::ResourceCatalog>,
    selected_resource_catalog_ref: ObjectRef,
    selected_resource_catalog_value: Arc<db::ResourceCatalog>,
    archive_value: Arc<ResourceArchive>,
    selected_archive_value: Arc<ResourceArchive>,
    folders_value: Arc<Folders>,
    selected_folders_value: Arc<Folders>,
    selected_settings_value: Arc<db::ProjectSettings>,
    state: ProjectResourceState,
    settings: db::ProjectSettings,
    // effective 地址包含旧 seed 的计算身份；只有原始 Some ref 可记为 CAS 已验证叶子。
    folders: ObjectRef,
    selected_folders: ObjectRef,
    author: Index,
    saved: Index,
    images: Index,
    results: Index,
    result_ledger: QuotaSet,
    result_fact_ledger: QuotaSet,
    result_facts: Vec<Arc<TerminalResult>>,
    history_ledger: HistoryLedger,
    history_baseline: BTreeMap<AssetId, ObjectRef>,
    owners: BTreeMap<AssetId, AuthorOwner>,
    selections: BTreeMap<AssetId, SavedOwner>,
    history: db::OperationHistory<crate::ProjectChangeSet>,
    causes: entry_reuse::RetainedCauses,
    resolved_images: Arc<BTreeMap<ImageId, ResolvedImage>>,
    /// exact历史替代表示未并入resolved；未知其当前profile资格时不得借整state。
    exact_profiles: Vec<ExactImageProfile>,
    domain_registry: Vec<Arc<dyn ProjectDomainAdapter>>,
    save_receipts: Arc<SavedReceipts>,
    receipts: Vec<Arc<AuthorReceipt>>,
}
