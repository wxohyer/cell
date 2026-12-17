//! 组织控件持有展示租约，并排队共享作者操作。
use super::*;
use crate::organization_view as projection;
use blueprint_editor::organization::{
    Alignment, OrganizationAxis, OrganizationOperation, new_presentation_id,
};
use blueprint_editor::{CollapsedGroup, CommentBox, PresentationId, WireRoute};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
#[path = "blueprint_organization_interaction.rs"]
mod interaction;
pub(super) use interaction::{OrganizationLayoutDraft, OrganizationRegionDraft};
#[path = "blueprint_organization_properties.rs"]
mod properties;
pub(super) use properties::{
    OrganizationPropertiesControls, OrganizationPropertiesDraft, OrganizationPropertiesLease,
};

thread_local! {
    static CONTROLS: ParsedTemplate = ParsedTemplate::parse("blueprint", "organization", 1,
        include_str!("../ui/organization.eui.xml"), "").expect("organization controls");
}
/// 画布组织工具的保留式控件与模板，绑定当前图和展示上下文。
pub(super) struct OrganizationControls {
    root: eui::WidgetRef,
    template: TemplateInstance,
    context: Option<BlueprintEditContext>,
    view_key: Option<crate::blueprint_actions::BlueprintGraphViewKey>,
    pub(super) visible: bool,
}
impl OrganizationControls {
    fn is_needed(state: &State) -> bool {
        (state.author.context.is_some() || state.read_only && state.org.group_scope.is_some())
            && !state.busy
            && state.org.organization_properties.is_none()
            && (state.org.organization_layout.is_some() || state.org.group_scope.is_some())
    }
    pub(super) fn new(context: Option<BlueprintEditContext>, theme: &eui::Theme) -> Self {
        let mut template = CONTROLS.with(|t| {
            t.instantiate(&WidgetFactoryRegistry::new(), theme)
                .expect("organization controls")
        });
        let root = template.take_root();
        Self {
            root,
            template,
            context,
            view_key: context.map(BlueprintEditContext::view_key),
            visible: false,
        }
    }
    pub(super) fn visit(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.visible {
            visitor(&*self.root);
        }
    }
    pub(super) fn render(
        &self,
        renderer: &mut Renderer,
        colors: crate::blueprint_theme::CanvasColors,
    ) {
        if self.visible {
            renderer.draw_rounded_rect(
                self.root.bounds(),
                4.,
                Some(colors.palette.surface.with_alpha(235)),
                None,
            );
            renderer.render_widget(&*self.root);
        }
    }
    pub(super) fn visit_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.visible {
            visitor(&mut *self.root);
        }
    }
    pub(super) fn arrange(&mut self, bounds: Rect) {
        let preferred = self.root.preferred_size();
        let size = Vec2::new(
            preferred.x.min((bounds.width() - 16.).max(0.)),
            preferred.y.min((bounds.height() - 16.).max(0.)),
        );
        self.root.layout(
            Vec2::new(bounds.max.x - size.x - 8., bounds.min.y + 8.),
            size,
        );
    }
    pub(super) fn sync(&mut self, state: &State) {
        let preview = state.org.organization_layout.is_some();
        let group = state.org.group_scope.is_some();
        self.visible = Self::is_needed(state);
        let can_confirm = !state.read_only
            && state.operation_reason("blueprint.organize").is_none()
            && state
                .org
                .organization_layout
                .as_ref()
                .is_some_and(|layout| {
                    state
                        .organization_scope_reason(Some(&layout.operation))
                        .is_none()
                });
        fn update(
            widget: &mut dyn Widget,
            template: &TemplateInstance,
            preview: bool,
            group: bool,
            can_confirm: bool,
        ) {
            let id = widget.id();
            if let Some(visibility) = widget.as_any_mut().downcast_mut::<eui::Visibility>() {
                let show = if template.id("org-layout-actions") == Some(id) {
                    preview
                } else {
                    group
                };
                visibility.set_visibility(if show {
                    eui::WidgetVisibility::Visible
                } else {
                    eui::WidgetVisibility::Collapsed
                });
            } else if let Some(button) = widget.as_any_mut().downcast_mut::<eui::Button>() {
                button.set_enabled(if template.id("org-layout-confirm") == Some(id) {
                    can_confirm
                } else {
                    true
                });
                button.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
            }
            widget.visit_children_mut(&mut |child| {
                update(child, template, preview, group, can_confirm)
            });
        }
        update(&mut *self.root, &self.template, preview, group, can_confirm);
    }
}

#[derive(Clone)]
pub(super) enum OrganizationIntent {
    Preview(OrganizationOperation),
    Edit(OrganizationOperation),
    Enter(PresentationId),
    Leave,
    Properties(PresentationId),
    RouteName(WireRoute),
    Extract {
        nodes: Vec<NodeId>,
        name: Option<String>,
        task: bool,
        pure: bool,
    },
    /// 移除流程控制节点上的动态执行输出引脚。
    RemoveFlowPin {
        node: NodeId,
        key: u32,
    },
}
/// 一次组织菜单打开时冻结的作者、作用域、相机及菜单项映射。
#[derive(Clone)]
pub(super) struct OrganizationMenuLease {
    context: BlueprintEditContext,
    scope: Option<PresentationId>,
    geometry: CanvasGeometry,
    pub(super) menu: WidgetId,
    items: Vec<(eui::MenuItemId, OrganizationIntent)>,
}
/// 组织按钮的冻结目标集合与几何租约，防止迟到控件动作改用新选择。
#[derive(Clone)]
pub(super) struct OrganizationControlLease {
    scope: Option<PresentationId>,
    // Frozen canvases have no author geometry and can only navigate to a parent group.
    geometry: Option<CanvasGeometry>,
    layout_generation: u64,
    ids: std::collections::BTreeMap<&'static str, WidgetId>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OrganizationHit {
    Group(PresentationId),
    Wire(NodeId, usize),
}
/// 单个 route point 的本地拖动候选，保存原点位及捕获时图/几何上下文。
pub(super) struct OrganizationPointDraft {
    context: BlueprintEditContext,
    geometry: CanvasGeometry,
    pub(super) route: WireRoute,
    index: usize,
    original: [f32; 2],
    down: Vec2,
}

impl OrganizationPointDraft {
    fn update(&mut self, position: Vec2) {
        let point = Vec2::from(self.original) + (position - self.down) / self.geometry.scale;
        if point.x.abs() <= 10_000_000.
            && point.y.abs() <= 10_000_000.
            && contains(self.geometry.bounds, position)
        {
            self.route.points[self.index] = [point.x, point.y];
        }
    }
}

impl State {
    /// 松手后与普通连线共用提交、拒绝与作者交付的生命周期，不再从旧图回读拐点。
    pub(super) fn pending_route(&self) -> Option<&WireRoute> {
        let pending = self.pending.pending_wire.as_ref()?;
        match &pending.kind {
            BlueprintEditKind::Organize {
                operation: OrganizationOperation::PutRoute { route },
            } if self.author.author_context == Some(pending.context) => Some(route),
            _ => None,
        }
    }

