//! Blueprint authoring uses ProjectSession transactions; the controller owns transient selection only.
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditContext, BlueprintEditKind};
use blueprint_editor::author_commands::blueprint_ref;
use blueprint_editor::{BlueprintEditor, BlueprintProjectAdapter, GraphTarget, NodeId};
use cell_id::IdGeneratorExt;
use cell_project::{ProjectAuthorDocumentRequest, ProjectRevision};
use cell_semantics::{SemanticActionRequest, SemanticChange, SemanticName, SemanticValue};
use std::collections::BTreeMap;

fn definite_blueprint_rejection(code: ProjectSessionErrorCode) -> bool {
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
async fn yield_blueprint_feedback_frame() {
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
pub(super) struct BlueprintControllerState {
    snapshot: Option<Arc<BlueprintAuthorSnapshot>>,
    graph_targets: BTreeMap<(ProjectId, AssetId), GraphTarget>,
    owner_graph_requested: std::collections::BTreeSet<(ProjectId, AssetId)>,
    selected: Option<NodeId>,
    selected_nodes: Vec<NodeId>,
    created_selection: Option<(BlueprintEditContext, Vec<NodeId>)>,
    attempted: Option<(ProjectId, AssetId, u64, Option<GraphTarget>)>,
    read_lease: Option<(u64, Option<cell_project::ProjectEditCursor>)>,
    read_retries: u8,
    read_retry_requested: bool,
    snapshot_qualification: Option<BlueprintSnapshotQualification>,
    error: Option<String>,
    generation: Arc<AtomicU64>,
    pending_edit: bool,
    applied_receipt: Option<crate::blueprint_actions::BlueprintAppliedReceipt>,
    #[cfg(test)]
    fail_next_submission_delivery: bool,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) session_edits: bool,
    #[cfg(feature = "memory-authoring-test")]
    spatial_pending: Option<cell_project::ProjectCommandId>,
}
/// A decoded display candidate awaiting only its original closing read proofs.
/// `attempts` shares the reader's initial-plus-three frontier; it is not a new
/// author cursor, body cache, or independent retry budget.
struct BlueprintSnapshotQualification {
    key: (ProjectId, AssetId, u64, Option<GraphTarget>),
    snapshot: Arc<BlueprintAuthorSnapshot>,
    cursor: Option<cell_project::ProjectEditCursor>,
    session: ProjectSessionHandle,
    binding_generation: u64,
    view_generation: u64,
    attempts: u8,
    due: web_time::Instant,
}
const MAX_BLUEPRINT_READ_ATTEMPTS: u8 = 4;
pub(super) enum BlueprintTaskEvent {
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

#[cfg(feature = "memory-authoring-test")]
#[derive(Clone)]
pub(super) struct SpatialReadySource {
    session: ProjectSessionHandle,
    binding_generation: u64,
    view_generation: u64,
    view_guard: Arc<AtomicU64>,
    project: ProjectId,
    asset: AssetId,
    kind: EditorKind,
    graph: Option<GraphTarget>,
    published: ProjectRevision,
    cursor: cell_project::ProjectEditCursor,
    command_id: cell_project::ProjectCommandId,
    document_revision: Option<u64>,
}

#[cfg(feature = "memory-authoring-test")]
pub(super) struct SpatialReadyCompletion {
    source: SpatialReadySource,
    result: Result<cell_project::ProjectSessionEditResult, ProjectSessionPortError>,
    delivery: Option<Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError>>,
}

#[cfg(feature = "memory-authoring-test")]
impl SpatialReadySource {
    fn key(&self) -> (ProjectId, AssetId, u64, Option<GraphTarget>) {
        (self.project, self.asset, self.published.value(), self.graph)
    }

    fn host_event(&self) -> &'static str {
        if self.kind == EditorKind::Prefab {
            "prefab.ready"
        } else {
            "scene.ready"
        }
    }

    fn validate_before_apply(&self) -> Result<(), ProjectSessionPortError> {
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
async fn prepare_spatial_ready_completion(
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
        let prepared = source
            .session
            .prepare_session_edit(
                source.command_id,
                ProjectCommand::ApplySemanticAction {
                    asset: source.asset,
                    request: SemanticActionRequest {
                        request_id: cell_id::SystemIdGenerator.generate(),
                        target: blueprint_editor::behavior::behavior_owner_ref(
                            source.asset.into_raw(),
                        ),
                        operation: blueprint_name("behavior.event_handler_ensure"),
                        arguments: BTreeMap::from([(
                            blueprint_name("behavior.host_event"),
                            SemanticValue::Text(source.host_event().into()),
                        )]),
                        expected_revision: source.document_revision,
                        dry_run: false,
                    },
                },
                "Create owned spatial ready logic".into(),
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
async fn spatial_ready_delivery(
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

impl ProjectController {
    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn session_blueprint_projection(&self) -> Option<Arc<BlueprintAuthorSnapshot>> {
        self.blueprint_author.snapshot.clone().filter(|snapshot| {
            Some(snapshot.project) == self.current_project_id() && snapshot.edit_cursor.is_some()
        })
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn retire_session_blueprint_for_changes(
        &mut self,
        changes: &[cell_project::ProjectChange],
    ) {
        if self
            .blueprint_author
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| {
                super::production_authoring::author_body_changed(changes, snapshot.asset)
            })
        {
            self.retire_blueprint_projection();
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn advance_session_blueprint_cursor(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
    ) {
        let Some(snapshot) = self.blueprint_author.snapshot.as_mut() else {
            return;
        };
        if snapshot.edit_cursor != Some(accepted.from)
            || super::production_authoring::author_body_changed(&accepted.changes, snapshot.asset)
        {
            return;
        }
        let snapshot = Arc::make_mut(snapshot);
        snapshot.edit_cursor = Some(accepted.to);
        if self.blueprint_author.read_lease
            == Some((self.session_binding_generation, Some(accepted.from)))
        {
            self.blueprint_author.read_lease =
                Some((self.session_binding_generation, Some(accepted.to)));
        }
        for change in &accepted.changes {
            if let cell_project::ProjectChange::WorkingCopyChanged { asset, dirty } = change
                && *asset == snapshot.asset
            {
                snapshot.dirty = *dirty;
            }
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn install_session_blueprint_receipt(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
        delivery: Option<Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError>>,
    ) {
        let Some(previous) = self.blueprint_author.snapshot.as_ref() else {
            return;
        };
        if !super::production_authoring::author_body_changed(&accepted.changes, previous.asset) {
            return;
        }
        match delivery {
            Some(Ok(mut next))
                if next.project == previous.project
                    && next.asset == previous.asset
                    && next.graph == previous.graph
                    && next.edit_cursor == Some(accepted.to) =>
            {
                let revision = self.document_revision.unwrap_or(next.project_revision);
                if !self.publication_bridge(next.project_revision, revision, accepted.to.session) {
                    self.retire_blueprint_projection();
                    return;
                }
                Arc::make_mut(&mut next).project_revision = revision;
                self.blueprint_author.snapshot = Some(next);
                self.blueprint_author.error = None;
                self.blueprint_author.attempted = self.blueprint_key();
            }
            _ => self.retire_blueprint_projection(),
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn rebase_session_blueprint_revision(
        &mut self,
        from: ProjectRevision,
        to: ProjectRevision,
    ) {
        if let Some(snapshot) = self.blueprint_author.snapshot.as_mut()
            && snapshot.project_revision == from
        {
            Arc::make_mut(snapshot).project_revision = to;
        }
        if let Some(key) = self.blueprint_author.attempted.as_mut()
            && key.2 == from.value()
        {
            key.2 = to.value();
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn rebase_session_blueprint_publication(
        &mut self,
        saved: &cell_project::ProjectSessionSaveResult,
    ) {
        let Some(snapshot) = self.blueprint_author.snapshot.clone() else {
            return;
        };
        if snapshot.project_revision != saved.command.diff.from_revision
            && snapshot.project_revision != saved.command.revision
        {
            return;
        }
        let old_key = (
            snapshot.project,
            snapshot.asset,
            snapshot.project_revision.value(),
            Some(snapshot.graph),
        );
        // A retained but invisible graph is not a current publication delivery.
        if self.blueprint_key() != Some(old_key) {
            return;
        }
        if self.blueprint_author.pending_edit {
            // The original command/result still owns its lease and must be consumed.
            return;
        }
        if self.blueprint_author.error.is_some() || self.blueprint_author.read_retry_requested {
            self.invalidate_blueprint_publication_read();
            return;
        }
        let verified = (|| {
            let session = self.session.as_ref()?;
            let cursor = snapshot.edit_cursor?;
            let (asset, kind) = self.active_document()?;
            let expected_kind = match kind {
                EditorKind::Blueprint => db::AssetKind::Blueprint,
                EditorKind::Ui => db::AssetKind::Custom("ui".into()),
                EditorKind::Scene => db::AssetKind::Scene,
                EditorKind::Prefab => db::AssetKind::Prefab,
                _ => return None,
            };
            if asset != snapshot.asset
                || self.active_editor != kind
                || !self.blueprint_author.session_edits
                || !self
                    .production_authoring_mode()
                    .is_ok_and(|mode| mode == ProjectAuthoringMode::Session)
                || !self
                    .scene
                    .authoring_binding
                    .as_ref()
                    .is_some_and(|binding| ProjectSessionHandle::ptr_eq(binding, session))
                || self.blueprint_author.read_lease
                    != Some((self.session_binding_generation, Some(cursor)))
                || self.blueprint_author.attempted != Some(old_key)
                || session.manifest().project_id != snapshot.project
                || session.author_cursor().ok()? != Some(cursor)
                || cursor.session != saved.saved_through.session
                || cursor.seq < saved.saved_through.seq
            {
                return None;
            }
            let current = session.current_explorer_snapshot().ok()?;
            let catalog = session.current_catalog().ok()?;
            if current.project_id != snapshot.project
                || current.generation != saved.command.revision.value()
                || catalog.project_id != snapshot.project
                || catalog
                    .assets
                    .get(&asset)
                    .is_none_or(|record| record.id != asset || record.kind != expected_kind)
            {
                return None;
            }
            let actual = self.current_session_author_metadata(asset, saved.command.revision)?;
            (actual.cursor == cursor
                && actual.document_revision == snapshot.document_revision
                && session.author_cursor().ok()? == Some(cursor))
            .then_some(actual)
        })();
        let Some(actual) = verified else {
            self.invalidate_blueprint_publication_read();
            return;
        };
        let next = Arc::make_mut(
            self.blueprint_author
                .snapshot
                .as_mut()
                .expect("verified projection"),
        );
        next.project_revision = saved.command.revision;
        next.dirty = actual.dirty;
        next.edit_cursor = Some(actual.cursor);
        self.blueprint_author.attempted = Some((
            next.project,
            next.asset,
            saved.command.revision.value(),
            Some(next.graph),
        ));
    }

    #[cfg(feature = "memory-authoring-test")]
    fn invalidate_blueprint_publication_read(&mut self) {
        // Use the formal view invalidation entry, not a replay of an author command.
        self.invalidate_blueprint_work();
        self.blueprint_author.read_lease = None;
        self.blueprint_author.read_retries = 0;
        self.blueprint_author.read_retry_requested = false;
        // The caller installs the new Published revision after this hook. The normal
        // poll/start entry then dispatches its first read with a fresh bounded budget.
    }
    pub(super) fn retire_blueprint_projection(&mut self) {
        self.clear_blueprint_snapshot_qualification();
        self.blueprint_author.attempted = None;
        self.blueprint_author.snapshot = None;
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn retire_session_blueprint_projection(&mut self) {
        self.retire_blueprint_projection();
        self.blueprint_author
            .generation
            .fetch_add(1, Ordering::AcqRel);
        self.blueprint_author.graph_targets.clear();
        self.blueprint_author.owner_graph_requested.clear();
        self.blueprint_author.selected = None;
        self.blueprint_author.selected_nodes.clear();
        self.blueprint_author.read_lease = None;
        self.blueprint_author.read_retries = 0;
        self.blueprint_author.read_retry_requested = false;
        self.blueprint_author.error = None;
        // pending_edit/spatial_pending/applied_receipt and submitted selection
        // retain their original completion ownership across the view invalidation.
    }
    /// View-only request to discover the canonical graph from the complete owner body.
    /// Prefab reads its definition asset, never a projected Scene instance.
    pub fn request_owned_blueprint_graph(&mut self) {
        if let Some((project, (asset, EditorKind::Scene | EditorKind::Prefab))) =
            self.current_project_id().zip(self.active_document())
        {
            self.blueprint_author
                .owner_graph_requested
                .insert((project, asset));
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    fn freeze_spatial_ready_source(
        &self,
        asset: AssetId,
        kind: EditorKind,
    ) -> Result<SpatialReadySource, ProjectSessionPortError> {
        let session = self.session.as_ref().ok_or_else(|| {
            blueprint_failure(
                ProjectSessionErrorCode::NotFound,
                "Spatial project is closed",
            )
        })?;
        let published = self.document_revision.ok_or_else(|| {
            blueprint_failure(
                ProjectSessionErrorCode::RevisionConflict,
                "Spatial revision is absent",
            )
        })?;
        let project = session.manifest().project_id;
        let catalog = session.current_catalog()?;
        let expected_kind = if kind == EditorKind::Prefab {
            db::AssetKind::Prefab
        } else {
            db::AssetKind::Scene
        };
        if !matches!(kind, EditorKind::Scene | EditorKind::Prefab)
            || self.active_document() != Some((asset, kind))
            || catalog.project_id != project
            || catalog
                .assets
                .get(&asset)
                .is_none_or(|record| record.kind != expected_kind)
        {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::InvalidTarget,
                "Spatial owner identity or kind changed",
            ));
        }
        let source = SpatialReadySource {
            session: session.clone(),
            binding_generation: self.session_binding_generation,
            view_generation: self.blueprint_author.generation.load(Ordering::Acquire),
            view_guard: self.blueprint_author.generation.clone(),
            project,
            asset,
            kind,
            graph: self.blueprint_graph_target(),
            published,
            cursor: session.edit_cursor()?,
            command_id: cell_id::SystemIdGenerator.generate(),
            document_revision: None,
        };
        source.validate_before_apply()?;
        Ok(source)
    }

    #[cfg(feature = "memory-authoring-test")]
    fn spatial_ready_source_is_current(&self, source: &SpatialReadySource) -> bool {
        self.session_binding_generation == source.binding_generation
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &source.session))
            && Arc::ptr_eq(&self.blueprint_author.generation, &source.view_guard)
            && source.view_guard.load(Ordering::Acquire) == source.view_generation
            && self.current_project_id() == Some(source.project)
            && self.active_document() == Some((source.asset, source.kind))
            && self.blueprint_key() == Some(source.key())
    }

    #[cfg(feature = "memory-authoring-test")]
    fn apply_spatial_ready_completion(
        &mut self,
        completion: SpatialReadyCompletion,
    ) -> ProjectControllerOutcome {
        let SpatialReadyCompletion {
            source,
            result,
            delivery,
        } = completion;
        if self.blueprint_author.spatial_pending == Some(source.command_id) {
            self.blueprint_author.spatial_pending = None;
            self.blueprint_author.pending_edit = false;
        }
        let accepted = match result {
            Ok(accepted)
                if accepted.status == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
            {
                accepted
            }
            Ok(result) => {
                if !self.spatial_ready_source_is_current(&source) {
                    return outcome("Original spatial command was not accepted");
                }
                return scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    format!(
                        "Spatial command was not accepted: {:?}: {:?}",
                        result.status, result.diagnostics
                    ),
                );
            }
            Err(error) => {
                if !self.spatial_ready_source_is_current(&source) {
                    return outcome("Original spatial source retired; no current view was changed");
                }
                return scene_port_outcome(error);
            }
        };
        // Recovery owns the original accepted result even if its display lease retired.
        self.record_session_accepted(source.project, source.session.clone(), &accepted);
        if !self.spatial_ready_source_is_current(&source)
            || accepted.command_id != source.command_id
            || accepted.from != source.cursor
            || accepted.published_revision != source.published
            || source.session.author_cursor().ok().flatten() != Some(accepted.to)
        {
            return outcome("Original spatial command accepted; current display was not changed");
        }
        self.model.can_undo = accepted.history.can_undo;
        self.model.can_redo = accepted.history.can_redo;
        if let Some(item) = self
            .model
            .items
            .iter_mut()
            .find(|item| item.key == source.asset.to_string())
        {
            item.state = eui_components::ProjectExplorerItemState::Dirty;
        }
        self.invalidate_scene_snapshot();
        match delivery {
            Some(Ok(snapshot))
                if snapshot.project == source.project
                    && snapshot.asset == source.asset
                    && snapshot.project_revision == source.published
                    && snapshot.edit_cursor == Some(accepted.to) =>
            {
                self.blueprint_author
                    .graph_targets
                    .insert((source.project, source.asset), snapshot.graph);
                let key = (
                    source.project,
                    source.asset,
                    source.published.value(),
                    Some(snapshot.graph),
                );
                let loaded = self.apply_blueprint_event(BlueprintTaskEvent::Loaded {
                    key,
                    session: Some(source.session),
                    cursor: Some(accepted.to),
                    result: Ok(snapshot),
                });
                ProjectControllerOutcome {
                    model_changed: true,
                    ..loaded
                }
            }
            _ => {
                self.blueprint_author.attempted = None;
                self.blueprint_author.error =
                    Some("Spatial command accepted; projection needs an authorized refresh".into());
                ProjectControllerOutcome {
                    model_changed: true,
                    ..outcome("Spatial command accepted; projection needs an authorized refresh")
                }
            }
        }
    }

    pub fn ensure_spatial_ready_handler(&mut self) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        let Some((asset, kind @ (EditorKind::Scene | EditorKind::Prefab))) = self.active_document()
        else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "当前不是 Scene/Prefab 作者资源",
            );
        };
        let host_event = if kind == EditorKind::Prefab {
            "prefab.ready"
        } else {
            "scene.ready"
        };
        let existing = self
            .blueprint_snapshot()
            .and_then(|snapshot| snapshot.author_definition.as_ref())
            .and_then(|definition| {
                definition
                    .handlers
                    .iter()
                    .find(|handler| handler.host_event == host_event && handler.target.is_none())
                    .map(|handler| GraphTarget::Definition {
                        definition: definition.id,
                        graph: handler.graph,
                    })
            });
        if let Some(graph) = existing {
            self.select_blueprint_graph_target(graph);
            return outcome("已定位所属资源就绪逻辑");
        }
        if !self.has_project_write_access() {
            return scene_controller_error(
                ProjectSessionErrorCode::ReadOnly,
                "Spatial project is not writable",
            );
        }
        if self.has_pending_author_operation() {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "请等待当前作者操作完成");
        }
        let Some(session) = self.session.clone() else {
            return outcome("项目未打开");
        };
        let Some(revision) = self.document_revision else {
            return outcome("项目版本未就绪");
        };
        let project = session.manifest().project_id;
        self.request_owned_blueprint_graph();
        #[cfg(feature = "memory-authoring-test")]
        if self.blueprint_author.session_edits {
            let source = match self.freeze_spatial_ready_source(asset, kind) {
                Ok(source) => source,
                Err(error) => return scene_port_outcome(error),
            };
            self.blueprint_author.pending_edit = true;
            self.blueprint_author.spatial_pending = Some(source.command_id);
            return self.dispatch_task(
                move || async move {
                    ProjectTaskEvent::Blueprint(BlueprintTaskEvent::SpatialReady(
                        prepare_spatial_ready_completion(source).await,
                    ))
                },
                "Preparing owned spatial ready logic".into(),
            );
        }
        self.dispatch_task(
            move || async move {
                let result = async {
                    let author = session
                        .read_author_document(
                            ProjectAuthorDocumentRequest {
                                project,
                                asset,
                                expected_project_revision: revision,
                                max_bytes: 32 * 1024 * 1024,
                            },
                            cell_storage::OperationContext::default(),
                        )
                        .await?;
                    session
                        .execute_command_at_revision(
                            cell_project::ProjectCommand::ApplySemanticAction {
                                asset,
                                request: SemanticActionRequest {
                                    request_id: cell_id::SystemIdGenerator.generate(),
                                    target: blueprint_editor::behavior::behavior_owner_ref(
                                        asset.into_raw(),
                                    ),
                                    operation: blueprint_name("behavior.event_handler_ensure"),
                                    arguments: BTreeMap::from([(
                                        blueprint_name("behavior.host_event"),
                                        SemanticValue::Text(
                                            if kind == EditorKind::Prefab {
                                                "prefab.ready"
                                            } else {
                                                "scene.ready"
                                            }
                                            .into(),
                                        ),
                                    )]),
                                    expected_revision: Some(author.document.revision),
                                    dry_run: false,
                                },
                            },
                            "创建所属资源就绪逻辑".into(),
                            revision,
                        )
                        .await
                }
                .await;
                match result {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label: "创建所属资源就绪逻辑".into(),
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            "正在创建所属资源就绪逻辑…".into(),
        )
    }
    pub(crate) fn create_spatial_local_reference(
        &mut self,
        context: BlueprintEditContext,
        name: String,
        target: cell_semantics::SemanticRef,
    ) -> ProjectControllerOutcome {
        self.create_spatial_local_reference_at(context, name, target, math::Vec2::new(80., 80.))
    }
    pub(crate) fn create_spatial_local_reference_at(
        &mut self,
        context: BlueprintEditContext,
        name: String,
        target: cell_semantics::SemanticRef,
        position: math::Vec2,
    ) -> ProjectControllerOutcome {
        if self.blueprint_edit_context() != Some(context)
            || !matches!(self.active_document(), Some((asset, EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab)) if asset == context.asset)
            || !self.can_modify_project()
            || self.has_pending_operation()
            || !self.blueprint_snapshot().is_some_and(|s| {
                s.spatial_local_choices
                    .iter()
                    .any(|c| c.reference == target && c.label == name)
            })
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "局部引用选择已过期或不可编辑",
            );
        }
        self.execute_blueprint_command(
            ProjectCommand::ApplySemanticAction {
                asset: context.asset,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: blueprint_editor::graph_semantic_ref(
                        context.asset.into_raw(),
                        context.graph,
                    ),
                    operation: blueprint_name("behavior.local_reference_create"),
                    arguments: BTreeMap::from([
                        (blueprint_name("behavior.name"), SemanticValue::Text(name)),
                        (
                            blueprint_name("behavior.target"),
                            SemanticValue::Reference(Box::new(target)),
                        ),
                        (
                            blueprint_name("blueprint.position_x"),
                            SemanticValue::Number(f64::from(position.x)),
                        ),
                        (
                            blueprint_name("blueprint.position_y"),
                            SemanticValue::Number(f64::from(position.y)),
                        ),
                    ]),
                    expected_revision: Some(context.document_revision),
                    dry_run: false,
                },
            },
            "添加局部目标引用",
        )
    }
    pub fn blueprint_graph_target(&self) -> Option<GraphTarget> {
        self.current_project_id()
            .zip(self.active_document().map(|(asset, _)| asset))
            .and_then(|key| self.blueprint_author.graph_targets.get(&key).copied())
    }
    /// View routing only. The owning Adapter validates graph existence and permissions.
    pub fn select_blueprint_graph_target(&mut self, graph: GraphTarget) -> bool {
        let Some(key) = self
            .current_project_id()
            .zip(self.active_document().map(|(asset, _)| asset))
        else {
            return false;
        };
        if self.blueprint_graph_target() == Some(graph) {
            return false;
        }
        self.blueprint_author.graph_targets.insert(key, graph);
        self.blueprint_author.snapshot = None;
        self.blueprint_author.attempted = None;
        self.blueprint_author.selected = None;
        self.blueprint_author.selected_nodes.clear();
        self.blueprint_author.created_selection = None;
        self.blueprint_author.applied_receipt = None;
        self.blueprint_author.error = None;
        // The complete key retires presentation. Do not bump the shared dispatch guard:
        // that would cancel a confirmed write still preparing on the worker.
        true
    }
    #[cfg(all(feature = "memory-authoring-test", test))]
    pub fn enable_blueprint_session_edits_for_test(&mut self) {
        self.blueprint_author.session_edits = true;
        self.blueprint_author.snapshot = None;
        self.blueprint_author.attempted = None;
    }

    pub(super) fn blueprint_author_has_error(&self) -> bool {
        self.blueprint_author.error.is_some()
    }

    fn blueprint_key(&self) -> Option<(ProjectId, AssetId, u64, Option<GraphTarget>)> {
        let (asset, kind) = self.active_document()?;
        if kind != EditorKind::Blueprint
            && !(matches!(
                kind,
                EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab
            ) && (self
                .blueprint_author
                .graph_targets
                .get(&(self.current_project_id()?, asset))
                .is_some_and(|target| matches!(target, GraphTarget::Definition { .. }))
                || self
                    .blueprint_author
                    .owner_graph_requested
                    .contains(&(self.current_project_id()?, asset))))
        {
            return None;
        }
        Some((
            self.current_project_id()?,
            asset,
            self.document_revision?.value(),
            self.blueprint_graph_target(),
        ))
    }
    pub fn blueprint_snapshot(&self) -> Option<&BlueprintAuthorSnapshot> {
        let key = self.blueprint_key()?;
        self.blueprint_author.snapshot.as_deref().filter(|s| {
            (
                s.project,
                s.asset,
                s.project_revision.value(),
                Some(s.graph),
            ) == key
        })
    }
    /// Activate a retained graph without a new author read when the exact
    /// intervening Scene edits cannot affect its Catalog dependency closure.
    pub(super) fn try_rebase_retained_blueprint(
        &mut self,
        asset: AssetId,
        current: &ProjectExplorerSnapshot,
    ) -> bool {
        let Some(snapshot) = self.blueprint_author.snapshot.as_ref() else {
            return false;
        };
        if self.blueprint_author.pending_edit || self.blueprint_author.error.is_some() {
            return false;
        }
        let target_revision = ProjectRevision::new(current.generation);
        if snapshot.project == current.project_id
            && snapshot.asset == asset
            && snapshot.project_revision == target_revision
        {
            let graph = snapshot.graph;
            #[cfg(feature = "memory-authoring-test")]
            if let Some(previous_cursor) = snapshot.edit_cursor {
                let Some(session) = self.session.as_ref() else {
                    return false;
                };
                let Ok(cursor) = session.edit_cursor() else {
                    return false;
                };
                let metadata = session.session_author_image(
                    current.project_id,
                    asset,
                    target_revision,
                    cursor,
                    32 * 1024 * 1024,
                );
                let dirty = match metadata {
                    Ok(image) if image.document.revision == snapshot.document_revision => {
                        image.document.dirty
                    }
                    Err(error)
                        if error.code() == ProjectSessionErrorCode::Unsupported
                            && previous_cursor == cursor =>
                    {
                        snapshot.dirty
                    }
                    _ => {
                        self.blueprint_author.attempted = None;
                        self.blueprint_author.read_retry_requested = false;
                        return false;
                    }
                };
                let retained = Arc::make_mut(
                    self.blueprint_author
                        .snapshot
                        .as_mut()
                        .expect("retained snapshot"),
                );
                retained.edit_cursor = Some(cursor);
                retained.dirty = dirty;
                if self.blueprint_author.read_lease
                    == Some((self.session_binding_generation, Some(previous_cursor)))
                {
                    self.blueprint_author.read_lease =
                        Some((self.session_binding_generation, Some(cursor)));
                }
            }
            self.blueprint_author.attempted =
                Some((current.project_id, asset, current.generation, Some(graph)));
            return true;
        }
        if snapshot.project != current.project_id
            || snapshot.asset != asset
            || snapshot.project_revision.value() > target_revision.value()
        {
            return false;
        }
        let Some(changed_assets) = self.verified_changed_assets(
            current.project_id,
            snapshot.project_revision,
            target_revision,
        ) else {
            return false;
        };
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let Ok(catalog) = session.current_catalog() else {
            return false;
        };
        if catalog.project_id != current.project_id
            || !session.current_explorer_snapshot().is_ok_and(|latest| {
                latest.project_id == current.project_id && latest.generation == current.generation
            })
            || catalog
                .assets
                .get(&asset)
                .is_none_or(|record| record.id != asset || record.kind != AssetKind::Blueprint)
            || changed_assets.iter().any(|changed| {
                catalog
                    .assets
                    .get(changed)
                    .is_none_or(|record| record.id != *changed || record.kind != AssetKind::Scene)
            })
            || super::scoped_invalidation::dependent_closure(changed_assets, &catalog.dependencies)
                .contains(&asset)
        {
            return false;
        }
        let graph = snapshot.graph;
        Arc::make_mut(
            self.blueprint_author
                .snapshot
                .as_mut()
                .expect("checked snapshot"),
        )
        .project_revision = target_revision;
        self.blueprint_author.attempted =
            Some((current.project_id, asset, current.generation, Some(graph)));
        true
    }
    pub fn blueprint_applied_receipt(
        &self,
    ) -> Option<crate::blueprint_actions::BlueprintAppliedReceipt> {
        let receipt = self.blueprint_author.applied_receipt?;
        self.blueprint_edit_context()
            .filter(|current| *current == receipt.after)
            .map(|_| receipt)
    }
    pub fn blueprint_selected_node(&self) -> Option<NodeId> {
        self.blueprint_snapshot()
            .and(self.blueprint_author.selected)
    }
    pub fn blueprint_select_node(&mut self, node: Option<NodeId>) -> ProjectControllerOutcome {
        self.blueprint_select_nodes(node.into_iter().collect(), node)
    }
    pub fn blueprint_selected_nodes(&self) -> Vec<NodeId> {
        self.blueprint_snapshot()
            .map(|_| self.blueprint_author.selected_nodes.clone())
            .unwrap_or_default()
    }
    pub fn blueprint_select_nodes(
        &mut self,
        mut nodes: Vec<NodeId>,
        primary: Option<NodeId>,
    ) -> ProjectControllerOutcome {
        if self.author_surface_suspended() {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "蓝图作者表面当前未激活",
            );
        }
        nodes.sort_unstable();
        nodes.dedup();
        if nodes.iter().any(|id| {
            !self
                .blueprint_snapshot()
                .is_some_and(|s| s.document.node(*id).is_some())
        }) {
            return outcome("蓝图节点已不可用");
        }
        self.blueprint_author.selected = primary
            .filter(|id| nodes.contains(id))
            .or_else(|| nodes.last().copied());
        self.blueprint_author.selected_nodes = nodes;
        self.blueprint_author.created_selection = None;
        outcome("已选择蓝图节点")
    }
    /// Immutable author fragment; copying also works in an authorized read-only session.
    pub fn blueprint_copy_fragment(&self, nodes: &[NodeId]) -> Result<String, String> {
        let snapshot = self.blueprint_snapshot().ok_or("蓝图作者文档尚未加载")?;
        blueprint_editor::copy_blueprint_fragment_with_context(
            &snapshot.document,
            snapshot
                .author_definition
                .as_ref()
                .map_or(&[], |definition| definition.library_imports.as_slice()),
            nodes,
        )
        .map_err(|e| e.to_string())
    }
    pub fn blueprint_status(&self) -> String {
        if self.blueprint_key().is_none() {
            return "从 Projects 打开 Blueprint 资源".into();
        }
        if self.blueprint_author.attempted == self.blueprint_key()
            && let Some(error) = &self.blueprint_author.error
        {
            return error.clone();
        }
        match self.blueprint_snapshot() {
            Some(s) => format!(
                "{} 个节点 · {} 条连接{}",
                s.document.nodes.len(),
                s.document.connections.len(),
                if s.dirty { " · 未保存" } else { "" }
            ),
            None => "正在读取 Blueprint…".into(),
        }
    }
    pub(super) fn blueprint_refresh_needed(&self) -> bool {
        self.blueprint_author.snapshot_qualification.is_some()
            || self.blueprint_key().is_some_and(|key| {
                self.blueprint_author.attempted != Some(key)
                    || self.blueprint_author.read_retry_requested
                    || self.blueprint_read_source_changed()
            })
    }

    fn blueprint_read_source_changed(&self) -> bool {
        self.blueprint_author.error.is_some()
            && self
                .session
                .as_ref()
                .and_then(|session| session.author_cursor().ok())
                .is_some_and(|cursor| {
                    self.blueprint_author.read_lease.is_some_and(|(binding, previous)| {
                        binding != self.session_binding_generation
                            // An unavailable cursor is not evidence of a new
                            // epoch. In particular a failed worker capture must
                            // not turn every later Some observation into a fresh
                            // initial-plus-three read budget.
                            || previous.zip(cursor).is_some_and(|(previous, current)| previous != current)
                    })
                })
    }

    fn defer_blueprint_read(
        &mut self,
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        cursor: Option<cell_project::ProjectEditCursor>,
        error: ProjectSessionPortError,
    ) -> ProjectControllerOutcome {
        self.blueprint_author.read_lease = Some((self.session_binding_generation, cursor));
        self.blueprint_author.attempted = Some(key);
        self.blueprint_author.error = Some(error.to_string());
        let retryable = matches!(
            error.code(),
            ProjectSessionErrorCode::Busy
                | ProjectSessionErrorCode::RevisionConflict
                | ProjectSessionErrorCode::Cancelled
        );
        self.blueprint_author.read_retry_requested =
            retryable && self.blueprint_author.read_retries < 3;
        #[cfg(test)]
        eprintln!(
            "R7_BLUEPRINT_READ stage=defer_full_read code={:?} operation={} key={key:?} retries={} retry_requested={}",
            error.code(),
            error.operation(),
            self.blueprint_author.read_retries,
            self.blueprint_author.read_retry_requested,
        );
        // An owner without an inline canvas offers creation or Library navigation.
        // Explicit graph requests and provider/authorization errors still fail.
        if error.code() == ProjectSessionErrorCode::Unsupported
            && error.operation() == "owner graph projection"
            && key.3.is_none()
            && self.current_project_id() == Some(key.0)
            && matches!(
                self.active_document(),
                Some((asset, EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab))
                    if asset == key.1
            )
        {
            return outcome(error.to_string());
        }
        // A read failure is not a rejected author command. Keep the last body
        // and its submitted pose until a matching authoritative delivery arrives.
        scene_port_outcome(error)
    }
    fn clear_blueprint_snapshot_qualification(&mut self) {
        if let Some(retained) = self.blueprint_author.snapshot_qualification.take()
            && self.blueprint_author.attempted == Some(retained.key)
            && self.blueprint_author.generation.load(Ordering::Acquire) == retained.view_generation
        {
            self.blueprint_author.read_retry_requested = false;
        }
    }

    fn fail_blueprint_snapshot_qualification(
        &mut self,
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        cursor: Option<cell_project::ProjectEditCursor>,
        error: ProjectSessionPortError,
    ) -> ProjectControllerOutcome {
        self.clear_blueprint_snapshot_qualification();
        self.blueprint_author.read_lease = Some((self.session_binding_generation, cursor));
        self.blueprint_author.attempted = Some(key);
        self.blueprint_author.read_retry_requested = false;
        self.blueprint_author.error = Some(error.to_string());
        scene_port_outcome(error)
    }

    fn defer_blueprint_snapshot_qualification(
        &mut self,
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        cursor: Option<cell_project::ProjectEditCursor>,
        session: ProjectSessionHandle,
        snapshot: Arc<BlueprintAuthorSnapshot>,
        attempts: u8,
        error: Option<ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        if attempts >= MAX_BLUEPRINT_READ_ATTEMPTS {
            #[cfg(test)]
            eprintln!(
                "R7_BLUEPRINT_READ stage=qualification_exhausted key={key:?} attempts={attempts}"
            );
            return self.fail_blueprint_snapshot_qualification(
                key,
                cursor,
                error.expect("only an actual Busy proof consumes the last attempt"),
            );
        }
        self.blueprint_author.snapshot_qualification = Some(BlueprintSnapshotQualification {
            key,
            snapshot,
            cursor,
            session,
            binding_generation: self.session_binding_generation,
            view_generation: self.blueprint_author.generation.load(Ordering::Acquire),
            attempts,
            due: web_time::Instant::now()
                + std::time::Duration::from_millis(10_u64 << attempts.min(3)),
        });
        self.blueprint_author.read_lease = Some((self.session_binding_generation, cursor));
        self.blueprint_author.attempted = Some(key);
        self.blueprint_author.read_retry_requested = true;
        self.blueprint_author.error = Some("Blueprint 快照等待原来源资格校验…".into());
        #[cfg(test)]
        eprintln!("R7_BLUEPRINT_READ stage=defer_qualification key={key:?} attempts={attempts}");
        outcome("Blueprint 快照等待原来源资格校验…")
    }

    fn poll_blueprint_snapshot_qualification(&mut self) -> Option<ProjectControllerOutcome> {
        let retained = self.blueprint_author.snapshot_qualification.as_ref()?;
        if self.blueprint_key() != Some(retained.key)
            || retained.binding_generation != self.session_binding_generation
            || retained.view_generation != self.blueprint_author.generation.load(Ordering::Acquire)
            || self
                .session
                .as_ref()
                .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &retained.session))
        {
            // Only retire the old candidate's own frontier. A newer key or
            // generation may already own a separate refresh demand.
            self.clear_blueprint_snapshot_qualification();
            return Some(outcome("已忽略退役来源的 Blueprint 资格校验候选"));
        }
        if self.tasks.is_pending()
            || self.session_save_pending()
            || self.background_read_in_flight()
            || web_time::Instant::now() < retained.due
        {
            return None;
        }
        let event = BlueprintTaskEvent::Loaded {
            key: retained.key,
            session: Some(retained.session.clone()),
            cursor: retained.cursor,
            result: Ok(retained.snapshot.clone()),
        };
        Some(self.apply_blueprint_event(event))
    }

    pub(super) fn start_blueprint_refresh(&mut self) -> Option<ProjectControllerOutcome> {
        if self.blueprint_author.snapshot_qualification.is_some() {
            return self.poll_blueprint_snapshot_qualification();
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return Some(scene_port_outcome(error));
        }
        if self.background_read_in_flight() {
            return None;
        }
        let key = self.blueprint_key()?;
        if self.tasks.is_pending() {
            return None;
        }
        let source_changed = self.blueprint_read_source_changed();
        if self.blueprint_author.attempted == Some(key)
            && !self.blueprint_author.read_retry_requested
            && !source_changed
        {
            return None;
        }
        if self.blueprint_author.attempted != Some(key) || source_changed {
            self.blueprint_author.read_retries = 0;
        }
        if self.blueprint_author.read_retry_requested && !source_changed {
            self.blueprint_author.read_retries += 1;
        }
        self.blueprint_author.read_retry_requested = false;
        let session = self.session.as_ref()?.clone();
        let select_initial = !self
            .blueprint_author
            .graph_targets
            .contains_key(&(key.0, key.1));
        #[cfg(feature = "memory-authoring-test")]
        let session_edits = self.blueprint_author.session_edits;
        self.blueprint_author.attempted = Some(key);
        self.blueprint_author.error = None;
        if !self
            .blueprint_author
            .snapshot
            .as_ref()
            .is_some_and(|s| s.project == key.0 && s.asset == key.1 && Some(s.graph) == key.3)
        {
            self.blueprint_author.selected = None;
            self.blueprint_author.selected_nodes.clear();
            self.blueprint_author.created_selection = None;
        }
        let result = self.dispatch_task(
            move || async move {
                #[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
                let cursor = read_lease_tests::at_proof(
                    read_lease_tests::ProofStage::WorkerCursor,
                    key,
                    || session.author_cursor(),
                );
                #[cfg(not(all(
                    test,
                    feature = "memory-authoring-test",
                    not(target_arch = "wasm32")
                )))]
                let cursor = session.author_cursor();
                #[cfg(feature = "memory-authoring-test")]
                let result = if let Err(error) = &cursor {
                    Err(error.clone())
                } else if session_edits {
                    read_blueprint_session_snapshot(
                        session.as_ref(),
                        key,
                        cursor.as_ref().ok().copied().flatten(),
                        select_initial,
                    )
                    .await
                } else {
                    read_blueprint_snapshot(session.as_ref(), key, select_initial)
                        .await
                        .map(|mut snapshot| {
                            Arc::make_mut(&mut snapshot).edit_cursor =
                                cursor.as_ref().ok().copied().flatten();
                            snapshot
                        })
                };
                #[cfg(not(feature = "memory-authoring-test"))]
                let result = match &cursor {
                    Ok(_) => read_blueprint_snapshot(session.as_ref(), key, select_initial).await,
                    Err(error) => Err(error.clone()),
                };
                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::Loaded {
                    key,
                    session: Some(session),
                    cursor: cursor.ok().flatten(),
                    result,
                })
            },
            "正在读取 Blueprint…".into(),
        );
        if result.error_code.is_some() {
            self.blueprint_author.error = Some(result.status.clone());
        }
        Some(result)
    }
    pub(super) fn apply_blueprint_event(
        &mut self,
        mut event: BlueprintTaskEvent,
    ) -> ProjectControllerOutcome {
        #[cfg(all(test, feature = "memory-authoring-test"))]
        if self.blueprint_author.fail_next_submission_delivery
            && let BlueprintTaskEvent::SessionEdited {
                delivery, result, ..
            } = &mut event
            && result.as_ref().is_ok_and(|result| {
                result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession
            })
        {
            *delivery = Some(Err(blueprint_failure(
                ProjectSessionErrorCode::Busy,
                "deterministic first presentation read failure",
            )));
            self.blueprint_author.fail_next_submission_delivery = false;
        }
        let submission = match &mut event {
            BlueprintTaskEvent::Edited { submission, .. } => submission.take(),
            #[cfg(feature = "memory-authoring-test")]
            BlueprintTaskEvent::SessionEdited { submission, .. } => submission.take(),
            _ => None,
        };
        let mut outcome = self.apply_blueprint_event_inner(event);
        if let Some(receipt) = submission {
            outcome.discard_submitted_edit |= receipt.result == BlueprintSubmissionResult::Rejected;
            outcome.blueprint_submission = Some(Box::new(receipt));
        }
        outcome
    }

    #[cfg(test)]
    pub(crate) fn fail_next_blueprint_submission_delivery_for_test(&mut self) {
        self.blueprint_author.fail_next_submission_delivery = true;
    }

    fn apply_blueprint_event_inner(
        &mut self,
        event: BlueprintTaskEvent,
    ) -> ProjectControllerOutcome {
        let (mut key, result) = match event {
            #[cfg(feature = "memory-authoring-test")]
            BlueprintTaskEvent::SpatialReady(completion) => {
                return self.apply_spatial_ready_completion(completion);
            }
            BlueprintTaskEvent::Loaded {
                key,
                session,
                cursor,
                result,
            } => {
                let same_binding = session
                    .as_ref()
                    .zip(self.session.as_ref())
                    .is_some_and(|(source, current)| ProjectSessionHandle::ptr_eq(source, current));
                if self.blueprint_key() != Some(key) || !same_binding {
                    if self.blueprint_author.attempted == Some(key)
                        && self.blueprint_key().is_none()
                    {
                        self.blueprint_author.attempted = None;
                    }
                    return outcome("已忽略退役来源的 Blueprint 读取回执");
                }
                let source = session.as_ref().expect("verified source");
                if let Ok(snapshot) = &result {
                    let attempts = self
                        .blueprint_author
                        .snapshot_qualification
                        .as_ref()
                        .filter(|retained| {
                            retained.key == key
                                && retained.cursor == cursor
                                && retained.binding_generation == self.session_binding_generation
                                && retained.view_generation
                                    == self.blueprint_author.generation.load(Ordering::Acquire)
                                && ProjectSessionHandle::ptr_eq(&retained.session, source)
                                && Arc::ptr_eq(&retained.snapshot, snapshot)
                        })
                        .map_or(self.blueprint_author.read_retries, |retained| {
                            retained.attempts
                        });
                    // The read may finish just before the original source starts
                    // recovery/publication I/O. Keep its decoded candidate and
                    // wait without spending another qualification attempt.
                    if self.tasks.is_pending()
                        || self.session_save_pending()
                        || self.background_read_in_flight()
                    {
                        return self.defer_blueprint_snapshot_qualification(
                            key,
                            cursor,
                            source.clone(),
                            snapshot.clone(),
                            attempts,
                            None,
                        );
                    }
                    let attempts = attempts + 1;
                    self.blueprint_author.read_retries = attempts - 1;
                    let valid = (|| {
                        if source.manifest().project_id != key.0
                            || snapshot.project != key.0
                            || snapshot.asset != key.1
                            || snapshot.project_revision.value() != key.2
                        {
                            return Err(blueprint_failure(
                                ProjectSessionErrorCode::InvalidTarget,
                                "Blueprint 读取结果身份与原请求不一致",
                            ));
                        }
                        let authorize = || {
                            source.authorize_asset_views(key.0, &[key.1], snapshot.project_revision)
                        };
                        #[cfg(all(
                            test,
                            feature = "memory-authoring-test",
                            not(target_arch = "wasm32")
                        ))]
                        let authorization = read_lease_tests::at_proof(
                            read_lease_tests::ProofStage::ClosingAssetView,
                            key,
                            authorize,
                        );
                        #[cfg(not(all(
                            test,
                            feature = "memory-authoring-test",
                            not(target_arch = "wasm32")
                        )))]
                        let authorization = authorize();
                        authorization?;
                        if {
                            #[cfg(all(
                                test,
                                feature = "memory-authoring-test",
                                not(target_arch = "wasm32")
                            ))]
                            let current = read_lease_tests::at_proof(
                                read_lease_tests::ProofStage::ClosingCursor,
                                key,
                                || source.author_cursor(),
                            );
                            #[cfg(not(all(
                                test,
                                feature = "memory-authoring-test",
                                not(target_arch = "wasm32")
                            )))]
                            let current = source.author_cursor();
                            current? != cursor
                        } {
                            return Err(blueprint_failure(
                                ProjectSessionErrorCode::RevisionConflict,
                                "Blueprint 读取来源已变化，等待当前作者映像",
                            ));
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if snapshot.edit_cursor != cursor {
                            return Err(blueprint_failure(
                                ProjectSessionErrorCode::RevisionConflict,
                                "Blueprint 读取游标与回执租约不一致",
                            ));
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if let Some(cursor) = cursor {
                            let read_image = || {
                                source.session_author_image(
                                    key.0,
                                    key.1,
                                    snapshot.project_revision,
                                    cursor,
                                    32 * 1024 * 1024,
                                )
                            };
                            #[cfg(all(test, not(target_arch = "wasm32")))]
                            let image = read_lease_tests::at_proof(
                                read_lease_tests::ProofStage::ClosingImage,
                                key,
                                read_image,
                            );
                            #[cfg(not(all(test, not(target_arch = "wasm32"))))]
                            let image = read_image();
                            match image {
                                Ok(image)
                                    if image.project == key.0
                                        && image.asset == key.1
                                        && image.published_revision
                                            == snapshot.project_revision
                                        && image.cursor == cursor
                                        && image.document.revision
                                            == snapshot.document_revision
                                        && image.document.dirty == snapshot.dirty => {}
                                Ok(_) => {
                                    return Err(blueprint_failure(
                                        ProjectSessionErrorCode::RevisionConflict,
                                        "Blueprint 文档作者版本已变化",
                                    ));
                                }
                                Err(error)
                                    if error.code() == ProjectSessionErrorCode::Unsupported => {}
                                Err(error) => return Err(error),
                            }
                        }
                        Ok(())
                    })();
                    if let Err(error) = valid {
                        if error.code() == ProjectSessionErrorCode::Busy {
                            return self.defer_blueprint_snapshot_qualification(
                                key,
                                cursor,
                                source.clone(),
                                snapshot.clone(),
                                attempts,
                                Some(error),
                            );
                        }
                        self.clear_blueprint_snapshot_qualification();
                        if error.code() == ProjectSessionErrorCode::RevisionConflict {
                            // A genuinely changed source may request its own
                            // fresh reader through the existing frontier. The
                            // old candidate never becomes an authoritative view.
                            return self.defer_blueprint_read(key, cursor, error);
                        }
                        return self.fail_blueprint_snapshot_qualification(key, cursor, error);
                    }
                    self.clear_blueprint_snapshot_qualification();
                }
                if let Err(error) = result {
                    self.clear_blueprint_snapshot_qualification();
                    #[cfg(test)]
                    eprintln!(
                        "R7_BLUEPRINT_READ stage=loaded_read_error code={:?} operation={} key={key:?} retries={}",
                        error.code(),
                        error.operation(),
                        self.blueprint_author.read_retries,
                    );
                    return self.defer_blueprint_read(key, cursor, error);
                }
                self.blueprint_author.read_lease = Some((self.session_binding_generation, cursor));
                self.blueprint_author.read_retries = 0;
                self.blueprint_author.read_retry_requested = false;
                (key, result)
            }
            #[cfg(feature = "memory-authoring-test")]
            BlueprintTaskEvent::SessionEdited {
                mut key,
                session,
                generation,
                label,
                result,
                delivery,
                incremental,
                submission: _,
            } => {
                self.blueprint_author.pending_edit = false;
                self.blueprint_author.attempted = None;
                let accepted = match result {
                    Ok(result)
                        if result.status
                            == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                    {
                        result
                    }
                    Ok(result) => {
                        if let Some(diagnostic) = result.diagnostics.first() {
                            let error = ProjectSessionPortError::from_command(
                                "Blueprint session edit",
                                diagnostic.code,
                                diagnostic.message.clone(),
                            );
                            let code = if result.status
                                == cell_project::ProjectSessionEditStatus::Conflict
                            {
                                ProjectSessionErrorCode::RevisionConflict
                            } else {
                                error.code()
                            };
                            return scene_controller_error(code, diagnostic.message.clone());
                        }
                        let code = match result.status {
                            cell_project::ProjectSessionEditStatus::Conflict => {
                                ProjectSessionErrorCode::RevisionConflict
                            }
                            cell_project::ProjectSessionEditStatus::Unsupported => {
                                ProjectSessionErrorCode::Unsupported
                            }
                            _ => ProjectSessionErrorCode::InvalidRequest,
                        };
                        return scene_controller_error(
                            code,
                            format!("{label} 未被项目会话接受：{:?}", result.status),
                        );
                    }
                    Err(error) => return scene_port_outcome(error),
                };
                let same_binding = self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
                self.record_session_accepted(key.0, session.clone(), &accepted);
                if let Some(current_key) = self.blueprint_key()
                    && current_key.0 == key.0
                    && current_key.1 == key.1
                    && current_key.3 == key.3
                    && self.publication_bridge(
                        ProjectRevision::new(key.2),
                        ProjectRevision::new(current_key.2),
                        accepted.to.session,
                    )
                {
                    key.2 = current_key.2;
                }
                let current = same_binding
                    && self.blueprint_key() == Some(key)
                    && self.blueprint_author.generation.load(Ordering::Acquire) == generation;
                if !same_binding || self.current_project_id() != Some(key.0) {
                    return outcome("原项目 Blueprint 编辑已被会话接受");
                }
                if self
                    .active_document()
                    .is_some_and(|(asset, kind)| asset == key.1 && kind != EditorKind::Blueprint)
                {
                    if incremental {
                        self.defer_session_host_projection(key.1);
                    } else {
                        self.invalidate_scene_snapshot();
                    }
                }
                self.model.can_undo = accepted.history.can_undo;
                self.model.can_redo = accepted.history.can_redo;
                if let Some(item) = self
                    .model
                    .items
                    .iter_mut()
                    .find(|item| item.key == key.1.to_string())
                {
                    item.state = eui_components::ProjectExplorerItemState::Dirty;
                }
                if !current {
                    return outcome("Blueprint 编辑已接受；切回时重新投影");
                }
                return match delivery {
                    Some(Ok(mut snapshot)) if snapshot.edit_cursor == Some(accepted.to) => {
                        let revision = ProjectRevision::new(key.2);
                        if !self.publication_bridge(
                            snapshot.project_revision,
                            revision,
                            accepted.to.session,
                        ) {
                            self.retire_blueprint_projection();
                            return outcome("Blueprint 已接受；发布基线变化，等待重新投影");
                        }
                        Arc::make_mut(&mut snapshot).project_revision = revision;
                        let before = self.blueprint_edit_context();
                        let after = BlueprintEditContext {
                            graph: snapshot.graph,
                            project: snapshot.project,
                            asset: snapshot.asset,
                            project_revision: snapshot.project_revision,
                            document_revision: snapshot.document_revision,
                        };
                        self.blueprint_author.applied_receipt = before.map(|before| {
                            crate::blueprint_actions::BlueprintAppliedReceipt { before, after }
                        });
                        self.apply_blueprint_event(BlueprintTaskEvent::Loaded {
                            key,
                            session: Some(session.clone()),
                            cursor: Some(accepted.to),
                            result: Ok(snapshot),
                        });
                        self.blueprint_author.attempted = Some(key);
                        ProjectControllerOutcome {
                            status: format!("{label} · 会话编辑 {}", accepted.to.seq),
                            model_changed: true,
                            ..ProjectControllerOutcome::default()
                        }
                    }
                    _ => {
                        // The write is accepted even if presentation decoding failed.
                        // A later authorized session image repairs this disposable view.
                        self.blueprint_author.error =
                            Some("Blueprint 已接受，回显等待重新读取".into());
                        outcome("Blueprint 已接受，回显等待重新读取")
                    }
                };
            }
            #[cfg(feature = "memory-authoring-test")]
            BlueprintTaskEvent::SessionSaved {
                key,
                session,
                label,
                result,
            } => {
                return self.apply_document_session_publication(key.0, session, label, result);
            }
            BlueprintTaskEvent::Edited {
                key,
                generation,
                label,
                result,
                delivery,
                submission: _,
            } => {
                let current = self.blueprint_key() == Some(key)
                    && self.blueprint_author.generation.load(Ordering::Acquire) == generation;
                self.blueprint_author.pending_edit = false;
                self.blueprint_author.attempted = None;
                if current
                    && result
                        .as_ref()
                        .is_ok_and(|r| r.status == ProjectCommandStatus::Applied)
                    && let Some(Ok(delivery)) = delivery.map(|delivery| *delivery)
                {
                    let (mut snapshot, model_changed) = match delivery {
                        BlueprintEditDelivery::Full {
                            snapshot,
                            model,
                            metadata,
                            projection,
                        } if projection == self.browser_projection => {
                            self.document_metadata = metadata;
                            self.model = model;
                            self.invalidate_scene_snapshot();
                            (snapshot, true)
                        }
                        BlueprintEditDelivery::Local { snapshot, property } => {
                            let applied = result.as_ref().expect("checked Applied");
                            if property {
                                self.record_verified_author_edit(applied);
                            }
                            self.model.generation = applied.revision.value();
                            self.model.can_undo = applied.history.can_undo;
                            self.model.can_redo = applied.history.can_redo;
                            if let Some(item) = self
                                .model
                                .items
                                .iter_mut()
                                .find(|item| item.key == key.1.to_string())
                            {
                                item.state = eui_components::ProjectExplorerItemState::Dirty;
                            }
                            (snapshot, true)
                        }
                        _ => {
                            return self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                                result: result.expect("checked Applied"),
                                label,
                                effects: CommandCompletionEffects::default(),
                            });
                        }
                    };
                    self.blueprint_author.applied_receipt =
                        self.blueprint_edit_context().map(|before| {
                            crate::blueprint_actions::BlueprintAppliedReceipt {
                                before,
                                after: BlueprintEditContext {
                                    graph: snapshot.graph,
                                    project: snapshot.project,
                                    asset: snapshot.asset,
                                    project_revision: snapshot.project_revision,
                                    document_revision: snapshot.document_revision,
                                },
                            }
                        });
                    let revision = snapshot.project_revision;
                    self.document_revision = Some(revision);
                    let new_key = (key.0, key.1, revision.value(), key.3);
                    #[cfg(feature = "memory-authoring-test")]
                    {
                        Arc::make_mut(&mut snapshot).edit_cursor = self
                            .session
                            .as_ref()
                            .and_then(|source| source.author_cursor().ok())
                            .flatten();
                    }
                    self.apply_blueprint_event(BlueprintTaskEvent::Loaded {
                        key: new_key,
                        session: self.session.clone(),
                        cursor: self
                            .session
                            .as_ref()
                            .and_then(|source| source.author_cursor().ok())
                            .flatten(),
                        result: Ok(snapshot),
                    });
                    self.blueprint_author.attempted = Some(new_key);
                    return ProjectControllerOutcome {
                        status: format!("{label} · Revision {}", revision.value()),
                        model_changed,
                        ..ProjectControllerOutcome::default()
                    };
                }
                // A failed/obsolete read must never erase an already Applied write. Fall
                // back to the ordinary completion and refresh/recovery path, without retrying it.
                return match result {
                    Ok(result) if self.current_project_id() == Some(key.0) => self
                        .apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result,
                            label,
                            effects: CommandCompletionEffects::default(),
                        }),
                    Ok(_) => outcome("原项目蓝图操作已完成"),
                    Err(error) if current => {
                        self.blueprint_author.created_selection = None;
                        self.blueprint_author.error = Some(error.to_string());
                        ProjectControllerOutcome {
                            discard_submitted_edit: true,
                            ..scene_port_outcome(error)
                        }
                    }
                    Err(_) => outcome("蓝图操作目标已切换"),
                };
            }
        };
        if self.blueprint_key() != Some(key) {
            // A tab/project change invalidates the old in-flight document.
            self.blueprint_author.attempted = None;
            return outcome("蓝图文档已切换");
        }
        let discard_submitted_edit = result.is_err();
        match result {
            Ok(snapshot) => {
                if Some(snapshot.graph) != key.3 {
                    // Only an unselected first-open view may choose the canonical graph.
                    // A selected graph must retain its complete Definition/Graph identity.
                    if key.3.is_some()
                        || self
                            .blueprint_author
                            .graph_targets
                            .contains_key(&(key.0, key.1))
                    {
                        self.blueprint_author.error =
                            Some("读取结果的图身份与当前目标不一致".into());
                        return outcome("读取结果的图身份与当前目标不一致");
                    }
                    self.blueprint_author
                        .graph_targets
                        .insert((key.0, key.1), snapshot.graph);
                    key.3 = Some(snapshot.graph);
                    self.blueprint_author.attempted = Some(key);
                }
                self.blueprint_author
                    .selected_nodes
                    .retain(|id| snapshot.document.node(*id).is_some());
                if self
                    .blueprint_author
                    .selected
                    .is_some_and(|id| snapshot.document.node(id).is_none())
                {
                    self.blueprint_author.selected =
                        self.blueprint_author.selected_nodes.last().copied();
                }
                if let Some((context, previous)) = self.blueprint_author.created_selection.take()
                    && context.project == snapshot.project
                    && context.asset == snapshot.asset
                    && context.graph == snapshot.graph
                    && context.document_revision < snapshot.document_revision
                {
                    let nodes = snapshot
                        .document
                        .nodes
                        .iter()
                        .map(|n| n.id)
                        .filter(|id| !previous.contains(id))
                        .collect::<Vec<_>>();
                    if !nodes.is_empty() {
                        self.blueprint_author.selected = nodes.last().copied();
                        self.blueprint_author.selected_nodes = nodes;
                    }
                }
                self.blueprint_author.snapshot = Some(snapshot);
                self.blueprint_author.error = None;
            }
            Err(error) => {
                self.blueprint_author.snapshot = None;
                self.blueprint_author.error = Some(error.to_string());
            }
        }
        ProjectControllerOutcome {
            discard_submitted_edit,
            ..outcome(self.blueprint_status())
        }
    }
}

