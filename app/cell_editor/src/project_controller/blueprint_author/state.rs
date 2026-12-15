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
    pub(crate) spatial_local_choices: Vec<super::author_graph::SpatialLocalChoice>,
    pub dirty: bool,
    #[cfg(feature = "memory-authoring-test")]
    pub edit_cursor: Option<cell_project::ProjectEditCursor>,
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
    #[cfg(feature = "memory-authoring-test")]
    pub(super) declaration_projection: Option<Arc<BlueprintAuthorSnapshot>>,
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
    #[cfg(feature = "memory-authoring-test")]
    pub(super) root_lease: Option<cell_project::ProjectAuthorRootLease>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) geometry_receipt: Option<blueprint_editor_frontend::geometry_receipt::BlueprintGeometryReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) content_receipt: Option<blueprint_editor_frontend::content_receipt::BlueprintContentReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) declaration_semantics_current: bool,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) declaration_semantics_invalidated:
        Option<(ProjectId, AssetId, cell_project::ProjectEditSessionId)>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) full_declaration_read: bool,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) slice_declaration_semantics: Option<(std::sync::Weak<BlueprintAuthorSnapshot>, bool)>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) receipt_delivery: Option<BlueprintPendingReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) history_receipt_delivery: Option<HistoryPendingReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) pending_local_projection: Option<BlueprintPendingLocalProjection>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) accepted_presentation: Option<BlueprintAcceptedPresentation>,
    #[cfg(test)]
    pub(super) fail_next_submission_delivery: bool,
    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) session_edits: bool,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) spatial_pending: Option<cell_project::ProjectCommandId>,
}
/// Single-slot confirmed Blueprint edit waiting for a disposable read to drain.
#[derive(Clone)]
pub(super) struct QueuedBlueprintEdit {
    pub(super) action: BlueprintEditAction,
    pub(super) request_id: cell_semantics::SemanticRequestId,
}

