//! 蓝图画布 `View` 的初始化重绑、手势校验、事件菜单与内联字段编辑实现。

use super::*;

impl View {
    pub(super) fn new(kind: Kind, state: Rc<RefCell<State>>) -> Self {
        let mut field_input = eui::TextInput::new();
        field_input.set_enabled(false);
        field_input.style_mut().font_size = 13.;
        field_input.style_mut().padding = Vec2::new(4., 2.);
        field_input.style_mut().min_size = Vec2::new(20., 24.);
        let mut field_select = eui::Select::from_options(Vec::new());
        field_select.set_enabled(false);
        let mut event_once_menu = eui::ContextMenu::themed();
        event_once_menu.add_item(eui::MenuItem::new("触发此事件一次"));
        let id = WidgetId::new_v4();
        state.borrow_mut().view_ids.push(id);
        if matches!(kind, Kind::Canvas) {
            let mut shared = state.borrow_mut();
            shared.debug_surface.debug_canvas = Some(id);
            shared.canvas_ids.insert(id);
        }
        let graph_view_key = state
            .borrow()
            .author
            .context
            .map(BlueprintEditContext::view_key);
        let organization_context = state.borrow().author.context;
        let seen_debug_transition_seq = state.borrow().debug_surface.debug.transition_seq;
        let node_search = NodeSearch::new(state.clone());
        Self {
            theme: eui::Theme::default(),
            id,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            kind,
            state,
            painted: Cell::new(0),
            painted_debug: Cell::new(0),
            painted_pin_effects: Cell::new(0),
            dirty: true,
            node_search,
            variable_access_menu: eui::ContextMenu::themed(),
            blocked_search_secondary: None,
            org: ViewOrganizationState {
                organization_properties_controls: None,
                organization_controls: OrganizationControls::new(
                    organization_context,
                    &eui::Theme::default(),
                ),
                organization_menu: eui::ContextMenu::themed(),
                presented_group_scope: None,
                last_organization_click: None,
                organization_secondary_start: None,
                organization_point_draft: None,
                organization_region_draft: None,
                presented_layout_generation: 0,
            },
            camera: ViewCameraState {
                zoom: 1.,
                graph_view_key,
                ..Default::default()
            },
            interaction: ViewInteractionState::default(),
            inline_editor: ViewInlineEditorState {
                formula: None,
                field_input,
                field_select,
                event_once_menu,
                field: None,
                field_inline: None,
                literal_pin: None,
                field_selection: Vec::new(),
                field_error: None,
                last_value_click: None,
            },
            hover: ViewHoverState::default(),
            render_caches: ViewRenderCaches::default(),
            vfx: vfx_overlay::CanvasVfxLayer::default(),
            debug_flow_phase: 0.,
            seen_debug_transition_seq,
        }
    }
    pub(super) fn rebind(&mut self, state: Rc<RefCell<State>>) {
        if Rc::ptr_eq(&self.state, &state) {
            return;
        }
        self.close_event_once_menu();
        self.close_variable_access_menu();
        {
            let mut old = self.state.borrow_mut();
            old.selection.actions.clear();
            old.selection.selection_actions.clear();
            old.clear_queued_edits();
            old.view_ids.retain(|id| *id != self.id);
        }
        {
            let mut new = state.borrow_mut();
            new.selection.actions.clear();
            new.selection.selection_actions.clear();
            new.clear_queued_edits();
            if !new.view_ids.contains(&self.id) {
                new.view_ids.push(self.id);
            }
        }
        self.interaction.released_fusion = None;
        self.interaction.retracting_wires.clear();
        self.interaction.debug_wire_pulses.clear();
        self.vfx.clear();
        self.debug_flow_phase = 0.;
        self.seen_debug_transition_seq = state.borrow().debug_surface.debug.transition_seq;
        self.render_caches.reset_on_rebind();
        self.cancel_pointer_intents(true);
        self.state = state;
        // Preserve the visible pose, but never carry a gesture, animation or
        // graph-specific navigation cache into the newly bound document.
        self.camera = ViewCameraState {
            pan: self.camera.pan,
            zoom: self.camera.zoom,
            ..Default::default()
        };
        self.interaction.drag = None;
        self.interaction.gesture = None;
        self.clear_hover();
        self.hover.pin_hover = PinHover::default();
        self.cancel_field();
        self.dirty = true;
    }
    pub(super) fn released_fusion_valid(&self, effect: ReleasedFusion) -> bool {
        let s = self.state.borrow();
        let same_document = s
            .author
            .context
            .or(s.author.author_context)
            .map(|c| c.same_graph(effect.context))
            .unwrap_or(
                s.author.graph_owner == Some(effect.context.view_key()) && s.busy && !s.read_only,
            );
        let backed = s.pending.pending_wire.as_ref().is_some_and(|pending| {
            pending.context == effect.context
                && matches!(&pending.kind, BlueprintEditKind::Connect { from_node, from_pin, to_node, to_pin }
                    if (*from_node, *from_pin, *to_node, *to_pin) == effect.edge)
        }) || s.author.document.as_ref().is_some_and(|d| {
            d.connections.iter().any(|edge| effect.matches_edge(d, edge))
        });
        same_document
            && !s.read_only
            && backed
            && self.bounds == effect.bounds
            && s.author.document.as_ref().is_some_and(|d| {
                d.node(effect.node).is_some_and(|n| {
                    n.pin_index(effect.pin).is_some_and(|pin| {
                        self.pin_position(n, pin, effect.origin, effect.scale) == effect.endpoint
                    })
                }) && {
                    let (node, pin) = if effect.output_drag {
                        (effect.edge.0, effect.edge.1)
                    } else {
                        (effect.edge.2, effect.edge.3)
                    };
                    d.node(node).is_some_and(|n| {
                        n.pin_index(pin).is_some_and(|index| {
                            self.pin_position(n, index, effect.origin, effect.scale) == effect.fixed
                        })
                    })
                } && self.transform(d) == (effect.origin, effect.scale)
                    && (s
                        .author
                        .context
                        .is_none_or(|c| c.document_revision == effect.context.document_revision)
                        || d.connections
                            .iter()
                            .any(|edge| effect.matches_edge(d, edge)))
            })
    }
    pub(super) fn retracting_wire_valid(&self, effect: &RetractingWire) -> bool {
        let s = self.state.borrow();
        let same_document = s
            .author
            .context
            .or(s.author.author_context)
            .map(|c| c.same_graph(effect.context))
            .unwrap_or(
                s.author.graph_owner == Some(effect.context.view_key()) && s.busy && !s.read_only,
            );
        same_document
            && !s.read_only
            && self.bounds == effect.bounds
            && s.author
                .document
                .as_ref()
                .is_some_and(|d| self.transform(d) == (effect.origin, effect.scale))
    }
    pub(super) fn blank_canvas_point(&self, document: &Arc<BlueprintEditor>, point: Vec2) -> bool {
        let (origin, scale) = self.transform(document);
        !document
            .nodes
            .iter()
            .any(|node| contains(self.node_rect(node, origin, scale), point))
            && self.hit_pin(document, point, origin, scale).is_none()
            && self.hit_wire(document, point, origin, scale).is_none()
            && !document.presentation.groups.values().any(|g| {
                contains(
                    crate::organization_view::group_rect(g, origin, scale),
                    point,
                )
            })
            && !document.presentation.comments.values().any(|c| {
                contains(
                    Rect::from_min_max(
                        origin + Vec2::new(c.position[0], c.position[1]) * scale,
                        origin
                            + (Vec2::new(c.position[0], c.position[1])
                                + Vec2::new(c.size[0], c.size[1]))
                                * scale,
                    ),
                    point,
                )
            })
    }
    pub(super) fn open_node_search(&mut self, point: Vec2, ctx: &mut EventContext<'_>) -> bool {
        if !self.state.borrow().can_open_node_search() {
            self.state.borrow_mut().deny_operation(NODE_CREATE);
            ctx.request_paint();
            ctx.stop_propagation();
            return true;
        }
        let context = self.state.borrow().author.context;
        let Some(geometry) = context.and_then(|c| self.capture_gesture_geometry(c)) else {
            return false;
        };
        self.close_event_once_menu();
        self.org.organization_menu.set_visible(false);
        self.cancel_field();
        self.node_search.open(geometry, point);
        ctx.request_layout();
        ctx.request_focus_for(self.node_search.input_id());
        ctx.stop_propagation();
        true
    }
    pub(super) fn editable(&self, context: BlueprintEditContext) -> bool {
        let s = self.state.borrow();
        s.author.context == Some(context)
            && s.availability
                .as_ref()
                .is_none_or(|a| a.context == Some(context) && a.blocked_reason.is_none())
            && !s.read_only
            && !s.busy
            && s.pending.pending_move.is_none()
            && s.pending.pending_field.is_none()
            && s.pending.pending_wire.is_none()
    }
    pub(super) fn cancel_field(&mut self) {
        if self
            .state
            .borrow()
            .pending
            .field_select
            .is_some_and(|(source, _)| source == self.inline_editor.field_select.id())
        {
            self.state.borrow_mut().pending.field_select = None;
        }
        self.inline_editor.formula = None;
        self.inline_editor.field = None;
        self.inline_editor.field_inline = None;
        self.inline_editor.literal_pin = None;
        self.inline_editor
            .field_input
            .update_interaction(eui::EventState::default());
        self.inline_editor.field_input.set_enabled(false);
        self.inline_editor.field_input.set_text("");
        self.inline_editor.field_input.clear_error();
        self.inline_editor.field_input.style_mut().min_size = Vec2::new(20., 24.);
        self.inline_editor
            .field_input
            .layout(self.bounds.min, Vec2::ZERO);
        self.inline_editor.field_select.set_enabled(false);
        self.inline_editor.field_select.set_open(false);
        self.inline_editor
            .field_select
            .layout(self.bounds.min, Vec2::ZERO);
        self.dirty = true;
    }
    pub(super) fn field_kind(&self, field: FieldLease) -> Option<FieldEditorKind> {
        let s = self.state.borrow();
        let node = s
            .author
            .document
            .as_ref()
            .and_then(|document| document.node(field.node))?;
        if let Some(pin) = self.inline_editor.literal_pin {
            return Some(match node.pin(node.pin_index(pin)?)?.data_type {
                blueprint_editor::PinType::Integer => FieldEditorKind::Integer,
                _ => FieldEditorKind::Decimal,
            });
        }
        Some(field_editor_kind(node, field.field))
    }