// A single worker receipt delivers both the accepted author graph and its UI projection.
// These are query results, not another author state or GUI-only write path.
pub(super) enum BlueprintEditDelivery {
    Full {
        snapshot: Arc<BlueprintAuthorSnapshot>,
        model: ProjectExplorerModel,
        metadata: Vec<(AssetId, String, EditorKind)>,
        projection: BrowserProjection,
    },
    Local {
        snapshot: Arc<BlueprintAuthorSnapshot>,
        property: bool,
    },
}
async fn read_blueprint_snapshot(
    session: &dyn ProjectSessionPort,
    key: (ProjectId, AssetId, u64, Option<GraphTarget>),
    select_initial: bool,
) -> Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError> {
    let author = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: key.0,
                asset: key.1,
                expected_project_revision: ProjectRevision::new(key.2),
                max_bytes: 32 * 1024 * 1024,
            },
            OperationContext::default(),
        )
        .await?;
    let fail = |message: String| {
        ProjectSessionPortError::new(
            ProjectSessionErrorCode::InvalidRequest,
            "Blueprint display",
            message,
        )
    };
    if author.project != key.0 || author.asset != key.1 || author.project_revision.value() != key.2
    {
        return Err(fail("Blueprint 作者文档身份不一致".into()));
    }
    let projection = super::author_graph::decode_owner_graph(
        &author.document.domain,
        &author.document.bytes,
        if select_initial { None } else { key.3 },
    )?;
    let graph = projection.graph;
    let document = projection.editor;
    if document.nodes.len() > 4096 || document.connections.len() > 16384 {
        return Err(fail("Blueprint 超出当前显示预算".into()));
    }
    Ok(Arc::new(BlueprintAuthorSnapshot {
        graph,
        project: key.0,
        asset: key.1,
        project_revision: author.project_revision,
        document_revision: author.document.revision,
        document: Arc::new(document),
        attachment_slot: projection.attachment_slot,
        author_definition: projection.definition,
        library_bindings: projection.library_bindings,
        spatial_local_choices: super::author_graph::spatial_local_choices(
            &author.document.domain,
            &author.document.bytes,
            key.1,
        )?,
        dirty: author.document.dirty,
        #[cfg(feature = "memory-authoring-test")]
        edit_cursor: None,
    }))
}

