use cell_semantics::{SemanticActionRequest, SemanticDiff, SemanticName};
use db::{AssetId, AssetKind};

use crate::ProjectCommandError;

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectDomainApplyResult {
    pub bytes: Vec<u8>,
    pub diff: SemanticDiff,
    pub reverse_diff: SemanticDiff,
}

/// An immutable typed author body, owned exclusively through ProjectWorkingCopy.
/// Implementations use structural sharing and local validation for supported edits.
/// Returning None explicitly requests the existing full byte adapter path.
pub trait ProjectDomainWorkingState: Send + Sync {
    /// 已验证 owning root 的缓存输入/留存投影；不得为查询这些数值编码正文。
    fn preparation_metrics(&self) -> Option<ProjectDomainPreparationMetrics> {
        None
    }

    fn schema(&self) -> &str;
    /// A domain may expose a read-only typed lease without encoding its body.
    /// Project never downcasts or depends on the concrete type.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
    /// Borrow an immutable component from this owning root without encoding.
    /// Schema selects a domain-defined read contract; it never grants write authority.
    fn component(&self, _schema: &str) -> Option<&dyn std::any::Any> {
        None
    }
    /// Conservative serialized byte bound, maintained by local deltas. This
    /// must never encode the body; session author leases use it for read budgets.
    fn encoded_size_upper_bound(&self) -> usize;
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError>;
    /// Project supplies the original command/source identity when it exists.
    /// Pure legacy proofs may pass None; domains needing identity allocation
    /// must reject a missing context instead of deriving birth from semantic IDs.
    fn prepare_action_with_context(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        _context: Option<&ProjectDomainPrepareContext>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_action(asset, revision, request)
    }
    /// Opt in only when the exact prepared action is proven to preserve the
    /// complete current author state. Project calls this after authorization
    /// and preparation, and also requires both semantic diffs to be empty.
    /// An empty Diff alone is never proof. This check must not encode the body.
    fn is_noop_action(
        &self,
        _asset: AssetId,
        _revision: u64,
        _request: &SemanticActionRequest,
        _prepared: &ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        Ok(false)
    }
    /// A saved Full body omits derived identities carried by this domain's
    /// typed transitions. Opt in only for bounded, deterministic reducers whose
    /// replay preserves the author projection and exact asset references.
    /// This flag must be constant-time and allocation-free.
    fn recover_reanchored_identities(&self) -> bool {
        false
    }
    /// Default false preserves the existing decoder/encoding order and charges.
    /// True requires the complete preflight and retained-root contracts below.
    fn requires_transition_budget(&self) -> bool {
        false
    }
    /// Select additional accounting for one delta variant without changing the
    /// accounting contract of the root's other reducers. This discriminator
    /// may only inspect a fixed local tag; it must not allocate, walk a payload,
    /// encode a body or perform validation before the input has been prepaid.
    /// Reuse eligibility remains a separate, conservative root contract.
    fn requires_transition_budget_for(&self, _delta: &serde_json::Value) -> bool {
        self.requires_transition_budget()
    }
    /// Prepay a borrowed request scan before asking for its numeric typed upper.
    /// The selector itself only inspects a fixed operation tag, without walking
    /// arguments or allocating. Existing root-wide accounting keeps its order.
    fn requires_prepare_input_budget_for(&self, _request: &SemanticActionRequest) -> bool {
        self.requires_transition_budget()
    }
    /// Total Work for one numeric typed-action quote, including the input
    /// scan and any reads from this exact immutable source. Computing this
    /// number must itself take O(1) work and allocate nothing: inspect only a
    /// fixed operation discriminator, the supplied length and cached scalar
    /// bounds. It cannot look up targets, scan arguments/records or build a
    /// candidate. Core consumes this Work before the visitor, independently of
    /// the subsequent producer peak. No result is transferred between calls.
    fn prepare_quote_work_upper(
        &self,
        request: &SemanticActionRequest,
        request_bytes: u64,
    ) -> Result<u64, ProjectCommandError> {
        Ok(if self.requires_prepare_input_budget_for(request) {
            request_bytes
        } else {
            0
        })
    }
    /// Same quote-only contract for a selected bounded transition. The default
    /// prepays its encoded input. Core keeps that input floor in both directions;
    /// legacy transitions do not run a numeric quote or call this selector.
    fn transition_quote_work_upper(
        &self,
        _delta: &serde_json::Value,
        _reverse: bool,
        encoded_delta_bytes: u64,
    ) -> Result<u64, ProjectCommandError> {
        Ok(encoded_delta_bytes)
    }
    /// Optional temporary Stage/Resident bound for a numeric quote. The
    /// selector obeys the same fixed-time cached-input contract as Work. A
    /// nonzero bound admits only disposable symbolic/request data, never an
    /// author candidate or a hidden retained cache. The complete scratch must
    /// drop before the visitor returns its numeric result.
    fn prepare_quote_scratch_upper(
        &self,
        _request: &SemanticActionRequest,
        _input_bytes: u64,
    ) -> Result<u64, ProjectCommandError> {
        Ok(0)
    }
    fn transition_quote_scratch_upper(
        &self,
        _delta: &serde_json::Value,
        _reverse: bool,
        _input_bytes: u64,
    ) -> Result<u64, ProjectCommandError> {
        Ok(0)
    }

    /// Explicit native typed-cause settlement contract for one request family.
    /// After a successful non-noop prepare, all newly retained allocations are
    /// confined to its returned delta and paired Diff; no new cache or hidden
    /// retained state may survive outside that result. Root totals are cached
    /// complete bounds. Core still reserves the original peak, executes the
    /// real producer and charges all work/stage. The selector must only borrow
    /// fixed tags/cached facts and must not construct a candidate or scan a body.
    fn supports_native_typed_cause_settlement_for(&self, _request: &SemanticActionRequest) -> bool {
        self.requires_transition_budget()
    }
    /// A mixed root can have complete-document metrics and also implement the
    /// native typed-cause contract for a closed request family. Prefer the native
    /// route only after its ordinary cause/root prerequisites succeed. Full and
    /// all other requests still use their original metrics and proof contracts.
    fn prefers_native_typed_cause_settlement_for(&self, _request: &SemanticActionRequest) -> bool {
        false
    }
    /// Hot prepare may release only unused resident peak after this exact request
    /// returns a non-empty typed result. The validator and producer must retain
    /// nothing outside the returned delta and paired Diffs on success. Their
    /// entire work, staging and temporary peak must fit the separately paid A.
    /// Inspect only fixed request tags/cached facts. No cold, source or
    /// transition proof follows from this contract.
    fn supports_native_hot_typed_settlement_for(&self, _request: &SemanticActionRequest) -> bool {
        false
    }
    /// Candidate opt-in for validating an ordinary typed edit's source from
    /// the actual current Session root instead of reconstructing its already
    /// accepted history.
    /// This is a separate, default-off provenance contract: it grants no cause
    /// settlement, transition-reuse or persistence credit. Selection may only
    /// borrow fixed tags and cached facts. The adapter's current persistent
    /// action validator must be deterministic and purely borrowing for an
    /// admitted typed request, with no heap allocation, candidate preparation
    /// or hidden retained effects. Core additionally requires the actual
    /// already-paid complete typed upper before constructing a source proof;
    /// None retains the original path and any capture costs already incurred.
    /// Core still authenticates physical source metadata, exact
    /// root/ticket identity, current rules and permissions independently.
    fn supports_native_typed_source_validation_for(
        &self,
        _request: &SemanticActionRequest,
    ) -> bool {
        false
    }
    /// Runs only after Core consumes the source's transition quote Work.
    /// The visitor may borrow its payload and source records within that prepaid
    /// bound. Any symbolic scratch must have its own prior reservation; never encode or materialize an author body.
    /// Required when requires_transition_budget is true; returning None in that
    /// mode is a missing accounting contract and cannot select a legacy path.
    fn transition_upper_bound(
        &self,
        _delta: &serde_json::Value,
        _reverse: bool,
        _encoded_delta_bytes: u64,
    ) -> Result<Option<ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        Ok(None)
    }
    /// The same preflight contract, optionally distinguishing peak resident
    /// reservation from allocations that can survive in the returned root.
    /// The latter counts newly allocated paths and owned values, including
    /// values that survive through retirement. It excludes shared old roots
    /// and allocations that drop before the reducer returns. Adapters without
    /// this proof continue to consume the entire resident reservation.
    fn transition_budget_upper_bound(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
        encoded_delta_bytes: u64,
    ) -> Result<Option<ProjectDomainTransitionUpperBound>, ProjectCommandError> {
        self.transition_upper_bound(delta, reverse, encoded_delta_bytes)
            .map(|upper| upper.map(ProjectDomainTransitionUpperBound::from))
    }
    /// Conservative total retained allocation of this immutable root, maintained
    /// incrementally with the root. Required for an opted-in transition; this is
    /// an admission bound, not a charge for allocating the entire root again.
    fn retained_root_upper_bound(&self) -> Option<u64> {
        None
    }
    /// Check complete identity, exact old values and budgets before returning a new body.
    /// Errors must leave the original body unchanged. Recovery uses this same reducer.
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<std::sync::Arc<dyn ProjectDomainWorkingState>, ProjectCommandError>;
    /// Only valid, serializable, byte-budgeted states may implement this contract.
    /// Called lazily for explicit reads, snapshots, publication, and byte fallbacks.
    fn encode(&self) -> Vec<u8>;
    /// Topology-preserving edits retain these exact identities; Project reauthorizes them.
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference];
}

