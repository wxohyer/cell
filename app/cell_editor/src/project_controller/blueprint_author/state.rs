//! 蓝图编辑控制器状态、快照结构、任务事件与空间就绪源定义。

use super::*;

pub(super) fn definite_blueprint_rejection(code: ProjectSessionErrorCode) -> bool {
    matches!(
        code,
        ProjectSessionErrorCode::InvalidRequest
            | ProjectSessionErrorCode::InvalidTarget
            | ProjectSessionErrorCode::RevisionConflict
            | ProjectSessionErrorCode::PermissionDenied
            | ProjectSessionErrorCode::ReadOnly
            | ProjectSessionErrorCode::Unsupported
            | ProjectSessionErrorCode::BudgetExceeded
    )
}
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

#[cfg(target_arch = "wasm32")]
pub(super) async fn yield_blueprint_feedback_frame() {
    // spawn_local begins in a microtask, before the browser can present the
    // Inspector/drag draft. Start heavy Project work in the task following a
    // rendered frame so the first feedback frame is independent of storage IO.
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let Some(window) = web_sys::window() else {
            let _ = reject.call1(&wasm_bindgen::JsValue::UNDEFINED, &"missing window".into());
            return;
        };
        // Background tabs may throttle animation frames indefinitely; the
        // timeout keeps a confirmed edit from waiting for tab visibility.
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 100);
        let callback_window = window.clone();
        let fallback_resolve = resolve.clone();
        let callback = wasm_bindgen::closure::Closure::once_into_js(move |_: f64| {
            if callback_window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0)
                .is_err()
            {
                let _ = fallback_resolve.call0(&wasm_bindgen::JsValue::UNDEFINED);
            }
        });
        if window
            .request_animation_frame(callback.unchecked_ref())
            .is_err()
        {
            let _ = reject.call1(&wasm_bindgen::JsValue::UNDEFINED, &"frame failed".into());
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

#[derive(Clone)]
pub struct BlueprintAuthorSnapshot {
    pub project: ProjectId,
    pub asset: AssetId,
    pub graph: GraphTarget,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
    pub document: Arc<BlueprintEditor>,
    /// Declaration projection. Geometry-only receipts retain this immutable
    /// component; current graph presentation is always read from `document`.
    /// Full document/export/compile reads use the Project source, not this cache.
    pub author_definition: Option<Arc<blueprint_editor::BlueprintDefinition>>,
    pub(crate) library_bindings: Option<blueprint_editor::inspector_schema::LibraryBindingContext>,
    pub(crate) attachment_slot: Option<blueprint_editor::BehaviorSlotId>,
    pub(crate) effect_targets: Arc<super::author_graph::EffectTargets>,
    pub(crate) spatial_local_choices: Vec<super::author_graph::SpatialLocalChoice>,
    pub dirty: bool,
}
/// Optional author cursor is part of a source lease on memory author sessions.
/// Platforms without that feature retain the published ProjectRevision guard.
pub(crate) fn behavior_source_edit_cursor(
    session: &dyn ProjectSessionPort,
) -> Option<cell_project::ProjectEditCursor> {
    session.author_cursor().ok().flatten()
}
/// Exact lease for a host attachment even when it has no editable inline graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BehaviorSourceContext {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
    pub target: cell_semantics::SemanticRef,
    pub attachment_target: Option<cell_semantics::SemanticRef>,
    pub edit_cursor: Option<cell_project::ProjectEditCursor>,
}
#[derive(Default)]
pub(in crate::project_controller) struct BlueprintControllerState {
    pub(super) snapshot: Option<Arc<BlueprintAuthorSnapshot>>,
    // Qualified declarations survive view-only graph navigation. Their old
    // graph body is never installed for a different graph; that graph is read
    // independently from the exact current root lease.
    pub(super) graph_targets: BTreeMap<(ProjectId, AssetId), GraphTarget>,
    pub(super) initialize_owner_graph: Option<(ProjectId, AssetId)>,
    pub(super) owner_graph_requested: std::collections::BTreeSet<(ProjectId, AssetId)>,
    pub(super) selected: Option<NodeId>,
    pub(super) selected_nodes: Vec<NodeId>,
    pub(super) created_selection: Option<(BlueprintEditContext, Vec<NodeId>)>,
    pub(super) attempted: Option<(ProjectId, AssetId, u64, Option<GraphTarget>)>,
    pub(super) read_lease: Option<(u64, Option<cell_project::ProjectEditCursor>)>,
    pub(super) read_retries: u8,
    pub(super) read_retry_requested: bool,
    pub(super) snapshot_qualification: Option<BlueprintSnapshotQualification>,
    pub(super) error: Option<String>,
    pub(super) generation: Arc<AtomicU64>,
    pub(super) pending_edit: bool,
    pub(super) queued_edit: Option<QueuedBlueprintEdit>,
    // 一个作者槽位的展示租约；迟到错误不得借当前图重建来源。
    pub(super) feedback_submission: Option<(
        cell_semantics::SemanticRequestId,
        BlueprintEditContext,
        u64,
        u64,
    )>,
    pub(super) applied_receipt: Option<crate::blueprint_actions::BlueprintAppliedReceipt>,
    pub(super) structure_revision: u64,
    pub(super) preserve_structure_revision_once: bool,
}

impl ProjectController {
    /// 仅在蓝图文档/节点结构或标题变化时递增；纯几何移动不递增此版本号。
    pub(crate) fn blueprint_structure_revision(&self) -> u64 {
        self.authoring.blueprint_author.structure_revision
    }
}
/// Single-slot confirmed Blueprint edit waiting for a disposable read to drain.
#[derive(Clone)]
pub(super) struct QueuedBlueprintEdit {
    pub(super) action: BlueprintEditAction,
    pub(super) request_id: cell_semantics::SemanticRequestId,
}

/// A decoded display candidate awaiting only its original closing read proofs.
/// `attempts` shares the reader's initial-plus-three frontier; it is not a new
/// author cursor, body cache, or independent retry budget.
pub(super) struct BlueprintSnapshotQualification {
    pub(super) key: (ProjectId, AssetId, u64, Option<GraphTarget>),
    pub(super) snapshot: Arc<BlueprintAuthorSnapshot>,
    pub(super) cursor: Option<cell_project::ProjectEditCursor>,
    pub(super) session: ProjectSessionHandle,
    pub(super) binding_generation: u64,
    pub(super) view_generation: u64,
    pub(super) attempts: u8,
    pub(super) due: web_time::Instant,
}
pub(super) const MAX_BLUEPRINT_READ_ATTEMPTS: u8 = 4;


pub(in crate::project_controller) enum BlueprintTaskEvent {
    DocumentSpatialReady {
        source: spatial_ready::DocumentSpatialSource,
        result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
    },
    Loaded {
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        session: Option<ProjectSessionHandle>,
        cursor: Option<cell_project::ProjectEditCursor>,
        result: Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError>,
    },
    Edited {
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        generation: u64,
        label: String,
        result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
        delivery: Option<Box<Result<BlueprintEditDelivery, ProjectSessionPortError>>>,
        submission: Option<BlueprintSubmissionReceipt>,
    },
}

pub(super) fn initialize_owner_graph_command(asset: AssetId, revision: u64) -> ProjectCommand {
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
            operation: blueprint_name("behavior.ensure"),
            arguments: BTreeMap::new(),
            expected_revision: Some(revision),
            dry_run: false,
        },
    }
}