#[cfg(feature = "memory-authoring-test")]
async fn read_blueprint_session_snapshot(
    session: &dyn ProjectSessionPort,
    key: (ProjectId, AssetId, u64, Option<GraphTarget>),
    expected_cursor: Option<cell_project::ProjectEditCursor>,
    select_initial: bool,
) -> Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError> {
    let context = OperationContext::default();
    let advertised_cursor =
        crate::run_input::read_with_backoff(&context, || async { session.author_cursor() }).await?;
    let cursor =
        crate::run_input::read_with_backoff(&context, || async { session.edit_cursor() }).await?;
    if advertised_cursor.is_some_and(|advertised| advertised != cursor)
        || expected_cursor
            .is_some_and(|expected| expected != cursor || advertised_cursor != Some(expected))
    {
        return Err(blueprint_failure(
            ProjectSessionErrorCode::RevisionConflict,
            "Blueprint 会话编辑序列已变化",
        ));
    }
    let revision = ProjectRevision::new(key.2);
    match crate::run_input::read_with_backoff(&context, || async {
        session.session_author_image(key.0, key.1, revision, cursor, 32 * 1024 * 1024)
    })
    .await
    {
        Ok(image) => {
            if image.project != key.0
                || image.asset != key.1
                || image.published_revision != revision
                || image.cursor != cursor
            {
                return Err(blueprint_failure(
                    ProjectSessionErrorCode::InvalidTarget,
                    "Blueprint 会话作者映像身份不一致",
                ));
            }
            let projection = super::author_graph::decode_owner_graph(
                &image.document.domain,
                &image.document.bytes,
                if select_initial { None } else { key.3 },
            )?;
            let graph = projection.graph;
            let document = projection.editor;
            if document.nodes.len() > 4096 || document.connections.len() > 16384 {
                return Err(blueprint_failure(
                    ProjectSessionErrorCode::BudgetExceeded,
                    "Blueprint 超出显示预算",
                ));
            }
            Ok(Arc::new(BlueprintAuthorSnapshot {
                graph,
                project: key.0,
                asset: key.1,
                project_revision: revision,
                document_revision: image.document.revision,
                document: Arc::new(document),
                attachment_slot: projection.attachment_slot,
                author_definition: projection.definition,
                library_bindings: projection.library_bindings,
                spatial_local_choices: super::author_graph::spatial_local_choices(
                    &image.document.domain,
                    &image.document.bytes,
                    key.1,
                )?,
                dirty: image.document.dirty,
                edit_cursor: Some(cursor),
            }))
        }
        Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => {
            let snapshot = read_blueprint_snapshot(session, key, select_initial).await?;
            if crate::run_input::read_with_backoff(&context, || async { session.edit_cursor() })
                .await?
                != cursor
            {
                return Err(blueprint_failure(
                    ProjectSessionErrorCode::RevisionConflict,
                    "Blueprint 读取期间会话编辑序列已变化",
                ));
            }
            Ok(Arc::new(BlueprintAuthorSnapshot {
                edit_cursor: Some(cursor),
                ..(*snapshot).clone()
            }))
        }
        Err(error) => Err(error),
    }
}