pub struct ProjectDomainDeltaResult {
    pub delta: serde_json::Value,
    pub diff: SemanticDiff,
    pub reverse_diff: SemanticDiff,
}

/// Borrowed inputs for verifying a cold history entry's original domain cause.
/// Core supplies the exact action from the stored Author request and its
/// original prepare context, independently of the authenticated delta. Both
/// roots belong to one successful forward transition. A frozen Save may lend
/// that exact pair through its separately verified physical image intersection.
pub struct ProjectDomainVerifiedForwardCause<'a> {
    pub request: &'a SemanticActionRequest,
    pub context: ProjectDomainPrepareContext,
    pub before_revision: u64,
    pub after_revision: u64,
    pub source: &'a dyn ProjectDomainWorkingState,
    pub result: &'a dyn ProjectDomainWorkingState,
    pub delta: &'a serde_json::Value,
    pub request_bytes: u64,
    pub delta_bytes: u64,
}

/// Complete actual semantic diffs of a verified, non-noop forward cause.
pub struct ProjectDomainVerifiedForwardDiffs {
    pub forward: SemanticDiff,
    pub reverse: SemanticDiff,
}

/// Original typed-prepare identity data, not an authorization or publication
/// token. Replay reconstructs it from the stored Author request, never a delta.
/// Construction neither allocates an identity nor advances any revision/cursor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectDomainPrepareContext {
    project: db::ProjectId,
    asset: AssetId,
    command_id: crate::ProjectCommandId,
    source_cursor: crate::ProjectEditCursor,
}
impl ProjectDomainPrepareContext {
    pub fn new(
        project: db::ProjectId,
        asset: AssetId,
        command_id: crate::ProjectCommandId,
        source_cursor: crate::ProjectEditCursor,
    ) -> Self {
        Self {
            project,
            asset,
            command_id,
            source_cursor,
        }
    }
    pub fn project(self) -> db::ProjectId {
        self.project
    }
    pub fn asset(self) -> AssetId {
        self.asset
    }
    pub fn command_id(self) -> crate::ProjectCommandId {
        self.command_id
    }
    pub fn source_cursor(self) -> crate::ProjectEditCursor {
        self.source_cursor
    }
}

pub(crate) fn verified_noop_action(
    body: &dyn ProjectDomainWorkingState,
    asset: AssetId,
    revision: u64,
    request: &SemanticActionRequest,
    prepared: &ProjectDomainDeltaResult,
) -> Result<bool, ProjectCommandError> {
    Ok(prepared.diff.changes.is_empty()
        && prepared.reverse_diff.changes.is_empty()
        && body.is_noop_action(asset, revision, request, prepared)?)
}

/// Project-owned publication identity for a domain candidate. Author document
/// revisions can move backwards during Undo; the commit revision cannot.
/// This is supplied by Project after command authorization and never decoded
/// from semantic arguments. It does not authorize independent publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectDomainActionContext<'a> {
    project: db::ProjectId,
    asset: AssetId,
    asset_kind: &'a AssetKind,
    base_revision: crate::ProjectRevision,
    commit_revision: crate::ProjectRevision,
    allocated_identity: Option<cell_id::CellId>,
}
impl<'a> ProjectDomainActionContext<'a> {
    pub(crate) fn new(
        project: db::ProjectId,
        asset: AssetId,
        asset_kind: &'a AssetKind,
        base_revision: crate::ProjectRevision,
    ) -> Result<Self, ProjectCommandError> {
        let commit_revision = base_revision.next().map_err(|_| {
            ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "project revision overflow",
            )
        })?;
        Ok(Self {
            project,
            asset,
            asset_kind,
            base_revision,
            commit_revision,
            allocated_identity: None,
        })
    }
    pub fn project(self) -> db::ProjectId {
        self.project
    }
    pub fn asset(self) -> AssetId {
        self.asset
    }
    pub fn asset_kind(self) -> &'a AssetKind {
        self.asset_kind
    }
    pub fn base_revision(self) -> crate::ProjectRevision {
        self.base_revision
    }
    pub fn commit_revision(self) -> crate::ProjectRevision {
        self.commit_revision
    }
    /// A nonce allocated by Project for this prepared candidate. Client semantic
    /// arguments cannot select it or reuse an identity retired by another command.
    pub fn allocated_identity(self) -> Option<cell_id::CellId> {
        self.allocated_identity
    }
    pub(crate) fn with_allocated_identity(mut self, identity: cell_id::CellId) -> Self {
        self.allocated_identity = Some(identity);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDomainAssetReference {
    pub asset: AssetId,
    /// None means any active asset; typed built-in slots declare their required kind.
    pub expected_kind: Option<AssetKind>,
    /// Optional exact revision; validation checks ownership as well as asset identity.
    pub pinned_revision: Option<db::AssetRevisionId>,
}

/// Frozen identities for an entire resource copy or portable package import.
/// Saved and unsaved images use the same map. Exact versions are keyed by their
/// original owner as well as revision; missing pins never fall back to latest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectDocumentIdentityMap {
    /// Actual destination project for qualified interface imports. Copy preparation
    /// supplies this scope; an absent project cannot remap qualified references.
    pub destination_project: Option<db::ProjectId>,
    pub assets: std::collections::BTreeMap<AssetId, AssetId>,
    pub revisions: std::collections::BTreeMap<(AssetId, db::AssetRevisionId), db::AssetRevisionId>,
}

impl ProjectDocumentIdentityMap {
    pub fn remap(
        &self,
        source: crate::ImportAssetIdentity,
    ) -> Result<crate::ImportAssetIdentity, ProjectCommandError> {
        let Some(asset) = self.assets.get(&source.asset) else {
            return Ok(source);
        };
        let revision = source
            .revision
            .map(|revision| {
                self.revisions
                    .get(&(source.asset, revision))
                    .copied()
                    .ok_or_else(|| {
                        ProjectCommandError::new(
                            crate::ProjectErrorCode::Unsupported,
                            "copied asset has no exact mapping for the referenced revision",
                        )
                    })
            })
            .transpose()?;
        Ok(crate::ImportAssetIdentity {
            asset: *asset,
            revision,
        })
    }
}

/// Domain-owned validation state for exactly one canonical imported image.
/// Core lends one hash-verified block at a time; retained bytes and validation
/// work must have explicit domain budgets. Drop releases state on any failure
/// or cancellation, and consuming `finish` checks the complete image.
pub trait ProjectImportBlobValidator: Send {
    fn push(
        &mut self,
        reference: &db::BlobReference,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError>;
    fn finish(self: Box<Self>) -> Result<(), ProjectCommandError>;
}

/// Domain-owned persistent representation contract. Codec, working schema and
/// delta version are independent axes; this declaration never validates bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectDomainPersistenceDescriptor {
    pub canonical_codec: &'static str,
    pub canonical_version: u32,
    pub working_schema: &'static str,
    pub delta_version: u32,
    pub operations: &'static [&'static str],
    pub max_body_bytes: u64,
    pub max_delta_bytes: u64,
    pub max_paired_diff_bytes: u64,
}