    pub(super) fn organization_scope_reason(
        &self,
        operation: Option<&OrganizationOperation>,
    ) -> Option<String> {
        if self
            .availability
            .as_ref()
            .is_some_and(|value| value.layout_only_organization)
        {
            if !operation.is_some_and(blueprint_editor::organization::is_layout_operation) {
                return Some("当前蓝图仅支持自动排列、对齐和分布".into());
            }
            if self
                .author
                .document
                .as_ref()
                .is_some_and(|doc| !doc.presentation.groups.is_empty())
            {
                return Some("含折叠组的图暂不支持布局整理".into());
            }
        }
        None
    }
    pub(super) fn queue_organization(
        &mut self,
        context: BlueprintEditContext,
        operation: OrganizationOperation,
    ) -> bool {
        if self.author.context != Some(context)
            || self.read_only
            || self.busy
            || self.pending.pending_move.is_some()
            || self.pending.pending_field.is_some()
            || self.pending.pending_wire.is_some()
            || self.org.organization_point_draft
            || self.org.organization_region_active
            || self.org.organization_properties.is_some()
            || !self.edits.is_empty()
            || self.author.document.is_none()
            || self.operation_reason("blueprint.organize").is_some()
            || self.organization_scope_reason(Some(&operation)).is_some()
        {
            return false;
        }
        self.edits.push(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::Organize { operation },
        });
        self.epoch = self.epoch.wrapping_add(1);
        true
    }
    fn organization_intent_denial(&self, intent: &OrganizationIntent) -> Option<String> {
        match intent {
            OrganizationIntent::Preview(operation) => {
                self.organization_scope_reason(Some(operation))
            }
            OrganizationIntent::Enter(_) | OrganizationIntent::Leave => None,
            OrganizationIntent::Extract { .. } => {
                self.operation_reason("behavior.function_extract")
            }
            OrganizationIntent::RemoveFlowPin { .. } => {
                self.operation_reason("blueprint.property_set")
            }
            OrganizationIntent::Edit(operation) => self
                .operation_reason("blueprint.organize")
                .or_else(|| self.organization_scope_reason(Some(operation))),
            OrganizationIntent::Properties(_) | OrganizationIntent::RouteName(_) => self
                .operation_reason("blueprint.organize")
                .or_else(|| self.organization_scope_reason(None)),
        }
    }
    fn apply_organization_intent(
        &mut self,
        context: BlueprintEditContext,
        intent: OrganizationIntent,
    ) -> bool {
        if self.author.context != Some(context) || self.busy {
            return false;
        }
        if self.organization_intent_denial(&intent).is_some() {
            return false;
        }
        match intent {
            OrganizationIntent::Preview(operation) => self.preview_organization(context, operation),
            OrganizationIntent::Edit(operation) => self.queue_organization(context, operation),
            OrganizationIntent::Properties(id) => self.begin_organization_properties(context, id),
            OrganizationIntent::RouteName(route) => {
                self.begin_organization_route_name(context, route)
            }
            OrganizationIntent::Extract {
                nodes,
                name,
                task,
                pure,
            } => {
                if self.read_only
                    || self.pending.pending_move.is_some()
                    || self.pending.pending_field.is_some()
                    || self.pending.pending_wire.is_some()
                    || !self.edits.is_empty()
                    || nodes.is_empty()
                    || name.as_deref().is_some_and(|label| {
                        label.trim().is_empty()
                            || label.len() > blueprint_editor::organization::MAX_ORGANIZATION_TEXT
                    })
                {
                    return false;
                }
                self.edits.push(BlueprintEditAction {
                    context,
                    kind: BlueprintEditKind::ExtractFunction {
                        nodes,
                        name,
                        task,
                        pure,
                    },
                });
                self.epoch = self.epoch.wrapping_add(1);
                true
            }
            OrganizationIntent::RemoveFlowPin { node, key } => {
                if self.read_only
                    || self.pending.pending_move.is_some()
                    || self.pending.pending_field.is_some()
                    || self.pending.pending_wire.is_some()
                    || !self.edits.is_empty()
                {
                    return false;
                }
                let Some(kind) = self
                    .author.document
                    .as_ref()
                    .and_then(|document| document.node(node))
                    .and_then(|target| parse_field(target, Field::FlowRemove(key), "activate").ok())
                else {
                    return false;
                };
                self.edits.push(BlueprintEditAction { context, kind });
                self.epoch = self.epoch.wrapping_add(1);
                true
            }
            OrganizationIntent::Enter(id) => {
                if !self.author.document.as_ref().is_some_and(|d| {
                    d.presentation
                        .groups
                        .get(&id)
                        .is_some_and(|g| g.parent == self.org.group_scope)
                }) {
                    return false;
                }
                self.cancel_layout_preview();
                self.org.group_scope = Some(id);
                self.org.selected_presentation = None;
                self.select_target(None, editor_input::SelectionIntent::Replace);
                self.viewport.geometry = None;
                self.org.organization_controls = None;
                self.epoch = self.epoch.wrapping_add(1);
                true
            }
            OrganizationIntent::Leave => self.leave_group(),
        }
    }

    fn leave_group(&mut self) -> bool {
        let Some(group) = self
            .org.group_scope
            .and_then(|id| self.author.document.as_ref()?.presentation.groups.get(&id))
        else {
            return false;
        };
        let parent = group.parent;
        self.cancel_layout_preview();
        self.org.group_scope = parent;
        self.org.selected_presentation = None;
        self.select_target(None, editor_input::SelectionIntent::Replace);
        self.viewport.geometry = None;
        self.org.organization_controls = None;
        self.epoch = self.epoch.wrapping_add(1);
        true
    }
}

impl BlueprintViews {
    /// 菜单关闭后焦点可能留在布局按钮或暂时为空，取消意图仍归已展示的布局预览。
    pub fn cancel_presented_layout(&self, scene: &mut eui::UiScene) -> bool {
        if scene.overlay_keyboard_owned() || self.node_search_open() {
            return false;
        }
        let mut state = self.state.borrow_mut();
        let Some(lease) = &state.org.organization_controls else {
            return false;
        };
        let Some(geometry) = lease.geometry else {
            return false;
        };
        if state.org.organization_layout.is_none()
            || state.org.organization_properties.is_some()
            || state.author.context != Some(geometry.context)
            || state.viewport.geometry != Some(geometry)
            || lease.layout_generation != state.org.organization_layout_generation
            || state.org.group_scope != lease.scope
            || scene.focused_widget().is_some_and(|id| {
                id != geometry.widget && !lease.ids.values().any(|control| *control == id)
            })
        {
            return false;
        }
        state.cancel_layout_preview();
        drop(state);
        scene.request_focus(geometry.widget);
        self.invalidate_changed_views(scene);
        true
    }

    pub fn submit_function_extraction(
        &self,
        context: BlueprintEditContext,
        nodes: Vec<NodeId>,
        name: String,
        task: bool,
        pure: bool,
    ) -> bool {
        self.state.borrow_mut().apply_organization_intent(
            context,
            OrganizationIntent::Extract {
                nodes,
                name: Some(name),
                task,
                pure,
            },
        )
    }
    /// 组合根可在自己的菜单或工具栏提供相同工具。
    pub fn submit_organization(
        &self,
        context: BlueprintEditContext,
        operation: OrganizationOperation,
    ) -> bool {
        self.state
            .borrow_mut()
            .queue_organization(context, operation)
    }
    pub fn organization_scope(&self) -> Option<PresentationId> {
        self.state.borrow().org.group_scope
    }
    pub fn enter_organization_group(
        &self,
        context: BlueprintEditContext,
        id: PresentationId,
    ) -> bool {
        self.state
            .borrow_mut()
            .apply_organization_intent(context, OrganizationIntent::Enter(id))
    }
    pub fn leave_organization_group(&self, context: BlueprintEditContext) -> bool {
        self.state
            .borrow_mut()
            .apply_organization_intent(context, OrganizationIntent::Leave)
    }
    pub fn organization_breadcrumbs(&self) -> Vec<(PresentationId, String)> {
        let state = self.state.borrow();
        let Some(document) = &state.author.document else {
            return vec![];
        };
        let mut result = vec![];
        let mut scope = state.org.group_scope;
        while let Some(id) = scope {
            if result.len() >= 64 {
                break;
            }
            let Some(group) = document.presentation.groups.get(&id) else {
                break;
            };
            result.push((id, group.title.clone()));
            scope = group.parent;
        }
        result.reverse();
        result
    }
    pub(super) fn handle_organization_action(&self, action: &UiAction) -> bool {
        if self.handle_organization_properties_action(action) {
            return true;
        }
        let mut state = self.state.borrow_mut();
        if state.org.organization_properties.is_some() {
            return state
                .org.organization_controls
                .as_ref()
                .is_some_and(|lease| lease.ids.values().any(|id| *id == action.source))
                || state
                    .org.organization_menu
                    .as_ref()
                    .is_some_and(|lease| lease.menu == action.source);
        }
        if let Some(lease) = state
            .org.organization_menu
            .clone()
            .filter(|l| l.menu == action.source)
        {
            let combined = state
                .debug_surface.debug_menu
                .is_some_and(|menu| menu.menu == action.source)
                || state
                    .event_once_menu
                    .is_some_and(|menu| menu.menu == action.source);
            if action.kind == UiActionKind::Dismissed {
                state.org.organization_menu = None;
                state.context_flow_pin = None;
                return !combined;
            }
            if action.kind != UiActionKind::SelectionChanged {
                return false;
            }
            let UiActionValue::Selection {
                key: Some(UiSelectionKey::StableId(id)),
                ..
            } = &action.value
            else {
                return false;
            };
            state.org.organization_menu = None;
            state.context_flow_pin = None;
            let Some((_, intent)) = lease.items.into_iter().find(|(item, _)| item == id) else {
                return !combined;
            };
            if state.viewport.geometry == Some(lease.geometry)
                && state.author.context == Some(lease.context)
                && state.org.group_scope == lease.scope
            {
                state.apply_organization_intent(lease.context, intent);
            }
            if combined {
                state.event_once_menu = None;
                if state.debug_surface.debug_menu.take().is_some() {
                    state.debug_surface.debug.epoch = state.debug_surface.debug.epoch.wrapping_add(1);
                }
            }
            state.epoch = state.epoch.wrapping_add(1);
            return true;
        }
        let Some(lease) = state.org.organization_controls.clone() else {
            return false;
        };
        let Some((&key, _)) = lease.ids.iter().find(|(_, id)| **id == action.source) else {
            return false;
        };
        if let Some(geometry) = lease.geometry {
            if state.author.context != Some(geometry.context) || state.viewport.geometry != Some(geometry) {
                return false;
            }
        } else if key != "org-back" || !state.read_only || state.author.context.is_some() {
            return false;
        }
        if state.org.group_scope != lease.scope || action.kind != UiActionKind::Activated || state.busy {
            return false;
        }
        match key {
            "org-layout-confirm"
                if lease.layout_generation == state.org.organization_layout_generation
                    && state.operation_reason("blueprint.organize").is_none() =>
            {
                state.confirm_layout_preview();
            }
            "org-layout-cancel"
                if lease.layout_generation == state.org.organization_layout_generation
                    && state.org.organization_layout.is_some() =>
            {
                state.cancel_layout_preview();
            }
            "org-back" => {
                state.leave_group();
            }
            _ => {}
        }
        true
    }
}