/// Install authoritative scalar receipts into disposable projections. No body read,
/// JSON document codec or whole-graph semantic comparison occurs on this path.
#[cfg(feature = "memory-authoring-test")]
pub(super) async fn session_blueprint_receipt(
    session: &dyn ProjectSessionPort,
    baseline: &BlueprintAuthorSnapshot,
    accepted: &cell_project::ProjectSessionEditResult,
) -> Result<SessionBlueprintDelivery, ProjectSessionPortError> {
    // The accepted exact cursor/doc-version edge is authoritative. Core may have
    // authorized its old published lease across a concurrent save-only alias.
    let mut baseline = baseline.clone();
    baseline.project_revision = accepted.published_revision;
    if let Some(snapshot) = project_scalar_receipt(&baseline, accepted) {
        return Ok(SessionBlueprintDelivery {
            snapshot,
            incremental: true,
        });
    }
    let snapshot = read_blueprint_session_snapshot(
        session,
        (
            baseline.project,
            baseline.asset,
            accepted.published_revision.value(),
            Some(baseline.graph),
        ),
        Some(accepted.to),
        false,
    )
    .await?;
    Ok(SessionBlueprintDelivery {
        snapshot,
        incremental: false,
    })
}

#[cfg(feature = "memory-authoring-test")]
pub(super) struct SessionBlueprintDelivery {
    pub snapshot: Arc<BlueprintAuthorSnapshot>,
    pub incremental: bool,
}

