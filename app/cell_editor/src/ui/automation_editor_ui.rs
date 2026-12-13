//! The local bridge is a bounded input adapter for the real retained Inspector.
//! Author edits remain owned by its existing Draft and Project Command handlers.
use super::*;
use crate::automation::editor_ui_protocol::{
    EDITOR_UI_OBSERVE_TTL, EditorUiAction, EditorUiContext, EditorUiGuardState, EditorUiHostIntent,
    EditorUiHostReply, EditorUiViewIdentity, FrozenEditorUiSource,
};
use crate::automation::{BridgeError, Reply};
use eui::{
    BoundedSemanticsSnapshot, GuardedSemanticsAction, SemanticsAction, SemanticsActionRequest,
    SemanticsDispatchStatus, SemanticsDispatchTicket, SemanticsLimits, SemanticsRejection,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

fn edit_context_to_ui(context: crate::blueprint_actions::BlueprintEditContext) -> EditorUiContext {
    EditorUiContext {
        project: context.project,
        asset: context.asset,
        graph: context.graph,
        project_revision: context.project_revision,
        document_revision: context.document_revision,
    }
}

#[derive(Default)]
pub(super) struct EditorUiHost {
    sequence: u64,
    observation: Option<Observation>,
    pending: Option<Pending>,
    guard_state: Rc<RefCell<Option<EditorUiGuardState>>>,
}
struct Observation {
    generation: String,
    source: FrozenEditorUiSource,
    scope: HostScope,
    snapshot: BoundedSemanticsSnapshot,
    expires: Instant,
}
#[derive(Clone, PartialEq)]
struct HostScope {
    context: EditorUiContext,
    node: blueprint_editor::NodeId,
    root: WidgetId,
    view: EditorUiViewIdentity,
    focus_generation: u64,
    origin: ViewOrigin,
}
#[derive(Clone)]
struct ViewOrigin {
    project: db::ProjectId,
    asset: db::AssetId,
    kind: EditorKind,
    ui_views: Option<crate::ui_author_view::UiAuthorViews>,
    scene_surface: Option<Rc<Cell<crate::spatial_author_document::SceneAuthorSurface>>>,
    document_root: WidgetId,
    grid: WidgetId,
    key: String,
}
impl PartialEq for ViewOrigin {
    fn eq(&self, other: &Self) -> bool {
        self.project == other.project
            && self.asset == other.asset
            && self.kind == other.kind
            && self.document_root == other.document_root
            && self.grid == other.grid
            && self.key == other.key
    }
}
impl ViewOrigin {
    fn resolve(&self, scene: &eui::UiScene) -> Result<EditorUiViewIdentity, BridgeError> {
        if self.ui_views.as_ref().is_some_and(|views| {
            views.surface() != ui_editor_frontend::author_view::UiAuthorSurface::Logic
        }) {
            return Err(error("stale_observation", "UI 作者表面已离开 Logic"));
        }
        if self.scene_surface.as_ref().is_some_and(|surface| {
            surface.get() != crate::spatial_author_document::SceneAuthorSurface::Logic
        }) {
            return Err(error("stale_observation", "Scene 作者表面已离开 Logic"));
        }
        scene
            .with_widget_bounded(self.grid, SemanticsLimits::default(), |widget| {
                let grid = widget
                    .as_any()
                    .downcast_ref::<eui_components::WorkbenchViewGrid>()
                    .ok_or_else(|| error("unsupported", "活动文档容器不支持有界观察"))?;
                let limits = SemanticsLimits::default();
                if grid.group_count() > limits.scanned_children {
                    return Err(error("budget_exceeded", "文档组超过语义预算"));
                }
                if grid.active_view_key() != Some(self.key.as_str()) {
                    return Err(error("stale_observation", "活动文档已改变"));
                }
                let group = grid.active_group_key();
                if group.is_some_and(|group| group.len() > limits.string_bytes) {
                    return Err(error("budget_exceeded", "文档组身份超过语义预算"));
                }
                Ok(EditorUiViewIdentity {
                    project: self.project,
                    asset: self.asset,
                    kind: format!("{:?}", self.kind),
                    document_root: self.document_root,
                    group: group.map(str::to_owned),
                })
            })
            .map_err(snapshot_error)?
    }
}
impl HostScope {
    fn matches_state(&self, state: &EditorUiGuardState) -> bool {
        state.live
            && state.context == Some(self.context)
            && state.selected_node == Some(self.node)
            && state.inspector_context == Some(self.context)
            && state.inspector_node == Some(self.node)
            && state.inspector_owner_is_editor
            && state.inspector_root == Some(self.root)
            && state.active_view.as_ref() == Some(&self.view)
    }
}
struct Pending {
    sequence: u64,
    operation: String,
    source: FrozenEditorUiSource,
    expires: Instant,
    live: Rc<Cell<bool>>,
    kind: PendingKind,
    phase: Phase,
}
enum PendingKind {
    Observe {
        context: EditorUiContext,
        expected_generation: Option<String>,
    },
    Perform {
        scope: HostScope,
        snapshot: BoundedSemanticsSnapshot,
        target: WidgetId,
        action: EditorUiAction,
    },
    SelectNode {
        context: EditorUiContext,
        target: cell_semantics::SemanticRef,
    },
}
enum Phase {
    AwaitFrame,
    ReadyAfterFrame,
    Selected(cell_semantics::SemanticRef),
    Queued(SemanticsDispatchTicket),
    Retiring(SemanticsDispatchTicket),
    Finished(Reply),
}
impl EditorUiHost {
    pub(super) fn needs_frame(&self) -> bool {
        self.pending.as_ref().is_some_and(|pending| {
            matches!(
                pending.phase,
                Phase::AwaitFrame | Phase::ReadyAfterFrame | Phase::Selected(_)
            ) && Instant::now() < pending.expires
        })
    }
}
fn error(code: &str, message: &str) -> BridgeError {
    BridgeError::new(code, message)
}
fn pending_reply(sequence: u64) -> Reply {
    EditorUiHostReply::Pending { sequence }.into_reply()
}
fn expired() -> BridgeError {
    error("stale_observation", "Inspector 输入租约已过期，请重新观察")
}
fn snapshot_error(error: eui::SemanticsSnapshotError) -> BridgeError {
    match error {
        eui::SemanticsSnapshotError::BudgetExceeded => {
            self::error("budget_exceeded", "Inspector 观察超过语义预算")
        }
        eui::SemanticsSnapshotError::FocusScopeBlocked => {
            self::error("view_blocked", "Inspector 正被其它输入表面阻挡")
        }
        _ => self::error("unsupported", "当前 Inspector 不支持有界语义观察"),
    }
}
fn rejected(error: SemanticsRejection) -> BridgeError {
    match error {
        SemanticsRejection::PermissionDenied => {
            self::error("permission_denied", "Inspector 输入授权已退休")
        }
        SemanticsRejection::BudgetExceeded => {
            self::error("budget_exceeded", "Inspector 输入超过语义预算")
        }
        SemanticsRejection::InputConflict => {
            self::error("input_conflict", "本帧已有其它输入；原请求没有重发")
        }
        SemanticsRejection::GuardExpired => expired(),
        SemanticsRejection::Unhandled => self::error(
            "input_unhandled",
            "原 Inspector 输入未完成，可能已聚焦或滚动；请观察原操作结果，不要重放",
        ),
        _ => self::error(
            "stale_observation",
            "Inspector 输入目标或观察已变化，请重新观察",
        ),
    }
}
fn map_guard(error: BridgeError) -> SemanticsRejection {
    match error.code.as_str() {
        "permission_denied" | "authentication_required" => SemanticsRejection::PermissionDenied,
        "budget_exceeded" => SemanticsRejection::BudgetExceeded,
        _ => SemanticsRejection::GuardChanged,
    }
}

impl CellEditor {
    /// Source kind comes from the actual owning document and active author surface.
    /// Scene Logic uses the same original source/view guard; Prefab and Layout are excluded.
    fn editor_ui_document_kind(&self) -> Option<EditorKind> {
        match self.project_controller.active_document()?.1 {
            EditorKind::Blueprint => Some(EditorKind::Blueprint),
            EditorKind::Scene
                if self.editor_documents.spatial_author_surface()
                    == Some(crate::spatial_author_document::SceneAuthorSurface::Logic) =>
            {
                Some(EditorKind::Scene)
            }
            EditorKind::Ui
                if self.ui_author_surface()
                    == Some(ui_editor_frontend::author_view::UiAuthorSurface::Logic) =>
            {
                Some(EditorKind::Ui)
            }
            _ => None,
        }
    }

    fn editor_ui_guard_state(&self) -> EditorUiGuardState {
        let context = self
            .editor_ui_document_kind()
            .and_then(|_| self.project_controller.blueprint_edit_context())
            .map(edit_context_to_ui);
        let inspector = self.blueprint_views.inspector_identity();
        let active_view = None; // Filled from bounded live Scene only at consumption.
        let project_writable = self.project_controller.has_project_write_access();
        let writes = self.automation_write_enabled();
        let project_scope = self
            .project_controller
            .current_project_id()
            .and_then(|project| {
                "project"
                    .parse::<cell_permission::ScopePath>()
                    .ok()?
                    .child(project.to_string())
                    .ok()
            });
        let perform_authorized_now = super::automation_host::authorize_host_operation(
            "editor.ui.perform",
            &[],
            project_scope.as_ref(),
            writes,
            project_writable,
        );
        EditorUiGuardState {
            session: self.project_controller.automation_session(),
            session_generation: self.project_controller.automation_generation(),
            context,
            selected_node: self.project_controller.blueprint_selected_node(),
            inspector_context: inspector.map(|(context, _)| edit_context_to_ui(context)),
            inspector_node: inspector.map(|(_, node)| node),
            active_view,
            inspector_root: self.declarative.output().id("blueprint-inspector-rows"),
            inspector_owner_is_editor: self.inspector_owner == InspectorOwner::Editor,
            project_writable,
            perform_authorized_now,
            foreign_author_pending: self.project_controller.has_pending_operation(),
            live: true,
        }
    }

    fn editor_ui_view_origin(&self) -> Result<ViewOrigin, BridgeError> {
        let (project, asset, kind, document_root, grid, key) = self
            .editor_documents
            .active_blueprint_inspector_view_identity()
            .ok_or_else(|| {
                error(
                    "unsupported",
                    "当前不是独立 Blueprint、UI Logic 或 Scene Logic 文档",
                )
            })?;
        if key.len() > SemanticsLimits::default().string_bytes {
            return Err(error("budget_exceeded", "文档身份超过语义预算"));
        }
        Ok(ViewOrigin {
            project,
            asset,
            kind,
            ui_views: (kind == EditorKind::Ui)
                .then(|| self.editor_documents.active_ui_views())
                .flatten(),
            scene_surface: (kind == EditorKind::Scene)
                .then(|| self.editor_documents.active_scene_logic_surface_identity())
                .flatten(),
            document_root,
            grid,
            key: key.to_owned(),
        })
    }

    fn editor_ui_scope(&self, context: &EditorUiContext) -> Result<HostScope, BridgeError> {
        let state = self.editor_ui_guard_state();
        if state.context.as_ref() != Some(context)
            || self.editor_ui_document_kind().is_none_or(|kind| {
                self.project_controller.active_document() != Some((context.asset, kind))
            })
            || !state.inspector_owner_is_editor
            || state.inspector_context.as_ref() != Some(context)
            || state.foreign_author_pending
        {
            return Err(error(
                "stale_observation",
                "当前 Blueprint Inspector 来源或上下文已变化",
            ));
        }
        let node = state
            .selected_node
            .filter(|node| state.inspector_node == Some(*node))
            .ok_or_else(|| error("invalid_target", "请先选择当前 Blueprint 的函数库节点"))?;
        if !self
            .project_controller
            .blueprint_snapshot()
            .is_some_and(|snapshot| {
                snapshot.document.node(node).is_some_and(|node| {
                    matches!(
                        node.property,
                        blueprint_editor::NodeProperty::LibraryCall(_)
                    )
                })
            })
        {
            return Err(error("invalid_target", "当前 Inspector 不是函数库调用节点"));
        }
        let origin = self.editor_ui_view_origin()?;
        if origin.project != context.project || origin.asset != context.asset {
            return Err(error(
                "stale_observation",
                "活动文档不属于此 Inspector 作者来源",
            ));
        }
        let view = origin.resolve(self.declarative.runtime().scene())?;
        if self.blueprint_views.semantics_interaction_blocked(
            self.declarative.runtime().scene(),
            SemanticsLimits::default(),
        ) {
            return Err(error("busy", "当前画布仍有未完成的交互"));
        }
        let root = state
            .inspector_root
            .ok_or_else(|| error("unsupported", "Inspector 字段未挂载"))?;
        Ok(HostScope {
            context: context.clone(),
            node,
            root,
            view,
            focus_generation: self.declarative.runtime().scene().focus_generation(),
            origin,
        })
    }

    fn editor_ui_snapshot(
        &self,
        scope: &HostScope,
    ) -> Result<BoundedSemanticsSnapshot, BridgeError> {
        // The EUI collector checks the actual focus scope and ancestors first;
        // a pass-through pointer layer can still fence all author input.
        let snapshot = self
            .declarative
            .runtime()
            .scene()
            .semantics_subtree_bounded(scope.root, SemanticsLimits::default())
            .map_err(snapshot_error)?;
        if !self
            .declarative
            .runtime()
            .scene()
            .overlay_manager()
            .entries()
            .is_empty()
        {
            return Err(error("view_blocked", "请先关闭工作台浮层再操作 Inspector"));
        }
        Ok(snapshot)
    }

    pub(super) fn editor_ui_intent(
        &mut self,
        operation: String,
        source: FrozenEditorUiSource,
        intent: EditorUiHostIntent,
    ) -> Reply {
        source.validate_before_dispatch(&self.editor_ui_guard_state())?;
        if self.automation_editor_ui.pending.is_some() {
            return Err(error("busy", "原 Inspector 输入尚未退休，请读取原操作"));
        }
        match intent {
            EditorUiHostIntent::Observe {
                context,
                expected_generation,
            } => self.editor_ui_stage(
                operation,
                source,
                PendingKind::Observe {
                    context,
                    expected_generation,
                },
            ),
            EditorUiHostIntent::Perform {
                context,
                expected_generation,
                target,
                action,
            } => {
                if !source.is_perform() {
                    return Err(error("permission_denied", "Inspector 输入需要独立写授权"));
                }
                action.validate()?;
                let scope = self.editor_ui_scope(&context)?;
                let snapshot = self.editor_ui_snapshot(&scope)?;
                let old = self
                    .automation_editor_ui
                    .observation
                    .as_ref()
                    .filter(|old| {
                        old.generation == expected_generation
                            && Instant::now() < old.expires
                            && old.source.same_origin_scope(&source)
                            && old.scope == scope
                            && old.snapshot == snapshot
                    })
                    .ok_or_else(|| error("stale_observation", "Inspector 观察已退休"))?;
                validate_target(&old.snapshot, target, &action)?;
                if self
                    .inspector_host
                    .blueprint
                    .semantics_target_blocked_by_draft(
                        self.declarative.runtime().scene(),
                        Some(target),
                        SemanticsLimits::default(),
                    )
                {
                    return Err(error("busy", "请先确认或取消其它属性草稿"));
                }
                let old = self
                    .automation_editor_ui
                    .observation
                    .take()
                    .expect("validated observation");
                self.editor_ui_stage(
                    operation,
                    source,
                    PendingKind::Perform {
                        scope: old.scope,
                        snapshot: old.snapshot,
                        target,
                        action,
                    },
                )
            }
            EditorUiHostIntent::SelectNode { context, target } => {
                self.automation_editor_ui.observation = None;
                self.editor_ui_stage(
                    operation,
                    source,
                    PendingKind::SelectNode { context, target },
                )
            }
        }
    }

    fn editor_ui_stage(
        &mut self,
        operation: String,
        source: FrozenEditorUiSource,
        kind: PendingKind,
    ) -> Reply {
        let sequence = self
            .automation_editor_ui
            .sequence
            .checked_add(1)
            .ok_or_else(|| error("budget_exceeded", "Inspector 输入序列已耗尽"))?;
        let expires = source
            .request_deadline()
            .ok_or_else(|| error("permission_denied", "Inspector 请求缺少原始提交期限"))?;
        if Instant::now() >= expires {
            return Err(expired());
        }
        self.automation_editor_ui.sequence = sequence;
        self.automation_editor_ui.pending = Some(Pending {
            sequence,
            operation,
            source,
            kind,
            expires,
            live: Rc::new(Cell::new(true)),
            phase: Phase::AwaitFrame,
        });
        pending_reply(sequence)
    }

    pub(super) fn editor_ui_poll(&mut self, operation: &str, sequence: u64) -> Reply {
        let Some(mut pending) = self.automation_editor_ui.pending.take() else {
            return Err(error("not_found", "Inspector 输入序列不存在"));
        };
        if pending.sequence != sequence || pending.operation != operation {
            self.automation_editor_ui.pending = Some(pending);
            return Err(error("invalid_target", "Inspector 输入序列不属于此操作"));
        }
        expire_pending(&mut pending);
        if let Phase::Finished(result) = pending.phase {
            self.automation_editor_ui.guard_state.borrow_mut().take();
            return result;
        }
        self.automation_editor_ui.pending = Some(pending);
        pending_reply(sequence)
    }

    pub(super) fn editor_ui_retire(&mut self, operation: &str, sequence: u64) -> Reply {
        if let Some(pending) = self
            .automation_editor_ui
            .pending
            .as_mut()
            .filter(|pending| pending.operation == operation && pending.sequence == sequence)
        {
            pending.live.set(false);
            match &pending.phase {
                Phase::Queued(ticket) | Phase::Retiring(ticket) => {
                    if !matches!(ticket.status(), SemanticsDispatchStatus::Dispatched { .. }) {
                        ticket.cancel();
                        pending.phase = Phase::Retiring(ticket.clone());
                    }
                }
                Phase::Finished(_) | Phase::Selected(_) => {}
                _ => pending.phase = Phase::Finished(Err(expired())),
            }
        }
        self.editor_ui_poll(operation, sequence)
    }

    pub(super) fn editor_ui_readback(&self, expected: &str) -> Reply {
        let old = self
            .automation_editor_ui
            .observation
            .as_ref()
            .filter(|old| old.generation == expected && Instant::now() < old.expires)
            .ok_or_else(|| error("stale_observation", "Inspector 观察已退休"))?;
        old.source
            .validate_before_dispatch(&self.editor_ui_guard_state())?;
        if self.editor_ui_scope(&old.scope.context)? != old.scope
            || self.editor_ui_snapshot(&old.scope)? != old.snapshot
        {
            return Err(error("stale_observation", "Inspector 观察已退休"));
        }
        Ok(serde_json::json!({"valid":true}))
    }

    pub(super) fn editor_ui_before_input(&mut self, input: &eui::UiInputFrame) {
        self.editor_ui_retire_observation_if_needed();
        if self.automation_editor_ui.pending.is_none() {
            self.automation_editor_ui.guard_state.borrow_mut().take();
            return;
        }
        let state = self.editor_ui_guard_state();
        *self.automation_editor_ui.guard_state.borrow_mut() = Some(state.clone());
        let Some(mut pending) = self.automation_editor_ui.pending.take() else {
            return;
        };
        expire_pending(&mut pending);
        if !matches!(pending.phase, Phase::AwaitFrame) {
            self.automation_editor_ui.pending = Some(pending);
            return;
        }
        let result = pending.source.validate_before_dispatch(&state);
        if let Err(error) = result {
            pending.live.set(false);
            pending.phase = Phase::Finished(Err(error));
        } else if input.events().is_empty()
            && !input.pointer_down()
            && !input.secondary_pointer_down()
            && !self.declarative.runtime().has_pending_input_transactions()
        {
            let result = self.editor_ui_dispatch(&mut pending);
            if let Err(error) = result {
                pending.live.set(false);
                pending.phase = Phase::Finished(Err(error));
            }
        } else {
            // A real user/imperative input batch owns this frame. End this
            // request rather than polling redraws until that input goes away.
            // The original batch is still consumed by the normal Runtime pass.
            pending.live.set(false);
            pending.phase = Phase::Finished(Err(error(
                "input_conflict",
                "本帧已有其它输入；原请求已结束，请重新观察，不要重放",
            )));
        }
        self.automation_editor_ui.pending = Some(pending);
    }

    fn editor_ui_dispatch(&mut self, pending: &mut Pending) -> Result<(), BridgeError> {
        match &pending.kind {
            PendingKind::Observe { .. } | PendingKind::SelectNode { .. } => {
                pending.phase = Phase::ReadyAfterFrame;
            }
            PendingKind::Perform {
                scope,
                snapshot,
                target,
                action,
            } => {
                let current = self.editor_ui_guard_state();
                if current.context != Some(scope.context)
                    || current.selected_node != Some(scope.node)
                    || current.inspector_context != Some(scope.context)
                    || current.inspector_node != Some(scope.node)
                    || !current.inspector_owner_is_editor
                    || current.inspector_root != Some(scope.root)
                    || self.editor_ui_view_origin()? != scope.origin
                {
                    return Err(error("stale_observation", "Inspector 输入前上下文已变化"));
                }
                validate_target(snapshot, *target, action)?;
                if self
                    .inspector_host
                    .blueprint
                    .semantics_target_blocked_by_draft(
                        self.declarative.runtime().scene(),
                        Some(*target),
                        SemanticsLimits::default(),
                    )
                {
                    return Err(error("busy", "其它属性草稿仍持有输入"));
                }
                let source = pending.source.clone();
                let live = pending.live.clone();
                let deadline = pending.expires;
                let observed_scope = scope.clone();
                let guard_state = self.automation_editor_ui.guard_state.clone();
                let views = self.blueprint_views.clone();
                let ticket = self
                    .declarative
                    .runtime_mut()
                    .perform_guarded_semantics_action_after_input(
                        SemanticsActionRequest {
                            target: *target,
                            action: action_semantics(action),
                        },
                        0,
                        GuardedSemanticsAction {
                            root: scope.root,
                            expected_snapshot: snapshot.clone(),
                            limits: SemanticsLimits::default(),
                            validate: Box::new(move |scene| {
                                if !live.get() || Instant::now() >= deadline {
                                    return Err(SemanticsRejection::GuardExpired);
                                }
                                let current = guard_state.borrow();
                                let mut current = current
                                    .as_ref()
                                    .ok_or(SemanticsRejection::GuardChanged)?
                                    .clone();
                                current.active_view =
                                    Some(observed_scope.origin.resolve(scene).map_err(map_guard)?);
                                if !observed_scope.matches_state(&current)
                                    || scene.focus_generation() != observed_scope.focus_generation
                                    || views.semantics_interaction_blocked(
                                        scene,
                                        SemanticsLimits::default(),
                                    )
                                {
                                    log::debug!(target: "cell_editor_bridge", "Inspector consume guard changed: scope={} focus={} canvas_blocked={}", observed_scope.matches_state(&current), scene.focus_generation() == observed_scope.focus_generation, views.semantics_interaction_blocked(scene, SemanticsLimits::default()));
                                    return Err(SemanticsRejection::GuardChanged);
                                }
                                source.validate_before_dispatch(&current).map_err(map_guard)
                            }),
                        },
                    )
                    .map_err(|_| error("input_conflict", "Inspector 输入队列已有其它事务"))?;
                pending.phase = Phase::Queued(ticket);
            }
        }
        Ok(())
    }

    pub(super) fn editor_ui_after_frame(&mut self, frame: &UiFrame) -> bool {
        let Some(mut pending) = self.automation_editor_ui.pending.take() else {
            return false;
        };
        expire_pending(&mut pending);
        let mut changed = false;
        if matches!(pending.phase, Phase::ReadyAfterFrame) {
            let result = (|| -> Result<(), BridgeError> {
                pending
                    .source
                    .validate_before_dispatch(&self.editor_ui_guard_state())?;
                match &pending.kind {
                    PendingKind::Observe {
                        context,
                        expected_generation,
                    } => {
                        let scope = self.editor_ui_scope(context)?;
                        let snapshot = self.editor_ui_snapshot(&scope)?;
                        if Instant::now() >= pending.expires {
                            return Err(expired());
                        }
                        let value = if let Some(expected) = expected_generation {
                            let old = self
                                .automation_editor_ui
                                .observation
                                .as_ref()
                                .filter(|old| {
                                    old.generation == *expected
                                        && Instant::now() < old.expires
                                        && old.source.same_origin_scope(&pending.source)
                                        && old.scope == scope
                                        && old.snapshot == snapshot
                                })
                                .ok_or_else(|| {
                                    error("stale_observation", "Inspector 观察已退休")
                                })?;
                            observation_value(old)
                        } else {
                            let observation = Observation {
                                generation: uuid::Uuid::new_v4().to_string(),
                                source: pending.source.clone(),
                                scope,
                                snapshot,
                                expires: Instant::now() + EDITOR_UI_OBSERVE_TTL,
                            };
                            let value = observation_value(&observation);
                            self.automation_editor_ui.observation = Some(observation);
                            value
                        };
                        pending.phase = Phase::Finished(Ok(value));
                    }
                    PendingKind::SelectNode { context, target } => {
                        validate_select(self, context, target)?;
                        let (_, _, node) = blueprint_editor::parse_node_target(target)
                            .expect("validated reference");
                        self.inspector_owner = InspectorOwner::Editor;
                        let outcome = self.project_controller.blueprint_select_node(Some(node));
                        self.apply_project_outcome(outcome);
                        pending.phase = Phase::Selected(target.clone());
                        changed = true;
                    }
                    _ => unreachable!(),
                }
                Ok(())
            })();
            if let Err(error) = result {
                pending.live.set(false);
                pending.phase = Phase::Finished(Err(error));
            }
        } else if let Phase::Queued(ticket) | Phase::Retiring(ticket) = &pending.phase {
            if frame.contains_semantics_dispatch(ticket) {
                let result = match ticket.status() {
                    SemanticsDispatchStatus::Pending => None,
                    SemanticsDispatchStatus::Dispatched { .. } => {
                        Some(EditorUiHostReply::ui_consumed().into_reply())
                    }
                    SemanticsDispatchStatus::Rejected(reason) => {
                        log::debug!(target: "cell_editor_bridge", "Inspector input rejected at consume: {reason:?}");
                        Some(Err(rejected(reason)))
                    }
                };
                if let Some(result) = result {
                    pending.live.set(false);
                    pending.phase = Phase::Finished(result);
                }
            }
        }
        self.automation_editor_ui.pending = Some(pending);
        changed
    }

    /// Complete only the selection already consumed by this normal frame,
    /// after its existing render establishes the actual Inspector structure.
    /// Background windows need not receive another OS redraw for this receipt.
    pub(super) fn editor_ui_after_selection_render(&mut self) {
        let Some(mut pending) = self.automation_editor_ui.pending.take() else {
            return;
        };
        if let Phase::Selected(target) = &pending.phase {
            let result = (|| {
                pending
                    .source
                    .validate_before_dispatch(&self.editor_ui_guard_state())?;
                let (_, _, node) = blueprint_editor::parse_node_target(target)
                    .ok_or_else(|| error("invalid_target", "节点引用已退休"))?;
                if self.editor_ui_scope(pending.source.context())?.node != node {
                    return Err(error("stale_observation", "Inspector 选择未建立"));
                }
                Ok(serde_json::json!({"status":"selected","selected":target,
                    "author_acceptance":"not_reported","retry_safe":false}))
            })();
            pending.phase = Phase::Finished(result);
        }
        self.automation_editor_ui.pending = Some(pending);
    }

    pub(super) fn editor_ui_retire_observation_if_needed(&mut self) {
        let session = self.project_controller.automation_session();
        let generation = self.project_controller.automation_generation();
        let context = self
            .editor_ui_document_kind()
            .and_then(|_| self.project_controller.blueprint_edit_context())
            .map(edit_context_to_ui);
        let retire = self
            .automation_editor_ui
            .observation
            .as_ref()
            .is_some_and(|old| {
                Instant::now() >= old.expires
                    || !old.source.is_live()
                    || !old.source.is_bound_to(session.as_ref(), generation)
                    || context != Some(old.scope.context)
            });
        if retire {
            if let Some(old) = self.automation_editor_ui.observation.take() {
                old.source.retire();
            }
        }
        if self
            .automation_editor_ui
            .pending
            .as_ref()
            .is_none_or(|pending| !pending.source.is_bound_to(session.as_ref(), generation))
        {
            self.automation_editor_ui.guard_state.borrow_mut().take();
        }
    }
}

fn expire_pending(pending: &mut Pending) {
    if Instant::now() < pending.expires {
        return;
    }
    pending.live.set(false);
    pending.phase = match &pending.phase {
        Phase::AwaitFrame | Phase::ReadyAfterFrame => Phase::Finished(Err(expired())),
        Phase::Queued(ticket) | Phase::Retiring(ticket) => {
            if matches!(ticket.status(), SemanticsDispatchStatus::Dispatched { .. }) {
                return;
            }
            ticket.cancel();
            Phase::Retiring(ticket.clone())
        }
        Phase::Finished(_) | Phase::Selected(_) => return,
    };
}
fn action_semantics(action: &EditorUiAction) -> SemanticsAction {
    match action {
        EditorUiAction::Focus => SemanticsAction::Focus,
        EditorUiAction::Activate => SemanticsAction::Activate,
        EditorUiAction::SetValue { value } => SemanticsAction::SetValue(value.clone()),
    }
}
fn validate_target(
    snapshot: &BoundedSemanticsSnapshot,
    target: WidgetId,
    action: &EditorUiAction,
) -> Result<(), BridgeError> {
    let node = snapshot
        .nodes
        .iter()
        .find(|node| node.id == target && node.owner == target)
        .ok_or_else(|| error("invalid_target", "目标不属于当前 Inspector 控件"))?;
    if !node.enabled
        || node.semantics.sensitive
        || !node
            .semantics
            .actions
            .contains(&action_semantics(action).kind())
    {
        return Err(error("invalid_target", "Inspector 控件当前不接受此动作"));
    }
    match action {
        EditorUiAction::SetValue { value }
            if node.semantics.role == eui::SemanticsRole::ComboBox =>
        {
            let mut options = snapshot
                .options
                .iter()
                .filter(|option| option.owner == target && option.key == *value);
            if !options.next().is_some_and(|option| option.enabled) || options.next().is_some() {
                return Err(error("invalid_target", "选项已退休、禁用或不唯一"));
            }
        }
        EditorUiAction::Activate if node.semantics.role == eui::SemanticsRole::Button => {}
        EditorUiAction::Focus
            if matches!(
                node.semantics.role,
                eui::SemanticsRole::Button | eui::SemanticsRole::ComboBox
            ) => {}
        _ => {
            return Err(error(
                "unsupported",
                "首版 Inspector 仅支持选择项、按钮和焦点",
            ));
        }
    }
    Ok(())
}
fn validate_select(
    app: &CellEditor,
    context: &EditorUiContext,
    target: &cell_semantics::SemanticRef,
) -> Result<(), BridgeError> {
    // Validate the real mounted document/group before changing even view-only
    // selection. A cached controller context does not identify the active grid.
    let origin = app.editor_ui_view_origin()?;
    if origin.project != context.project || origin.asset != context.asset {
        return Err(error("stale_observation", "活动文档不属于此节点作者来源"));
    }
    origin.resolve(app.declarative.runtime().scene())?;
    let (owner, graph, node) = blueprint_editor::parse_node_target(target).ok_or_else(|| {
        error(
            "invalid_target",
            "需要当前查询返回的完整 Blueprint 节点引用",
        )
    })?;
    if owner != context.asset.into_raw()
        || graph != context.graph
        || app.project_controller.current_project_id() != Some(context.project)
        || app.editor_ui_document_kind().is_none_or(|kind| {
            app.project_controller.active_document() != Some((context.asset, kind))
        })
        || app
            .project_controller
            .blueprint_edit_context()
            .map(edit_context_to_ui)
            .as_ref()
            != Some(context)
        || !app
            .project_controller
            .blueprint_snapshot()
            .is_some_and(|snapshot| {
                snapshot.document.node(node).is_some_and(|node| {
                    matches!(
                        node.property,
                        blueprint_editor::NodeProperty::LibraryCall(_)
                    )
                })
            })
    {
        return Err(error(
            "invalid_target",
            "节点不属于当前已加载的函数库图来源",
        ));
    }
    // Source validation and transient interaction admission are distinct. This
    // reports only a fixed busy category, never author data or draft contents.
    if app.project_controller.has_pending_operation()
        || app.blueprint_views.semantics_interaction_blocked(
            app.declarative.runtime().scene(),
            SemanticsLimits::default(),
        )
        || app
            .inspector_host
            .blueprint
            .semantics_target_blocked_by_draft(
                app.declarative.runtime().scene(),
                None,
                SemanticsLimits::default(),
            )
        || !app
            .declarative
            .runtime()
            .scene()
            .overlay_manager()
            .entries()
            .is_empty()
    {
        return Err(error("busy", "当前图仍有未完成的作者操作、交互或浮层"));
    }
    Ok(())
}
fn observation_value(observation: &Observation) -> serde_json::Value {
    let nodes = observation.snapshot.nodes.iter().map(|node| serde_json::json!({
        "target":node.id,"owner":node.owner,"parent":node.parent,"enabled":node.enabled,"focused":node.focused,
        "role":format!("{:?}",node.semantics.role),"label":node.semantics.label,"description":node.semantics.description,
        "bounds":[node.bounds.min.x,node.bounds.min.y,node.bounds.max.x,node.bounds.max.y],
        "clip":node.clip.map(|clip|[clip.min.x,clip.min.y,clip.max.x,clip.max.y]),
        "sensitive":node.semantics.sensitive,"read_only":node.semantics.read_only,
        "value":if node.semantics.sensitive {None} else {node.semantics.value.as_ref()},
        "text_selection":if node.semantics.sensitive {None} else {node.semantics.text_selection},
        "actions":node.semantics.actions.iter().filter_map(|action| match action {
            _ if node.semantics.sensitive => None,
            eui::SemanticsActionKind::Focus if matches!(node.semantics.role, eui::SemanticsRole::Button | eui::SemanticsRole::ComboBox) => Some("focus"),
            eui::SemanticsActionKind::Activate if node.semantics.role == eui::SemanticsRole::Button => Some("activate"),
            eui::SemanticsActionKind::SetValue if node.semantics.role == eui::SemanticsRole::ComboBox => Some("set_value"), _ => None,
        }).collect::<Vec<_>>(),
    })).collect::<Vec<_>>();
    let options = observation
        .snapshot
        .options
        .iter()
        .filter(|option| {
            observation
                .snapshot
                .nodes
                .iter()
                .any(|node| node.id == option.owner && !node.semantics.sensitive)
        })
        .map(|option| {
            serde_json::json!({
                "owner":option.owner,"target":option.target,"key":option.key,"label":option.label,
                "enabled":option.enabled,"selected":option.selected,
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({"observation_kind":"blueprint_inspector","context":observation.scope.context,
        "generation":observation.generation,"selected":blueprint_editor::node_semantic_ref(
            observation.scope.context.asset.into_raw(),observation.scope.context.graph,observation.scope.node),
        "root":observation.scope.root,"window_focused":observation.snapshot.window_focused,"nodes":nodes,"options":options})
}

#[cfg(test)]
fn inspector_document_history(app: &CellEditor) -> cell_project::ProjectHistoryState {
    // The inspector edits the owning document, including embedded Logic graphs.
    let (asset, _) = app.project_controller.active_document().unwrap();
    let session = app.project_controller.automation_session().unwrap();
    let documents = session.document_session().unwrap();
    let snapshot = documents.current_open_document(asset).unwrap();
    documents.document_history(snapshot.baseline).unwrap()
}

#[cfg(test)]
#[path = "automation_editor_ui_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "automation_embedded_ui_tests.rs"]
mod embedded_tests;