    pub(super) fn field_uses_select(&self, field: FieldLease) -> bool {
        self.field_kind(field) == Some(FieldEditorKind::Choice)
    }
    pub(super) fn gesture_valid(&self) -> bool {
        let Some(gesture) = &self.interaction.gesture else {
            return false;
        };
        if !self.editable(gesture.context()) {
            return false;
        }
        let state = self.state.borrow();
        if self
            .interaction
            .gesture_selection
            .as_ref()
            .is_some_and(|(primary, nodes)| {
                state.selection.selected != *primary || state.selection.selected_nodes != *nodes
            })
        {
            return false;
        }
        // 发布使作者几何租约在下一绘制前退役，但屏幕相机仍有效；
        // 不能把租约交接当成真实平移/缩放，上方已校验原作者上下文。
        self.interaction.gesture_geometry.is_some_and(|frozen| {
            state.viewport.painted_canvas.is_some_and(|painted| {
                painted.widget == frozen.widget
                    && painted.bounds == frozen.bounds
                    && (painted.origin == frozen.origin
                        || self.interaction.previous_edge_origin.get() == Some(painted.origin))
                    && painted.scale == frozen.scale
                    && painted
                        .context
                        .is_some_and(|context| context.same_graph(frozen.context))
            })
        })
    }
    /// 新手势绑定已交付作者及屏幕实际相机；同文档回执可能在 Down 前到达，中间没有绘制。
    /// 不能从临时布局或未呈现所属来源虚构相机。
    pub(super) fn capture_gesture_geometry(
        &self,
        context: BlueprintEditContext,
    ) -> Option<CanvasGeometry> {
        if !self.editable(context) {
            return None;
        }
        let state = self.state.borrow();
        let painted = state.viewport.painted_canvas?;
        let owner = painted.context?;
        if painted.widget != self.id
            || painted.bounds != self.bounds
            || !owner.same_graph(context)
            || !painted.scale.is_finite()
            || painted.scale <= 0.
        {
            return None;
        }
        // 单独的命令上下文不能证明作者图已经到达。
        let delivered = match state.author.author_context {
            Some(author) => author == context,
            None => state
                .viewport
                .geometry
                .is_some_and(|geometry| geometry.context == context),
        };
        if !delivered {
            return None;
        }
        let document = state.author.document.as_ref()?;
        let (origin, scale) = self.transform(document);
        if scale != painted.scale
            || (origin != painted.origin
                && self.interaction.previous_edge_origin.get() != Some(painted.origin))
        {
            return None;
        }
        Some(CanvasGeometry {
            widget: self.id,
            bounds: painted.bounds,
            origin,
            scale: painted.scale,
            context,
            lease: state.viewport.geometry_lease,
        })
    }
    pub(super) fn gesture_at_presented_bounds(&self) -> bool {
        self.gesture_valid()
            && self
                .interaction
                .gesture_geometry
                .is_some_and(|geometry| geometry.bounds == self.bounds)
    }
    pub(super) fn cancel_stale(&mut self) {
        self.cancel_stale_variable_access_menu();
        if let Some(geometry) = self.node_search.geometry {
            let current = self.capture_gesture_geometry(geometry.context);
            if !self.node_search.retains_admission()
                || current.is_none_or(|now| {
                    now.widget != geometry.widget
                        || now.bounds != geometry.bounds
                        || now.origin != geometry.origin
                        || now.scale != geometry.scale
                        || now.context != geometry.context
                        || now.lease != geometry.lease
                })
            {
                self.node_search.close();
            }
        }
        self.retire_stale_organization_point();
        self.retire_stale_organization_region();
        self.sync_organization_controls();
        if self.inline_editor.event_once_menu.is_visible() && !self.event_once_menu_valid() {
            self.close_event_once_menu();
        }
        self.reconcile_pointer_intents();
        if self.interaction.gesture.is_some() && !self.gesture_valid() {
            let state = self.state.borrow();
            log::debug!(target: "cell_editor::blueprint_drag",
                "cancel captured gesture: author_context={:?} busy={} readonly={} selection={:?} frozen_camera={:?} painted_camera={:?}",
                state.author.context, state.busy, state.read_only, state.selection.selected,
                self.interaction.gesture_geometry, state.viewport.painted_canvas);
            drop(state);
            self.interaction.gesture = None;
            self.dirty = true;
        }
        if self.inline_editor.field.is_some_and(|f| {
            !self.editable(f.context)
                || self.state.borrow().selection.selected != Some(f.node)
                || self.state.borrow().selection.selected_nodes
                    != self.inline_editor.field_selection
                || (self.field_uses_select(f)
                    && !self
                        .state
                        .borrow()
                        .pending
                        .field_select
                        .is_some_and(|(source, _)| source == self.inline_editor.field_select.id()))
        }) {
            self.cancel_field();
        }
    }
    pub(super) fn event_once_menu_valid(&self) -> bool {
        let state = self.state.borrow();
        if let Some(lease) = state.debug_surface.debug_menu {
            // 组合菜单作为一份租约整体失效，包括其中的作者项。
            return lease.menu == self.inline_editor.event_once_menu.id()
                && lease.valid(&state)
                && lease.bounds == self.bounds
                && state.author.document.as_ref().is_some_and(|document| {
                    self.transform(document) == (lease.origin, lease.scale)
                });
        }
        state.event_once_menu.is_some_and(|lease| {
            lease.menu == self.inline_editor.event_once_menu.id()
                && lease.geometry.bounds == self.bounds
                && lease.valid(&state)
                && state.author.document.as_ref().is_some_and(|document| {
                    self.transform(document) == (lease.geometry.origin, lease.geometry.scale)
                })
        })
    }
    pub(super) fn close_event_once_menu(&mut self) {
        self.inline_editor.event_once_menu.set_visible(false);
        let mut state = self.state.borrow_mut();
        if state
            .org
            .organization_menu
            .as_ref()
            .is_some_and(|lease| lease.menu == self.inline_editor.event_once_menu.id())
        {
            state.org.organization_menu = None;
            state.context_flow_pin = None;
        }
        if state
            .debug_surface
            .debug_menu
            .is_some_and(|lease| lease.menu == self.inline_editor.event_once_menu.id())
        {
            state.debug_surface.debug_menu = None;
            state.debug_surface.debug.epoch = state.debug_surface.debug.epoch.wrapping_add(1);
        }
        if state
            .event_once_menu
            .is_some_and(|lease| lease.menu == self.inline_editor.event_once_menu.id())
        {
            state.event_once_menu = None;
            state.epoch = state.epoch.wrapping_add(1);
        }
        self.dirty = true;
    }
    pub(super) fn open_event_once_menu(&mut self, node: NodeId, position: Vec2) -> bool {
        let (geometry, debug_context, origin, scale) = {
            let state = self.state.borrow();
            let Some(document) = state.author.document.as_ref() else {
                return false;
            };
            let Some(real_node) = document.node(node) else {
                return false;
            };
            if !crate::organization_view::node_visible(document, state.org.group_scope, node) {
                return false;
            }
            let (origin, scale) = self.transform(document);
            let geometry = state.viewport.geometry.filter(|geometry| {
                !state.busy
                    && state.author.context == Some(geometry.context)
                    && geometry.widget == self.id
                    && geometry.bounds == self.bounds
                    && (geometry.origin, geometry.scale) == (origin, scale)
                    && (matches!(
                        real_node.template,
                        blueprint_editor::NodeTemplate::BeginPlay
                            | blueprint_editor::NodeTemplate::InputEvent
                    ) || (real_node.template == blueprint_editor::NodeTemplate::GetBinding
                        && state.widget_refs.widget_reference_context == state.author.context
                        && state
                            .widget_refs
                            .widget_reference_capabilities
                            .contains_key(&node)))
            });
            (geometry, state.debug_surface.debug.context, origin, scale)
        };
        if (geometry.is_none() && debug_context.is_none())
            || self.inline_editor.field.is_some()
            || self.interaction.gesture.is_some()
            || self.interaction.drag.is_some()
            || self.interaction.marquee.is_some()
        {
            return false;
        }
        self.camera.pan_inertia.cancel();
        // 每次打开使用新 ID，使先前打开的迟到动作失效，即使节点相同。
        self.inline_editor.event_once_menu = eui::ContextMenu::themed();
        self.inline_editor.event_once_menu.apply_theme(&self.theme);
        let (item, get_value, get_text) = if geometry.is_none() {
            (eui::MenuItemId::new_v4(), None, None)
        } else if let Some(label) = self
            .state
            .borrow()
            .author
            .document
            .as_ref()
            .and_then(|document| document.node(node))
            .and_then(|node| match node.template {
                blueprint_editor::NodeTemplate::BeginPlay => Some("触发此事件一次"),
                blueprint_editor::NodeTemplate::InputEvent => Some("触发按下一次"),
                _ => None,
            })
        {
            (
                self.inline_editor
                    .event_once_menu
                    .add_item(eui::MenuItem::new(label)),
                None,
                None,
            )
        } else {
            let (value, text) = self
                .state
                .borrow()
                .widget_refs
                .widget_reference_capabilities
                .get(&node)
                .copied()
                .unwrap_or_default();
            let mut value_item = eui::MenuItem::new("获取值");
            value_item.enabled = value;
            let mut text_item = eui::MenuItem::new("获取文本");
            text_item.enabled = text;
            if self
                .state
                .borrow()
                .widget_refs
                .widget_reference_labels
                .get(&node)
                .is_some_and(|(_, missing)| *missing)
            {
                value_item.label = "获取值（控件未绑定，撤销删除可恢复）".into();
                text_item.label = "获取文本（控件未绑定，撤销删除可恢复）".into();
            }
            (
                eui::MenuItemId::new_v4(),
                value.then_some(self.inline_editor.event_once_menu.add_item(value_item)),
                text.then_some(self.inline_editor.event_once_menu.add_item(text_item)),
            )
        };
        let debug_menu = debug_context.map(|context| {
            let state = self.state.borrow();
            let marker = state
                .debug_surface
                .debug
                .markers
                .get(&node)
                .filter(|marker| marker.configured);
            let toggle_or_remove = self
                .inline_editor
                .event_once_menu
                .add_item(eui::MenuItem::new(if marker.is_some() {
                    "移除断点"
                } else {
                    "添加断点"
                }));
            let enabled = marker.map(|marker| {
                (
                    self.inline_editor
                        .event_once_menu
                        .add_item(eui::MenuItem::new(if marker.enabled {
                            "禁用断点"
                        } else {
                            "启用断点"
                        })),
                    !marker.enabled,
                )
            });
            DebugMenuLease {
                context,
                node,
                epoch: state.debug_surface.debug.epoch,
                menu: self.inline_editor.event_once_menu.id(),
                toggle_or_remove,
                enabled,
                remove: marker.is_some(),
                bounds: self.bounds,
                origin,
                scale,
            }
        });
        self.add_organization_to_node_menu();
        if !self
            .inline_editor
            .event_once_menu
            .open_at(position, self.bounds)
        {
            let mut state = self.state.borrow_mut();
            state.org.organization_menu = None;
            state.debug_surface.debug_menu = None;
            state.event_once_menu = None;
            state.epoch = state.epoch.wrapping_add(1);
            self.dirty = true;
            return false;
        }
        let mut state = self.state.borrow_mut();
        state.debug_surface.debug_menu = debug_menu;
        state.event_once_menu = geometry.map(|geometry| EventOnceMenuLease {
            request: EventOnceRequest {
                context: geometry.context,
                node,
            },
            geometry,
            menu: self.inline_editor.event_once_menu.id(),
            item,
            get_value,
            get_text,
        });
        state.epoch = state.epoch.wrapping_add(1);
        self.dirty = true;
        true
    }
    fn inline_constant(&self, field: FieldLease) -> bool {
        field.field == Field::Value
            && self
                .inline_editor
                .field_inline
                .is_some_and(|r| r.height() >= 20. && r.width() >= 64.)
            && self
                .state
                .borrow()
                .author
                .document
                .as_ref()
                .and_then(|doc| doc.node(field.node))
                .is_some_and(|node| BlueprintPaint::constant_size(node).is_some())
    }