#[cfg(feature = "memory-authoring-test")]
fn project_scalar_receipt(
    baseline: &BlueprintAuthorSnapshot,
    accepted: &cell_project::ProjectSessionEditResult,
) -> Option<Arc<BlueprintAuthorSnapshot>> {
    if baseline.edit_cursor != Some(accepted.from)
        || accepted.status != cell_project::ProjectSessionEditStatus::AcceptedInSession
        || accepted.published_revision != baseline.project_revision
    {
        return None;
    }
    if baseline.library_bindings.is_some()
        && !accepted.changes.iter().all(|change| match change {
            cell_project::ProjectChange::Semantic { asset, diff, .. }
                if *asset == baseline.asset =>
            {
                library_binding_graph_diff_proof(baseline, diff)
            }
            cell_project::ProjectChange::WorkingCopyChanged { asset, .. }
                if *asset == baseline.asset =>
            {
                true
            }
            _ => false,
        })
    {
        // A binding/slot/entity/component/declaration change needs a new complete
        // owner projection; it cannot inherit categories from the old body.
        return None;
    }
    let mut next = baseline.clone();
    let mut edits = 0usize;
    let mut author_revision = None;
    for change in &accepted.changes {
        let cell_project::ProjectChange::Semantic {
            asset,
            diff,
            before_author_revision,
            after_author_revision,
            ..
        } = change
        else {
            continue;
        };
        if *asset != baseline.asset || *before_author_revision != Some(baseline.document_revision) {
            return None;
        }
        author_revision = *after_author_revision;
        for change in &diff.changes {
            let SemanticChange::PropertyChanged {
                target,
                property,
                before: Some(SemanticValue::Text(before)),
                after: Some(SemanticValue::Text(after)),
            } = change
            else {
                continue;
            };
            if property.as_str() == "behavior.group_presentation" {
                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct GroupImage {
                    id: blueprint_editor::PresentationId,
                    group: blueprint_editor::CollapsedGroup,
                }
                if target
                    != &blueprint_editor::graph_semantic_ref(
                        baseline.asset.into_raw(),
                        baseline.graph,
                    )
                {
                    return None;
                }
                let before: GroupImage = serde_json::from_str(before).ok()?;
                let after: GroupImage = serde_json::from_str(after).ok()?;
                let mut unchanged = before.group.clone();
                unchanged.position = after.group.position;
                if before.id != after.id
                    || unchanged != after.group
                    || after
                        .group
                        .position
                        .iter()
                        .any(|value| !value.is_finite() || value.abs() > 10_000_000.)
                    || next.document.presentation.groups.get(&before.id) != Some(&before.group)
                {
                    return None;
                }
                Arc::make_mut(&mut next.document)
                    .presentation
                    .groups
                    .insert(after.id, after.group.clone());
                if let Some(definition) = next.author_definition.as_mut() {
                    let blueprint_editor::GraphTarget::Definition {
                        definition: definition_id,
                        graph: graph_id,
                    } = baseline.graph;
                    let definition = Arc::make_mut(definition);
                    if definition.id != definition_id {
                        return None;
                    }
                    let graph = definition
                        .graphs
                        .iter_mut()
                        .find(|graph| graph.id == graph_id)?;
                    if graph.data.presentation.groups.get(&before.id) != Some(&before.group) {
                        return None;
                    }
                    graph.data.presentation.groups.insert(after.id, after.group);
                }
                edits += 1;
                continue;
            }
            if matches!(
                property.as_str(),
                "behavior.variable_name" | "behavior.variable_default" | "behavior.interface_name"
            ) {
                let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                    &target.identity
                else {
                    return None;
                };
                if *document != baseline.asset.into_raw() {
                    return None;
                }
                let parts = path.as_str().split('/').collect::<Vec<_>>();
                let ["behavior", definition, collection, id] = parts.as_slice() else {
                    return None;
                };
                let definition_id = definition.parse::<blueprint_editor::DefinitionId>().ok()?;
                let definition = Arc::make_mut(next.author_definition.as_mut()?);
                if definition.id != definition_id {
                    return None;
                }
                match (property.as_str(), *collection) {
                    ("behavior.variable_name" | "behavior.variable_default", "variables") => {
                        let id = id.parse::<blueprint_editor::VariableId>().ok()?;
                        if blueprint_editor::behavior::member_ref(
                            *document,
                            definition_id,
                            "variables",
                            id,
                        ) != *target
                        {
                            return None;
                        }
                        let variable = definition.variables.iter_mut().find(|v| v.id == id)?;
                        if property.as_str() == "behavior.variable_name" {
                            let old: String = serde_json::from_str(before).ok()?;
                            if variable.name != old {
                                return None;
                            }
                            variable.name = serde_json::from_str(after).ok()?;
                        } else {
                            let old: blueprint_editor::AuthorValue =
                                serde_json::from_str(before).ok()?;
                            if variable.default != old {
                                return None;
                            }
                            variable.default = serde_json::from_str(after).ok()?;
                        }
                    }
                    ("behavior.interface_name", "interfaces") => {
                        let id = id.parse::<blueprint_editor::ExportId>().ok()?;
                        if blueprint_editor::behavior::member_ref(
                            *document,
                            definition_id,
                            "interfaces",
                            id,
                        ) != *target
                        {
                            return None;
                        }
                        let interface = definition.interfaces.iter_mut().find(|i| i.id == id)?;
                        let old: String = serde_json::from_str(before).ok()?;
                        if interface.name != old {
                            return None;
                        }
                        interface.name = serde_json::from_str(after).ok()?;
                    }
                    _ => return None,
                }
                edits += 1;
                continue;
            }
            if !property.as_str().starts_with("behavior.node_") {
                continue;
            }
            let (owner, graph, node_id) = blueprint_editor::parse_node_target(target)?;
            if owner != baseline.asset.into_raw() || graph != baseline.graph {
                return None;
            }
            let editor = Arc::make_mut(&mut next.document);
            let node = editor.node_mut(node_id)?;
            match property.as_str() {
                "behavior.node_title" => {
                    let old: String = serde_json::from_str(before).ok()?;
                    if node.title != old {
                        return None;
                    }
                    node.title = serde_json::from_str(after).ok()?;
                }
                "behavior.node_enabled" => {
                    let old: bool = serde_json::from_str(before).ok()?;
                    if node.enabled != old {
                        return None;
                    }
                    node.enabled = serde_json::from_str(after).ok()?;
                }
                "behavior.node_property" => {
                    let old: blueprint_editor::NodeProperty = serde_json::from_str(before).ok()?;
                    if node.property != old {
                        return None;
                    }
                    node.property = serde_json::from_str(after).ok()?;
                }
                "behavior.node_presentation" => {
                    let old: Option<blueprint_editor::NodePresentation> =
                        serde_json::from_str(before).ok()?;
                    if editor.presentation.nodes.get(&node_id) != old.as_ref() {
                        return None;
                    }
                    let new: Option<blueprint_editor::NodePresentation> =
                        serde_json::from_str(after).ok()?;
                    let layout = new.clone().unwrap_or_else(|| {
                        blueprint_editor::NodePresentation::for_node(
                            &blueprint_editor::NodeData::from(editor.node(node_id).unwrap()),
                            [0., 0.],
                        )
                    });
                    let node = editor.node_mut(node_id)?;
                    node.position = math::Vec2::new(layout.position[0], layout.position[1]);
                    node.size = math::Vec2::new(layout.size[0], layout.size[1]);
                    if let Some(new) = new {
                        editor.presentation.nodes.insert(node_id, new);
                    } else {
                        editor.presentation.nodes.remove(&node_id);
                    }
                }
                _ => return None,
            }
            let definition = Arc::make_mut(next.author_definition.as_mut()?);
            let blueprint_editor::GraphTarget::Definition { graph, .. } = baseline.graph;
            let graph = definition.graphs.iter_mut().find(|g| g.id == graph)?;
            *graph.data.nodes.iter_mut().find(|n| n.id == node_id)? =
                blueprint_editor::NodeData::from(editor.node(node_id)?);
            if let Some(layout) = editor.presentation.nodes.get(&node_id) {
                graph
                    .data
                    .presentation
                    .nodes
                    .insert(node_id, layout.clone());
            } else {
                graph.data.presentation.nodes.remove(&node_id);
            }
            edits += 1;
        }
    }
    if edits == 0 {
        return None;
    }
    next.document_revision = author_revision?;
    next.edit_cursor = Some(accepted.to);
    next.dirty = accepted
        .changes
        .iter()
        .rev()
        .find_map(|change| match change {
            cell_project::ProjectChange::WorkingCopyChanged { asset, dirty }
                if *asset == baseline.asset =>
            {
                Some(*dirty)
            }
            _ => None,
        })?;
    if let Some(bindings) = &next.library_bindings {
        bindings.validate(next.author_definition.as_deref()?).ok()?;
    }
    Some(Arc::new(next))
}

/// A complete Diff can carry the frozen object category projection forward
/// only when every persistent change is a scalar on this graph. The attachment
/// record proof checks the entire shell, including slot.targets, requirements,
/// binding kinds and library/import identities, with only graph data replaced.
fn library_binding_graph_diff_proof(
    baseline: &BlueprintAuthorSnapshot,
    diff: &cell_semantics::SemanticDiff,
) -> bool {
    let Some((graph_diff, _)) = graph_attachment_receipt(baseline, diff) else {
        return false;
    };
    graph_diff.changes.iter().all(|change| {
        let SemanticChange::PropertyChanged {
            target,
            property,
            before: Some(before_value),
            after: Some(after_value),
        } = change
        else {
            return false;
        };
        if property.as_str() == "blueprint.value" {
            return literal_value_alias_proof(
                baseline,
                &graph_diff,
                target,
                before_value,
                after_value,
            );
        }
        let (SemanticValue::Text(before), SemanticValue::Text(after)) = (before_value, after_value)
        else {
            return false;
        };
        let Some((owner, graph, node)) = blueprint_editor::parse_node_target(target) else {
            return false;
        };
        if owner != baseline.asset.into_raw()
            || graph != baseline.graph
            || baseline.document.node(node).is_none()
        {
            return false;
        }
        match property.as_str() {
            "behavior.node_title" | "behavior.node_enabled" | "behavior.node_presentation" => true,
            "behavior.node_property" => {
                let (Ok(before), Ok(after)) = (
                    serde_json::from_str::<blueprint_editor::NodeProperty>(before),
                    serde_json::from_str::<blueprint_editor::NodeProperty>(after),
                ) else {
                    return false;
                };
                let Some(stored) = baseline.document.node(node) else {
                    return false;
                };
                if stored.property != before {
                    return false;
                }
                match (&before, &after) {
                    (
                        blueprint_editor::NodeProperty::LibraryCall(before),
                        blueprint_editor::NodeProperty::LibraryCall(after),
                    ) => before.import == after.import && before.function_id == after.function_id,
                    _ => literal_property_keeps_binding_shape(stored.template, &before, &after),
                }
            }
            _ => false,
        }
    })
}
/// The generic semantic value is a mirror of the authoritative typed property,
/// not another edit to ignore. Require exactly one matching canonical field and
/// derive both mirror values with the domain's existing semantic projection.
fn literal_value_alias_proof(
    baseline: &BlueprintAuthorSnapshot,
    diff: &cell_semantics::SemanticDiff,
    target: &cell_semantics::SemanticRef,
    before_value: &SemanticValue,
    after_value: &SemanticValue,
) -> bool {
    let Some((owner, graph, node)) = blueprint_editor::parse_node_target(target) else {
        return false;
    };
    if owner != baseline.asset.into_raw() || graph != baseline.graph {
        return false;
    }
    let Some(stored) = baseline.document.node(node) else {
        return false;
    };
    let mut properties = diff.changes.iter().filter_map(|change| match change {
        SemanticChange::PropertyChanged {
            target: candidate,
            property,
            before: Some(SemanticValue::Text(before)),
            after: Some(SemanticValue::Text(after)),
        } if candidate == target && property.as_str() == "behavior.node_property" => {
            Some((before, after))
        }
        _ => None,
    });
    let Some((before, after)) = properties.next() else {
        return false;
    };
    if properties.next().is_some() {
        return false;
    }
    let (Ok(before), Ok(after)) = (
        serde_json::from_str::<blueprint_editor::NodeProperty>(before),
        serde_json::from_str::<blueprint_editor::NodeProperty>(after),
    ) else {
        return false;
    };
    stored.property == before
        && literal_property_keeps_binding_shape(stored.template, &before, &after)
        && blueprint_editor::BlueprintSemanticAdapter::property_semantic_value(&before)
            == *before_value
        && blueprint_editor::BlueprintSemanticAdapter::property_semantic_value(&after)
            == *after_value
}
/// These literal templates have fixed pin types and no Binding/Variable/resource
/// identity. Keep the whole attachment-shell proof above and the canonical scalar
/// receipt replay below; same enum variant alone is not sufficient (FormatText,
/// Object and all declaration/call properties still require a complete image).
fn literal_property_keeps_binding_shape(
    template: blueprint_editor::NodeTemplate,
    before: &blueprint_editor::NodeProperty,
    after: &blueprint_editor::NodeProperty,
) -> bool {
    use blueprint_editor::{NodeProperty as P, NodeTemplate as T};
    match (template, before, after) {
        (T::Float, P::Float(a), P::Float(b)) => a.is_finite() && b.is_finite(),
        (T::Integer, P::Integer(_), P::Integer(_)) | (T::Boolean, P::Boolean(_), P::Boolean(_)) => {
            true
        }
        (T::String | T::Text | T::Name, P::Text(_), P::Text(_)) => true,
        (T::Color, P::Color(a), P::Color(b)) => a.iter().chain(b).all(|value| value.is_finite()),
        (T::Vector, P::Vector(a), P::Vector(b)) => a.iter().chain(b).all(|value| value.is_finite()),
        _ => false,
    }
}
async fn read_blueprint_delivery(
    session: &dyn ProjectSessionPort,
    key: (ProjectId, AssetId, u64, Option<GraphTarget>),
    projection: BrowserProjection,
) -> Result<BlueprintEditDelivery, ProjectSessionPortError> {
    let snapshot = read_blueprint_snapshot(session, key, false).await?;
    let explorer = session.current_explorer_snapshot()?;
    if explorer.project_id != key.0 || explorer.generation != key.2 {
        return Err(blueprint_failure(
            ProjectSessionErrorCode::RevisionConflict,
            "project changed before Blueprint presentation delivery",
        ));
    }
    let metadata = document_metadata_from_snapshot(&explorer);
    let browser = if projection == BrowserProjection::Full {
        explorer
    } else {
        snapshot_from_session_projection(session, &projection)?
    };
    if browser.project_id != key.0 || browser.generation != key.2 {
        return Err(blueprint_failure(
            ProjectSessionErrorCode::RevisionConflict,
            "project changed during Blueprint presentation delivery",
        ));
    }
    let model = model_from_project_snapshot(session, &browser)
        .map_err(|e| blueprint_failure(ProjectSessionErrorCode::Internal, e))?;
    Ok(BlueprintEditDelivery::Full {
        snapshot,
        model,
        metadata,
        projection,
    })
}