/// One original accepted command's display continuity across the existing reader.
/// This holds no body, work queue or author baseline for a subsequent write.
#[cfg(feature = "memory-authoring-test")]
#[derive(Clone)]
pub(super) struct BlueprintAcceptedPresentation {
    pub(super) command: cell_project::ProjectCommandId,
    pub(super) request: cell_semantics::SemanticRequestId,
    pub(super) before: BlueprintEditContext,
    pub(super) from: cell_project::ProjectEditCursor,
    pub(super) to: cell_project::ProjectEditCursor,
    pub(super) session: ProjectSessionHandle,
    pub(super) binding: u64,
    pub(super) view: u64,
    pub(super) source: std::sync::Weak<BlueprintEditor>,
    pub(super) lease: cell_project::ProjectAuthorRootLease,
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
#[cfg(feature = "memory-authoring-test")]
pub(super) struct BlueprintPendingReceipt {
    pub(super) source: std::sync::Weak<BlueprintEditor>,
    pub(super) key: (ProjectId, AssetId, u64, Option<GraphTarget>),
    pub(super) session: ProjectSessionHandle,
    pub(super) generation: u64,
    pub(super) label: String,
    pub(super) receipt: cell_project::ProjectSessionEditReceipt,
    pub(super) bytes: Vec<u8>,
    pub(super) offset: usize,
    pub(super) due: web_time::Instant,
    pub(super) retries: u8,
}
#[cfg(feature = "memory-authoring-test")]
pub(super) struct BlueprintPendingLocalProjection {
    pub(super) key: (ProjectId, AssetId, u64, Option<GraphTarget>),
    pub(super) session: ProjectSessionHandle,
    pub(super) binding_generation: u64,
    pub(super) view_generation: u64,
    pub(super) accepted: cell_project::ProjectSessionEditResult,
    pub(super) label: String,
    pub(super) attempts: u8,
    pub(super) due: web_time::Instant,
}

#[cfg(feature = "memory-authoring-test")]
pub(super) struct HistoryPendingReceipt {
    pub(super) project: ProjectId,
    pub(super) session: ProjectSessionHandle,
    pub(super) label: String,
    pub(super) receipt: cell_project::ProjectSessionEditReceipt,
    pub(super) scene_selection: Option<SceneRequestKey>,
    pub(super) effects: CommandCompletionEffects,
    pub(super) bytes: Vec<u8>,
    pub(super) offset: usize,
    pub(super) due: web_time::Instant,
    pub(super) retries: u8,
    pub(super) view: Option<(AssetId, EditorKind)>,
    pub(super) graph: Option<GraphTarget>,
}

#[cfg(feature = "memory-authoring-test")]
pub(in crate::project_controller) fn read_accepted_result_page(
    session: &dyn ProjectSessionPort,
    receipt: &cell_project::ProjectSessionEditReceipt,
    bytes: &mut Vec<u8>,
    offset: &mut usize,
) -> Result<Option<cell_project::ProjectSessionEditResult>, ProjectSessionPortError> {
    let fail = |message| blueprint_failure(ProjectSessionErrorCode::InvalidRequest, message);
    let cell_project::ProjectSessionChangeDelivery::Reference { reference } = &receipt.changes
    else {
        return Err(fail("accepted delivery has no exact result reference"));
    };
    if *offset != bytes.len() || *offset > reference.result_bytes {
        return Err(fail("accepted result assembly exceeds its source extent"));
    }
    let page = session.session_edit_result_byte_page(reference, *offset, 64 * 1024, 128 * 1024)?;
    if page.reference != *reference
        || page.offset != *offset
        || page.next_offset != offset.saturating_add(page.bytes.len())
        || page.next_offset > reference.result_bytes
        || page.complete != (page.next_offset == reference.result_bytes)
        || (!page.complete && page.next_offset <= *offset)
    {
        return Err(fail("accepted result page has an invalid range or source"));
    }
    *offset = page.next_offset;
    bytes.extend(page.bytes);
    if page.complete {
        receipt
            .clone()
            .with_complete_result_bytes(bytes)
            .map(Some)
            .map_err(|error| {
                ProjectSessionPortError::from_command(
                    "accepted result projection",
                    error.code,
                    error.message,
                )
            })
    } else {
        Ok(None)
    }
}
pub(in crate::project_controller) enum BlueprintTaskEvent {
    #[cfg(feature = "memory-authoring-test")]
    HistoryReceipt {
        project: ProjectId,
        session: ProjectSessionHandle,
        label: String,
        result: Result<cell_project::ProjectSessionEditReceipt, ProjectSessionPortError>,
        scene_selection: Option<SceneRequestKey>,
        effects: CommandCompletionEffects,
    },
    #[cfg(feature = "memory-authoring-test")]
    GraphSliceLoaded {
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        session: ProjectSessionHandle,
        lease: cell_project::ProjectAuthorRootLease,
        snapshot: Arc<BlueprintAuthorSnapshot>,
        declaration_semantics_current: bool,
    },
    #[cfg(feature = "memory-authoring-test")]
    SessionReceipt {
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        session: ProjectSessionHandle,
        generation: u64,
        label: String,
        result: Result<cell_project::ProjectSessionEditReceipt, ProjectSessionPortError>,
        submission: Option<BlueprintSubmissionReceipt>,
    },
    #[cfg(feature = "memory-authoring-test")]
    SpatialReady(SpatialReadyCompletion),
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
    #[cfg(feature = "memory-authoring-test")]
    SessionEdited {
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        session: ProjectSessionHandle,
        generation: u64,
        label: String,
        result: Result<cell_project::ProjectSessionEditResult, ProjectSessionPortError>,
        delivery: Option<Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError>>,
        incremental: bool,
        submission: Option<BlueprintSubmissionReceipt>,
    },
    #[cfg(feature = "memory-authoring-test")]
    SessionSaved {
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        session: ProjectSessionHandle,
        label: String,
        result: Result<cell_project::ProjectSessionSaveResult, ProjectSessionPortError>,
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

#[cfg(feature = "memory-authoring-test")]
#[derive(Clone)]
pub(in crate::project_controller) struct SpatialReadySource {
    pub(super) session: ProjectSessionHandle,
    pub(super) binding_generation: u64,
    pub(super) view_generation: u64,
    pub(super) view_guard: Arc<AtomicU64>,
    pub(super) project: ProjectId,
    pub(super) asset: AssetId,
    pub(super) kind: EditorKind,
    pub(super) graph: Option<GraphTarget>,
    pub(super) published: ProjectRevision,
    pub(super) cursor: cell_project::ProjectEditCursor,
    pub(super) command_id: cell_project::ProjectCommandId,
    pub(super) document_revision: Option<u64>,
    pub(super) initialize_empty: bool,
}

#[cfg(feature = "memory-authoring-test")]
pub(in crate::project_controller) struct SpatialReadyCompletion {
    pub(super) source: SpatialReadySource,
    pub(super) result: Result<cell_project::ProjectSessionEditResult, ProjectSessionPortError>,
    pub(super) delivery: Option<Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError>>,
}

#[cfg(feature = "memory-authoring-test")]
impl SpatialReadySource {
    pub(super) fn key(&self) -> (ProjectId, AssetId, u64, Option<GraphTarget>) {
        (self.project, self.asset, self.published.value(), self.graph)
    }

    pub(super) fn host_event(&self) -> &'static str {
        match self.kind {
            EditorKind::Prefab => "prefab.ready",
            EditorKind::Effect => "effect.ready",
            _ => "scene.ready",
        }
    }

    pub(super) fn validate_before_apply(&self) -> Result<(), ProjectSessionPortError> {
        if self.view_guard.load(Ordering::Acquire) != self.view_generation {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::Cancelled,
                "Spatial author view retired before acceptance",
            ));
        }
        let current = self.session.current_explorer_snapshot()?;
        if self.session.manifest().project_id != self.project
            || current.project_id != self.project
            || current.generation != self.published.value()
            || self.session.author_cursor()? != Some(self.cursor)
        {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::RevisionConflict,
                "Spatial author source changed before acceptance",
            ));
        }
        Ok(())
    }
}