/// 受控根已经维护的数值投影，不是授权、实际 RSS 或可转移的费用信用。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectDomainPreparationMetrics {
    pub canonical_bytes: u64,
    pub snapshot_bytes: u64,
    pub snapshot_rows: u64,
    /// 根结构与字符串的留存投影；CSS 规则扩张另列，不重复纳入此项。
    pub retained_bytes: u64,
    pub static_schema_bytes: u64,
    pub style_projection_bytes: u64,
    pub style_work_units: u64,
    pub style_staged_bytes: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectDomainWorkingStateOpenUpperBound {
    pub work_units: u64,
    pub staged_bytes: u64,
    pub resident_bytes: u64,
}

/// The original Current index or an independently named historical Full image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectDomainFullImageOpenKind {
    Current,
    Exact,
}

/// A complete domain opening of one freshly read raw Full body.
pub struct ProjectDomainFullImageOpening {
    pub working_state: std::sync::Arc<dyn ProjectDomainWorkingState>,
    pub canonical: Vec<u8>,
}

/// 显式retained-opening验证过程的受控成功费用；不改变原opening峰值上界。
/// Some只能来自已闭合的同次实际验证，不是作者参数或可转移的预算信用。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectDomainRetainedOpenUsage {
    pub work_units: u64,
    pub staged_bytes: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectDomainRetainedOpenReport {
    pub canonical_digest: db::BlobId,
    pub canonical_bytes: u64,
    /// None沿原完整结算；未知Factory/Profile不得推断廉价临时费用。
    pub usage: Option<ProjectDomainRetainedOpenUsage>,
}
/// 只消费原作业的三轴额度；没有 Clone、退款或增发预算能力。
pub trait ProjectDomainPreparationBudget {
    fn reserve(
        &mut self,
        work_units: u64,
        staged_bytes: u64,
        resident_bytes: u64,
    ) -> Result<(), ProjectCommandError>;
}

/// 单次 typed prepare 尝试的独立预收上界。它只读取当前 owning root/request，
/// 不计算 Full 候选、检查 Full 首片资格或访问来源。None 保原既有 typed 路线。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProjectDomainTypedActionUpperBound {
    pub work_units: u64,
    pub staged_bytes: u64,
    pub resident_bytes: u64,
}

/// One immutable transition, including its synchronous persistent decoder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectDomainTransitionUpperBound {
    pub peak: ProjectDomainTypedActionUpperBound,
    /// `None` consumes the original reservation. `Some` may be settled only
    /// after the decoder, reducer and candidate admission all succeed.
    pub retained_resident_bytes: Option<u64>,
}

impl From<ProjectDomainTypedActionUpperBound> for ProjectDomainTransitionUpperBound {
    fn from(peak: ProjectDomainTypedActionUpperBound) -> Self {
        Self {
            peak,
            retained_resident_bytes: None,
        }
    }
}

/// 原完整候选各阶段的保守上界。只由可信 Adapter 根据已有根的缓存计数返回，
/// 不能为了计算它先编码/克隆全文。work 是输入/语法项投影，不是 CPU 或 allocator 沙箱。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectDomainFullActionUpperBound {
    /// 精确 Reference 准入/请求校验的 work；Core 在调用 validator 前扣除。
    pub admission_work_units: u64,
    pub admission_staged_bytes: u64,
    pub admission_resident_bytes: u64,
    /// 完整 reducer 与 canonical 输出长度上界；每个返回 Vec 另核 2*bound+128 容量。
    pub output_bytes: u64,
    pub paired_diff_bytes: u64,
    /// 后续 materialize/reducer/snapshot/Diff/canonical/root 的总 work 投影。
    pub work_units: u64,
    /// 后续阶段的累计分配投影与保守驻留投影，非实测 RSS/峰值。
    pub staged_bytes: u64,
    pub resident_bytes: u64,
}

/// 持久局部身份只从原 nonce 和封闭语义键派生；不会产生写入或授权凭证。
/// 调用方应使用本领域已登记的静态 ASCII key 与稳定 ordinal，并检查已有身份冲突。
pub fn derive_domain_local_identity<T: cell_id::TypedCellId>(
    nonce: cell_id::CellId,
    key: &str,
    ordinal: u64,
) -> Result<T, ProjectCommandError> {
    let domain = b"cell.project.domain-full-local-id.v1\0";
    if key.is_empty() || !key.is_ascii() {
        return Err(ProjectCommandError::new(
            crate::ProjectErrorCode::InvalidRequest,
            "domain local identity key must be nonempty ASCII",
        ));
    }
    let length = u32::try_from(key.len()).map_err(|_| {
        ProjectCommandError::new(
            crate::ProjectErrorCode::BudgetExceeded,
            "domain local identity key length",
        )
    })?;
    let capacity = domain
        .len()
        .checked_add(16 + 4 + 8)
        .and_then(|n| n.checked_add(key.len()))
        .ok_or_else(|| {
            ProjectCommandError::new(
                crate::ProjectErrorCode::BudgetExceeded,
                "domain local identity hash input",
            )
        })?;
    let mut input = Vec::new();
    input.try_reserve_exact(capacity).map_err(|_| {
        ProjectCommandError::new(
            crate::ProjectErrorCode::BudgetExceeded,
            "domain local identity allocation",
        )
    })?;
    input.extend_from_slice(domain);
    input.extend_from_slice(nonce.as_bytes());
    input.extend_from_slice(&length.to_be_bytes());
    input.extend_from_slice(key.as_bytes());
    input.extend_from_slice(&ordinal.to_be_bytes());
    let digest = db::BlobId::for_bytes(&input);
    let mut raw = [0u8; 16];
    raw.copy_from_slice(&digest.as_bytes()[..16]);
    raw[6] = (raw[6] & 0x0f) | 0x80;
    raw[8] = (raw[8] & 0x3f) | 0x80;
    cell_id::CellId::from_bytes(raw)
        .map(T::from_raw)
        .map_err(|e| {
            ProjectCommandError::new(crate::ProjectErrorCode::InvalidRequest, e.to_string())
        })
}

pub trait ProjectDomainAdapter: Send + Sync {
    /// Advertise a bounded initial factory and a page codec which can open
    /// its output under the same document project rules as a cold read.
    fn supports_document_project_creation(&self) -> bool {
        false
    }

    /// Whether a specific `AssetKind` handled by this adapter uses paged
    /// author documents (as opposed to immutable raw imported blobs).
    fn supports_document_pages_for_kind(&self, _kind: &AssetKind) -> bool {
        self.supports_document_project_creation()
    }

    fn document_operation_schema(&self) -> Result<crate::ProjectDomainSchema, ProjectCommandError> {
        self.operation_schema()
    }

    /// Prepare bounded, independently addressable domain payload groups for
    /// the document-addressed store. The caller owns all physical references.
    fn encode_document_pages(
        &self,
        _asset: AssetId,
        _kind: &AssetKind,
        _bytes: &[u8],
    ) -> Result<crate::ProjectDocumentPages, ProjectCommandError> {
        Err(crate::document_session::unsupported(
            "domain has no paged author codec",
        ))
    }