fn selected_edge(
    document: &BlueprintEditor,
    wire: Option<(NodeId, BlueprintPinId)>,
) -> Option<&blueprint_editor::BlueprintConnection> {
    let (node, pin) = wire?;
    let index = document.node(node)?.pin_index(pin)?;
    document
        .connections
        .iter()
        .find(|edge| edge.to_node == node && edge.to_pin == index)
}
fn comment_operation(
    document: &BlueprintEditor,
    nodes: &[NodeId],
    empty_anchor: Option<Vec2>,
) -> Option<OrganizationOperation> {
    let (position, size) = if nodes.is_empty() {
        let anchor = empty_anchor?;
        ([anchor.x, anchor.y], [280., 160.])
    } else {
        selection_bounds(document, nodes)?
    };
    Some(OrganizationOperation::PutComment {
        comment: CommentBox {
            id: new_presentation_id(),
            title: "区块".into(),
            position,
            size,
            color: [0.22, 0.43, 0.58, 0.18],
            members: nodes.to_vec(),
        },
    })
}

fn selection_bounds(document: &BlueprintEditor, nodes: &[NodeId]) -> Option<([f32; 2], [f32; 2])> {
    if nodes.is_empty() {
        return None;
    }
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for id in nodes {
        let node = document.node(*id)?;
        min.x = min.x.min(node.position.x);
        min.y = min.y.min(node.position.y);
        let size = BlueprintPaint::projected_size(node);
        max.x = max.x.max(node.position.x + size.x);
        max.y = max.y.max(node.position.y + size.y);
    }
    min -= Vec2::new(24., 44.);
    max += Vec2::splat(24.);
    Some(([min.x, min.y], [max.x - min.x, max.y - min.y]))
}

impl View {
    pub(super) fn quick_create_comment(&mut self, document: &BlueprintEditor) -> bool {
        if self.node_search.visible() || self.inline_editor.field.is_some() {
            return false;
        }
        let context = {
            let state = self.state.borrow();
            if state.debug_surface.graph_trial || state.org.organization_layout.is_some() {
                return false;
            }
            state.author.context
        };
        let Some(geometry) = context.and_then(|context| self.capture_gesture_geometry(context)) else {
            return false;
        };
        let anchor = (geometry.bounds.min + geometry.bounds.max) * 0.5 - geometry.origin;
        let anchor = anchor / geometry.scale - Vec2::new(140., 80.);
        let mut state = self.state.borrow_mut();
        let Some(operation) = comment_operation(document, &state.selection.selected_nodes, Some(anchor)) else {
            return false;
        };
        if let Some(reason) = state.organization_scope_reason(Some(&operation)) {
            state.ui_feedback.push(reason);
            return true;
        }
        state.queue_organization(geometry.context, operation)
    }

    pub(super) fn organization_layout_pending(&self) -> bool {
        if !matches!(self.kind, Kind::Canvas) {
            return false;
        }
        let state = self.state.borrow();
        self.org.presented_group_scope != state.org.group_scope
            || self.org.presented_layout_generation != state.org.organization_layout_generation
            || self.org.organization_controls.visible != OrganizationControls::is_needed(&state)
            || self
                .org.organization_properties_controls
                .as_ref()
                .map(|controls| controls.generation)
                != state
                    .org.organization_properties
                    .as_ref()
                    .map(|draft| draft.generation)
    }