    pub(super) fn arrange_field(&mut self) {
        if let (Some(anchor), Some(field)) =
            (self.inline_editor.field_inline, self.inline_editor.field)
        {
            if field.field == Field::MathExpression {
                self.arrange_formula(field, anchor);
                return;
            }
            let constant = self.inline_constant(field);
            let in_place = field.field == Field::PrintText || constant;
            let width = if constant {
                anchor.width().min(184.)
            } else if in_place {
                anchor.width().max(120.)
            } else {
                match self.field_kind(field).unwrap_or(FieldEditorKind::Text) {
                    FieldEditorKind::Text => 260.,
                    FieldEditorKind::NumericList | FieldEditorKind::Color => 240.,
                    FieldEditorKind::Integer
                    | FieldEditorKind::Decimal
                    | FieldEditorKind::Choice
                    | FieldEditorKind::Boolean
                    | FieldEditorKind::Reference
                    | FieldEditorKind::ReadOnly
                    | FieldEditorKind::Action
                    | FieldEditorKind::AuthorValue => 184.,
                }
            }
            .min((self.bounds.width() - 32.).max(80.));
            let height = if in_place {
                anchor.height().clamp(24., 32.)
            } else {
                32.
            };
            let mut min = if in_place && !constant {
                anchor.min
            } else {
                (anchor.min + anchor.max - Vec2::new(width, height)) * 0.5
            };
            let min_x = self.bounds.min.x + 16.;
            let min_y = self.bounds.min.y + 34.;
            let max_x = (self.bounds.max.x - width - 16.).max(min_x);
            let bottom_inset = if in_place { 4. } else { 34. };
            let max_y = (self.bounds.max.y - height - bottom_inset).max(min_y);
            min.x = min.x.clamp(min_x, max_x);
            min.y = min.y.clamp(min_y, max_y);
            let rect = Rect::from_min_max(min, min + Vec2::new(width, height));
            self.inline_editor.field_input.style_mut().min_size = rect.size();
            self.inline_editor.field_input.layout(rect.min, rect.size());
            self.inline_editor
                .field_select
                .set_available_bounds(self.bounds);
            self.inline_editor
                .field_select
                .layout(rect.min, rect.size());
            return;
        }
        self.inline_editor
            .field_input
            .layout(self.bounds.min, Vec2::ZERO);
        self.inline_editor
            .field_select
            .layout(self.bounds.min, Vec2::ZERO);
    }
    pub(super) fn begin_field_at(
        &mut self,
        lease: FieldLease,
        value: String,
        anchor: Rect,
        ctx: &mut EventContext<'_>,
    ) {
        if self
            .state
            .borrow_mut()
            .deny_operation(operation_for_inspector_field(lease.field))
        {
            ctx.request_paint();
            return;
        }
        let focus = self.activate_field(lease, value, anchor);
        ctx.request_layout();
        ctx.request_focus_for(focus);
    }
    pub(super) fn activate_field(
        &mut self,
        lease: FieldLease,
        value: String,
        anchor: Rect,
    ) -> WidgetId {
        self.cancel_field();
        self.clear_hover();
        self.inline_editor.field = Some(lease);
        self.inline_editor.field_selection = self.state.borrow().selection.selected_nodes.clone();
        self.inline_editor.field_inline = Some(anchor);
        self.inline_editor.field_error = None;
        self.inline_editor.field_input.clear_error();
        let label = self
            .field_kind(lease)
            .map(field_editor_label)
            .unwrap_or("值");
        self.inline_editor
            .field_input
            .set_placeholder(format!("输入{label}"));
        if self.field_uses_select(lease) {
            let state = self.state.borrow();
            let options = state
                .author
                .document
                .as_ref()
                .and_then(|document| document.node(lease.node))
                .map(|node| state.inspector_choices(node, lease.field))
                .unwrap_or_default();
            self.inline_editor.field_select.set_option_items(
                options
                    .into_iter()
                    .map(|c| eui::SelectOption::new(c.key, c.label))
                    .collect(),
            );
            self.inline_editor.field_select.set_value(Some(&value));
            drop(state);
            self.inline_editor.field_select.set_enabled(true);
            self.state.borrow_mut().pending.field_select =
                Some((self.inline_editor.field_select.id(), lease));
        } else {
            self.inline_editor.field_input.set_text(value);
            self.inline_editor.field_input.select_all();
            self.inline_editor.field_input.set_enabled(true);
        }
        if lease.field == Field::MathExpression {
            self.inline_editor
                .field_input
                .set_placeholder("y = ax^2 + bx + c");
            self.update_formula(lease);
        }
        self.arrange_field();
        if self.field_uses_select(lease) {
            self.inline_editor.field_select.id()
        } else {
            self.inline_editor.field_input.id()
        }
    }
    pub(super) fn commit_field(&mut self) -> bool {
        let Some(field) = self.inline_editor.field else {
            return true;
        };
        if !self.editable(field.context) {
            self.cancel_field();
            return false;
        }
        let result = if let Some(pin) = self.inline_editor.literal_pin {
            if self.inline_editor.field_input.text().trim().is_empty() {
                self.cancel_field();
                self.inline_editor.field_error = None;
                self.inline_editor.field_input.clear_error();
                self.dirty = true;
                return true;
            }
            self.literal_edit(field, pin, self.inline_editor.field_input.text())
                .map(|kind| (kind, false))
        } else {
            let s = self.state.borrow();
            s.author
                .document
                .as_ref()
                .and_then(|d| d.node(field.node))
                .ok_or_else(|| "节点已变化".to_owned())
                .and_then(|node| {
                    parse_field(node, field.field, self.inline_editor.field_input.text()).map(
                        |kind| {
                            let unchanged = field_feedback::unchanged(node, field.field, &kind);
                            (kind, unchanged)
                        },
                    )
                })
        };
        let result = result.and_then(|(kind, unchanged)| {
            let mut state = self.state.borrow_mut();
            let operation = operation_for_edit(&kind);
            if state.deny_operation(operation) {
                Err(state.operation_reason(operation).unwrap())
            } else {
                Ok((kind, unchanged))
            }
        });
        match result {
            Ok((kind, unchanged)) => {
                if self.inline_editor.literal_pin.is_some() {
                    self.state.borrow_mut().edits.push(BlueprintEditAction {
                        context: field.context,
                        kind,
                    });
                } else if !unchanged {
                    self.state.borrow_mut().queue_field(
                        field,
                        self.inline_editor.field_input.text().to_owned(),
                        kind,
                    );
                }
                // 关闭画布浮层，已提交反馈继续由共享状态持有。
                self.cancel_field();
                self.inline_editor.field_error = None;
                self.inline_editor.field_input.clear_error();
                self.dirty = true;
                true
            }
            Err(error) => {
                self.inline_editor.field_error = Some(error);
                self.inline_editor
                    .field_input
                    .set_error(self.inline_editor.field_error.clone().unwrap_or_default());
                self.dirty = true;
                false
            }
        }
    }