    /// Verify and open the selected document under the current domain rules.
    fn open_document_pages(
        &self,
        _asset: AssetId,
        _kind: &AssetKind,
        _pages: &crate::ProjectDocumentPages,
    ) -> Result<std::sync::Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        Err(crate::document_session::unsupported(
            "domain has no paged author opener",
        ))
    }

    /// Prepare a typed author candidate and the replacement of a single existing
    /// group. None is reserved for a verified domain no-op.
    fn prepare_document_page_edit(
        &self,
        _asset: AssetId,
        _revision: u64,
        _source: &std::sync::Arc<dyn ProjectDomainWorkingState>,
        _pages: &crate::ProjectDocumentPages,
        _request: &SemanticActionRequest,
    ) -> Result<crate::ProjectDocumentPageEdit, ProjectCommandError> {
        Err(crate::document_session::unsupported(
            "domain has no paged edit producer",
        ))
    }
    /// Paged resource actions may bind exact, immutable inputs verified by Project.
    /// Never fall through to the ordinary producer without those descriptors.
    fn prepare_document_resource_page_changes(
        &self,
        _revision: u64,
        _source: &std::sync::Arc<dyn ProjectDomainWorkingState>,
        _pages: &crate::ProjectDocumentPages,
        _request: &SemanticActionRequest,
        _context: &ProjectDomainPrepareContext,
        _sources: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDocumentPageChanges, ProjectCommandError> {
        Err(crate::document_session::unsupported(
            "domain has no paged resource action producer",
        ))
    }
    /// Prepare a single semantic transaction against the original ordered groups.
    fn prepare_document_page_changes(
        &self,
        asset: AssetId,
        revision: u64,
        source: &std::sync::Arc<dyn ProjectDomainWorkingState>,
        pages: &crate::ProjectDocumentPages,
        request: &SemanticActionRequest,
        _context: &ProjectDomainPrepareContext,
    ) -> Result<crate::ProjectDocumentPageChanges, ProjectCommandError> {
        let change = self.prepare_document_page_edit(asset, revision, source, pages, request)?;
        let mut splices = Vec::new();
        if let Some((start, group)) = change.replacement {
            if !pages.groups.get(start).is_some_and(|old| {
                (old.role, old.first, old.last) == (group.role, group.first, group.last)
            }) {
                return Err(ProjectCommandError::new(
                    crate::ProjectErrorCode::InvalidRequest,
                    "invalid replacement group key",
                ));
            }
            splices.push(crate::ProjectDocumentPageSplice {
                start,
                remove: 1,
                insert: vec![group],
            });
        }
        Ok(crate::ProjectDocumentPageChanges {
            candidate: change.candidate,
            result: change.result,
            splices,
        })
    }
    /// 正式领域入口前，在调用方原作业预算内准备共享只读环境。
    /// 默认无准备；实现不得另建 Session、预算池或把未付款缓存发布为已准备。
    fn prepare_environment(
        &self,
        _budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<(), ProjectCommandError> {
        Ok(())
    }

    /// Closed persistent operation profile. Unsupported domains cannot accept
    /// author changes in a reference-format session.
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        None
    }

    /// 默认 None 保原根打开费用路径。启用者先通过 sink 收有限 scanner 输入，
    /// 再无 AST 预检精确节点数，返回后续 validate/canonical/open 的 peak 上界。
    fn working_state_open_upper_bound(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
        _budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<Option<ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError> {
        Ok(None)
    }

    /// Prepay a domain's combined Full opening after environment preparation.
    /// The budget sink covers any quote scan and its scratch. `Some` admits
    /// exactly one complete opener and must bound its work, cumulative Stage
    /// and peak Resident, including canonical bytes and the retained root.
    /// `None` selects the original separate validation, canonical and opening
    /// callbacks. Core still verifies the physical body and semantic identity.
    fn full_image_open_upper_bound(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
        _kind: ProjectDomainFullImageOpenKind,
        _budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<Option<ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError> {
        Ok(None)
    }

    /// Apply the complete current validation, canonical serialization and
    /// working-root rules to this owner and fresh raw input. `Exact` includes
    /// the canonical author-content rules of a separately stored historical
    /// Full image. Core checks the returned schema, lengths, capacity, digest,
    /// and current-image equivalence separately. An admitted callback error
    /// rejects the image. It cannot select the old opening path.
    fn open_full_image(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
        _kind: ProjectDomainFullImageOpenKind,
    ) -> Result<ProjectDomainFullImageOpening, ProjectCommandError> {
        Err(crate::reference_format::invalid(
            "combined Full opener missing",
        ))
    }

    /// Optional resident settlement for this combined opener's exact freshly
    /// returned root. The bound covers the whole owning root and all other
    /// allocations from the opener that survive its return, apart from the
    /// returned canonical Vec and previously charged input. The query uses
    /// cached root facts and allocates nothing. Core charges canonical capacity
    /// separately, keeps the full Work/Stage and original resident admission,
    /// and settles only after its synchronous output checks succeed. Missing
    /// or unusable bounds keep the full resident charge.
    fn full_image_open_retained_root_upper_bound(
        &self,
        _asset: AssetId,
        _kind: ProjectDomainFullImageOpenKind,
        _root: &dyn ProjectDomainWorkingState,
    ) -> Option<u64> {
        None
    }

    /// Explicit conservative opener accounting, independent of cached metrics.
    /// Requires a complete working_state_open_upper_bound; Core consumes that
    /// entire reservation even on success. The opener must itself enforce its
    /// typed root's retained-allocation admission bound. Default false preserves
    /// the existing metrics-based settlement and unbounded adapter path.
    fn conservative_working_state_open_budget(&self) -> bool {
        false
    }

    /// 默认关闭的同一读取作业内完整owning root复用合同；独立于action准入。
    /// 只有已证明当前opener全部规则可在不再构造owning root时重核的Adapter启用。
    /// Core仍调用原working_state_open_upper_bound并在同一同步escrow内执行下方hook；
    /// 不免除RawBody鲜读/hash、完整codec/owner身份、当前权限或Image元数据费用。
    fn supports_retained_working_state_open(&self) -> bool {
        false
    }

    /// Conservative opening may settle only after explicit, complete retained
    /// validation succeeds under the locked peak. Keep all Work, and all
    /// Stage unless a complete usage report accounts for it. The callback
    /// initializes no roots, environments or projection caches and retains
    /// zero new bytes. Other adapters keep their existing settlement policy.
    fn uses_conservative_retained_open_settlement(&self) -> bool {
        false
    }

    /// 返回Some仅表示当前validate/canonical/opener全部规则仍接受这个完整不可变根。
    /// `(canonical_digest, canonical_bytes)`必须来自当前规则，不得沿用未重核的旧结果。
    /// canonical_bytes须等于该已验证根preparation_metrics中的完整canonical字节数。
    /// 不得构造新的owning root或返回新的作者权威；其当前完整正文必须与retained一致。
    /// 当前opener会Err时原样Err，会None或缺少闭合证明时返回None，不能借action hook放行。
    /// 一个显式封闭的纯语义规则族可以用不可伪造的本进程成功证据证明当前
    /// 逻辑可建性：证据须只由完整opener成功发行，绑定不可替换AST、owner、
    /// 完整当前canonical输入/hash/长度、codec/schema版本、全部规则/预算上下文；
    /// 值Clone或修改不得继承，未知/失配仍执行当前完整重核。旧摘要、ptr_eq、
    /// 裸bool或单纯metrics不是此证据。该例外不声称重采样临时随机ID或资源失败，
    /// 也不免物理读取/hash、当前权限、原upper/work或后续完整原因/双Diff检查。
    /// 有可变逻辑输入的通用Adapter不能借此复用旧成功；默认行为保持。
    /// Core仅在显式opt-in、原opening upper和完整preparation_metrics均成立时消费Some；
    /// Err/执行后的None不获得未证明的费用退款。默认保持原完整open_working_state路径。
    fn validate_retained_working_state_open(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
        _retained: &dyn ProjectDomainWorkingState,
    ) -> Result<Option<(db::BlobId, u64)>, ProjectCommandError> {
        Ok(None)
    }

    /// 兼容现有opening验证；默认没有新费用证明，保留原work/stage结算。
    /// usage.staged_bytes必须覆盖同次registry/IR/控件/CSS/编码等全部真实临时分配，
    /// 不能仅因没有新owning root就省掉其它仍发生的临时对象。work_units仅可增加
    /// 保守work：Core取max(原结算,报告)，不为共享cache Drop等授予新的work信用。
    /// 原peak/失败烧尽不变。
    fn validate_retained_working_state_open_with_usage(
        &self,
        asset: AssetId,
        bytes: &[u8],
        retained: &dyn ProjectDomainWorkingState,
    ) -> Result<Option<ProjectDomainRetainedOpenReport>, ProjectCommandError> {
        Ok(self
            .validate_retained_working_state_open(asset, bytes, retained)?
            .map(
                |(canonical_digest, canonical_bytes)| ProjectDomainRetainedOpenReport {
                    canonical_digest,
                    canonical_bytes,
                    usage: None,
                },
            ))
    }

    /// 显式为原 typed reducer/合法 None 尝试提供独立费用。Full 的缺失上界、
    /// F 阶段溢出或窄 profile 不得阻止已具备此上界的合法 typed Some。
    /// Core 在每次调用前按 source.prepare_quote_work_upper 独立预收 Work。
    /// 只可借用已覆盖的输入与来源记录，独立预付的暂存限于报价所需的符号／请求数据；不得构造作品候选或保留隐式缓存。
    fn typed_action_upper_bound(
        &self,
        _asset: AssetId,
        _source: &dyn ProjectDomainWorkingState,
        _revision: u64,
        _request: &SemanticActionRequest,
        _request_bytes: u64,
    ) -> Result<Option<ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        Ok(None)
    }

    /// 默认关闭的同一Cold作业精确Entry复用费用合同；不授予作者操作或CAS信用。
    /// 启用者仅在已有preparation_metrics证明的受控根上结算当前准入validator：
    /// generic/Full hook不得构造候选Root/Diff或扫描未计量作者正文，其实际工作
    /// 必须由完整request/reference查找、static_schema及style分项覆盖。Core仍先
    /// 锁定原typed A；Full另核当前完整A/F资格并锁定max(Atyped,Afull)。
    /// 未证明此validator闭集的Adapter保持false，沿原完整cause及费用。
    /// 唯一native例外仅限非Full、请求选择native typed-cause结算且缓存retained根上界
    /// 有效的同作业已完整验证cause：成功validator必须纯借用，不分配heap/JSON/
    /// candidate/Root/Diff或产生全局留存副作用。Core仍核原typed A的Hot可行性。
    /// Ready opt-in还须给出不可变规则epoch，证明validator成功无堆分配；只预付
    /// 实际借用请求/引用查找work。其他native路径仍锁原typed A峰值。
    fn supports_retained_cause_validation(&self) -> bool {
        false
    }

    /// Defaults to false. Opt in only when persistent-delta validation and the
    /// immutable working-root reducer are deterministic for their complete
    /// owner/schema/payload and frozen root inputs. Neither may depend on mutable
    /// external rules, clocks, permissions or other unbound state. A successful
    /// validation/transition must not have side effects needed by later calls.
    ///
    /// Cold loading may then reuse that already completed validation and exact
    /// successor root inside the same private Images resolver. Core still reads
    /// and hashes the original delta again, checks the complete codec, owner,
    /// revisions, direction, source/result root identity and current adapter,
    /// and independently validates the original cause, permissions and both
    /// semantic diffs. This opt-in alone grants no cross-resolver or persisted
    /// proof, Full endpoint shortcut or reuse after a rule change.
    /// No second transition is performed or charged; actual proof storage and
    /// comparisons retain their own prepayment in the original cold budget.
    fn supports_same_job_delta_transition_reuse(&self) -> bool {
        false
    }

    /// Separately opt in for this operation's cold source→result cause proof.
    /// Selection inspects only a fixed operation tag. Core also requires an
    /// exact successful forward transition and this adapter's unchanged
    /// `cold_ready_rules_epoch`. Core normally uses the local resolver's proof.
    /// The closed frozen Save intersection can separately lend the exact pair
    /// after the original complete SavedAbsent source has been checked. The
    /// epoch must cover this selector, preparation, pairing, the persistence
    /// profile and the validation and reducer used for the roots. The default
    /// preserves ordinary preparation. With an exact proof, Core requires the
    /// matching epoch before asking whether its endpoints qualify.
    fn supports_verified_forward_cause_for(&self, _request: &SemanticActionRequest) -> bool {
        false
    }

    /// Refine an opted-in operation using the actual immutable endpoints of the
    /// verified forward reducer. Inspect only constant-time, allocation-free
    /// tags or cached scalars. Traversal, decoding and cause verification belong
    /// in the separately budgeted hooks below. The rules epoch covers this
    /// selector. Returning false keeps the exact transition proof and performs
    /// ordinary typed cause replay. The default keeps existing opt-ins.
    fn supports_verified_forward_cause_for_result(
        &self,
        _request: &SemanticActionRequest,
        _source: &dyn ProjectDomainWorkingState,
        _result: &dyn ProjectDomainWorkingState,
    ) -> bool {
        true
    }

    /// Work, cumulative Stage and peak Resident for the ordinary persistent
    /// action validator and the verification hook below. Include local record
    /// reads, input checks, comparisons, diff production and measurement of
    /// returned deep allocations, including on failure. Quote work beyond a
    /// fixed operation/length/cached-scalar check must be reserved through the
    /// sink before visiting request, delta or source/result records. This
    /// quote may only keep numeric bounds. All scratch must drop before it
    /// returns. Core accounts for its own change shell.
    fn verified_forward_cause_upper_bound(
        &self,
        _cause: &ProjectDomainVerifiedForwardCause<'_>,
        _budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        Err(crate::reference_format::invalid(
            "verified forward cause upper missing",
        ))
    }

    /// Prove that ordinary typed preparation of the complete original request
    /// at this project/owner/revision/command/cursor would produce exactly this
    /// delta and both actual semantic diffs of these immutable roots. Check all
    /// domain action, target, effect and identity rules. Use bit-exact value
    /// comparison wherever the codec distinguishes encodings. The already
    /// validated delta and exact reducer result alone cannot prove its cause.
    /// Success retains only the two returned diffs. No side effects, root
    /// construction, full-body encoding or fallback are permitted on this path.
    fn verify_forward_cause(
        &self,
        _cause: &ProjectDomainVerifiedForwardCause<'_>,
    ) -> Result<ProjectDomainVerifiedForwardDiffs, ProjectCommandError> {
        Err(crate::reference_format::invalid(
            "verified forward cause hook missing",
        ))
    }

    /// Defaults to false. A separate, closed contract for borrowing immutable
    /// roots and already verified typed entries while the same cold load checks
    /// an empty-tail Save's frozen source. A Checkpoint Save with a selection
    /// entry also requires a Ready rule stamp captured before its exact
    /// after-state validation. Full document decoding,
    /// validation, canonicalization and opening (including validation with an
    /// empty auxiliary/import binding set), persisted-delta validation, root
    /// transitions, typed cause preparation and paired semantic-Diff production
    /// must be deterministic for the complete project/owner/kind, codec, bytes,
    /// original request/revision/prepare context and immutable adapter
    /// environment. They must not depend on mutable external state or have side
    /// effects needed by subsequent calls. Owner-kind dispatch through
    /// `supports` must stay stable for the adapter instance's lifetime.
    /// Root-size/reference qualification
    /// queries must use cached, allocation-free data. This also covers Full
    /// ancestors of an otherwise Delta-only chain.
    ///
    /// Core binds the actual Save source/target and publication boundary, the
    /// same adapter instances and unchanged author metadata/policies. Only exact
    /// complete Image/Entry references with no asset references, pins or
    /// auxiliary data qualify. Every material is read and hashed in the frozen
    /// resolver; current opening limits, cause validators and permissions are
    /// checked again. Its coverage, Saved interpretation and history ledger
    /// remain independent. Whole-entry reuse requires SavedPresent. For
    /// SavedAbsent in a Preserve Save, Core checks the complete original source
    /// and resolves its archives. A separately opted-in verification hook may use
    /// the prior exact forward transition for fresh cause and Diff verification
    /// after both endpoint materials have been freshly checked in this resolver.
    /// Core checks the frozen rule epoch after the Diff reads and at resolver
    /// completion. This opt-in grants no persistent or local token credit.
    fn supports_same_job_frozen_save_reuse(&self) -> bool {
        false
    }

    /// Ready may prepare and capture this adapter's rule epoch before any
    /// initial source validation. Unknown adapters retain the ordinary path.
    fn supports_ready_cold_material_reuse(&self) -> bool {
        false
    }
    /// Optional immutable rule identity for a Ready cold open's exact old
    /// material carry. It must cover persisted validation, typed reducers and
    /// cause preparation and owner-kind dispatch. It remains stable for
    /// unchanged adapter rules and must change before any of them changes.
    /// Core rechecks the same epoch and complete profile after its final
    /// material and HEAD reads. None keeps the per-state read/validation path.
    fn cold_ready_rules_epoch(&self) -> Option<std::sync::Arc<dyn std::any::Any + Send + Sync>> {
        None
    }

    /// Opt in to the same closed Image/typed-cause determinism contract for
    /// the exact historical Preserve Save after-state named by a checkpoint.
    /// The current checkpoint and the proof state must share the same complete
    /// metadata and publication. Each proof state retains its own fresh
    /// object reads, current authority checks, history ledger and coverage.
    fn supports_same_job_checkpoint_save_reuse(&self) -> bool {
        false
    }

    /// Defaults to false. Independent opt-in for borrowing an already validated
    /// closed Image while this same cold load verifies Saved body proofs or the
    /// physical Saved projection of the exact same publication. Full decoding,
    /// validation, canonicalization and opening (including the empty auxiliary
    /// import-validation hook), persisted-delta validation and root transitions
    /// must be deterministic for the complete project/owner/kind, codec, bytes
    /// and immutable adapter environment, with no mutable external inputs or
    /// side effects required by later calls. Owner-kind dispatch through
    /// `supports` must stay stable for the adapter instance's lifetime.
    /// Root-size/reference qualification
    /// queries must use cached, allocation-free data.
    ///
    /// Core requires the same publication/generation, adapter instances, exact
    /// Image index and complete catalog, and binds physical catalog/settings/
    /// folders/archive roots when verifying the final projection. Only roots
    /// without asset references, pins or auxiliary data qualify. Each resolver
    /// freshly reads and hashes the complete Image closure, checks current
    /// profiles before and after I/O, and retains its own scratch and ledger.
    /// Saved revision/chooser/content validation and exact historical Image
    /// comparison still run. This grants no Entry/cause, coverage, cross-load
    /// or same-resolver delta-transition proof credit.
    fn supports_same_job_saved_image_reuse(&self) -> bool {
        false
    }

    /// Explicit opt-in for an existing owner's atomic body/dependency edit.
    /// This route never acts as fallback for an ordinary typed action.
    fn supports_resource_action(&self, _request: &SemanticActionRequest) -> bool {
        false
    }
    /// Allocation-free plan over the original request and cached owning-root counts.
    /// Admission covers source-list construction; execution covers reducer and paired Diff.
    fn resource_action_upper_bound(
        &self,
        _source: &dyn ProjectDomainWorkingState,
        _request: &SemanticActionRequest,
        _request_bytes: u64,
    ) -> Result<Option<ProjectDomainFullActionUpperBound>, ProjectCommandError> {
        Ok(None)
    }
    /// Exact saved inputs required by this action. Floating/author sources are rejected.
    /// Core calls this only after reserving the plan's admission allocation/work.
    fn resource_action_sources(
        &self,
        _source: &dyn ProjectDomainWorkingState,
        _request: &SemanticActionRequest,
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain has no resource action source planner",
        ))
    }
    /// Same domain reducer, supplied only with verified read-only exact sources.
    /// Persistent local identities, if needed, derive from the original prepare context.
    /// The domain validates the complete target identity and action schema; Core fixes
    /// the owner, exact document revision and any DocumentPath's owner binding.
    #[allow(clippy::too_many_arguments)]
    fn prepare_resource_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        sources: &crate::ProjectDomainDescriptors,
        context: &ProjectDomainActionContext<'_>,
        _prepare: &ProjectDomainPrepareContext,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.apply_action_with_context(asset, bytes, revision, request, sources, context)
    }

    /// 默认关闭的完整候选 producer。这里只声明操作路由；精确参数由下面的
    /// Reference 准入验证。typed prepare 的错误不能被完整 fallback 吞掉。
    fn supports_full_action(&self, _request: &SemanticActionRequest) -> bool {
        false
    }
    /// 只读已有根缓存计数；默认 None 不准入完整候选。不得物化正文计算上界。
    fn full_action_upper_bound(
        &self,
        _asset: AssetId,
        _source: &dyn ProjectDomainWorkingState,
        _revision: u64,
        _request: &SemanticActionRequest,
        _request_bytes: u64,
    ) -> Result<Option<ProjectDomainFullActionUpperBound>, ProjectCommandError> {
        Ok(None)
    }
    /// 仅 Reference 的 typed/full 分派前统一执行。Core 先预扣 admission_work_units；
    /// 默认无额外限制，保留已登记 Adapter 的原 typed 规则，不授予新 producer。
    fn validate_persistent_action(
        &self,
        _asset: AssetId,
        _source: &dyn ProjectDomainWorkingState,
        _revision: u64,
        _request: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        Ok(())
    }

    /// 仅在合法 typed prepare 返回 None 后，或冷重放既有 DomainFull cause 时执行。
    /// Full 首片的领域范围不得缩窄已登记 typed producer；对应费用由 Full upper 预收。
    /// 默认复用通用准入，保持既有显式 Full opt-in Adapter 的验证合同。
    fn validate_full_action(
        &self,
        asset: AssetId,
        source: &dyn ProjectDomainWorkingState,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        self.validate_persistent_action(asset, source, revision, request)
    }

    /// 校验并规范编码本领域作者正文；同一语义输入的规范输出必须稳定且幂等。
    ///
    /// Project 在创建、目标导入候选及保存生成新版本和内容摘要前，使用实际规范输出
    /// 作为不可变 content 字节；本方法也用于验证历史图像的语义端点。规范编码不得
    /// 重分配持久身份、重排具有语义的数组/声明、改写文本或抹去领域要求保留的浮点
    /// 位及显式/缺省区别；不能用通用 JSON 清洗代替领域 codec。
    ///
    /// 调用方先校验外部来源的原 hash、身份、权限、预算和目标映射，再规范化目标
    /// 作者候选。原外部文件及图片、音频、字体、模型原件等二进制资源保持原字节；
    /// 本方法不执行存储写入、身份分配或发布，也不自行创建操作预算。
    ///
    /// 启用持久作者profile的Adapter成功返回时，Vec长度不得超过descriptor的
    /// max_body_bytes，capacity不得超过2 * max_body_bytes + 128（checked计算）。
    /// 当前锁定serde JSON Vec producer满足此增长界；Project在返回后精确检查，
    /// 违约候选不能进入RawBody、Saved baseline或发布。该合同约束支持的返回值，
    /// 不声称为任意native Adapter内部临时分配或错误路径提供allocator沙箱。
    fn canonical_image_bytes(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain has no canonical persistent image codec",
        ))
    }

    /// Strict, domain-owned decoder for a persistent delta from a closed project.
    /// Validates schema, owner and complete payload under the current domain contract.
    /// Unknown codecs fail closed by default.
    fn validate_persisted_delta(
        &self,
        _asset: AssetId,
        _schema: &str,
        _delta: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain has no registered persistent delta validator",
        ))
    }

    /// Stable codec key. Changing adapter configuration may disable/reinitialize typed work.
    fn working_state_schema(&self) -> Option<&str> {
        None
    }
    /// Pure applicability check before opening or validating an incremental body.
    /// False uses the existing full byte path, including its candidate source
    /// validation. This does not accept an action or waive any authorization.
    fn supports_incremental_action(&self, _request: &SemanticActionRequest) -> bool {
        true
    }
    /// Narrow applicability for a durable no-op proof. False preserves the
    /// existing byte path without an additional typed open or reducer call.
    fn supports_noop_action(&self, _request: &SemanticActionRequest) -> bool {
        false
    }
    /// Opt in to a full-byte no-op proof after the ordinary reducer and complete
    /// document/reference validation. Project additionally requires byte-for-byte
    /// equality, empty forward/reverse diffs, unchanged dependencies and domain,
    /// and complete relation validation. This never trusts empty Diff alone and
    /// does not open a typed body or bypass the original action validation.
    fn supports_byte_noop_action(&self, _request: &SemanticActionRequest) -> bool {
        false
    }
    fn open_working_state(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
    ) -> Result<Option<std::sync::Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        Ok(None)
    }
    /// 同次打开的不可变原字节；只允许共享所有权，不授予任何验证信用。
    /// 默认仍调用原借用入口，既有 Adapter 无需实现这个可选优化。
    fn open_working_state_shared(
        &self,
        asset: AssetId,
        bytes: std::sync::Arc<Vec<u8>>,
    ) -> Result<Option<std::sync::Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        self.open_working_state(asset, bytes.as_slice())
    }
    /// Opt in only for an action creating a new local domain object. Allocation
    /// happens on Project's cloned generator during prepare, before publication.
    fn requires_local_identity_allocation(&self, _request: &SemanticActionRequest) -> bool {
        false
    }
    /// Request only the authorized source images needed to project a query.
    /// This uses the same exact/current distinction as relation validation.
    fn query_source_requirements(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
        _descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainRelationCheck, ProjectCommandError> {
        Ok(crate::ProjectDomainRelationCheck::Complete)
    }

    /// A source change may require a new resource which is absent from the
    /// existing body. Resolve it under the same caller before invoking a reducer.
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        _request: &SemanticActionRequest,
        descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainRelationCheck, ProjectCommandError> {
        self.query_source_requirements(asset, bytes, descriptors)
    }

    /// Confirms that this exact typed root was validated under this adapter's
    /// rules and that document/relation reads need no external descriptors.
    /// A true result allows Project to return a borrowed immutable body.
    fn supports_independent_working_read(
        &self,
        _asset: AssetId,
        _root: &dyn ProjectDomainWorkingState,
    ) -> bool {
        false
    }

    /// An accepted, source-independent author root may serve canonical filtered
    /// rows directly. Only opt in when the complete document and query have no
    /// external-source requirements and this adapter's current rules accept the
    /// exact root. Reserve before projecting. None retains the byte path.
    /// A result contains the requested slice and the count BEFORE slicing.
    #[allow(clippy::too_many_arguments)]
    fn query_working_page(
        &self,
        _project: db::ProjectId,
        _asset: AssetId,
        _revision: u64,
        _root: &dyn ProjectDomainWorkingState,
        _query: &cell_semantics::SemanticQuery,
        _offset: usize,
        _limit: usize,
        _projection: Option<&crate::ProjectDomainProjection>,
        _budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<Option<(cell_semantics::SemanticSnapshot, usize)>, ProjectCommandError> {
        Ok(None)
    }

    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        _descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        self.query_snapshot_with_project(project, asset, bytes, revision)
    }

    /// Copy one complete current package image with exact per-source revision identities.
    fn prepare_package_document_with_identities(
        &self,
        _source: AssetId,
        _bytes: &[u8],
        _context: &crate::ImportDocumentContext<'_>,
        _identities: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain does not implement current exact-identity package copying",
        ))
    }
    /// Portable bodies and their source closure are verified from the same sealed
    /// package. Destination catalog images never replace a source exact pin.
    fn prepare_package_document_with_sources(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &crate::ImportDocumentContext<'_>,
        identities: &ProjectDocumentIdentityMap,
        _sources: &crate::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.prepare_package_document_with_identities(source, bytes, context, identities)
    }
    /// A document owned by this domain accompanies any referenced resource during packaging.
    /// Used for typed ownership records that preserve a resource's associated outputs.
    fn packages_with_referenced_assets(&self, _target_kind: &AssetKind) -> bool {
        false
    }

    /// Resolve import-local binding slots into author-format references. No storage writes.
    fn prepare_import_document(
        &self,
        _bytes: &[u8],
        _context: &crate::ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain does not support candidate graph import",
        ))
    }
    /// Validate a resolved v2 asset image and its complete auxiliary role manifest.
    /// The v2 importer independently verifies all supplied role bytes and references.
    fn validate_resolved_import_manifest(
        &self,
        _kind: &AssetKind,
        canonical_document: &[u8],
        _blobs: &[db::BlobReference],
    ) -> Result<(), ProjectCommandError> {
        self.validate_document(canonical_document)
    }

    /// Independent allocation contract; default false keeps the original full charge.
    /// The query itself must be allocation-free and stable for this adapter instance.
    /// With empty context.blobs and context.bindings, a successful begin call must
    /// return None without allocating a heap buffer, validator or working root,
    /// staging document data, retaining borrowed inputs/owned clones, or
    /// initializing per-call/global caches.
    /// This does not cover prepare_environment, which keeps its own actual charges.
    /// It grants no credit from the Saved-image reuse contracts and skips no validation.
    /// Core still calls begin, pays the original Work and fixed auxiliary costs, and
    /// holds the original document Stage and Resident reservations outside the
    /// callback throughout preparation and begin. Only a fresh successful None
    /// with the opt-in still present leaves those reservations unconsumed. Errors
    /// or unexpected Some retain the full charge; Some still finishes and is then
    /// rejected. Nonempty auxiliary data is unchanged.
    fn supports_allocation_free_empty_import_blob_validation(&self) -> bool {
        false
    }

    /// Begin optional cross-block validation for one canonical candidate or saved image.
    /// Each image gets independent state, including saved-current reuse. Returning
    /// None preserves the existing per-block validation contract below.
    fn begin_import_blob_validation(
        &self,
        _kind: &AssetKind,
        _canonical_document: &[u8],
        _context: &crate::ImportDocumentContext<'_>,
    ) -> Result<Option<Box<dyn ProjectImportBlobValidator>>, ProjectCommandError> {
        Ok(None)
    }

    /// Validate one already hash-verified data block against its canonical descriptor.
    /// Called for every role, even when the same bytes are shared by several candidates.
    fn validate_import_blob(
        &self,
        _kind: &AssetKind,
        _document: &[u8],
        _role: &str,
        _bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain does not support imported data blocks",
        ))
    }

    fn operation_schema(&self) -> Result<crate::ProjectDomainSchema, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain discovery is not implemented",
        ))
    }

    /// Current discovery always receives the actual owning project identity.
    fn query_snapshot_with_project(
        &self,
        _project: db::ProjectId,
        _asset: AssetId,
        _bytes: &[u8],
        _revision: u64,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain does not implement current project-scoped discovery",
        ))
    }
    fn referenced_assets(
        &self,
        _bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(Default::default())
    }
    /// Opt in to bounded cross-resource validation of saved and author documents.
    /// Existing domains retain their single-document contract until explicitly enabled.
    fn validates_relations(&self) -> bool {
        false
    }
    /// Narrow relation roots for an adapter owning several asset kinds. The
    /// adapter-wide flag remains the opt-in; existing adapters keep its scope.
    fn validates_relations_for_kind(&self, _kind: &AssetKind) -> bool {
        self.validates_relations()
    }
    /// Check domain-owned identities using verified saved descriptors. Return only
    /// the missing reads; repeating an entirely satisfied request is a protocol error.
    /// Project owns I/O, authorization, budgets, and publication of the evidence.
    fn validate_relations(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
        _descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainRelationCheck, ProjectCommandError> {
        Ok(crate::ProjectDomainRelationCheck::Complete)
    }

    /// Stable semantic namespace for this domain adapter.
    fn domain(&self) -> SemanticName;
    /// Optional allocation-free view of this adapter's current complete domain.
    /// Some must equal domain().as_str() for the same current adapter state; it
    /// is an identity accessor, not a cached hint or a persistence declaration.
    /// Every call, including the first, must allocate nothing and must not
    /// initialize caches or have side effects required by subsequent calls.
    /// The caller may compare this borrow without constructing an owned name.
    /// None retains the existing owned-domain path and its allocation charge.
    fn borrowed_domain(&self) -> Option<&str> {
        None
    }
    fn supports(&self, kind: &AssetKind) -> bool;
    /// 确定性初始正文与其canonical编码的保守上界；默认不准入普通reference创建。
    /// 两次受控输出均须len<=bound、capacity<=2*bound+128，且只由AssetId决定身份。
    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        None
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError>;
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError>;
    /// The same author reducer with trusted authorized source images. Shared
    /// source declarations must never be read from a frontend or signature cache.
    fn apply_action_with_sources(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        _descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.apply_action(asset, bytes, revision, request)
    }
    /// Existing reducers keep their source-aware behavior. Domains allocating
    /// new local identities may bind their birth to this Project-owned commit
    /// revision, rather than to a rollbackable author revision.
    fn apply_action_with_context(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &crate::ProjectDomainDescriptors,
        _context: &ProjectDomainActionContext<'_>,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.apply_action_with_sources(asset, bytes, revision, request, descriptors)
    }
    /// A pure candidate callback for an atomic author-resource extraction. The
    /// Project allocator and sealed command own publication and history.
    fn prepare_extraction(
        &self,
        _context: &crate::ProjectDomainExtractionContext,
        _input: crate::ProjectDomainExtractionInput<'_>,
        _descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainExtraction, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain does not support author-resource extraction",
        ))
    }

    /// reference复制回调的受控输出上界；默认None不准入该新路径，legacy合同不变。
    /// 返回Vec须len<=bound、capacity<=2*bound+128；调用方在回调前按原预算收费。
    /// 已验证输入正文的规范化输出上界；不授予create/copy或任何作者操作。
    fn canonical_document_size_upper_bound(
        &self,
        _source: &[u8],
        _budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<Option<usize>, ProjectCommandError> {
        Ok(None)
    }

    fn duplicate_document_size_upper_bound(&self, _input_len: usize) -> Option<usize> {
        None
    }

    /// Copies a document with the complete asset and exact-version map.
    /// Asset and exact revision identities are supplied together.
    fn duplicate_document_with_identities(
        &self,
        _source: AssetId,
        _destination: AssetId,
        _bytes: &[u8],
        _identities: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain does not implement current exact-identity document copying",
        ))
    }
    /// Exact saved/confirmed author dependencies resolved with this copy's
    /// principal and source image. This cache is evidence, never a writer.
    fn duplicate_document_with_sources(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &ProjectDocumentIdentityMap,
        _sources: &crate::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.duplicate_document_with_identities(source, destination, bytes, identities)
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError>;
    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.validate_document(bytes)
    }
    /// A publication path that creates only the primary `content` role.
    /// Domains with auxiliary data must reject descriptions requiring absent blocks.
    fn validate_content_only_commit(
        &self,
        _kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        self.validate_commit(bytes)
    }
    /// Whether single-role `content` replacement may preserve existing auxiliary
    /// blobs from the current revision and validate the resulting full manifest
    /// via `validate_resolved_import_manifest`. Default false keeps strict
    /// content-only commit enforcement.
    fn supports_preserved_blob_commit(&self, _kind: &AssetKind) -> bool {
        false
    }
}