fn blueprint_name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("static Blueprint name")
}
fn blueprint_failure(
    code: ProjectSessionErrorCode,
    message: impl Into<String>,
) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "Blueprint author", message)
}
/// BP4 adds a complete attachment record to the authoritative diff. Verify
/// that its only persistent difference is this graph, then keep the existing
/// strict graph/property replay comparison. No author read or partial acceptance.
fn graph_attachment_receipt(
    baseline: &BlueprintAuthorSnapshot,
    confirmed: &cell_semantics::SemanticDiff,
) -> Option<(
    cell_semantics::SemanticDiff,
    Option<blueprint_editor::BlueprintDefinition>,
)> {
    let mut graph_diff = confirmed.clone();
    let mut after_definition = None;
    for change in &confirmed.changes {
        let SemanticChange::PropertyChanged {
            target,
            property,
            before: Some(SemanticValue::Text(before)),
            after: Some(SemanticValue::Text(after)),
        } = change
        else {
            continue;
        };
        if property.as_str() != "behavior.attachment_record" {
            continue;
        }
        if after_definition.is_some() {
            return None;
        }
        let slot = baseline.attachment_slot?;
        if *target
            != blueprint_editor::attachment_authoring::attachment_ref(
                baseline.asset.into_raw(),
                slot,
            )
        {
            return None;
        }
        let before_value: serde_json::Value = serde_json::from_str(before).ok()?;
        let after_value: serde_json::Value = serde_json::from_str(after).ok()?;
        if before_value["slot_id"].as_str() != Some(slot.to_string().as_str())
            || before_value["source"]["kind"] != "inline"
        {
            return None;
        }
        let before_def: blueprint_editor::BlueprintDefinition =
            serde_json::from_value(before_value["source"]["definition"].clone()).ok()?;
        let after_def: blueprint_editor::BlueprintDefinition =
            serde_json::from_value(after_value["source"]["definition"].clone()).ok()?;
        let cached = baseline.author_definition.as_ref()?;
        if serde_json::to_string(&before_def).ok()?
            != serde_json::to_string(cached.as_ref()).ok()?
        {
            return None;
        }
        let GraphTarget::Definition { definition, graph } = baseline.graph;
        if before_def.id != definition || after_def.id != definition {
            return None;
        }
        after_def.validate(Default::default()).ok()?;
        let mut without_graph = after_def.clone();
        without_graph
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)?
            .data = before_def.graph(graph)?.clone();
        if serde_json::to_string(&without_graph).ok()? != serde_json::to_string(&before_def).ok()? {
            return None;
        }
        let mut expected = before_value;
        expected["source"]["definition"] = serde_json::to_value(&after_def).ok()?;
        if serde_json::to_string(&expected).ok()? != serde_json::to_string(&after_value).ok()? {
            return None;
        }
        after_definition = Some(after_def);
    }
    graph_diff.changes.retain(|change|!matches!(change,SemanticChange::PropertyChanged{property,..} if property.as_str()=="behavior.attachment_record"));
    Some((graph_diff, after_definition))
}
fn attachment_receipt_matches(
    baseline: &BlueprintAuthorSnapshot,
    document: &BlueprintEditor,
    expected: Option<&blueprint_editor::BlueprintDefinition>,
) -> bool {
    let Some(expected) = expected else {
        return true;
    };
    project_definition_metadata(baseline, document)
        .and_then(|d| d)
        .is_some_and(|actual| {
            serde_json::to_string(actual.as_ref()).ok() == serde_json::to_string(expected).ok()
        })
}
/// Reconcile only a confirmed position change. All other project changes still
/// use the authoritative full read. The Project result, not the GUI action, is
/// the source of both the values and author/project revisions.
fn project_moved_blueprint(
    baseline: &BlueprintAuthorSnapshot,
    result: &cell_project::ProjectCommandResult,
) -> Option<Arc<BlueprintAuthorSnapshot>> {
    let [
        cell_project::ProjectChange::Semantic {
            asset,
            diff,
            before_author_revision: Some(before_author),
            after_author_revision: Some(after_author),
        },
        cell_project::ProjectChange::WorkingCopyChanged {
            asset: dirty_asset,
            dirty: true,
        },
    ] = result.diff.changes.as_slice()
    else {
        return None;
    };
    if result.status != ProjectCommandStatus::Applied
        || *asset != baseline.asset
        || *dirty_asset != baseline.asset
        || result.diff.from_revision != baseline.project_revision
        || result.diff.to_revision != result.revision
        || *before_author != baseline.document_revision
        || before_author.checked_add(1) != Some(*after_author)
        || diff.changes.is_empty()
    {
        return None;
    }
    if baseline.library_bindings.is_some() && !library_binding_graph_diff_proof(baseline, diff) {
        return None;
    }
    let (graph_diff, attachment_definition) = graph_attachment_receipt(baseline, diff)?;
    let diff = &graph_diff;
    #[derive(Default, PartialEq)]
    struct Coordinates {
        x: Option<(f32, f32)>,
        y: Option<(f32, f32)>,
    }
    let mut coordinates = BTreeMap::<NodeId, Coordinates>::new();
    let mut graph_record = None;
    for change in &diff.changes {
        if let SemanticChange::PropertyChanged {
            target,
            property,
            before: Some(SemanticValue::Text(before)),
            after: Some(SemanticValue::Text(after)),
        } = change
            && property.as_str() == "behavior.graph_record"
        {
            if *target
                != blueprint_editor::graph_semantic_ref(baseline.asset.into_raw(), baseline.graph)
                || graph_record.replace((before, after)).is_some()
            {
                return None;
            }
            continue;
        }
        let SemanticChange::PropertyChanged {
            target,
            property,
            before: Some(SemanticValue::Number(before)),
            after: Some(SemanticValue::Number(after)),
        } = change
        else {
            return None;
        };
        let path = match &target.identity {
            cell_semantics::SemanticIdentity::DocumentPath { document, path }
                if *document == baseline.asset.into_raw()
                    && target.kind.as_str() == "blueprint.node" =>
            {
                path.as_str()
            }
            _ => return None,
        };
        let id = path
            .strip_prefix(&format!("{}/{}/", baseline.graph.graph_path(), "nodes"))?
            .parse::<NodeId>()
            .ok()?;
        if target
            != &blueprint_ref(
                baseline.asset,
                "blueprint.node",
                baseline.graph.node_path(id),
            )
        {
            return None;
        }
        let old = *before as f32;
        let new = *after as f32;
        if !before.is_finite()
            || !after.is_finite()
            || f64::from(old) != *before
            || f64::from(new) != *after
        {
            return None;
        }
        let entry = coordinates.entry(id).or_default();
        match property.as_str() {
            "blueprint.position_x" if entry.x.replace((old, new)).is_none() => {}
            "blueprint.position_y" if entry.y.replace((old, new)).is_none() => {}
            _ => return None,
        }
    }
    if let Some((before_record, after_record)) = graph_record {
        let before_data = baseline.document.to_graph_data().ok()?;
        if serde_json::to_string(&before_data).ok()? != *before_record {
            return None;
        }
        let after_data: blueprint_editor::GraphData = serde_json::from_str(after_record).ok()?;
        after_data.validate(Default::default()).ok()?;
        if after_data.nodes.len() != before_data.nodes.len() {
            return None;
        }
        let mut only_positions = after_data.clone();
        let mut expected = BTreeMap::new();
        for (old, new) in before_data.nodes.iter().zip(&after_data.nodes) {
            if old.id != new.id {
                return None;
            }
            let old_layout = before_data.node_presentation(old);
            let new_layout = after_data.node_presentation(new);
            if old_layout.size != new_layout.size {
                return None;
            }
            if let Some(original) = before_data.presentation.nodes.get(&old.id) {
                only_positions.presentation.nodes.get_mut(&old.id)?.position = original.position;
            } else if old_layout.position != new_layout.position {
                only_positions.presentation.nodes.remove(&old.id);
            }
            let mut axes = Coordinates::default();
            if old_layout.position[0] != new_layout.position[0] {
                axes.x = Some((old_layout.position[0], new_layout.position[0]));
            }
            if old_layout.position[1] != new_layout.position[1] {
                axes.y = Some((old_layout.position[1], new_layout.position[1]));
            }
            if axes.x.is_some() || axes.y.is_some() {
                expected.insert(old.id, axes);
            }
        }
        // Exact serialized comparison preserves signed zeros and ordered author fields.
        // Every non-position change must use the full owning-document read path.
        if serde_json::to_string(&only_positions).ok()? != *before_record || expected != coordinates
        {
            return None;
        }
        let document = BlueprintEditor::from_graph_data(&after_data).ok()?;
        if !attachment_receipt_matches(baseline, &document, attachment_definition.as_ref()) {
            return None;
        }
        return Some(Arc::new(BlueprintAuthorSnapshot {
            spatial_local_choices: baseline.spatial_local_choices.clone(),
            attachment_slot: baseline.attachment_slot,
            author_definition: project_definition_metadata(baseline, &document)?,
            document: Arc::new(document),
            project_revision: result.revision,
            document_revision: *after_author,
            dirty: true,
            ..baseline.clone()
        }));
    }
    // Check every changed target against the displayed author before cloning.
    for (id, change) in &coordinates {
        let node = baseline.document.node(*id)?;
        if change.x.is_some_and(|(old, _)| node.position.x != old)
            || change.y.is_some_and(|(old, _)| node.position.y != old)
        {
            return None;
        }
    }
    let mut document = (*baseline.document).clone();
    for (id, change) in coordinates {
        let node = document.node_mut(id)?;
        if let Some((_, x)) = change.x {
            node.position.x = x;
        }
        if let Some((_, y)) = change.y {
            node.position.y = y;
        }
    }
    if !attachment_receipt_matches(baseline, &document, attachment_definition.as_ref()) {
        return None;
    }
    Some(Arc::new(BlueprintAuthorSnapshot {
        graph: baseline.graph,
        project: baseline.project,
        asset: baseline.asset,
        project_revision: result.revision,
        document_revision: *after_author,
        spatial_local_choices: baseline.spatial_local_choices.clone(),
        attachment_slot: baseline.attachment_slot,
        author_definition: project_definition_metadata(baseline, &document)?,
        library_bindings: baseline.library_bindings.clone(),
        document: Arc::new(document),
        dirty: true,
        #[cfg(feature = "memory-authoring-test")]
        edit_cursor: baseline.edit_cursor,
    }))
}

fn project_definition_metadata(
    baseline: &BlueprintAuthorSnapshot,
    editor: &BlueprintEditor,
) -> Option<Option<Arc<blueprint_editor::BlueprintDefinition>>> {
    let Some(definition) = baseline.author_definition.as_ref() else {
        return Some(None);
    };
    let GraphTarget::Definition {
        definition: id,
        graph,
    } = baseline.graph;
    if definition.id != id {
        return None;
    }
    let mut projected = definition.clone();
    let record = Arc::make_mut(&mut projected)
        .graphs
        .iter_mut()
        .find(|record| record.id == graph)?;
    record.data = editor.to_graph_data().ok()?;
    projected.validate(Default::default()).ok()?;
    Some(Some(projected))
}