    pub(super) fn validate_field_draft(&mut self) {
        let Some(field) = self.inline_editor.field else {
            return;
        };
        if field.field == Field::MathExpression {
            self.update_formula(field);
            return;
        }
        let Some(kind) = self.field_kind(field) else {
            return;
        };
        if matches!(kind, FieldEditorKind::Text | FieldEditorKind::Choice) {
            self.inline_editor.field_error = None;
            self.inline_editor.field_input.clear_error();
            return;
        }
        let source = self.inline_editor.field_input.text().to_owned();
        let filtered = sanitize_field_text(kind, &source);
        if filtered != source {
            self.inline_editor.field_input.set_text(filtered.clone());
            self.inline_editor.field_error = Some(match kind {
                FieldEditorKind::Integer => "数字及开头负号".into(),
                FieldEditorKind::Decimal => "数字、负号及一个小数点".into(),
                FieldEditorKind::NumericList => "用逗号分隔数值".into(),
                FieldEditorKind::Color => "RGBA 0–1".into(),
                _ => String::new(),
            });
            self.inline_editor
                .field_input
                .set_error(self.inline_editor.field_error.clone().unwrap_or_default());
            self.dirty = true;
            return;
        }
        let valid = if let Some(pin) = self.inline_editor.literal_pin {
            self.literal_template(field, pin, &filtered).is_some()
        } else {
            let state = self.state.borrow();
            state
                .author
                .document
                .as_ref()
                .and_then(|document| document.node(field.node))
                .is_some_and(|node| parse_field(node, field.field, &filtered).is_ok())
        };
        self.inline_editor.field_error = (!valid).then(|| match kind {
            FieldEditorKind::Integer => "请输入有效整数".into(),
            FieldEditorKind::Decimal => "请输入有效浮点数".into(),
            FieldEditorKind::NumericList => "数值数量或范围无效".into(),
            FieldEditorKind::Color => "请输入 RGBA 0–1 的有限颜色值".into(),
            _ => "输入无效".into(),
        });
        if let Some(error) = &self.inline_editor.field_error {
            self.inline_editor.field_input.set_error(error.clone());
        } else {
            self.inline_editor.field_input.clear_error();
        }
        self.dirty = true;
    }