#[cfg(feature = "memory-authoring-test")]
pub(super) async fn prepare_spatial_ready_completion(
    mut source: SpatialReadySource,
) -> SpatialReadyCompletion {
    #[cfg(target_arch = "wasm32")]
    yield_blueprint_feedback_frame().await;
    let result = async {
        let read_context = OperationContext::default();
        crate::run_input::read_with_backoff(&read_context, || async {
            source.validate_before_apply()
        })
        .await?;
        let owner_request = ProjectAuthorDocumentRequest {
            project: source.project,
            asset: source.asset,
            expected_project_revision: source.published,
            max_bytes: 32 * 1024 * 1024,
        };
        let owner = crate::run_input::read_with_backoff(&read_context, || {
            source
                .session
                .read_author_document(owner_request.clone(), read_context.clone())
        })
        .await?;
        crate::run_input::read_with_backoff(&read_context, || async {
            source.validate_before_apply()
        })
        .await?;
        if owner.project != source.project
            || owner.asset != source.asset
            || owner.project_revision != source.published
        {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::InvalidTarget,
                "Spatial owner read does not match the frozen source",
            ));
        }
        source.document_revision = Some(owner.document.revision);
        let command = if source.initialize_empty {
            if !super::author_graph::decode_owner_graph(
                &owner.document.domain,
                &owner.document.bytes,
                None,
            )
            .is_err_and(|error| super::author_graph::is_missing_owner_attachment(&error))
            {
                return Err(blueprint_failure(
                    ProjectSessionErrorCode::RevisionConflict,
                    "所属资源的行为附件已变化",
                ));
            }
            initialize_owner_graph_command(source.asset, owner.document.revision)
        } else {
            ProjectCommand::ApplySemanticAction {
                asset: source.asset,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: blueprint_editor::behavior::behavior_owner_ref(source.asset.into_raw()),
                    operation: blueprint_name("behavior.event_handler_ensure"),
                    arguments: BTreeMap::from([(
                        blueprint_name("behavior.host_event"),
                        SemanticValue::Text(source.host_event().into()),
                    )]),
                    expected_revision: source.document_revision,
                    dry_run: false,
                },
            }
        };
        let prepared = source
            .session
            .prepare_session_edit(
                source.command_id,
                command,
                if source.initialize_empty {
                    "创建所属资源蓝图".into()
                } else {
                    "Create owned spatial ready logic".into()
                },
                source.published,
                source.cursor,
            )
            .await?;
        source.validate_before_apply()?;
        // Consume this exact review once; no durable fallback or replan.
        source.session.apply_prepared_session_edit(prepared).await
    }
    .await;
    let delivery = match &result {
        Ok(accepted)
            if accepted.status == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
        {
            Some(spatial_ready_delivery(&source, accepted.to).await)
        }
        _ => None,
    };
    SpatialReadyCompletion {
        source,
        result,
        delivery,
    }
}

#[cfg(feature = "memory-authoring-test")]
pub(super) async fn spatial_ready_delivery(
    source: &SpatialReadySource,
    cursor: cell_project::ProjectEditCursor,
) -> Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError> {
    let first = read_blueprint_session_snapshot(
        source.session.as_ref(),
        (source.project, source.asset, source.published.value(), None),
        Some(cursor),
        true,
    )
    .await?;
    if source.initialize_empty {
        return Ok(first);
    }
    let definition = first.author_definition.as_ref().ok_or_else(|| {
        blueprint_failure(
            ProjectSessionErrorCode::InvalidTarget,
            "Accepted spatial owner has no inline definition",
        )
    })?;
    let handler = definition
        .handlers
        .iter()
        .find(|handler| handler.host_event == source.host_event() && handler.target.is_none())
        .ok_or_else(|| {
            blueprint_failure(
                ProjectSessionErrorCode::InvalidTarget,
                "Accepted spatial owner has no matching ready handler",
            )
        })?;
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: handler.graph,
    };
    if first.graph == graph {
        return Ok(first);
    }
    read_blueprint_session_snapshot(
        source.session.as_ref(),
        (
            source.project,
            source.asset,
            source.published.value(),
            Some(graph),
        ),
        Some(cursor),
        false,
    )
    .await
}