fn project_property_blueprint(
    baseline: &BlueprintAuthorSnapshot,
    request: &SemanticActionRequest,
    result: &cell_project::ProjectCommandResult,
) -> Option<Arc<BlueprintAuthorSnapshot>> {
    let [
        cell_project::ProjectChange::Semantic {
            asset,
            diff,
            before_author_revision: Some(before_author),
            after_author_revision: Some(after_author),
        },
        cell_project::ProjectChange::WorkingCopyChanged {
            asset: dirty_asset,
            dirty: true,
        },
    ] = result.diff.changes.as_slice()
    else {
        return None;
    };
    if result.status != ProjectCommandStatus::Applied
        || *asset != baseline.asset
        || *dirty_asset != baseline.asset
        || result.diff.from_revision != baseline.project_revision
        || result.diff.to_revision != result.revision
        || *before_author != baseline.document_revision
        || before_author.checked_add(1) != Some(*after_author)
    {
        return None;
    }
    if baseline.library_bindings.is_some() && !library_binding_graph_diff_proof(baseline, diff) {
        return None;
    }
    let (graph_diff, attachment_definition) = graph_attachment_receipt(baseline, diff)?;
    let document = BlueprintProjectAdapter::new()
        .replay_confirmed_property_for_graph_with_libraries(
            *asset,
            baseline.graph,
            *before_author,
            &baseline.document,
            &baseline.author_definition.as_ref()?.library_imports,
            request,
            &graph_diff,
        )?;
    if !attachment_receipt_matches(baseline, &document, attachment_definition.as_ref()) {
        return None;
    }
    Some(Arc::new(BlueprintAuthorSnapshot {
        graph: baseline.graph,
        project: baseline.project,
        asset: baseline.asset,
        project_revision: result.revision,
        document_revision: *after_author,
        spatial_local_choices: baseline.spatial_local_choices.clone(),
        attachment_slot: baseline.attachment_slot,
        author_definition: project_definition_metadata(baseline, &document)?,
        library_bindings: baseline.library_bindings.clone(),
        document: Arc::new(document),
        dirty: true,
        #[cfg(feature = "memory-authoring-test")]
        edit_cursor: baseline.edit_cursor,
    }))
}
impl ProjectController {
    pub fn blueprint_edit_context(&self) -> Option<BlueprintEditContext> {
        if self.blueprint_author.error.is_some() {
            return None;
        }
        self.blueprint_snapshot().map(|s| BlueprintEditContext {
            graph: s.graph,
            project: s.project,
            asset: s.asset,
            project_revision: s.project_revision,
            document_revision: s.document_revision,
        })
    }
    /// Platform-neutral source for an internal readonly author form. Asset bytes
    /// and descriptors still pass through the bound, authorized Query Port.
    pub(crate) fn behavior_author_source(
        &self,
    ) -> Result<(ProjectSessionHandle, ProjectRevision, u64), ProjectSessionPortError> {
        let session = self
            .session
            .as_ref()
            .ok_or_else(|| blueprint_failure(ProjectSessionErrorCode::NotFound, "项目已关闭"))?;
        let current = session.current_explorer_snapshot()?;
        if current.project_id != session.manifest().project_id {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::RevisionConflict,
                "行为来源会话身份已变化",
            ));
        }
        Ok((
            session.clone(),
            ProjectRevision::new(current.generation),
            self.application_session_generation(),
        ))
    }

    pub(crate) fn behavior_source_owner(&self) -> Option<(ProjectId, AssetId, ProjectRevision)> {
        self.behavior_source_owner_result().ok().flatten()
    }
    /// Distinguish a resource without a host attachment from a temporarily busy
    /// authoritative reader, so a readonly refresh never discards a valid Draft.
    pub(crate) fn behavior_source_owner_result(
        &self,
    ) -> Result<Option<(ProjectId, AssetId, ProjectRevision)>, ProjectSessionPortError> {
        let Some((asset, kind)) = self.active_document() else {
            return Ok(None);
        };
        if !matches!(
            kind,
            EditorKind::Blueprint | EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab
        ) {
            return Ok(None);
        }
        let Some(session) = self.session.as_ref() else {
            return Ok(None);
        };
        let current = session.current_explorer_snapshot()?;
        let catalog = session.current_catalog()?;
        if catalog.project_id != current.project_id {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::RevisionConflict,
                "行为来源查询的项目身份已变化",
            ));
        }
        let Some(record) = catalog.assets.get(&asset) else {
            return Ok(None);
        };
        if !matches!(
            record.kind,
            AssetKind::Blueprint | AssetKind::Scene | AssetKind::Prefab
        ) && record.kind != AssetKind::Custom("ui".into())
        {
            return Ok(None);
        }
        Ok(Some((
            catalog.project_id,
            asset,
            ProjectRevision::new(current.generation),
        )))
    }

    pub(crate) fn behavior_source_context(&self) -> Option<BehaviorSourceContext> {
        let (asset, kind) = self.active_document()?;
        self.behavior_source_owner()?;
        let (project, project_revision, document_revision, slot) = match kind {
            EditorKind::Ui => {
                let snapshot = self.ui_snapshot()?;
                let document = snapshot.document.as_ref()?;
                (
                    snapshot.project,
                    snapshot.project_revision,
                    snapshot.document_revision,
                    document.attachment.as_ref().map(|a| a.slot_id),
                )
            }
            EditorKind::Scene | EditorKind::Prefab => {
                let snapshot = self.scene_snapshot()?;
                if snapshot.scene_asset != asset {
                    return None;
                }
                (
                    snapshot.project,
                    snapshot.project_revision,
                    snapshot.author_revision,
                    snapshot.scene.attachment.as_ref().map(|a| a.slot_id),
                )
            }
            EditorKind::Blueprint => {
                let snapshot = self.blueprint_snapshot()?;
                if snapshot.asset != asset {
                    return None;
                }
                (
                    snapshot.project,
                    snapshot.project_revision,
                    snapshot.document_revision,
                    snapshot.attachment_slot,
                )
            }
            _ => return None,
        };
        let current = self.session.as_ref()?.current_explorer_snapshot().ok()?;
        if current.project_id != project || current.generation != project_revision.value() {
            return None;
        }
        let attachment_target = slot
            .map(|id| blueprint_editor::attachment_authoring::attachment_ref(asset.into_raw(), id));
        Some(BehaviorSourceContext {
            project,
            asset,
            project_revision,
            document_revision,
            target: attachment_target.clone().unwrap_or_else(|| {
                blueprint_editor::behavior::behavior_owner_ref(asset.into_raw())
            }),
            attachment_target,
            edit_cursor: behavior_source_edit_cursor(self.session.as_ref()?.as_ref()),
        })
    }

    pub(crate) fn behavior_extraction_context(
        &self,
    ) -> Option<(BlueprintEditContext, cell_semantics::SemanticRef)> {
        let context = self.blueprint_edit_context()?;
        let owner = self.behavior_source_context()?;
        if context.project != owner.project
            || context.asset != owner.asset
            || context.project_revision != owner.project_revision
            || context.document_revision != owner.document_revision
        {
            return None;
        }
        Some((context, owner.attachment_target?))
    }

    pub(crate) fn apply_behavior_slot_request(
        &mut self,
        context: BehaviorSourceContext,
        request: SemanticActionRequest,
    ) -> ProjectControllerOutcome {
        let owns_target = matches!(&request.target.identity,
            cell_semantics::SemanticIdentity::DocumentPath { document, .. }
                if *document == context.asset.into_raw());
        if !owns_target
            || !matches!(
                request.operation.as_str(),
                "behavior.slot_initial_set"
                    | "behavior.slot_initial_remove"
                    | "behavior.resource_bind"
                    | "behavior.local_bind"
            )
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "实例参数表单的操作或完整目标身份无效",
            );
        }
        self.apply_behavior_owner_request(context, request, "修改蓝图实例参数")
    }

    pub(crate) fn apply_behavior_source_request(
        &mut self,
        context: BehaviorSourceContext,
        request: SemanticActionRequest,
    ) -> ProjectControllerOutcome {
        if request.target != context.target || request.operation.as_str() != "behavior.source_set" {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "共享来源表单的操作或完整目标身份无效",
            );
        }
        self.apply_behavior_owner_request(context, request, "选择共享蓝图来源")
    }

    fn apply_behavior_owner_request(
        &mut self,
        context: BehaviorSourceContext,
        request: SemanticActionRequest,
        label: &str,
    ) -> ProjectControllerOutcome {
        if self.behavior_source_owner()
            != Some((context.project, context.asset, context.project_revision))
            || request.expected_revision != Some(context.document_revision)
            || context.edit_cursor
                != self
                    .session
                    .as_ref()
                    .and_then(|s| behavior_source_edit_cursor(s.as_ref()))
            || request.dry_run
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "行为实例表单来源已过期，请重新读取",
            );
        }
        let label = label.to_string();
        if self.has_pending_author_operation() || !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "项目未就绪或没有写权限");
        }
        let Some(session) = self.session.clone() else {
            return scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "项目已关闭");
        };
        self.dispatch_task(
            move || async move {
                let result = async {
                    if behavior_source_edit_cursor(session.as_ref()) != context.edit_cursor {
                        return Err(blueprint_failure(
                            ProjectSessionErrorCode::RevisionConflict,
                            "行为实例来源读取后，作者会话已变化",
                        ));
                    }
                    let prepared = session
                        .prepare_command(
                            ProjectCommand::ApplySemanticAction {
                                asset: context.asset,
                                request,
                            },
                            label.clone(),
                            context.project_revision,
                        )
                        .await?;
                    if session.author_cursor()? != context.edit_cursor {
                        return Err(blueprint_failure(
                            ProjectSessionErrorCode::RevisionConflict,
                            "行为实例准备期间作者会话已变化",
                        ));
                    }
                    session.apply_prepared(prepared).await
                }
                .await;
                match result {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label: label.clone(),
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            "正在校验并选择共享蓝图来源…".into(),
        )
    }

    /// Declaration/Slot forms share the same exact-context author command path
    /// as graph edits. The form owns only a Draft and never publishes a body.
    pub(crate) fn apply_behavior_author_request(
        &mut self,
        context: BlueprintEditContext,
        request: SemanticActionRequest,
        label: &str,
    ) -> ProjectControllerOutcome {
        let request_id = request.request_id;
        let mut outcome = self.apply_behavior_author_request_inner(context, request, label);
        if matches!(outcome.error_code, Some(ProjectControllerErrorCode::Session(code)) if definite_blueprint_rejection(code))
        {
            outcome.blueprint_submission = Some(Box::new(BlueprintSubmissionReceipt {
                request: request_id,
                result: BlueprintSubmissionResult::Rejected,
            }));
            outcome.discard_submitted_edit = true;
        }
        outcome
    }

    fn apply_behavior_author_request_inner(
        &mut self,
        context: BlueprintEditContext,
        request: SemanticActionRequest,
        label: &str,
    ) -> ProjectControllerOutcome {
        if self.blueprint_edit_context() != Some(context)
            || request.expected_revision != Some(context.document_revision)
            || request.dry_run
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "行为作者表单来源已过期，请重新读取",
            );
        }
        if !request.operation.as_str().starts_with("behavior.") {
            return scene_controller_error(
                ProjectSessionErrorCode::Unsupported,
                "行为表单只能提交正式行为作者命令",
            );
        }
        self.execute_blueprint_command(
            ProjectCommand::ApplySemanticAction {
                asset: context.asset,
                request,
            },
            label,
        )
    }

    /// The Project port prepares a sealed two-resource candidate and applies it
    /// once. Late Applied still flows through the normal project consumer.
    pub(crate) fn extract_behavior_to_library(
        &mut self,
        context: BlueprintEditContext,
        request: SemanticActionRequest,
        destination: cell_project::ProjectEntryRef,
        name: String,
        pin_new_reference: bool,
    ) -> ProjectControllerOutcome {
        if self.blueprint_edit_context() != Some(context)
            || request.expected_revision != Some(context.document_revision)
            || request.dry_run
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "共享提取来源已过期，请重新读取",
            );
        }
        if self.has_pending_operation() || !self.can_modify_project() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作未就绪或没有写权限",
            );
        }
        let Some(session) = self.session.clone() else {
            return scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "项目已关闭");
        };
        let generation = self.session_binding_generation;
        self.dispatch_task(
            move || async move {
                let result = async {
                    let prepared = session
                        .prepare_command(
                            ProjectCommand::ExtractDomainArtifact {
                                asset: context.asset,
                                request,
                                destination,
                                name,
                                pin_new_reference,
                            },
                            "提取共享蓝图".into(),
                            context.project_revision,
                        )
                        .await?;
                    session.apply_prepared(prepared).await
                }
                .await;
                match result {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label: "提取共享蓝图".into(),
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            format!("正在准备共享蓝图提取 · 会话{generation}…"),
        )
    }

    pub fn apply_blueprint_edit(
        &mut self,
        action: BlueprintEditAction,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_blueprint_author() {
            Ok(s) => s,
            Err(e) => return e,
        };
        if self.blueprint_edit_context() != Some(action.context) {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "蓝图编辑上下文已改变，忽略旧操作",
            );
        }
        let asset = snapshot.asset;
        let created_selection = matches!(
            &action.kind,
            BlueprintEditKind::Clone { .. }
                | BlueprintEditKind::DuplicateMany { .. }
                | BlueprintEditKind::Paste { .. }
        )
        .then(|| {
            (
                action.context,
                snapshot
                    .document
                    .nodes
                    .iter()
                    .map(|node| node.id)
                    .collect::<Vec<_>>(),
            )
        });
        let plan = match blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
            asset,
            action.context.graph,
            &snapshot.document,
            action.kind,
        ) {
            Ok(Some(plan)) => plan,
            Ok(None) => {
                if !snapshot.dirty {
                    return outcome("蓝图已保存");
                }
                return self.execute_blueprint_command(
                    ProjectCommand::CommitWorkingCopy {
                        asset,
                        message: "Save Blueprint".into(),
                    },
                    "保存蓝图",
                );
            }
            Err(error) => return scene_controller_error(error.code, error.message),
        };
        let result = self.execute_blueprint_command(
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: plan.target,
                    operation: blueprint_name(plan.operation),
                    arguments: plan.arguments,
                    expected_revision: Some(action.context.document_revision),
                    dry_run: false,
                },
            },
            plan.label,
        );
        if result.error_code.is_none() && self.blueprint_author.pending_edit {
            self.blueprint_author.created_selection = created_selection;
        }
        result
    }
    pub(super) fn invalidate_blueprint_work(&mut self) {
        self.clear_blueprint_snapshot_qualification();
        self.blueprint_author.applied_receipt = None;
        self.blueprint_author
            .generation
            .fetch_add(1, Ordering::AcqRel);
        self.blueprint_author.attempted = None;
        self.blueprint_author.error = None;
    }
    pub(super) fn blueprint_task_failed(&mut self) {
        if self.blueprint_author.pending_edit {
            self.blueprint_author.pending_edit = false;
            self.invalidate_blueprint_work();
        }
    }
    fn current_blueprint_author(
        &self,
    ) -> Result<&BlueprintAuthorSnapshot, ProjectControllerOutcome> {
        if self.has_pending_operation() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            ));
        }
        if !self.can_modify_project() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::ReadOnly,
                "项目不可写",
            ));
        }
        let s = self.blueprint_snapshot().ok_or_else(|| {
            scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "蓝图作者文档尚未加载",
            )
        })?;
        // The immutable view supplies the baseline. Live revision/permission/Head checks
        // belong to prepare_command on the worker, not two synchronous full-tree UI reads.
        Ok(s)
    }
    fn execute_blueprint_command(
        &mut self,
        command: ProjectCommand,
        label: &str,
    ) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.blueprint_author.session_edits {
            return match command {
                ProjectCommand::ApplySemanticAction { .. } => {
                    self.execute_blueprint_session_edit(command, label)
                }
                ProjectCommand::CommitWorkingCopy { .. } => {
                    self.save_blueprint_session_edits(label)
                }
                _ => scene_controller_error(
                    ProjectSessionErrorCode::Unsupported,
                    "会话模式暂不支持此蓝图命令",
                ),
            };
        }
        let snapshot = match self.current_blueprint_author() {
            Ok(s) => s,
            Err(e) => return e,
        };
        // Embedded graph edits may change host projections as well. Read the complete
        // owning document and invalidate its UI/Scene cache after Applied.
        let baseline = self
            .active_document()
            .is_some_and(|(_, kind)| kind == EditorKind::Blueprint)
            .then(|| self.blueprint_author.snapshot.as_ref().cloned())
            .flatten();
        let key = (
            snapshot.project,
            snapshot.asset,
            snapshot.project_revision.value(),
            Some(snapshot.graph),
        );
        let revision = snapshot.project_revision;
        let submission_before = BlueprintEditContext {
            project: snapshot.project,
            asset: snapshot.asset,
            graph: snapshot.graph,
            project_revision: snapshot.project_revision,
            document_revision: snapshot.document_revision,
        };
        let submission_request = match &command {
            ProjectCommand::ApplySemanticAction { request, .. } => Some(request.request_id),
            _ => None,
        };
        let generation = self.blueprint_author.generation.load(Ordering::Acquire);
        let guard = self.blueprint_author.generation.clone();
        let session = self.session.as_ref().unwrap().clone();
        let property_request = match &command {
            ProjectCommand::ApplySemanticAction { request, .. }
                if request.operation.as_str() == "blueprint.property_set" =>
            {
                Some(request.clone())
            }
            _ => None,
        };
        let label = label.to_owned();
        let projection = self.browser_projection.clone();
        self.blueprint_author.pending_edit = true;
        let mut trace = crate::authoring_diagnostics::Trace::new(
            crate::authoring_diagnostics::Domain::Blueprint,
            key.0,
            key.1,
            self.application_session_generation(),
            key.3,
        )
        .map(|trace| trace.command_metadata(&command));
        let busy = trace.and_then(|trace| {
            trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiBusyInterval)
        });
        if let Some(trace) = trace {
            drop(
                trace.point(cell_project::diagnostics::ProjectPerformanceStage::UiCommandDispatch),
            );
        }
        let outcome = self.dispatch_task(
            move || async move {
                if let Some(trace) = trace {
                    drop(
                        trace.point(
                            cell_project::diagnostics::ProjectPerformanceStage::UiWorkerAccept,
                        ),
                    );
                }
                let _round_trip = trace.and_then(|trace| {
                    trace.span(
                        cell_project::diagnostics::ProjectPerformanceStage::UiCommandRoundTrip,
                    )
                });
                #[cfg(target_arch = "wasm32")]
                yield_blueprint_feedback_frame().await;
                #[cfg(target_arch = "wasm32")]
                let web_started = js_sys::Date::now();
                let result = async {
                    let check = || {
                        if guard.load(Ordering::Acquire) == generation {
                            Ok(())
                        } else {
                            Err(blueprint_failure(
                                ProjectSessionErrorCode::Cancelled,
                                "蓝图文档已切换，取消未发布操作",
                            ))
                        }
                    };
                    check()?;
                    #[cfg(not(target_arch = "wasm32"))]
                    let started = Instant::now();
                    #[cfg(target_arch = "wasm32")]
                    let started = web_started;
                    let prepared = session
                        .prepare_command(command, label.clone(), revision)
                        .await?;
                    if let Some(trace) = &mut trace {
                        trace.prepared(prepared.preview().command_id);
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    let prepared_at = Instant::now();
                    #[cfg(target_arch = "wasm32")]
                    let prepared_at = js_sys::Date::now();
                    check()?;
                    let result = session.apply_prepared(prepared).await;
                    #[cfg(not(target_arch = "wasm32"))]
                    log::debug!(target: "cell_editor::blueprint_latency",
                        "prepare_ms={:.3} apply_ms={:.3}",
                        prepared_at.duration_since(started).as_secs_f64() * 1000.,
                        prepared_at.elapsed().as_secs_f64() * 1000.);
                    #[cfg(target_arch = "wasm32")]
                    log::info!(target: "cell_editor::blueprint_latency",
                        "project={} asset={} prepare_ms={:.2} apply_ms={:.2}",
                        key.0, key.1, prepared_at - started, js_sys::Date::now() - prepared_at);
                    result
                }
                .await;
                if let (Some(trace), Ok(result)) = (&mut trace, &result) {
                    trace.command = Some(result.command_id);
                    if result.status == cell_project::ProjectCommandStatus::Applied {
                        trace.revision = Some(result.revision);
                    }
                }
                let delivery = match &result {
                    Ok(result) if result.status == ProjectCommandStatus::Applied => {
                        if let Some((snapshot, property)) =
                            baseline.as_deref().and_then(|baseline| {
                                project_moved_blueprint(baseline, result)
                                    .map(|snapshot| (snapshot, false))
                                    .or_else(|| {
                                        property_request.as_ref().and_then(|request| {
                                            project_property_blueprint(baseline, request, result)
                                                .map(|snapshot| (snapshot, true))
                                        })
                                    })
                            })
                        {
                            Some(Ok(BlueprintEditDelivery::Local { snapshot, property }))
                        } else {
                            Some(
                                read_blueprint_delivery(
                                    session.as_ref(),
                                    (key.0, key.1, result.revision.value(), key.3),
                                    projection,
                                )
                                .await,
                            )
                        }
                    }
                    _ => None,
                };
                #[cfg(target_arch = "wasm32")]
                log::info!(target: "cell_editor::blueprint_latency",
                    "project={} asset={} local_receipt={} task_to_delivery_ms={:.2}",
                    key.0, key.1,
                    matches!(delivery.as_ref(), Some(Ok(BlueprintEditDelivery::Local { .. }))),
                    js_sys::Date::now() - web_started);
                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::Edited {
                    key,
                    generation,
                    label,
                    submission: submission_request.and_then(|request| {
                        let terminal = match &result {
                            Ok(result) if result.status == ProjectCommandStatus::Applied => {
                                BlueprintSubmissionResult::Accepted {
                                    before: submission_before,
                                    cursor: None,
                                }
                            }
                            Err(error) if definite_blueprint_rejection(error.code()) => {
                                BlueprintSubmissionResult::Rejected
                            }
                            _ => return None,
                        };
                        Some(BlueprintSubmissionReceipt {
                            request,
                            result: terminal,
                        })
                    }),
                    result,
                    delivery: delivery.map(Box::new),
                })
                .observed(trace, busy)
            },
            "正在更新 Blueprint…".into(),
        );
        if outcome.error_code.is_some() {
            self.blueprint_author.pending_edit = false;
        }
        outcome
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn execute_blueprint_session_edit(
        &mut self,
        command: ProjectCommand,
        label: &str,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_blueprint_author() {
            Ok(snapshot) => snapshot,
            Err(outcome) => return outcome,
        };
        let Some(cursor) = snapshot.edit_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "蓝图会话快照缺少冻结编辑序列，请重读",
            );
        };
        let key = (
            snapshot.project,
            snapshot.asset,
            snapshot.project_revision.value(),
            Some(snapshot.graph),
        );
        let generation = self.blueprint_author.generation.load(Ordering::Acquire);
        let baseline = snapshot.clone();
        let submission_before = BlueprintEditContext {
            project: snapshot.project,
            asset: snapshot.asset,
            graph: snapshot.graph,
            project_revision: snapshot.project_revision,
            document_revision: snapshot.document_revision,
        };
        let submission_request = match &command {
            ProjectCommand::ApplySemanticAction { request, .. } => Some(request.request_id),
            _ => None,
        };
        let guard = self.blueprint_author.generation.clone();
        let session = self.session.as_ref().unwrap().clone();
        let label = label.to_owned();
        self.blueprint_author.pending_edit = true;
        let mut trace = crate::authoring_diagnostics::Trace::new(
            crate::authoring_diagnostics::Domain::Blueprint,
            key.0,
            key.1,
            self.application_session_generation(),
            key.3,
        )
        .map(|trace| trace.command_metadata(&command));
        let busy = trace.and_then(|trace| {
            trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiBusyInterval)
        });
        if let Some(trace) = trace {
            drop(
                trace.point(cell_project::diagnostics::ProjectPerformanceStage::UiCommandDispatch),
            );
        }
        let command_id = cell_id::SystemIdGenerator.generate();
        if let Some(trace) = &mut trace {
            trace.link(command_id);
        }
        let outcome = self.dispatch_task(
            move || async move {
                if let Some(trace) = trace { drop(trace.point(cell_project::diagnostics::ProjectPerformanceStage::UiWorkerAccept)); }
                let _round_trip = trace.and_then(|trace| trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiCommandRoundTrip));
                let result = if guard.load(Ordering::Acquire) != generation {
                    Err(blueprint_failure(
                        ProjectSessionErrorCode::Cancelled,
                        "蓝图文档已切换，未发出的编辑已取消",
                    ))
                } else {
                    session
                        .accept_session_edit(
                            command_id,
                            command,
                            label.clone(),
                            ProjectRevision::new(key.2),
                            cursor,
                        )
                        .await
                };
                if let (Some(trace), Ok(result)) = (&mut trace, &result) {
                    trace.command = Some(result.command_id);
                    if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession {
                        trace.revision = Some(ProjectRevision::new(key.2));
                        trace.cursor = Some(result.to);
                    }
                }
                let (delivery, incremental) = match &result {
                    Ok(accepted)
                        if accepted.status
                            == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                    {
                        match session_blueprint_receipt(session.as_ref(), &baseline, accepted).await
                        {
                            Ok(delivery) => (Some(Ok(delivery.snapshot)), delivery.incremental),
                            Err(error) => (Some(Err(error)), false),
                        }
                    }
                    _ => (None, false),
                };
                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::SessionEdited {
                    key,
                    session: session.clone(),
                    generation,
                    label,
                    submission: submission_request.and_then(|request| {
                        let terminal = match &result {
                            Ok(result) if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession => BlueprintSubmissionResult::Accepted { before: submission_before, cursor: Some(result.to) },
                            Ok(_) => BlueprintSubmissionResult::Rejected,
                            Err(error) if definite_blueprint_rejection(error.code()) => BlueprintSubmissionResult::Rejected,
                            _ => return None,
                        };
                        Some(BlueprintSubmissionReceipt { request, result: terminal })
                    }),
                    result,
                    delivery,
                    incremental,
                }).observed(trace, busy)
            },
            "正在接受 Blueprint 编辑…".into(),
        );
        if outcome.error_code.is_some() {
            self.blueprint_author.pending_edit = false;
        }
        outcome
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn apply_document_session_publication(
        &mut self,
        project: db::ProjectId,
        session: cell_project::ProjectSessionHandle,
        label: String,
        result: Result<
            cell_project::ProjectSessionSaveResult,
            cell_project::ProjectSessionPortError,
        >,
    ) -> ProjectControllerOutcome {
        if result.as_ref().is_ok_and(|saved| {
            saved.command.status == ProjectCommandStatus::Validated
                && saved.command.diff.changes.is_empty()
        }) {
            let current = self.current_project_id() == Some(project)
                && self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
            // A clean owner publishes nothing. Its receipt retains the previous
            // saved prefix and must not acknowledge unrelated confirmed edits.
            return if current {
                if let Ok(saved) = &result {
                    self.rebase_session_ui_publication(saved);
                }
                outcome(format!("{label}: no changes to save"))
            } else {
                outcome("Original project document save completed")
            };
        }
        self.apply_session_publication(project, session, label, result)
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn save_blueprint_session_edits(&mut self, label: &str) -> ProjectControllerOutcome {
        let snapshot = match self.current_blueprint_author() {
            Ok(snapshot) => snapshot,
            Err(outcome) => return outcome,
        };
        let Some(cursor) = snapshot.edit_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "蓝图会话快照缺少冻结编辑序列，请重读",
            );
        };
        let key = (
            snapshot.project,
            snapshot.asset,
            snapshot.project_revision.value(),
            Some(snapshot.graph),
        );
        let session = self.session.as_ref().unwrap().clone();
        let label = label.to_owned();
        self.dispatch_session_save(
            move || async move {
                let result = session
                    .save_document_session_edits(
                        cell_id::SystemIdGenerator.generate(),
                        key.1,
                        label.clone(),
                        ProjectRevision::new(key.2),
                        cursor,
                    )
                    .await;
                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::SessionSaved {
                    key,
                    session: session.clone(),
                    label,
                    result,
                })
            },
            "正在保存 Blueprint 会话…".into(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    #[test]
    fn binding_shape_proof_accepts_only_matching_fixed_type_literals() {
        use blueprint_editor::{NodeProperty as P, NodeTemplate as T};
        for (template, before, after) in [
            (T::Float, P::Float(0.5), P::Float(0.75)),
            (T::Integer, P::Integer(1), P::Integer(2)),
            (T::Boolean, P::Boolean(false), P::Boolean(true)),
            (T::String, P::Text("a".into()), P::Text("b".into())),
            (T::Color, P::Color([0.; 4]), P::Color([1.; 4])),
            (T::Vector, P::Vector([0.; 3]), P::Vector([1.; 3])),
        ] {
            assert!(literal_property_keeps_binding_shape(
                template, &before, &after
            ));
        }
        for (template, before, after) in [
            (T::Float, P::Float(0.5), P::Integer(1)),
            (T::Float, P::Float(0.5), P::Float(f64::NAN)),
            (
                T::FormatText,
                P::Text("{one}".into()),
                P::Text("{one}{two}".into()),
            ),
            (T::Object, P::Object("one".into()), P::Object("two".into())),
            (
                T::GetBinding,
                P::Binding(None),
                P::Binding(Some(cell_id::SystemIdGenerator.generate())),
            ),
            (
                T::GetVariable,
                P::Variable(None),
                P::Variable(Some(cell_id::SystemIdGenerator.generate())),
            ),
            (T::Color, P::Color([0.; 4]), P::Color([f32::INFINITY; 4])),
        ] {
            assert!(!literal_property_keeps_binding_shape(
                template, &before, &after
            ));
        }
    }
    #[test]
    fn literal_alias_requires_one_exact_canonical_property_with_matching_mirror() {
        use blueprint_editor::{NodeProperty as P, NodeTemplate as T};
        let project = cell_id::SystemIdGenerator.generate();
        let asset: AssetId = cell_id::SystemIdGenerator.generate();
        let graph = GraphTarget::Definition {
            definition: cell_id::SystemIdGenerator.generate(),
            graph: cell_id::SystemIdGenerator.generate(),
        };
        let mut document = BlueprintEditor::new();
        let node = document.add_node(T::Float, math::Vec2::ZERO);
        document.node_mut(node).unwrap().property = P::Float(0.5);
        let baseline = BlueprintAuthorSnapshot {
            graph,
            project,
            asset,
            project_revision: ProjectRevision::new(1),
            document_revision: 4,
            document: Arc::new(document),
            attachment_slot: None,
            author_definition: None,
            library_bindings: None,
            spatial_local_choices: Vec::new(),
            dirty: false,
            #[cfg(feature = "memory-authoring-test")]
            edit_cursor: None,
        };
        let target = blueprint_editor::node_semantic_ref(asset.into_raw(), graph, node);
        let canonical = SemanticChange::PropertyChanged {
            target: target.clone(),
            property: blueprint_name("behavior.node_property"),
            before: Some(SemanticValue::Text(
                serde_json::to_string(&P::Float(0.5)).unwrap(),
            )),
            after: Some(SemanticValue::Text(
                serde_json::to_string(&P::Float(0.75)).unwrap(),
            )),
        };
        let mirror = SemanticChange::PropertyChanged {
            target: target.clone(),
            property: blueprint_name("blueprint.value"),
            before: Some(SemanticValue::Number(0.5)),
            after: Some(SemanticValue::Number(0.75)),
        };
        let diff = cell_semantics::SemanticDiff {
            changes: vec![canonical.clone(), mirror.clone()],
        };
        assert!(library_binding_graph_diff_proof(&baseline, &diff));
        let verify = |changes| {
            library_binding_graph_diff_proof(&baseline, &cell_semantics::SemanticDiff { changes })
        };
        assert!(!verify(vec![mirror.clone()]));
        assert!(!verify(vec![
            canonical.clone(),
            canonical.clone(),
            mirror.clone()
        ]));
        let mut forged = mirror.clone();
        if let SemanticChange::PropertyChanged { after, .. } = &mut forged {
            *after = Some(SemanticValue::Number(99.));
        }
        assert!(!verify(vec![canonical.clone(), forged]));
        let mut foreign = mirror.clone();
        if let SemanticChange::PropertyChanged { target, .. } = &mut foreign {
            *target = blueprint_editor::node_semantic_ref(
                cell_id::SystemIdGenerator.generate::<AssetId>().into_raw(),
                graph,
                node,
            );
        }
        assert!(!verify(vec![canonical.clone(), foreign]));
        let mut unknown = mirror;
        if let SemanticChange::PropertyChanged { property, .. } = &mut unknown {
            *property = blueprint_name("blueprint.unknown_scalar");
        }
        assert!(!verify(vec![canonical, unknown]));
    }
    #[test]
    fn graph_selection_has_no_fabricated_identity_before_an_author_read() {
        let controller = ProjectController::new();
        assert_eq!(controller.blueprint_graph_target(), None);
        assert!(controller.blueprint_snapshot().is_none());
    }
    #[test]
    fn completion_after_document_close_does_not_install_old_snapshot() {
        let mut controller = ProjectController::new();
        controller.active_document = None;
        let project: ProjectId = cell_id::SystemIdGenerator.generate();
        let asset: AssetId = cell_id::SystemIdGenerator.generate();
        let graph = GraphTarget::Definition {
            definition: cell_id::SystemIdGenerator.generate(),
            graph: cell_id::SystemIdGenerator.generate(),
        };
        let key = (project, asset, 4, Some(graph));
        controller.blueprint_author.attempted = Some(key);
        controller.apply_blueprint_event(BlueprintTaskEvent::Loaded {
            key,
            session: None,
            cursor: None,
            result: Ok(Arc::new(BlueprintAuthorSnapshot {
                graph,
                project,
                asset,
                project_revision: ProjectRevision::new(4),
                document_revision: 0,
                document: Arc::new(BlueprintEditor::new()),
                attachment_slot: None,
                author_definition: None,
                library_bindings: None,
                spatial_local_choices: Vec::new(),
                dirty: false,
                #[cfg(feature = "memory-authoring-test")]
                edit_cursor: None,
            })),
        });
        assert!(controller.blueprint_author.snapshot.is_none());
        assert!(controller.blueprint_author.attempted.is_none());
    }
    #[test]
    fn unknown_node_cannot_become_active_selection_without_loaded_document() {
        let mut controller = ProjectController::new();
        controller.active_document = None;
        let node: NodeId = cell_id::SystemIdGenerator.generate();
        controller.blueprint_select_node(Some(node));
        assert_eq!(controller.blueprint_author.selected, None);
    }
}

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "blueprint_read_lease_tests.rs"]
mod read_lease_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "blueprint_edit_tests.rs"]
mod edit_tests;

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "spatial_session_scope_tests.rs"]
mod spatial_session_scope_tests;