    pub(super) fn render_inline_field(&self, renderer: &mut Renderer) {
        let (Some(field), Some(anchor)) =
            (self.inline_editor.field, self.inline_editor.field_inline)
        else {
            return;
        };
        if field.field == Field::MathExpression {
            self.render_formula(renderer, anchor);
            return;
        }
        if field.field == Field::PrintText || self.inline_constant(field) {
            renderer.render_widget(&self.inline_editor.field_input);
            return;
        }
        let uses_select = self.field_uses_select(field);
        let input = if uses_select {
            self.inline_editor.field_select.bounds()
        } else {
            self.inline_editor.field_input.bounds()
        };
        let popup = Rect::from_min_max(
            input.min - Vec2::new(8., 25.),
            input.max + Vec2::new(8., 24.),
        );
        renderer.draw_rounded_rect_with_shadow(
            popup,
            7.,
            Some(self.colors().palette.surface),
            Some(stroke(self.colors().palette.accent, 1.)),
            Some(eui::Shadow {
                offset: Vec2::new(0., 7.),
                spread: 1.,
                blur: 18.,
                color: self.colors().shadow(165),
            }),
        );
        let label = self
            .field_kind(field)
            .map(field_editor_label)
            .unwrap_or("输入");
        self.text(renderer, popup.min + Vec2::new(8., 6.), label, 11.);
        if self.inline_editor.field_error.is_none() {
            renderer.draw_text(
                popup.min + Vec2::new(8., popup.height() - 18.),
                "Enter 确认 · 失焦保存 · Esc 取消",
                self.colors().palette.muted,
                10.5,
                Some((popup.width() - 16.).max(0.)),
            );
        }
        if uses_select {
            renderer.render_widget(&self.inline_editor.field_select);
        } else {
            renderer.render_widget(&self.inline_editor.field_input);
        }
    }
}
