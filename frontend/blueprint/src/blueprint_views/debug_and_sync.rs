//! BlueprintViews 操作可用性、调试断点上下文、画布草稿与状态同步方法。

use super::*;

impl BlueprintViews {
    pub fn set_operation_availability(
        &self,
        value: crate::blueprint_availability::BlueprintAvailability,
    ) {
        let mut state = self.state.borrow_mut();
        if state.availability.as_ref() != Some(&value) {
            if !value.pending {
                state.inspector.inspector_draft_grants = value.context.map(|context| {
                    let grants = InspectorEditability::for_operations(|op| {
                        value.reason(Some(context), op).is_none()
                    });
                    (context, grants)
                });
            }
            state.availability = Some(value);
            state.retire_variable_access();
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    pub fn set_operation_feedback(
        &self,
        context: Option<BlueprintEditContext>,
        message: Option<String>,
    ) {
        let mut state = self.state.borrow_mut();
        let value = message.map(|message| (context, message));
        if state.operation_feedback != value {
            state.operation_feedback = value;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    pub fn operation_feedback(&self) -> Option<String> {
        let s = self.state.borrow();
        s.current_operation_error().map(str::to_owned)
    }
    pub fn take_sequence_advisory(&self) -> Option<&'static str> {
        let s = self.state.borrow();
        let document = s
            .author
            .document
            .as_ref()
            .filter(|_| !s.author.presentation_suspended);
        s.sequence_advisory
            .borrow_mut()
            .take_message(document, s.selection.selected)
    }
    pub fn take_ui_feedback(&self) -> Vec<String> {
        std::mem::take(&mut self.state.borrow_mut().ui_feedback)
    }
    pub fn operation_owner_context(&self) -> Option<BlueprintEditContext> {
        let s = self.state.borrow();
        (!s.author.presentation_suspended)
            .then_some(s.author.context.or(s.author.author_context))
            .flatten()
    }
    pub fn operation_reason(&self, operation: &str) -> Option<String> {
        self.state.borrow().operation_reason(operation)
    }
    pub fn handle_node_search_action(&self, action: &UiAction, scene: &mut eui::UiScene) -> bool {
        let ids = self
            .state
            .borrow()
            .canvas_ids
            .iter()
            .copied()
            .collect::<Vec<_>>();
        for id in ids {
            if scene
                .with_widget_mut(id, |w| {
                    let Some(view) = w.as_any_mut().downcast_mut::<View>() else {
                        return false;
                    };
                    view.cancel_stale();
                    view.node_search.handle_action(action)
                })
                .unwrap_or(false)
            {
                return true;
            }
        }
        false
    }
    pub fn node_search_open(&self) -> bool {
        self.state.borrow().node_search_open
    }

    // 只有保留式 BlueprintDocument 将投影生命周期交给实际画布；普通纯侧栏消费者仍显式持有来源。
    pub(crate) fn bind_document_lifetime(&self) {
        self.state.borrow_mut().document_lifetime = true;
    }

    /// A trial canvas leaves secondary clicks to host input and secondary drags to navigation.
    pub fn configure_graph_trial(&self) {
        self.set_edit_context(None, true, false);
        self.state.borrow_mut().debug_surface.graph_trial = true;
    }

    /// 绑定 Host 授权的调试来源，独立于作者权限。
    pub fn set_debug_context(&self, context: Option<BlueprintDebugContext>) {
        self.state.borrow_mut().debug_surface.debug.set_context(context);
    }

    pub fn debug_context(&self) -> Option<BlueprintDebugContext> {
        self.state.borrow().debug_surface.debug.context
    }

    /// 真实保留画布 ID；只读固定视图也可取得。
    pub fn debug_canvas_widget(&self) -> Option<WidgetId> {
        self.state.borrow().debug_surface.debug_canvas
    }

    /// 仅返回正式作者 ID；折叠组边界视觉不进入集合。
    pub fn debug_node_ids(&self) -> Vec<NodeId> {
        self.state.borrow().debug_surface.debug.nodes.iter().copied().collect()
    }

    pub fn set_debug_markers(&self, markers: Vec<BlueprintBreakpointMarker>) {
        self.state.borrow_mut().debug_surface.debug.set_markers(markers);
    }

    pub fn set_last_executed_node(&self, node: Option<NodeId>) {
        self.state.borrow_mut().debug_surface.debug.set_last_executed(node);
    }

    pub fn take_debug_request(&self) -> Option<BlueprintDebugRequest> {
        self.state.borrow_mut().debug_surface.debug.take_request()
    }

    /// Host 统一 Input 路由须先建立画布焦点；此处仅排队意图，不改变作者或断点权威。
    pub fn request_toggle_selected_breakpoint(&self) -> bool {
        let mut state = self.state.borrow_mut();
        let (Some(context), Some(node)) = (state.debug_surface.debug.context, state.selection.selected) else {
            return false;
        };
        if !state.author.document.as_ref().is_some_and(|document| {
            crate::organization_view::node_visible(document, state.org.group_scope, node)
        }) {
            return false;
        }
        state.debug_surface.debug.enqueue(BlueprintDebugRequest {
            context,
            node,
            action: BlueprintDebugAction::Toggle,
        })
    }

    /// 前端 QA 的只读计数器；作者修订不能来自这些值。
    pub fn canvas_cache_stats(&self, scene: &eui::UiScene) -> Option<(u64, u64, usize, usize)> {
        self.state.borrow().view_ids.iter().find_map(|id| {
            scene
                .with_widget(*id, |widget| {
                    let view = widget.as_any().downcast_ref::<View>()?;
                    if !matches!(view.kind, Kind::Canvas) {
                        return None;
                    }
                    let paint = view.render_caches.pan_cache.borrow();
                    let hit = view.render_caches.wire_hit_cache.borrow();
                    Some((
                        paint.node_rebuilds,
                        paint.wire_rebuilds,
                        hit.builds,
                        hit.curves_rebuilt,
                    ))
                })
                .flatten()
        })
    }
    pub fn new() -> Self {
        Self::default()
    }
    pub fn canvas_widget(&self) -> eui::WidgetRef {
        Box::new(View::new(Kind::Canvas, self.state.clone()))
    }
    /// 返回这些视图所属的保留画布，不创建第二个画布。
    pub fn canvas_widget_id(&self, scene: &eui::UiScene) -> Option<WidgetId> {
        self.state.borrow().view_ids.iter().find_map(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<View>()
                        .is_some_and(|view| matches!(view.kind, Kind::Canvas))
                })
                .filter(|found| *found)
                .map(|_| *id)
        })
    }
    /// Host 切换编辑表面时退役未确认指针/行内缓冲；已释放动作和待处理提交仍归原分派持有。
    pub fn cancel_input_drafts(&self, scene: &mut eui::UiScene) -> bool {
        let ids = self.state.borrow().view_ids.clone();
        let mut changed = false;
        for id in ids {
            changed |= scene
                .with_widget_mut(id, |widget| {
                    let Some(view) = widget.as_any_mut().downcast_mut::<View>() else {
                        return false;
                    };
                    let changed = view.interaction.gesture.is_some()
                        || view.interaction.pin_effects_drag.is_some()
                        || view
                            .org.organization_region_draft
                            .as_ref()
                            .is_some_and(|draft| !draft.submitted)
                        || view.state.borrow().org.organization_layout.is_some()
                        || view.state.borrow().org.organization_properties.is_some()
                        || view.org.organization_point_draft.is_some()
                        || view.interaction.drag.is_some()
                        || view.interaction.marquee.is_some()
                        || view.inline_editor.event_once_menu.is_visible()
                        || view.variable_access_menu.is_visible()
                        || view.inline_editor.field.is_some();
                    view.close_event_once_menu();
                    view.close_variable_access_menu();
                    view.cancel_organization_point();
                    view.cancel_organization_region(false);
                    view.state.borrow_mut().org.organization_layout = None;
                    view.state.borrow_mut().cancel_organization_properties();
                    if view.state.borrow().inspector.inspector_number_preview.is_some() {
                        let mut st = view.state.borrow_mut();
                        st.inspector.inspector_number_preview = None;
                        st.epoch = st.epoch.wrapping_add(1);
                    }
                    view.cancel_pointer_intents(false);
                    view.interaction.gesture = None;
                    view.interaction.drag = None;
                    view.inline_editor.field_input.retire_edit_session(true);
                    view.cancel_field();
                    if changed {
                        view.dirty = true;
                    }
                    changed
                })
                .unwrap_or(false);
        }
        changed
    }
    pub fn has_unconfirmed_draft(&self, scene: &eui::UiScene) -> bool {
        self.state.borrow().view_ids.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    let Some(view) = widget.as_any().downcast_ref::<View>() else {
                        return false;
                    };
                    let pointer = match &view.interaction.gesture {
                        Some(Gesture::Node { dragging, .. }) => *dragging,
                        Some(
                            Gesture::Wire { .. }
                            | Gesture::Disconnect { .. }
                            | Gesture::DisconnectWire { .. },
                        ) => true,
                        Some(Gesture::SpawnNode { .. } | Gesture::BooleanSwitch { .. }) | None => {
                            false
                        }
                    };
                    let deferred = view.interaction.deferred_drag.as_ref().is_some_and(|draft| {
                        !draft.released && draft.position() != draft.expected.position
                    });
                    let text = view.inline_editor.field.is_some_and(|field| {
                        let state = view.state.borrow();
                        state
                            .author.document
                            .as_ref()
                            .and_then(|document| document.node(field.node))
                            .and_then(|node| {
                                state
                                    .inspector_fields(node)
                                    .into_iter()
                                    .find(|spec| spec.field == field.field)
                            })
                            .is_some_and(|spec| {
                                !view.inline_editor.field_input.preedit().is_empty()
                                    || view.inline_editor.field_input.text() != spec.value
                            })
                    });
                    pointer
                        || deferred
                        || text
                        || (view.variable_access_menu.is_visible()
                            && view.variable_access_menu_valid())
                        || view.org.organization_point_draft.is_some()
                        || view
                            .org.organization_region_draft
                            .as_ref()
                            .is_some_and(|draft| !draft.submitted)
                        || view.state.borrow().org.organization_layout.is_some()
                        || view.state.borrow().org.organization_properties.is_some()
                })
                .unwrap_or(false)
        })
    }
    pub fn rebind_sidebars(&self, scene: &mut eui::UiScene, ids: &[WidgetId]) {
        for &id in ids {
            let needs_rebind = scene.with_widget(id, |widget| {
                widget.as_any().downcast_ref::<View>().is_some_and(|view| {
                    !matches!(view.kind, Kind::Canvas) && !Rc::ptr_eq(&view.state, &self.state)
                })
            });
            if needs_rebind == Some(true) {
                scene.with_widget_mut(id, |widget| {
                    if let Some(view) = widget.as_any_mut().downcast_mut::<View>() {
                        view.rebind(self.state.clone());
                    }
                });
            }
        }
    }
    pub fn register_factories(
        &self,
        registry: &mut WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        for (tag, kind) in [
            ("BlueprintCanvas", Kind::Canvas),
            ("BlueprintHierarchy", Kind::Hierarchy),
        ] {
            let state = self.state.clone();
            registry
                .register_composite_descriptor(WidgetDescriptor::custom(tag), move |_, _, _| {
                    Ok(Box::new(View::new(kind, state.clone())))
                })?;
            registry.register_layout_descriptor(
                tag,
                eui::WidgetLayoutDescriptor {
                    capability: eui::WidgetLayoutCapability::Slot,
                    ..Default::default()
                },
            )?;
        }
        Ok(())
    }
    pub fn sync(
        &self,
        document: Option<Arc<BlueprintEditor>>,
        selected: Option<NodeId>,
        status: String,
    ) {
        let mut s = self.state.borrow_mut();
        let same = match (&s.author.document, &document) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let same_geometry = same
            || match (&s.author.document, &document) {
                (Some(a), Some(b)) => crate::organization_view::same_geometry(a, b),
                (None, None) => true,
                _ => false,
            };
        if same && selected == s.selection.selected && status == s.status {
            return;
        }
        if document.is_none() {
            s.pin_effects.displayed_graph = None;
            s.pin_effects.dissolve = Default::default();
            s.pending.pending_wire = None;
            s.pending.pending_move = None;
        }
        if document.is_none() || selected != s.selection.selected {
            s.pending.field_view_generation = s.pending.field_view_generation.wrapping_add(1);
            s.pending.pending_field = None;
            s.inspector.inspector_number_preview = None;
            s.cancel_unsubmitted_move();
            s.pending.field_select = None;
            s.inspector.inspector_title_widget = None;
        }
        if !same && !same_geometry {
            s.author.author_context = None;
            s.selection.actions.clear();
            s.selection.selection_actions.clear();
            s.clear_queued_edits();
            s.pending.field_select = None;
            s.viewport.geometry = None;
            s.selection.selected_wire = None;
        }
        let mut scope = s.org.group_scope;
        for _ in 0..64 {
            let Some(id) = scope else {
                break;
            };
            if document
                .as_ref()
                .is_some_and(|d| d.presentation.groups.contains_key(&id))
            {
                break;
            }
            scope = s
                .author.document
                .as_ref()
                .and_then(|d| d.presentation.groups.get(&id))
                .and_then(|g| g.parent);
        }
        s.org.group_scope = scope;
        if s.org.selected_presentation.is_some_and(|id| {
            !document.as_ref().is_some_and(|d| {
                d.presentation.groups.contains_key(&id) || d.presentation.comments.contains_key(&id)
            })
        }) {
            s.org.selected_presentation = None;
        }
        if !same {
            if s.pin_effects.preview.take().is_some() {
                s.pin_effects.reset_position();
            }
            s.debug_surface.debug
                .sync_nodes(document.iter().flat_map(|d| d.nodes.iter().map(|n| n.id)));
        }
        if !same {
            s.note_inspector_document_change(document.as_deref(), selected);
        }
        s.author.document = document;
        let previous = std::mem::take(&mut s.selection.selected_nodes);
        s.selection.selected_nodes = previous
            .into_iter()
            .filter(|id| s.author.document.as_ref().is_some_and(|d| d.node(*id).is_some()))
            .collect();
        if selected != s.selection.selected || selected.is_some_and(|id| !s.selection.selected_nodes.contains(&id)) {
            s.selection.selected_nodes = selected.into_iter().collect();
            s.selection.selected_wire = None;
        }
        s.selection.selected = selected;
        s.status = status;
        s.epoch = s.epoch.wrapping_add(1);
    }
    /// 绑定当前作者快照后同步临时选择。
    pub fn set_selections(&self, nodes: &[NodeId], primary: Option<NodeId>) {
        let mut s = self.state.borrow_mut();
        let mut nodes = nodes
            .iter()
            .copied()
            .filter(|id| s.author.document.as_ref().is_some_and(|d| d.node(*id).is_some()))
            .collect::<Vec<_>>();
        nodes.sort_unstable();
        nodes.dedup();
        let primary = primary
            .filter(|id| nodes.contains(id))
            .or_else(|| nodes.last().copied());
        if s.selection.selected_nodes != nodes || s.selection.selected != primary {
            s.pending.field_view_generation = s.pending.field_view_generation.wrapping_add(1);
            s.pending.pending_field = None;
            s.inspector.inspector_number_preview = None;
            s.selection.selected_wire = None;
            s.selection.selected_nodes = nodes;
            s.selection.selected = primary;
            s.cancel_unsubmitted_move();
            s.pending.field_select = None;
            s.inspector.inspector_title_widget = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn has_selected_wire(&self) -> bool {
        self.state.borrow().selection.selected_wire.is_some()
    }

}