    pub(super) fn cancel_organization_point(&mut self) {
        if self.org.organization_point_draft.take().is_some() {
            self.state.borrow_mut().org.organization_point_draft = false;
            self.interaction.release_pointer_pending = true;
            self.dirty = true;
        }
    }
    pub(super) fn retire_stale_organization_point(&mut self) {
        let stale = self.org.organization_point_draft.as_ref().is_some_and(|draft| {
            let state = self.state.borrow();
            state.author.context != Some(draft.context)
                || state.viewport.geometry != Some(draft.geometry)
                || state.read_only
                || state.busy
        });
        if stale {
            self.cancel_organization_point();
        }
    }
    pub(super) fn handle_organization_point(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &editor_input::PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        if self.org.organization_point_draft.is_some() {
            match pointer.phase {
                editor_input::PointerPhase::Update => {
                    let draft = self.org.organization_point_draft.as_mut().unwrap();
                    draft.update(pointer.position);
                    self.dirty = true;
                    ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                editor_input::PointerPhase::End => {
                    if pointer.button != eui::PointerButton::Primary {
                        ctx.stop_propagation();
                        return true;
                    }
                    let mut draft = self.org.organization_point_draft.take().unwrap();
                    // 最后一次位移可能只随 End 到达。
                    draft.update(pointer.position);
                    let mut state = self.state.borrow_mut();
                    state.org.organization_point_draft = false;
                    if draft.route.points[draft.index] != draft.original {
                        let operation = OrganizationOperation::PutRoute { route: draft.route };
                        if state.queue_organization(draft.context, operation.clone()) {
                            state.pending.pending_wire = Some(PendingWire {
                                context: draft.context,
                                kind: BlueprintEditKind::Organize { operation },
                                accepted: false,
                            });
                        }
                    }
                    self.dirty = true;
                    ctx.set_cursor_icon(eui::CursorIcon::Default);
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                editor_input::PointerPhase::Cancel | editor_input::PointerPhase::Leave => {
                    self.cancel_organization_point();
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                _ => return true,
            }
        }
        if pointer.phase != editor_input::PointerPhase::Begin
            || pointer.button != eui::PointerButton::Primary
            || self.interaction.gesture.is_some()
            || self.inline_editor.field.is_some()
        {
            return false;
        }
        let context = self
            .state
            .borrow()
            .author.context
            .filter(|context| self.editable(*context));
        let Some(context) = context else {
            return false;
        };
        let Some(geometry) = self.capture_gesture_geometry(context) else {
            return false;
        };
        if document.presentation.routes.is_empty() {
            return false;
        }
        // Match exactly the visible, hovered edge, even when several wires
        // terminate on the same execution input. Nodes occlude handles.
        let Some(edge) =
            self.hit_wire_edge(document, pointer.position, geometry.origin, geometry.scale)
        else {
            return false;
        };
        let Some(route) = self.presented_wire_route(document, &edge, None) else {
            return false;
        };
        let Some(index) = projection::nearest_route_point(
            route,
            pointer.position,
            geometry.origin,
            geometry.scale,
        ) else {
            return false;
        };
        if self
            .state
            .borrow()
            .organization_scope_reason(None)
            .is_some()
        {
            return false;
        }
        self.org.organization_point_draft = Some(OrganizationPointDraft {
            context,
            geometry,
            route: route.clone(),
            index,
            original: route.points[index],
            down: pointer.position,
        });
        self.state.borrow_mut().org.organization_point_draft = true;
        ctx.capture_pointer();
        ctx.request_focus();
        ctx.request_paint();
        ctx.stop_propagation();
        true
    }
    /// 基础连线、选中、悬停和执行流光共用布线点草稿及当前作用域。
    pub(super) fn presented_wire_route<'a>(
        &'a self,
        document: &'a BlueprintEditor,
        edge: &BlueprintConnection,
        pending: Option<&'a WireRoute>,
    ) -> Option<&'a WireRoute> {
        if document.presentation.routes.is_empty()
            || !projection::edge_inside_scope(document, self.state.borrow().org.group_scope, edge)
        {
            return None;
        }
        self.org
            .organization_point_draft
            .as_ref()
            .map(|draft| &draft.route)
            .or(pending)
            .filter(|route| {
                projection::connection_data(document, edge).as_ref() == Some(&route.connection)
            })
            .or_else(|| projection::route_for_edge(document, edge))
    }

    pub(super) fn draw_organized_wire_emphasis(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        state: &State,
        origin: Vec2,
        scale: f32,
    ) {
        use crate::blueprint_paint::WireEmphasis;

        let selected = state
            .selection
            .selected_wire
            .and_then(|(node, pin)| Some((node, document.node(node)?.pin_index(pin)?)));
        let hovered = self.hover.hovered_wire;
        let dragging = self
            .org
            .organization_point_draft
            .as_ref()
            .map(|draft| &draft.route)
            .or_else(|| state.pending_route());
        if selected.is_none() && hovered.is_none() && dragging.is_none() {
            return;
        }
        let preview = self.wire_preview(document);
        let positions = self.organization_group_positions(document);
        let sizes = self.organization_group_size_preview();
        // 多条执行分支可汇入同一输入。悬停只强调命中的边，选中则标明断开命令影响的全部边。
        for edge in &document.connections {
            let emphasis = if Some((edge.to_node, edge.to_pin)) == selected
                || dragging.is_some_and(|route| {
                    projection::connection_data(document, edge).as_ref() == Some(&route.connection)
                }) {
                WireEmphasis::Selected
            } else if Some(*edge) == hovered {
                WireEmphasis::Hover
            } else {
                continue;
            };
            if preview.is_some_and(|p| p.hides(edge)) {
                continue;
            }
            let (Some(from), Some(to)) =
                (document.node(edge.from_node), document.node(edge.to_node))
            else {
                continue;
            };
            let start = self.pin_position(from, edge.from_pin, origin, scale);
            let end = self.pin_position(to, edge.to_pin, origin, scale);
            let Some((start, end)) = projection::wire_endpoints_with_geometry(
                document,
                state.org.group_scope,
                edge,
                (start, end),
                (origin, scale),
                &positions,
                &sizes,
            ) else {
                continue;
            };
            BlueprintPaint::draw_themed_routed_wire(
                self.colors(),
                renderer,
                start,
                end,
                edge.data_type,
                self.presented_wire_route(document, edge, state.pending_route()),
                (self.route_origin(edge, origin, scale), scale),
                emphasis,
            );
            if let Some(target) = to.pin(edge.to_pin) {
                BlueprintPaint::draw_conversion_mark(
                    self.colors(),
                    renderer,
                    end,
                    edge.data_type,
                    target.data_type,
                    scale,
                );
            }
        }
    }
    pub(super) fn organization_context_release(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &editor_input::PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        let Some((start, context)) = self.org.organization_secondary_start else {
            return false;
        };
        if pointer.phase == editor_input::PointerPhase::Update
            && pointer.position.distance(start) > 4.
            || matches!(
                pointer.phase,
                editor_input::PointerPhase::Cancel | editor_input::PointerPhase::Leave
            )
            || self.state.borrow().author.context != Some(context)
        {
            self.org.organization_secondary_start = None;
            return false;
        }
        if pointer.phase != editor_input::PointerPhase::End
            || pointer.button != eui::PointerButton::Secondary
        {
            return false;
        }
        self.org.organization_secondary_start = None;
        if pointer.position.distance(start) > 4. {
            return false;
        }
        self.interaction.drag = None;
        self.interaction.gesture = None;
        ctx.release_pointer();
        let (origin, scale) = self.transform(document);
        let target = document
            .presentation
            .groups
            .values()
            .find(|g| {
                g.parent == self.state.borrow().org.group_scope
                    && contains(projection::group_rect(g, origin, scale), start)
            })
            .map(|g| g.id)
            .or_else(|| {
                document
                    .presentation
                    .comments
                    .values()
                    .rev()
                    .filter(|c| {
                        projection::comment_visible(document, self.state.borrow().org.group_scope, c)
                    })
                    .find(|c| {
                        let p = origin + Vec2::new(c.position[0], c.position[1]) * scale;
                        contains(
                            Rect::from_min_max(
                                p,
                                p + Vec2::new(
                                    c.size[0],
                                    projection::COMMENT_HEADER_HEIGHT.min(c.size[1]),
                                ) * scale,
                            ),
                            start,
                        )
                    })
                    .map(|c| c.id)
            });
        if target.is_none() && self.blank_canvas_point(document, start) {
            return self.open_node_search(start, ctx);
        }
        if let Some(id) = target {
            self.state.borrow_mut().org.selected_presentation = Some(id);
        }
        let wire = self
            .hit_wire(document, start, origin, scale)
            .and_then(|(node, pin)| {
                document
                    .node(node)
                    .and_then(|n| n.pin_id(pin))
                    .map(|pin| (node, pin))
            });
        if let Some(wire) = wire {
            self.state.borrow_mut().selection.selected_wire = Some(wire);
        }
        let flow_pin = self
            .hit_pin(document, start, origin, scale)
            .and_then(|(node_id, pin_index)| {
                let target = document.node(node_id)?;
                BlueprintPaint::removable_flow_output_pin(target, pin_index)
                    .map(|(key, label)| (node_id, key, label))
            });
        self.state.borrow_mut().context_flow_pin = flow_pin;
        if self.open_organization_menu(start) {
            ctx.request_layout();
            ctx.request_focus_for(self.org.organization_menu.id());
            ctx.stop_propagation();
            return true;
        }
        self.state.borrow_mut().context_flow_pin = None;
        false
    }
    pub(super) fn sync_organization_controls(&mut self) {
        if !matches!(self.kind, Kind::Canvas) {
            return;
        }
        let state = self.state.borrow();
        let scope_changed = self.org.presented_group_scope != state.org.group_scope;
        if scope_changed {
            self.org.presented_group_scope = state.org.group_scope;
            self.camera.fitted.set(None);
            self.camera.pan = Vec2::ZERO;
            self.camera.zoom = 1.;
            self.hover.hovered_node = None;
            self.hover.hovered_value = None;
            self.hover.hovered_flow_add = None;
            self.hover.hovered_pin = None;
            self.hover.hovered_wire = None;
            self.hover.pin_hover = Default::default();
            self.interaction.gesture = None;
            self.interaction.deferred_drag = None;
            self.interaction.queued_drags.clear();
            self.interaction.marquee = None;
            *self.render_caches.wire_hit_cache.get_mut() = Default::default();
            self.org.last_organization_click = None;
        }
        let view_key = state
            .author.context
            .map(BlueprintEditContext::view_key)
            .or(state.author.graph_owner);
        if scope_changed || self.org.organization_controls.view_key != view_key {
            self.camera.layout_return = None;
        }
        if self.org.organization_controls.view_key != view_key
            || (scope_changed && state.read_only && state.author.context.is_none())
        {
            self.org.organization_controls =
                OrganizationControls::new(state.author.context, &self.theme);
        }
        self.org.organization_controls.context = state.author.context;
        self.org.organization_controls.view_key = view_key;
        if self.org.presented_layout_generation != state.org.organization_layout_generation {
            self.org.presented_layout_generation = state.org.organization_layout_generation;
            let camera = &mut self.camera;
            camera.cancel_animations();
            if state.org.organization_layout.is_some() {
                camera.layout_return.get_or_insert(LayoutCamera {
                    pan: camera.pan,
                    zoom: camera.zoom,
                    fitted: camera.fitted.get(),
                });
                camera.pan = Vec2::ZERO;
                camera.zoom = 1.;
                camera.fitted.set(None);
            } else if let Some(previous) = camera.layout_return.take()
                && state.org.organization_layout_cancelled
            {
                camera.pan = previous.pan;
                camera.zoom = previous.zoom;
                camera.fitted.set(previous.fitted);
            }
        }
        let was_visible = self.org.organization_controls.visible;
        self.org.organization_controls.sync(&state);
        if !was_visible && self.org.organization_controls.visible {
            // 未显示的组织工具不在当前画布子树中，首次显示时补齐最新主题。
            self.theme
                .apply_to_subtree(&mut *self.org.organization_controls.root);
        }
        self.org.organization_controls.arrange(self.bounds);
        drop(state);
        self.sync_organization_properties_controls();
    }
    pub(super) fn publish_organization_controls(&self) {
        if !matches!(self.kind, Kind::Canvas) {
            return;
        }
        let mut state = self.state.borrow_mut();
        let geometry = state.viewport.geometry.filter(|geometry| {
            geometry.widget == self.id
                && Some(geometry.context) == self.org.organization_controls.context
        });
        let frozen_group = state.read_only && state.author.context.is_none() && state.org.group_scope.is_some();
        let visible = self.org.organization_controls.visible && (geometry.is_some() || frozen_group);
        state.org.organization_controls = visible.then(|| {
            let mut ids = std::collections::BTreeMap::new();
            let mut add = |key| {
                if let Some(id) = self.org.organization_controls.template.id(key) {
                    ids.insert(key, id);
                }
            };
            if geometry.is_some() && state.org.organization_layout.is_some() {
                add("org-layout-confirm");
                add("org-layout-cancel");
            }
            if state.org.group_scope.is_some() {
                add("org-back");
            }
            OrganizationControlLease {
                scope: state.org.group_scope,
                geometry,
                layout_generation: state.org.organization_layout_generation,
                ids,
            }
        });
    }
    pub(super) fn organization_menu_valid(&self) -> bool {
        let state = self.state.borrow();
        state.org.organization_menu.as_ref().is_some_and(|lease| {
            state.author.context == Some(lease.context)
                && state.org.group_scope == lease.scope
                && state.viewport.geometry == Some(lease.geometry)
                && !state.busy
        })
    }
    fn organization_menu_items(
        state: &State,
        wire_hit: Option<(BlueprintConnection, Vec2, CanvasGeometry)>,
    ) -> Vec<(eui::MenuItem, OrganizationIntent)> {
        let Some(document) = state.author.document.as_ref() else {
            return vec![];
        };
        let mut items = vec![];
        let mut add = |label: &str, enabled: bool, intent: OrganizationIntent| {
            use cell_icons::builtin::editor as icons;
            let icon = match label {
                "左对齐" => icons::ALIGN_LEFT,
                "水平居中" => icons::ALIGN_CENTER_X,
                "右对齐" => icons::ALIGN_RIGHT,
                "顶部对齐" => icons::ALIGN_TOP,
                "垂直居中" => icons::ALIGN_CENTER_Y,
                "底部对齐" => icons::ALIGN_BOTTOM,
                "水平等距" => icons::DISTRIBUTE_HORIZONTAL,
                "垂直等距" => icons::DISTRIBUTE_VERTICAL,
                "为选区添加注释" | "删除注释" => icons::COMMENT,
                "折叠为命名区块" => icons::COLLAPSE_NODES,
                "进入区块" | "展开区块" => icons::EXPAND_NODES,
                "抽取纯函数" => icons::FUNCTION_PURE,
                "抽取函数" => icons::FUNCTION,
                "抽取异步任务" => icons::FUNCTION_ASYNC,
                "区块属性" => icons::COLLAPSE_NODES,
                "注释属性" => icons::COMMENT,
                "命名连线" => icons::NAMED_REROUTE,
                "恢复普通连线" | "移除此转接点" | "整理折返线" => icons::REROUTE,
                text if text.starts_with("移除引脚：") => icons::PIN_DISCONNECT,
                _ => icons::FUNCTION,
            };
            let reason = state.organization_intent_denial(&intent);
            let mut item = eui::MenuItem::new(if reason.is_some() {
                format!("{label}（暂不可用）")
            } else {
                label.to_string()
            })
            .with_icon_ref(icon);
            item.enabled = enabled && reason.is_none();
            items.push((item, intent));
        };
        let writable = !state.read_only;
        if let Some((node_id, key, label)) = &state.context_flow_pin {
            add(
                &format!("移除引脚：{label}"),
                writable,
                OrganizationIntent::RemoveFlowPin {
                    node: *node_id,
                    key: *key,
                },
            );
        }
        if let Some(id) = state.org.group_scope
            && let Some(group) = document.presentation.groups.get(&id)
        {
            for node in document.nodes.iter().filter(|node| {
                group.members.contains(&node.id) && state.selection.selected_nodes.contains(&node.id)
            }) {
                for index in 0..node.pin_count() {
                    let (Some(pin), Some(identity)) = (node.pin(index), node.pin_id(index)) else {
                        continue;
                    };
                    let reference = blueprint_editor::GroupPin {
                        node: node.id,
                        pin: identity,
                    };
                    let exposed = document
                        .presentation
                        .group_pins
                        .get(&id)
                        .is_some_and(|pins| pins.contains(&reference));
                    let side = if pin.direction == PinDirection::Output {
                        "输出"
                    } else {
                        "输入"
                    };
                    let action = if exposed {
                        "取消主动暴露"
                    } else {
                        "添加"
                    };
                    add(
                        &format!("{action}{side}引脚：{} / {}", node.title, pin.label),
                        writable,
                        OrganizationIntent::Edit(OrganizationOperation::SetGroupPin {
                            group: id,
                            pin: reference,
                            exposed: !exposed,
                        }),
                    );
                }
            }
        }
        for (label, nodes) in [
            ("预览整理选区", state.selection.selected_nodes.clone()),
            ("预览整理整个图", vec![]),
        ] {
            add(
                label,
                !document.nodes.is_empty(),
                OrganizationIntent::Preview(OrganizationOperation::AutoArrange {
                    nodes,
                    axis: OrganizationAxis::Horizontal,
                    spacing: [100., 60.],
                }),
            );
        }
        for (label, alignment) in [
            ("左对齐", Alignment::Left),
            ("水平居中", Alignment::Center),
            ("右对齐", Alignment::Right),
            ("顶部对齐", Alignment::Top),
            ("垂直居中", Alignment::Middle),
            ("底部对齐", Alignment::Bottom),
        ] {
            add(
                label,
                writable && state.selection.selected_nodes.len() >= 2,
                OrganizationIntent::Edit(OrganizationOperation::Align {
                    nodes: state.selection.selected_nodes.clone(),
                    alignment,
                }),
            );
        }
        for (label, axis) in [
            ("水平等距", OrganizationAxis::Horizontal),
            ("垂直等距", OrganizationAxis::Vertical),
        ] {
            add(
                label,
                writable && state.selection.selected_nodes.len() >= 3,
                OrganizationIntent::Edit(OrganizationOperation::Distribute {
                    nodes: state.selection.selected_nodes.clone(),
                    axis,
                }),
            );
        }
        let extraction = projection::extraction_nodes(
            document,
            state.org.group_scope,
            &state.selection.selected_nodes,
            state.org.selected_presentation,
        );
        for (label, task, pure) in [
            ("抽取纯函数", false, true),
            ("抽取函数", false, false),
            ("抽取异步任务", true, false),
        ] {
            add(
                label,
                writable && extraction.is_some(),
                OrganizationIntent::Extract {
                    nodes: extraction.clone().unwrap_or_default(),
                    name: None,
                    task,
                    pure,
                },
            );
        }
        if let Some((position, _)) = selection_bounds(document, &state.selection.selected_nodes) {
            if let Some(operation) = comment_operation(document, &state.selection.selected_nodes, None) {
                add("为选区添加注释", writable, OrganizationIntent::Edit(operation));
            }
            add(
                "折叠为命名区块",
                writable,
                OrganizationIntent::Edit(OrganizationOperation::Collapse {
                    group: CollapsedGroup {
                        id: new_presentation_id(),
                        title: "区块".into(),
                        members: state.selection.selected_nodes.clone(),
                        parent: state.org.group_scope,
                        position,
                        size: [240., 110.],
                    },
                }),
            );
        }
        if let Some(id) = state
            .org.selected_presentation
            .or(state.org.group_scope)
            .filter(|id| document.presentation.groups.contains_key(id))
        {
            if Some(id) != state.org.group_scope {
                add("进入区块", true, OrganizationIntent::Enter(id));
            }
            add("区块属性", writable, OrganizationIntent::Properties(id));
            add(
                "展开区块",
                writable,
                OrganizationIntent::Edit(OrganizationOperation::Expand { id }),
            );
        }
        if let Some(id) = state
            .org.selected_presentation
            .filter(|id| document.presentation.comments.contains_key(id))
        {
            add("注释属性", writable, OrganizationIntent::Properties(id));
            add(
                "删除注释",
                writable,
                OrganizationIntent::Edit(OrganizationOperation::RemoveComment { id }),
            );
        }
        if let Some(edge) = wire_hit
            .as_ref()
            .map(|(edge, _, _)| edge)
            .or_else(|| selected_edge(document, state.selection.selected_wire))
            && let Some(connection) = projection::connection_data(document, edge)
        {
            let existing = projection::route_for_edge(document, edge);
            let route = existing.cloned().unwrap_or_else(|| WireRoute {
                id: new_presentation_id(),
                connection,
                points: vec![],
                name: None,
            });
            if let Some((_, position, geometry)) = wire_hit
                && projection::edge_inside_scope(document, state.org.group_scope, edge)
                && route.name.is_none()
            {
                if let Some(index) = projection::nearest_route_point(
                    &route,
                    position,
                    geometry.origin,
                    geometry.scale,
                ) {
                    let mut changed = route.clone();
                    changed.points.remove(index);
                    let operation = if changed.points.is_empty() {
                        OrganizationOperation::RemoveRoute { id: changed.id }
                    } else {
                        OrganizationOperation::PutRoute { route: changed }
                    };
                    add(
                        "移除此转接点",
                        writable,
                        OrganizationIntent::Edit(operation),
                    );
                }
                if let Some(points) = projection::return_lane(document, edge)
                    && points != route.points
                {
                    let mut changed = route.clone();
                    changed.points = points;
                    add(
                        "整理折返线",
                        writable,
                        OrganizationIntent::Edit(OrganizationOperation::PutRoute {
                            route: changed,
                        }),
                    );
                }
            }
            add("命名连线", writable, OrganizationIntent::RouteName(route));
            if let Some(route) = existing {
                add(
                    "恢复普通连线",
                    writable,
                    OrganizationIntent::Edit(OrganizationOperation::RemoveRoute { id: route.id }),
                );
            }
        }
        if state.org.group_scope.is_some() {
            add("返回上层", true, OrganizationIntent::Leave);
        }
        items
    }
    pub(super) fn add_organization_to_node_menu(&mut self) {
        let mut state = self.state.borrow_mut();
        let Some(geometry) = state.viewport.geometry.filter(|geometry| {
            geometry.widget == self.id
                && geometry.bounds == self.bounds
                && state.author.context == Some(geometry.context)
                && !state.busy
        }) else {
            return;
        };
        let (menu_items, items): (Vec<_>, Vec<_>) = Self::organization_menu_items(&state, None)
            .into_iter()
            .map(|(item, intent)| {
                let id = item.id;
                (item, (id, intent))
            })
            .unzip();
        if menu_items.is_empty() {
            return;
        }
        let menu = self.inline_editor.event_once_menu.id();
        self.inline_editor.event_once_menu
            .add_item(eui::MenuItem::new("图组织").with_children(menu_items));
        state.org.organization_menu = Some(OrganizationMenuLease {
            context: geometry.context,
            scope: state.org.group_scope,
            geometry,
            menu,
            items,
        });
    }

    pub(super) fn open_organization_menu(&mut self, position: Vec2) -> bool {
        let state = self.state.borrow();
        let Some(geometry) = state.viewport.geometry.filter(|g| g.widget == self.id) else {
            return false;
        };
        if state.busy
            || self.interaction.gesture.is_some()
            || self.interaction.drag.is_some()
            || self.interaction.marquee.is_some()
            || self.inline_editor.field.is_some()
        {
            return false;
        }
        self.org.organization_menu = eui::ContextMenu::themed();
        self.org.organization_menu.apply_theme(&self.theme);
        let wire_hit = state.author.document.as_ref().and_then(|d| {
            self.hit_wire_edge(d, position, geometry.origin, geometry.scale)
                .map(|edge| (edge, position, geometry))
        });
        let items = Self::organization_menu_items(&state, wire_hit)
            .into_iter()
            .map(|(item, intent)| (self.org.organization_menu.add_item(item), intent))
            .collect();
        if !self.org.organization_menu.open_at(position, self.bounds) {
            drop(state);
            self.state.borrow_mut().org.organization_menu = None;
            self.dirty = true;
            return false;
        }
        let scope = state.org.group_scope;
        drop(state);
        self.state.borrow_mut().org.organization_menu = Some(OrganizationMenuLease {
            context: geometry.context,
            scope,
            geometry,
            menu: self.org.organization_menu.id(),
            items,
        });
        self.dirty = true;
        true
    }
    /// 注释只在标题和边缘接收窗口式操作，内容区仍可框选、连接或编辑节点。
    fn comment_chrome_hit(
        &self,
        document: &BlueprintEditor,
        point: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<(PresentationId, Option<projection::CommentResizeEdges>)> {
        let scope = self.state.borrow().org.group_scope;
        document
            .presentation
            .comments
            .values()
            .rev()
            .filter(|comment| projection::comment_visible(document, scope, comment))
            .find_map(|comment| {
                let size = self.presented_comment_size(comment).unwrap_or(comment.size);
                let position = self.presented_comment(comment);
                let min = origin + Vec2::new(position[0], position[1]) * scale;
                let rect = Rect::from_min_max(min, min + Vec2::new(size[0], size[1]) * scale);
                if let Some(edges) = projection::CommentResizeEdges::hit(rect, point) {
                    Some((comment.id, Some(edges)))
                } else {
                    contains(projection::comment_header_rect(rect, scale), point)
                        .then_some((comment.id, None))
                }
            })
    }
    pub(super) fn update_organization_cursor(
        &self,
        ctx: &mut EventContext<'_>,
        document: &BlueprintEditor,
        point: Vec2,
        origin: Vec2,
        scale: f32,
        hovered_foreground: bool,
    ) {
        if self.state.borrow().viewport.disconnect_cursor.is_some() {
            ctx.set_cursor_icon(eui::CursorIcon::Hidden);
            return;
        }
        // 没有注释块时直接返回默认光标，避免每次鼠标移动做冗余全图扫描。
        if document.presentation.comments.is_empty() || hovered_foreground {
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            return;
        }
        let (can_edit, scope) = {
            let state = self.state.borrow();
            (
                state.org.organization_layout.is_none()
                    && !state.org.organization_point_draft
                    && state.org.organization_properties.is_none()
                    && state.author.context.is_some_and(|context| self.editable(context)),
                state.org.group_scope,
            )
        };
        if !can_edit {
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            return;
        }
        let foreground = document.presentation.groups.values().any(|group| {
            group.parent == scope
                && contains(projection::group_rect(group, origin, scale), point)
        }) || scope
            .and_then(|id| document.presentation.groups.get(&id))
            .is_some_and(|group| {
                [false, true].into_iter().any(|output| {
                    contains(
                        projection::interface_rect(document, group, output, origin, scale),
                        point,
                    )
                })
            });
        let cursor = if !foreground {
            self.comment_chrome_hit(document, point, origin, scale)
                .map_or(eui::CursorIcon::Default, |(_, edges)| {
                    edges.map_or(eui::CursorIcon::Pointer, |edges| edges.cursor())
                })
        } else {
            eui::CursorIcon::Default
        };
        ctx.set_cursor_icon(cursor);
    }
    pub(super) fn organization_pointer_begin(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &editor_input::PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        if pointer.phase != editor_input::PointerPhase::Begin
            || pointer.button != eui::PointerButton::Primary
            || !matches!(self.kind, Kind::Canvas)
        {
            return false;
        }
        let (origin, scale) = self.transform(document);
        let scope = self.state.borrow().org.group_scope;
        let on_node = document.nodes.iter().any(|n| {
            projection::node_visible(document, scope, n.id)
                && contains(self.node_rect(n, origin, scale), pointer.position)
        });
        // 边界 socket 是真实 Pin 的别名，沿用普通连线意图处理；
        // 但若在引脚 3 个直径范围内双击紧邻引脚的连线（即使落入固定 12px 的 Pin 命中区），仍应允许双击断开。
        if self
            .hit_pin(document, pointer.position, origin, scale)
            .is_some()
        {
            if !on_node
                && let Some((node, pin)) = self.hit_wire(document, pointer.position, origin, scale)
            {
                return self.try_wire_double_click(
                    ctx,
                    document,
                    pointer.position,
                    (origin, scale),
                    scope,
                    (node, pin),
                    false,
                );
            }
            self.org.last_organization_click = None;
            return false;
        }
        if let Some(group) = scope.and_then(|id| document.presentation.groups.get(&id))
            && [false, true].into_iter().any(|output| {
                contains(
                    projection::interface_rect(document, group, output, origin, scale),
                    pointer.position,
                )
            })
        {
            // 边界卡片没有逻辑 NodeId，不能用普通节点手势删除或移动；参数通过菜单绑定。
            ctx.request_focus();
            ctx.stop_propagation();
            return true;
        }
        let group = document
            .presentation
            .groups
            .values()
            .rev()
            .filter(|g| g.parent == scope)
            .find(|g| contains(projection::group_rect(g, origin, scale), pointer.position))
            .map(|g| g.id);
        if let Some(id) = group {
            let hit = OrganizationHit::Group(id);
            let double = self
                .org.last_organization_click
                .is_some_and(|(last, at, point)| {
                    last == hit
                        && at.elapsed().as_millis() <= 450
                        && point.distance(pointer.position) <= 8.
                });
            self.org.last_organization_click = Some((hit, Instant::now(), pointer.position));
            let mut state = self.state.borrow_mut();
            if let Some(context) = state.author.context {
                if double {
                    state.apply_organization_intent(context, OrganizationIntent::Enter(id));
                } else {
                    state.org.selected_presentation = Some(id);
                    state.select_target(None, editor_input::SelectionIntent::Replace);
                    state.epoch = state.epoch.wrapping_add(1);
                }
            }
            drop(state);
            if !double {
                self.begin_group_region(id, pointer.position, document);
            }
            if self
                .org.organization_region_draft
                .as_ref()
                .is_some_and(|draft| !draft.submitted)
            {
                ctx.capture_pointer();
            }
            self.sync_organization_controls();
            ctx.request_focus();
            ctx.request_layout();
            ctx.stop_propagation();
            return true;
        }
        if !on_node
            && !editor_input::disconnect_requested(
                self.state.borrow().input_actions.disconnect,
                self.state.borrow().input_actions.disconnect_modifiers,
                pointer,
                self.state.borrow().input_actions.author_shortcuts_managed,
            )
            && let Some((id, edges)) =
                self.comment_chrome_hit(document, pointer.position, origin, scale)
        {
            self.org.last_organization_click = None;
            let comment = document
                .presentation
                .comments
                .get(&id)
                .expect("comment hit belongs to this document");
            let mut state = self.state.borrow_mut();
            state.select_target(None, editor_input::SelectionIntent::Replace);
            state.org.selected_presentation = Some(id);
            state.epoch = state.epoch.wrapping_add(1);
            drop(state);
            if let Some(edges) = edges {
                self.begin_comment_resize(comment, edges, pointer.position, document);
            } else {
                self.begin_comment_region(comment, pointer.position, document);
            }
            if self
                .org.organization_region_draft
                .as_ref()
                .is_some_and(|draft| !draft.submitted)
            {
                ctx.capture_pointer();
                ctx.set_cursor_icon(edges.map_or(eui::CursorIcon::Grabbing, |edge| edge.cursor()));
            }
            self.sync_organization_controls();
            ctx.request_focus();
            ctx.request_paint();
            ctx.stop_propagation();
            return true;
        }
        if !on_node
            && let Some((node, pin)) = self.hit_wire(document, pointer.position, origin, scale)
        {
            return self.try_wire_double_click(
                ctx,
                document,
                pointer.position,
                (origin, scale),
                scope,
                (node, pin),
                true,
            );
        } else {
            self.org.last_organization_click = None;
            self.state.borrow_mut().org.selected_presentation = None;
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn try_wire_double_click(
        &mut self,
        ctx: &mut EventContext<'_>,
        document: &Arc<BlueprintEditor>,
        position: Vec2,
        (origin, scale): (Vec2, f32),
        scope: Option<PresentationId>,
        (node, pin): (NodeId, usize),
        allow_route_insert: bool,
    ) -> bool {
        let hit = OrganizationHit::Wire(node, pin);
        let double = self
            .org
            .last_organization_click
            .is_some_and(|(last, at, point)| {
                last == hit && at.elapsed().as_millis() <= 450 && point.distance(position) <= 8.
            });
        self.org.last_organization_click = Some((hit, Instant::now(), position));
        if !double {
            return false;
        }
        let context = self.state.borrow().author.context;
        if let Some(context) = context
            && let Some(edge) = document
                .connections
                .iter()
                .find(|e| e.to_node == node && e.to_pin == pin)
        {
            let from = document.node(edge.from_node).unwrap();
            let to = document.node(edge.to_node).unwrap();
            let start = self.pin_position(from, edge.from_pin, origin, scale);
            let end = self.pin_position(to, edge.to_pin, origin, scale);
            let Some((start, end)) =
                projection::wire_endpoints(document, scope, edge, start, end, origin, scale)
            else {
                return false;
            };
            // 距离任一端引脚外轮廓 3 个引脚直径内双击连线，直接断开该连线并触发收回消失动画。
            let base_radius = 5.5 * scale;
            let base_diameter = 2.0 * base_radius;
            let endpoint_delete_radius = |pin_type: Option<blueprint_editor::PinType>| {
                let edge_radius = if pin_type == Some(blueprint_editor::PinType::Flow) {
                    10.0 * scale
                } else {
                    base_radius
                };
                edge_radius + 3.0 * base_diameter
            };
            let dist_start = position.distance(start);
            let dist_end = position.distance(end);
            let near_start =
                dist_start <= endpoint_delete_radius(from.pin(edge.from_pin).map(|p| p.data_type));
            let near_end =
                dist_end <= endpoint_delete_radius(to.pin(edge.to_pin).map(|p| p.data_type));
            if near_start || near_end {
                self.org.last_organization_click = None;
                if self.editable(context)
                    && let Some(pin_id) = to.pin_id(edge.to_pin)
                {
                    let kind = BlueprintEditKind::Disconnect {
                        node: edge.to_node,
                        pin: pin_id,
                    };
                    let denied = self
                        .state
                        .borrow_mut()
                        .deny_operation(operation_for_edit(&kind));
                    if !denied {
                        let route = projection::route_for_edge(document, edge)
                            .filter(|_| projection::edge_inside_scope(document, scope, edge));
                        let paths = projection::wire_paths(start, end, route, origin, scale);
                        let retract_from_start = match (near_start, near_end) {
                            (true, true) => dist_start <= dist_end,
                            (true, false) => true,
                            (false, true) => false,
                            (false, false) => unreachable!(),
                        };
                        {
                            let mut state = self.state.borrow_mut();
                            if state.selection.selected_wire == Some((edge.to_node, pin_id)) {
                                state.selection.selected_wire = None;
                            }
                            state.stage_wire(context, &kind);
                            state.edits.push(BlueprintEditAction { context, kind });
                        }
                        if self
                            .hover
                            .hovered_wire
                            .is_some_and(|wire| (wire.to_node, wire.to_pin) == (node, pin))
                        {
                            self.hover.hovered_wire = None;
                        }
                        if !paths.is_empty() {
                            if self.interaction.retracting_wires.len() >= 16 {
                                self.interaction.retracting_wires.remove(0);
                            }
                            self.interaction.retracting_wires.push(RetractingWire {
                                context,
                                paths,
                                data_type: edge.data_type,
                                origin,
                                scale,
                                bounds: self.bounds,
                                retract_from_start,
                                elapsed: 0.0,
                            });
                        }
                        self.dirty = true;
                    }
                }
                ctx.request_focus();
                ctx.request_paint();
                ctx.stop_propagation();
                return true;
            }
            if !allow_route_insert {
                return false;
            }
            if let Some(connection) = projection::connection_data(document, edge) {
                let mut route = projection::route_for_edge(document, edge)
                    .cloned()
                    .unwrap_or(WireRoute {
                        id: new_presentation_id(),
                        connection,
                        points: vec![],
                        name: None,
                    });
                if route.points.len() < blueprint_editor::organization::MAX_ROUTE_POINTS {
                    let start = (start - origin) / scale;
                    let end = (end - origin) / scale;
                    let point = (position - origin) / scale;
                    route.points = projection::insert_route_point(&route, start, end, point);
                    self.state.borrow_mut().queue_organization(
                        context,
                        OrganizationOperation::PutRoute { route },
                    );
                }
            }
        } else if !allow_route_insert {
            return false;
        }
        ctx.request_focus();
        ctx.request_paint();
        ctx.stop_propagation();
        true
    }
    pub(super) fn draw_organization_comments(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        origin: Vec2,
        scale: f32,
    ) {
        let state = self.state.borrow();
        for original in document.presentation.comments.values() {
            if !projection::comment_visible(document, state.org.group_scope, original) {
                continue;
            }
            let comment = self.organization_comment_preview(original);
            let position = self.presented_comment(original);
            let p = origin + Vec2::new(position[0], position[1]) * scale;
            let rect =
                Rect::from_min_max(p, p + Vec2::new(comment.size[0], comment.size[1]) * scale);
            if !rects_overlap(rect, self.bounds) {
                continue;
            }
            let c = comment
                .color
                .map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
            let selected = state.org.selected_presentation == Some(comment.id);
            let header_alpha = c[3].saturating_add(45);
            let luminance =
                (0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32) / 255.;
            // 注释色来自作品，标题带叠在正文之上。只根据实际底色选择文字。
            let alpha = c[3] as f32 / 255.;
            let body = {
                let p = self.colors().palette;
                let bg = (0.2126 * p.canvas.r() as f32
                    + 0.7152 * p.canvas.g() as f32
                    + 0.0722 * p.canvas.b() as f32)
                    / 255.;
                luminance * alpha + bg * (1. - alpha)
            };
            let header_light = luminance * (header_alpha as f32 / 255.)
                + body * (1. - header_alpha as f32 / 255.)
                > 0.6;
            let foreground = if header_light {
                Color32::from_rgb(25, 34, 46)
            } else {
                Color32::from_rgb(235, 242, 250)
            };
            // 正文保持轻量透明着色，独立标题带提供层次；选中只有细边框，不绘制handle或角部抓手。
            renderer.draw_rounded_rect(
                rect,
                6. * scale,
                Some(Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])),
                None,
            );
            let header = projection::comment_header_rect(rect, scale);
            renderer.push_clip(rect);
            renderer.draw_rounded_rect(
                header,
                math::CornerRadii::new(6. * scale, 6. * scale, 0., 0.),
                Some(Color32::from_rgba_unmultiplied(
                    c[0],
                    c[1],
                    c[2],
                    header_alpha,
                )),
                None,
            );
            let icon_min = header.min + Vec2::new(13., 12.) * scale;
            renderer.draw_icon(
                &cell_icons::builtin::editor::COMMENT,
                Rect::from_min_max(icon_min, icon_min + Vec2::splat(18. * scale)),
                foreground,
            );
            // 多行注释沿用原title字段：第一行作标题，其余为说明，不增加作者字段或变更作品格式。
            let (title, description) = comment
                .title
                .split_once('\n')
                .unwrap_or((&comment.title, ""));
            let title_min = header.min + Vec2::new(42., 10.) * scale;
            renderer.push_clip(Rect::from_min_max(
                title_min,
                Vec2::new(
                    (header.max.x - 14. * scale).max(title_min.x),
                    header.max.y.max(title_min.y),
                ),
            ));
            crate::blueprint_paint::draw_zoomed_text(
                renderer,
                title_min,
                title.trim_end_matches('\r'),
                foreground,
                18.,
                scale,
                None,
            );
            renderer.pop_clip();
            if !description.is_empty() {
                renderer.push_clip(Rect::from_min_max(
                    Vec2::new(rect.min.x, header.max.y),
                    rect.max,
                ));
                crate::blueprint_paint::draw_zoomed_text(
                    renderer,
                    Vec2::new(rect.min.x + 14. * scale, header.max.y + 10. * scale),
                    description,
                    if body > 0.6 {
                        Color32::from_rgb(51, 62, 78)
                    } else {
                        Color32::from_rgb(170, 188, 208)
                    },
                    13.,
                    scale,
                    Some((rect.width() - 28. * scale).max(0.)),
                );
                renderer.pop_clip();
            }
            renderer.pop_clip();
            renderer.draw_rounded_rect(
                rect,
                6. * scale,
                None,
                Some(stroke(
                    if selected {
                        self.colors().palette.accent
                    } else {
                        Color32::from_rgba_unmultiplied(c[0], c[1], c[2], 130)
                    },
                    1.,
                )),
            );
        }
    }
    pub(super) fn draw_organization_groups(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        origin: Vec2,
        scale: f32,
    ) {
        let state = self.state.borrow();
        let positions = self.organization_group_positions(document);
        let sizes = self.organization_group_size_preview();
        for group in document
            .presentation
            .groups
            .values()
            .filter(|g| g.parent == state.org.group_scope)
        {
            let preview = self.organization_group_preview(group);
            let group = &preview;
            let position = positions.get(&group.id).copied().unwrap_or(group.position);
            let min = origin + Vec2::new(position[0], position[1]) * scale;
            let rect =
                Rect::from_min_max(min, min + Vec2::new(group.size[0], group.size[1]) * scale);
            renderer.draw_rounded_rect(
                rect,
                7. * scale,
                Some(self.colors().palette.surface),
                Some(stroke(
                    if state.org.selected_presentation == Some(group.id) {
                        self.colors().palette.accent
                    } else {
                        self.colors().outline()
                    },
                    1.5,
                )),
            );
            renderer.push_clip(rect);
            self.text(
                renderer,
                rect.min + Vec2::new(12., 12.) * scale,
                &group.title,
                14. * scale,
            );
            self.text(
                renderer,
                rect.min + Vec2::new(12., 40.) * scale,
                &format!("{} 个节点 · 双击进入", group.members.len()),
                11. * scale,
            );
            renderer.pop_clip();
            for output in [false, true] {
                for (id, index) in projection::group_pins(document, group, output) {
                    let Some(node) = document.node(id) else {
                        continue;
                    };
                    let Some(pin) = node.pin(index) else {
                        continue;
                    };
                    let Some(point) = projection::group_socket(
                        document,
                        group,
                        output,
                        (id, index),
                        position,
                        sizes.get(&group.id).copied().unwrap_or(group.size),
                        (origin, scale),
                    ) else {
                        continue;
                    };
                    renderer.draw_circle(
                        point,
                        (4. * scale).max(2.),
                        Some(self.colors().pin(pin.data_type)),
                        None,
                    );
                    let p = if output {
                        point - Vec2::new(110., 15.) * scale
                    } else {
                        point + Vec2::new(8., -15.) * scale
                    };
                    renderer.push_clip(rect);
                    self.text(
                        renderer,
                        p,
                        &format!("{} / {}", node.title, pin.label),
                        10. * scale,
                    );
                    renderer.pop_clip();
                }
            }
        }
        if let Some(id) = state.org.group_scope {
            if let Some(group) = document.presentation.groups.get(&id) {
                for output in [false, true] {
                    let rect = projection::interface_rect(document, group, output, origin, scale);
                    let pins = projection::group_pins(document, group, output);
                    BlueprintPaint::draw_interface_card(
                        self.colors(),
                        renderer,
                        rect,
                        output,
                        &group.title,
                        scale,
                    );
                    for (node_id, index) in pins {
                        let Some(node) = document.node(node_id) else {
                            continue;
                        };
                        let Some(pin) = node.pin(index) else {
                            continue;
                        };
                        let Some(point) = projection::interface_socket(
                            document, group, output, node_id, index, origin, scale,
                        ) else {
                            continue;
                        };
                        let crosses = document.connections.iter().any(|edge| {
                            if output {
                                edge.from_node == node_id
                                    && edge.from_pin == index
                                    && !group.members.contains(&edge.to_node)
                            } else {
                                edge.to_node == node_id
                                    && edge.to_pin == index
                                    && !group.members.contains(&edge.from_node)
                            }
                        });
                        // 未连接的显式接口使用仅展示的绑定短线；已连接的跨边界连线仍绘制真实边。
                        if !crosses {
                            let inner = self.pin_position(node, index, origin, scale);
                            let (from, to) = if output {
                                (inner, point)
                            } else {
                                (point, inner)
                            };
                            BlueprintPaint::draw_themed_routed_wire(
                                self.colors(),
                                renderer,
                                from,
                                to,
                                pin.data_type,
                                None,
                                (origin, scale),
                                crate::blueprint_paint::WireEmphasis::Normal,
                            );
                        }
                        BlueprintPaint::draw_interface_pin(
                            self.colors(),
                            renderer,
                            point,
                            pin.data_type,
                            true,
                            scale,
                        );
                        BlueprintPaint::draw_interface_pin_label(
                            self.colors(),
                            renderer,
                            rect,
                            point,
                            &format!("{} / {}", node.title, pin.label),
                            pin.data_type,
                            scale,
                        );
                    }
                }
            }
            let mut titles = vec![];
            let mut cursor = Some(id);
            while let Some(id) = cursor {
                if titles.len() >= 64 {
                    break;
                }
                let Some(group) = document.presentation.groups.get(&id) else {
                    break;
                };
                titles.push(group.title.as_str());
                cursor = group.parent;
            }
            titles.reverse();
            let label = format!("主画布 / {}", titles.join(" / "));
            self.text(renderer, self.bounds.min + Vec2::new(12., 12.), &label, 12.);
        }
    }
}

#[cfg(test)]
#[path = "blueprint_organization_tests.rs"]
mod tests;