#[cfg(test)]
mod action_context_tests {
    use super::*;
    use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn publication_context_keeps_project_identity_and_checks_overflow() {
        let project = SequenceIdGenerator::new(70801).generate();
        let asset = SequenceIdGenerator::new(70804).generate();
        let context = ProjectDomainActionContext::new(
            project,
            asset,
            &AssetKind::Material,
            crate::ProjectRevision::new(17),
        )
        .unwrap();
        assert_eq!(context.project(), project);
        assert_eq!(context.asset(), asset);
        assert_eq!(context.asset_kind(), &AssetKind::Material);
        assert_eq!(context.base_revision().value(), 17);
        assert_eq!(context.commit_revision().value(), 18);
        assert_eq!(context.allocated_identity(), None);
        let identity = SequenceIdGenerator::new(70803).next_raw();
        assert_eq!(
            context
                .with_allocated_identity(identity)
                .allocated_identity(),
            Some(identity)
        );
        assert!(
            ProjectDomainActionContext::new(
                project,
                asset,
                &AssetKind::Material,
                crate::ProjectRevision::new(u64::MAX)
            )
            .is_err()
        );
    }

    struct SourceAwareAdapter;
    impl ProjectDomainAdapter for SourceAwareAdapter {
        fn domain(&self) -> SemanticName {
            "test.source".parse().unwrap()
        }
        fn supports(&self, _: &AssetKind) -> bool {
            true
        }
        fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
            unreachable!()
        }
        fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
            unreachable!()
        }
        fn apply_action(
            &self,
            _: AssetId,
            _: &[u8],
            _: u64,
            _: &SemanticActionRequest,
        ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
            panic!("context default must preserve source-aware dispatch")
        }
        fn apply_action_with_sources(
            &self,
            _: AssetId,
            bytes: &[u8],
            revision: u64,
            _: &SemanticActionRequest,
            _: &crate::ProjectDomainDescriptors,
        ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
            assert_eq!(bytes, b"authorized source");
            assert_eq!(revision, 3);
            Ok(ProjectDomainApplyResult {
                bytes: bytes.into(),
                diff: Default::default(),
                reverse_diff: Default::default(),
            })
        }
    }
    #[test]
    fn default_context_callback_preserves_existing_source_aware_reducer() {
        let mut ids = SequenceIdGenerator::new(70802);
        let project = ids.generate();
        let asset: AssetId = ids.generate();
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: cell_semantics::SemanticRef::document_path(
                "test.document".parse().unwrap(),
                asset.into_raw(),
                cell_semantics::SemanticPath::new("root").unwrap(),
            ),
            operation: "test.edit".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: Some(3),
            dry_run: false,
        };
        let result = SourceAwareAdapter
            .apply_action_with_context(
                asset,
                b"authorized source",
                3,
                &request,
                &Default::default(),
                &ProjectDomainActionContext::new(
                    project,
                    asset,
                    &AssetKind::Material,
                    crate::ProjectRevision::new(17),
                )
                .unwrap(),
            )
            .unwrap();
        assert_eq!(result.bytes, b"authorized source");
    }
}

/// Open byte-backed bodies before replaying typed recovery operations. Shared by
/// formal recovery; the operation's
/// exact old-value reducer remains ProjectResourceOperation/WorkingState.
pub(crate) fn initialize_recovery_working_states(
    state: &mut crate::ProjectResourceState,
    adapters: &[std::sync::Arc<dyn ProjectDomainAdapter>],
    operations: &[crate::ProjectResourceOperation],
) -> Result<(), crate::session_recovery::RecoveryLogError> {
    use crate::session_recovery::RecoveryLogError as Error;
    for operation in operations {
        if let crate::ProjectResourceOperation::ApplyDomainDelta { asset, schema, .. } = operation {
            let kind = &state
                .catalog
                .assets
                .get(asset)
                .ok_or(Error::Precondition)?
                .kind;
            let adapter = adapters
                .iter()
                .find(|adapter| adapter.supports(kind))
                .ok_or(Error::Validation)?;
            if adapter.working_state_schema() != Some(schema.as_str()) {
                return Err(Error::Validation);
            }
            let copy = state
                .working_copies
                .get_mut(asset)
                .ok_or(Error::Precondition)?;
            if copy
                .bytes
                .working_state()
                .is_none_or(|body| body.schema() != schema)
            {
                let bytes = copy
                    .bytes
                    .materialize(64 * 1024 * 1024)
                    .map_err(|_| Error::Budget)?
                    .to_vec();
                let body = adapter
                    .open_working_state(*asset, &bytes)
                    .map_err(|_| Error::Validation)?
                    .ok_or(Error::Validation)?;
                copy.bytes = crate::ProjectDocumentBytes::with_baseline(body, bytes);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod prepare_context_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    struct Legacy;
    impl ProjectDomainWorkingState for Legacy {
        fn schema(&self) -> &str {
            "qa.prepare-context"
        }
        fn encoded_size_upper_bound(&self) -> usize {
            1
        }
        fn prepare_action(
            &self,
            _: AssetId,
            revision: u64,
            _: &SemanticActionRequest,
        ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
            Ok(Some(ProjectDomainDeltaResult {
                delta: revision.into(),
                diff: Default::default(),
                reverse_diff: Default::default(),
            }))
        }
        fn transition(
            &self,
            _: &serde_json::Value,
            _: bool,
        ) -> Result<std::sync::Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
            unreachable!("prepare-context fixture")
        }
        fn encode(&self) -> Vec<u8> {
            panic!("context must not encode")
        }
        fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
            &[]
        }
    }

    #[test]
    fn prepare_context_preserves_original_identity_without_advancing_cursor() {
        let mut ids = SequenceIdGenerator::new(0x3dc902);
        let project = ids.generate();
        let asset = ids.generate();
        let command = ids.generate();
        let source = crate::ProjectEditCursor {
            session: ids.generate(),
            seq: u64::MAX,
        };
        let context = ProjectDomainPrepareContext::new(project, asset, command, source);
        assert_eq!(context.project(), project);
        assert_eq!(context.asset(), asset);
        assert_eq!(context.command_id(), command);
        assert_eq!(context.source_cursor(), source);
        let other = ProjectDomainPrepareContext::new(project, asset, ids.generate(), source);
        assert_ne!(context, other);
    }

    #[test]
    fn default_prepare_context_delegates_legacy_behavior_for_some_and_none() {
        let mut ids = SequenceIdGenerator::new(0x3dc903);
        let asset: AssetId = ids.generate();
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: cell_semantics::SemanticRef::persistent(
                "qa.context".parse().unwrap(),
                *asset.as_raw(),
            ),
            operation: "qa.context".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: Some(7),
            dry_run: false,
        };
        let context = ProjectDomainPrepareContext::new(
            ids.generate(),
            asset,
            ids.generate(),
            crate::ProjectEditCursor {
                session: ids.generate(),
                seq: u64::MAX,
            },
        );
        for source in [None, Some(&context)] {
            let prepared = Legacy
                .prepare_action_with_context(asset, 7, &request, source)
                .unwrap()
                .unwrap();
            assert_eq!(prepared.delta, serde_json::Value::from(7u64));
            assert!(prepared.diff.changes.is_empty());
            assert!(prepared.reverse_diff.changes.is_empty());
        }
    }
}
