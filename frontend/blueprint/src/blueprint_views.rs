//! 蓝图视图协调器（BlueprintViews）：连接宿主状态、属性检查器、导航与画布 Widget。
use super::*;

#[derive(Clone, Default)]
pub struct BlueprintViews {
    pub(super) state: Rc<RefCell<State>>,
}
impl BlueprintViews {
    pub fn set_operation_availability(
        &self,
        value: crate::blueprint_availability::BlueprintAvailability,
    ) {
        let mut state = self.state.borrow_mut();
        if state.availability.as_ref() != Some(&value) {
            if !value.pending {
                state.inspector_draft_grants = value.context.map(|context| {
                    let grants = InspectorEditability::for_operations(|op| {
                        value.reason(Some(context), op).is_none()
                    });
                    (context, grants)
                });
            }
            state.availability = Some(value);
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
    pub fn take_ui_feedback(&self) -> Vec<String> {
        std::mem::take(&mut self.state.borrow_mut().ui_feedback)
    }
    pub fn operation_owner_context(&self) -> Option<BlueprintEditContext> {
        let s = self.state.borrow();
        (!s.presentation_suspended)
            .then_some(s.context.or(s.author_context))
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

    /// 绑定 Host 授权的调试来源，独立于作者权限。
    pub fn set_debug_context(&self, context: Option<BlueprintDebugContext>) {
        self.state.borrow_mut().debug.set_context(context);
    }

    pub fn debug_context(&self) -> Option<BlueprintDebugContext> {
        self.state.borrow().debug.context
    }

    /// 真实保留画布 ID；只读固定视图也可取得。
    pub fn debug_canvas_widget(&self) -> Option<WidgetId> {
        self.state.borrow().debug_canvas
    }

    /// 仅返回正式作者 ID；折叠组边界视觉不进入集合。
    pub fn debug_node_ids(&self) -> Vec<NodeId> {
        self.state.borrow().debug.nodes.iter().copied().collect()
    }

    pub fn set_debug_markers(&self, markers: Vec<BlueprintBreakpointMarker>) {
        self.state.borrow_mut().debug.set_markers(markers);
    }

    pub fn take_debug_request(&self) -> Option<BlueprintDebugRequest> {
        self.state.borrow_mut().debug.take_request()
    }

    /// Host 统一 Input 路由须先建立画布焦点；此处仅排队意图，不改变作者或断点权威。
    pub fn request_toggle_selected_breakpoint(&self) -> bool {
        let mut state = self.state.borrow_mut();
        let (Some(context), Some(node)) = (state.debug.context, state.selected) else {
            return false;
        };
        if !state.document.as_ref().is_some_and(|document| {
            crate::organization_view::node_visible(document, state.group_scope, node)
        }) {
            return false;
        }
        state.debug.enqueue(BlueprintDebugRequest {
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
                    let paint = view.pan_cache.borrow();
                    let hit = view.wire_hit_cache.borrow();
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
                    let changed = view.gesture.is_some()
                        || view
                            .organization_region_draft
                            .as_ref()
                            .is_some_and(|draft| !draft.submitted)
                        || view.state.borrow().organization_layout.is_some()
                        || view.state.borrow().organization_properties.is_some()
                        || view.organization_point_draft.is_some()
                        || view.drag.is_some()
                        || view.marquee.is_some()
                        || view.event_once_menu.is_visible()
                        || view.field.is_some();
                    view.close_event_once_menu();
                    view.cancel_organization_point();
                    view.cancel_organization_region(false);
                    view.state.borrow_mut().organization_layout = None;
                    view.state.borrow_mut().cancel_organization_properties();
                    view.cancel_pointer_intents(false);
                    view.gesture = None;
                    view.drag = None;
                    view.field_input.retire_edit_session(true);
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
                    let pointer = match &view.gesture {
                        Some(Gesture::Node { dragging, .. }) => *dragging,
                        Some(
                            Gesture::Wire { .. }
                            | Gesture::Disconnect { .. }
                            | Gesture::DisconnectWire { .. },
                        ) => true,
                        None => false,
                    };
                    let deferred = view.deferred_drag.as_ref().is_some_and(|draft| {
                        !draft.released && draft.position() != draft.expected.position
                    });
                    let text = view.field.is_some_and(|field| {
                        let state = view.state.borrow();
                        state
                            .document
                            .as_ref()
                            .and_then(|document| document.node(field.node))
                            .and_then(|node| {
                                state
                                    .inspector_fields(node)
                                    .into_iter()
                                    .find(|spec| spec.field == field.field)
                            })
                            .is_some_and(|spec| {
                                !view.field_input.preedit().is_empty()
                                    || view.field_input.text() != spec.value
                            })
                    });
                    pointer
                        || deferred
                        || text
                        || view.organization_point_draft.is_some()
                        || view
                            .organization_region_draft
                            .as_ref()
                            .is_some_and(|draft| !draft.submitted)
                        || view.state.borrow().organization_layout.is_some()
                        || view.state.borrow().organization_properties.is_some()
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
        let same = match (&s.document, &document) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let same_geometry = same
            || match (&s.document, &document) {
                (Some(a), Some(b)) => crate::organization_view::same_geometry(a, b),
                (None, None) => true,
                _ => false,
            };
        if same && selected == s.selected && status == s.status {
            return;
        }
        if document.is_none() {
            s.pending_wire = None;
            s.pending_move = None;
        }
        if document.is_none() || selected != s.selected {
            s.field_view_generation = s.field_view_generation.wrapping_add(1);
            s.pending_field = None;
            s.cancel_unsubmitted_move();
            s.field_select = None;
            s.inspector_title_widget = None;
        }
        if !same && !same_geometry {
            s.author_context = None;
            s.actions.clear();
            s.selection_actions.clear();
            s.clear_queued_edits();
            s.field_select = None;
            s.geometry = None;
            s.selected_wire = None;
        }
        let mut scope = s.group_scope;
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
                .document
                .as_ref()
                .and_then(|d| d.presentation.groups.get(&id))
                .and_then(|g| g.parent);
        }
        s.group_scope = scope;
        if s.selected_presentation.is_some_and(|id| {
            !document.as_ref().is_some_and(|d| {
                d.presentation.groups.contains_key(&id) || d.presentation.comments.contains_key(&id)
            })
        }) {
            s.selected_presentation = None;
        }
        if !same {
            s.debug
                .sync_nodes(document.iter().flat_map(|d| d.nodes.iter().map(|n| n.id)));
        }
        if !same {
            s.note_inspector_document_change(document.as_deref(), selected);
        }
        s.document = document;
        let previous = std::mem::take(&mut s.selected_nodes);
        s.selected_nodes = previous
            .into_iter()
            .filter(|id| s.document.as_ref().is_some_and(|d| d.node(*id).is_some()))
            .collect();
        if selected != s.selected || selected.is_some_and(|id| !s.selected_nodes.contains(&id)) {
            s.selected_nodes = selected.into_iter().collect();
            s.selected_wire = None;
        }
        s.selected = selected;
        s.status = status;
        s.epoch = s.epoch.wrapping_add(1);
    }
    /// 绑定当前作者快照后同步临时选择。
    pub fn set_selections(&self, nodes: &[NodeId], primary: Option<NodeId>) {
        let mut s = self.state.borrow_mut();
        let mut nodes = nodes
            .iter()
            .copied()
            .filter(|id| s.document.as_ref().is_some_and(|d| d.node(*id).is_some()))
            .collect::<Vec<_>>();
        nodes.sort_unstable();
        nodes.dedup();
        let primary = primary
            .filter(|id| nodes.contains(id))
            .or_else(|| nodes.last().copied());
        if s.selected_nodes != nodes || s.selected != primary {
            s.field_view_generation = s.field_view_generation.wrapping_add(1);
            s.pending_field = None;
            s.selected_wire = None;
            s.selected_nodes = nodes;
            s.selected = primary;
            s.cancel_unsubmitted_move();
            s.field_select = None;
            s.inspector_title_widget = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn has_selected_wire(&self) -> bool {
        self.state.borrow().selected_wire.is_some()
    }

    /// 仅按身份检查属性输入接入，不构造字段值或选项载荷；不能用主节点冒充多选集合。
    pub fn inspector_identity(&self) -> Option<(BlueprintEditContext, NodeId)> {
        let s = self.state.borrow();
        let context = s.context?;
        let node = s.selected?;
        if s.author_context != Some(context) || s.selected_nodes.as_slice() != [node] {
            return None;
        }
        s.document.as_ref()?.node(node)?;
        Some((context, node))
    }

    /// 推进本地输入代次，作者状态和原命令身份仍归项目会话。
    pub(crate) fn advance_inspector_draft(&self) {
        let mut s = self.state.borrow_mut();
        s.field_draft_generation = s.field_draft_generation.wrapping_add(1);
    }

    /// 分派后将控制器已生成的请求 ID 关联到原字段提交。
    pub fn bind_field_submission(
        &self,
        action: &BlueprintEditAction,
        request: cell_semantics::SemanticRequestId,
        binding_generation: u64,
        author_generation: u64,
    ) {
        let mut s = self.state.borrow_mut();
        if let Some(pending) = &mut s.pending_field
            && pending.lease.context == action.context
            && field_feedback::same_field_edit(&pending.kind, &action.kind)
        {
            pending.submission = Some((request, binding_generation, author_generation));
        }
    }

    /// 由原会话消费完整终态后调用，按原请求和代次返还字段反馈。
    pub fn field_submission_result(
        &self,
        request: cell_semantics::SemanticRequestId,
        binding_generation: u64,
        author_generation: u64,
        accepted: bool,
    ) {
        let mut s = self.state.borrow_mut();
        let Some(pending) = s.pending_field.as_ref() else {
            return;
        };
        if pending.view_generation != s.field_view_generation
            || !pending.submission.is_some_and(|(id, binding, view)| {
                id == request && binding == binding_generation && view == author_generation
            })
        {
            return;
        }
        if accepted {
            let pending = s.pending_field.as_mut().unwrap();
            pending.accepted = true;
            pending.terminal_accepted = true;
        } else {
            s.pending_field = None;
        }
        s.epoch = s.epoch.wrapping_add(1);
    }

    pub(crate) fn inspector_draft_generation(&self) -> u64 {
        self.state.borrow().field_draft_generation
    }

    pub(crate) fn inspector_acknowledged_successor(
        &self,
        before: BlueprintEditContext,
    ) -> Option<BlueprintEditContext> {
        let s = self.state.borrow();
        if s.presentation_suspended {
            return None;
        }
        let (receipt, view, generation) = s.field_ack?;
        (receipt.before == before
            && Some(receipt.after) == s.author_context
            && view == s.field_view_generation
            && generation < s.field_draft_generation)
            .then_some(receipt.after)
    }

    /// 暂态展示按完整来源保留文字和输入法草稿，确认仍核对原基线。
    pub(crate) fn inspector_retained_target(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
    ) -> bool {
        let state = self.state.borrow();
        !state.read_only
            && state
                .context
                .is_some_and(|current| current.same_graph(context))
            && state.selected == Some(node)
            && state.selected_nodes.as_slice() == [node]
    }
    pub(crate) fn inspector_draft_editability(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
    ) -> InspectorEditability {
        let s = self.state.borrow();
        let editable = !s.read_only
            && s.context.is_some_and(|current| current.same_graph(context))
            && s.selected == Some(node)
            && s.selected_nodes.as_slice() == [node];
        if !editable {
            return InspectorEditability::default();
        }
        if s.availability
            .as_ref()
            .is_some_and(|availability| availability.pending)
        {
            // 保留同一图最近确认的草稿能力；提交仍核对当前能力及版本。
            return s
                .inspector_draft_grants
                .filter(|(previous, _)| previous.same_graph(context))
                .map(|(_, grants)| grants)
                .unwrap_or_default();
        }
        InspectorEditability::for_operations(|op| s.operation_reason(op).is_none())
    }

    /// 构造完整字段和选项投影，供结构挂载及显式查询使用。值刷新经选中节点游标读取可见字段。
    pub fn inspector_snapshot(&self) -> Option<BlueprintInspectorSnapshot> {
        let s = self.state.borrow();
        if s.presentation_suspended {
            return None;
        }
        let context = s.context?;
        let node = s.selected?;
        let author = s.document.as_ref()?.node(node)?;
        let fields = s.inspector_fields(author);
        let choices = fields
            .iter()
            .filter(|field| {
                matches!(
                    field.editor,
                    FieldEditorKind::Choice | FieldEditorKind::Reference
                )
            })
            .map(|field| (field.field, s.inspector_choices(author, field.field)))
            .collect();
        let editability = s.inspector_editability(context, node);
        Some(BlueprintInspectorSnapshot {
            context,
            node,
            fields,
            choices,
            pending: s
                .pending_field
                .as_ref()
                .filter(|pending| pending.lease.node == node)
                .map(|pending| (pending.lease.field, pending.value.clone())),
            editable: editability.property,
            position_editable: editability.position,
        })
    }

    /// 由已授权所属来源读取提供的不可变声明；其它版本/图的迟到元数据不能成为当前选项。
    pub fn set_author_metadata_source(
        &self,
        context: BlueprintEditContext,
        definition: Option<Arc<blueprint_editor::BlueprintDefinition>>,
        host_specs: Vec<blueprint::HostOperationSpec>,
        library_bindings: Option<blueprint_editor::inspector_schema::LibraryBindingContext>,
    ) -> Result<bool, String> {
        self.set_author_metadata(definition.map(|definition| {
            crate::inspector_metadata::BlueprintInspectorMetadata {
                context,
                definition,
                host_specs,
                library_bindings,
            }
        }))
    }

    pub fn set_author_metadata(
        &self,
        metadata: Option<crate::inspector_metadata::BlueprintInspectorMetadata>,
    ) -> Result<bool, String> {
        let mut state = self.state.borrow_mut();
        if metadata
            .as_ref()
            .is_some_and(|metadata| Some(metadata.context) != state.context)
        {
            return Ok(false);
        }
        // 只有不可变声明分配及所属来源/操作目录/绑定作用域完全相同，才复用已完成校验；
        // Host 仍须为当前根提供新授权上下文。
        if let (Some(proof), Some(new)) = (&state.inspector_validation, &metadata) {
            let GraphTarget::Definition { definition, graph } = new.context.graph;
            if proof.context.project == new.context.project
                && proof.context.asset == new.context.asset
                && std::sync::Weak::ptr_eq(&proof.definition, &Arc::downgrade(&new.definition))
                && proof.host_specs == new.host_specs
                && proof.bindings == new.library_bindings
                && new.definition.id == definition
                && new
                    .definition
                    .graphs
                    .iter()
                    .any(|candidate| candidate.id == graph)
            {
                let changed_graph = state
                    .inspector_metadata
                    .as_ref()
                    .is_none_or(|old| old.context.graph != new.context.graph);
                state.inspector_metadata = metadata;
                if changed_graph {
                    state.inspector_metadata_epoch =
                        state.inspector_metadata_epoch.saturating_add(1);
                    state.epoch = state.epoch.wrapping_add(1);
                }
                return Ok(true);
            }
        }
        if state.inspector_metadata.is_none() && metadata.is_none() {
            return Ok(true);
        }
        let preserve_choice_keys = state
            .inspector_metadata
            .as_ref()
            .zip(metadata.as_ref())
            .is_some_and(|(before, after)| {
                state.inspector_values_receipt
                    == Some(BlueprintAppliedReceipt {
                        before: before.context,
                        after: after.context,
                    })
                    && before.host_specs == after.host_specs
                    && before.library_bindings == after.library_bindings
            });
        let metadata = metadata
            .map(|metadata| {
                crate::inspector_metadata::BlueprintInspectorMetadata::new(
                    metadata.context,
                    metadata.definition,
                    metadata.host_specs,
                )?
                .with_library_bindings(metadata.library_bindings)
            })
            .transpose()?;
        if let Some(metadata) = &metadata {
            state.inspector_validation = Some(InspectorValidation {
                context: metadata.context,
                definition: Arc::downgrade(&metadata.definition),
                host_specs: metadata.host_specs.clone(),
                bindings: metadata.library_bindings.clone(),
            });
        }
        let next_epoch = if preserve_choice_keys {
            state.inspector_metadata_epoch
        } else {
            state
                .inspector_metadata_epoch
                .checked_add(1)
                .ok_or_else(|| "属性选项租约已耗尽".to_owned())?
        };
        state.inspector_metadata = metadata;
        state.inspector_metadata_epoch = next_epoch;
        state.epoch = state.epoch.wrapping_add(1);
        Ok(true)
    }

    /// 选择器将不透明键映射为当前授权声明中的类型化值。
    pub fn submit_inspector_choice(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
        key: String,
    ) -> Result<bool, String> {
        let mut state = self.state.borrow_mut();
        if state.context != Some(context)
            || state.author_context != Some(context)
            || state.selected != Some(node)
            || state.selected_nodes.as_slice() != [node]
            || state.read_only
            || state.busy
            || state.pending_field.is_some()
            || state.pending_wire.is_some()
            || state.pending_move.is_some()
        {
            return Ok(false);
        }
        if state.deny_operation("blueprint.property_set") {
            return Err(state.operation_reason("blueprint.property_set").unwrap());
        }
        let author = state
            .document
            .as_ref()
            .and_then(|document| document.node(node))
            .ok_or_else(|| "节点已失效".to_owned())?;
        let choices = state.inspector_choices(author, field);
        let Some(choice) = choices.into_iter().find(|choice| choice.key == key) else {
            return Ok(false);
        };
        let context_metadata = state
            .inspector_metadata
            .as_ref()
            .filter(|metadata| metadata.context == context)
            .ok_or_else(|| "需要当前授权的作者声明上下文".to_owned())?
            .declaration_context();
        if blueprint_editor::inspector_schema::field_value(author, field, &context_metadata)
            .as_ref()
            == Some(&choice.value)
        {
            return Ok(true);
        }
        let kind = blueprint_editor::inspector_schema::parse_typed_field(
            author,
            field,
            &choice.value,
            &context_metadata,
        )?;
        state.queue_field(
            FieldLease {
                context,
                node,
                field,
            },
            key,
            kind,
        );
        Ok(true)
    }

    pub fn set_inspector_title_widget(&self, id: Option<WidgetId>) {
        self.state.borrow_mut().inspector_title_widget = id;
    }

    pub(crate) fn inspector_confirmation_pending(&self) -> bool {
        let s = self.state.borrow();
        s.busy || s.pending_field.is_some() || s.pending_wire.is_some() || s.pending_move.is_some()
    }

    pub fn submit_inspector_field(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
        value: String,
    ) -> Result<bool, String> {
        let mut s = self.state.borrow_mut();
        if s.context != Some(context)
            || s.author_context != Some(context)
            || s.selected != Some(node)
            || s.selected_nodes.as_slice() != [node]
            || s.read_only
            || s.busy
            || s.pending_field.is_some()
            || s.pending_wire.is_some()
            || s.pending_move.is_some()
        {
            return Ok(false);
        }
        let author = s
            .document
            .as_ref()
            .and_then(|document| document.node(node))
            .ok_or_else(|| "节点已失效".to_owned())?;
        let Some(specification) = s.inspector_field(author, field) else {
            return Ok(false);
        };
        // 缺少声明目录时引用字段只读，不把类型化身份变成可编辑 UUID 文字；
        // 在展示门禁前先拒绝这种不支持的输入形状。
        if field_editor_kind(author, field) == FieldEditorKind::Reference {
            return Err("引用字段必须选择当前声明，不能使用 UUID 文本代替".into());
        }
        if specification.editor == FieldEditorKind::ReadOnly {
            return Ok(false);
        }
        let declaration_context = s
            .inspector_metadata
            .as_ref()
            .filter(|metadata| metadata.context == context)
            .map(|metadata| metadata.declaration_context());
        let parse = |text: &str| match declaration_context.as_ref() {
            Some(declarations) => blueprint_editor::inspector_schema::parse_field_with_context(
                author,
                field,
                text,
                declarations,
            ),
            None => parse_field(author, field, text),
        };
        let kind = parse(&value)?;
        let unchanged = parse(&specification.value)
            .ok()
            .is_some_and(|current| field_feedback::same_field_edit(&current, &kind));
        let operation = operation_for_edit(&kind);
        if s.deny_operation(operation) {
            return Err(s.operation_reason(operation).unwrap());
        }
        if !unchanged {
            s.queue_field(
                FieldLease {
                    context,
                    node,
                    field,
                },
                value,
                kind,
            );
        }
        Ok(true)
    }

    /// 本地结构化草稿使用的只读有界候选及真实声明资格；不改变作者图，也不授予 Source。
    pub fn inspector_library_value_editor(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
    ) -> Result<
        (
            blueprint_editor::PinType,
            Option<blueprint_editor::AuthorValue>,
            Arc<blueprint_editor::BlueprintDefinition>,
        ),
        String,
    > {
        let state = self.state.borrow();
        if state.context != Some(context)
            || state.author_context != Some(context)
            || state.selected != Some(node)
            || state.selected_nodes.as_slice() != [node]
        {
            return Err("字段来源已变化，原草稿仍可取消".into());
        }
        let author = state
            .document
            .as_ref()
            .and_then(|d| d.node(node))
            .ok_or("节点已失效")?;
        let metadata = state
            .inspector_metadata
            .as_ref()
            .filter(|m| m.context == context)
            .ok_or("完整库声明尚未载入")?;
        let candidate = blueprint_editor::inspector_schema::library_author_field_with_context(
            author,
            field,
            &metadata.declaration_context(),
        )?;
        Ok((candidate.ty, candidate.value, metadata.definition.clone()))
    }
    /// 既有版本绑定字段队列同时承载结构化值；Some 返回归一化预期值，None 表示未接纳写入。
    pub fn submit_inspector_author_value(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
        value: blueprint_editor::AuthorValue,
    ) -> Result<Option<blueprint_editor::AuthorValue>, String> {
        let mut state = self.state.borrow_mut();
        if state.context != Some(context)
            || state.author_context != Some(context)
            || state.selected != Some(node)
            || state.selected_nodes.as_slice() != [node]
            || state.read_only
            || state.busy
            || state.pending_field.is_some()
            || state.pending_wire.is_some()
            || state.pending_move.is_some()
        {
            return Ok(None);
        }
        if state.deny_operation("blueprint.property_set") {
            return Err(state.operation_reason("blueprint.property_set").unwrap());
        }
        let author = state
            .document
            .as_ref()
            .and_then(|d| d.node(node))
            .ok_or("节点已失效")?;
        if !state
            .inspector_field(author, field)
            .is_some_and(|spec| spec.editor == FieldEditorKind::AuthorValue)
        {
            return Ok(None);
        }
        let metadata = state
            .inspector_metadata
            .as_ref()
            .filter(|m| m.context == context)
            .ok_or("完整库声明尚未载入")?;
        let declarations = metadata.declaration_context();
        let (kind, value) = blueprint_editor::inspector_schema::author_field_edit_with_context(
            author,
            field,
            &value,
            &declarations,
        )?;
        let current = blueprint_editor::inspector_schema::library_author_field_with_context(
            author,
            field,
            &declarations,
        )?;
        if current.value.as_ref() != Some(&value) {
            let summary = match &value {
                blueprint_editor::AuthorValue::Array { items, .. } => {
                    format!("列表 · {} 项", items.len())
                }
                blueprint_editor::AuthorValue::Struct { fields, .. } => {
                    format!("记录 · {} 个字段", fields.len())
                }
                blueprint_editor::AuthorValue::Enum { .. } => "枚举值".into(),
                blueprint_editor::AuthorValue::Color(_) => "颜色 · RGBA".into(),
                blueprint_editor::AuthorValue::Vector(_) => "向量 · XYZ".into(),
                _ => return Err("此字段请使用原文本或选项编辑器".into()),
            };
            state.queue_field(
                FieldLease {
                    context,
                    node,
                    field,
                },
                summary,
                kind,
            );
        }
        Ok(Some(value))
    }

    /// 用于启用库字段重置控件的只读作者投影。
    pub fn inspector_field_has_override(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
    ) -> bool {
        let state = self.state.borrow();
        if state.context != Some(context) || state.author_context != Some(context) {
            return false;
        }
        state
            .document
            .as_ref()
            .and_then(|document| document.node(node))
            .is_some_and(|node| library_field_has_override(node, field))
    }

    /// 重置与确认文字编辑进入同一语义 SetProperty 队列；属性按钮不直接修改文档或本地历史。
    pub fn reset_inspector_library_field(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
    ) -> Result<bool, String> {
        let mut state = self.state.borrow_mut();
        if state.context != Some(context)
            || state.author_context != Some(context)
            || state.selected != Some(node)
            || state.selected_nodes.as_slice() != [node]
            || state.read_only
            || state.busy
            || state.pending_field.is_some()
            || state.pending_wire.is_some()
            || state.pending_move.is_some()
        {
            return Ok(false);
        }
        let author = state
            .document
            .as_ref()
            .and_then(|document| document.node(node))
            .ok_or_else(|| "节点已失效".to_owned())?;
        if !library_field_has_override(author, field) {
            return Ok(false);
        }
        let Some(spec) = state
            .inspector_field(author, field)
            .filter(|spec| spec.editor != FieldEditorKind::ReadOnly)
        else {
            return Ok(false);
        };
        let metadata = state
            .inspector_metadata
            .as_ref()
            .filter(|metadata| metadata.context == context)
            .ok_or_else(|| "函数库声明已失效".to_owned())?;
        let kind = blueprint_editor::inspector_schema::reset_field_with_context(
            author,
            field,
            &metadata.declaration_context(),
        )?;
        let pending = spec.value.clone();
        state.queue_field(
            FieldLease {
                context,
                node,
                field,
            },
            pending,
            kind,
        );
        Ok(true)
    }

    pub fn clear_wire_selection(&self) {
        let mut state = self.state.borrow_mut();
        if state.selected_wire.take().is_some() {
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    pub fn selected_wire_delete_action(&self) -> Option<BlueprintEditAction> {
        let state = self.state.borrow();
        let context = state
            .context
            .filter(|_| !state.read_only && !state.busy && state.pending_wire.is_none())?;
        let (node, pin) = state.selected_wire?;
        state.document.as_ref()?.node(node)?.pin_index(pin)?;
        Some(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::Disconnect { node, pin },
        })
    }
    pub fn take_selection_actions(&self) -> Vec<(Vec<NodeId>, Option<NodeId>)> {
        std::mem::take(&mut self.state.borrow_mut().selection_actions)
    }
    pub fn set_applied_receipt(
        &self,
        receipt: Option<crate::blueprint_actions::BlueprintAppliedReceipt>,
    ) {
        let receipt = receipt.filter(|receipt| receipt.before.same_graph(receipt.after));
        let mut state = self.state.borrow_mut();
        let receipt = receipt.filter(|receipt| {
            state
                .graph_owner
                .is_none_or(|owner| owner == receipt.after.view_key())
        });
        if state.applied_receipt != receipt {
            state.applied_receipt = receipt;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    pub fn node_drag_cursor(&self, scene: &eui::UiScene) -> Option<eui::CursorIcon> {
        let ids = self.state.borrow().view_ids.clone();
        ids.into_iter().find_map(|id| {
            scene
                .with_widget(id, |widget| {
                    let view = widget.as_any().downcast_ref::<View>()?;
                    if !matches!(view.kind, Kind::Canvas) {
                        return None;
                    }
                    if view.marquee.is_some() {
                        return Some(eui::CursorIcon::Crosshair);
                    }
                    ((matches!(view.gesture, Some(Gesture::Node { .. }))
                        && view.gesture_at_presented_bounds())
                        || view.deferred_drag.as_ref().is_some_and(|d| !d.released))
                    .then_some(eui::CursorIcon::Grabbing)
                })
                .flatten()
        })
    }
    /// 对当前已绘制画布执行有界只读接入检查；缺少几何、祖先不支持或索引已退役时拒绝自动化，不回退全场景搜索。
    pub fn semantics_interaction_blocked(
        &self,
        scene: &eui::UiScene,
        limits: eui::SemanticsLimits,
    ) -> bool {
        let (geometry, context) = {
            let state = self.state.borrow();
            (state.geometry, state.context)
        };
        let Some(geometry) = geometry.filter(|geometry| Some(geometry.context) == context) else {
            return true;
        };
        scene
            .with_widget_bounded(geometry.widget, limits, |widget| {
                let Some(view) = widget.as_any().downcast_ref::<View>() else {
                    return true;
                };
                if !Rc::ptr_eq(&view.state, &self.state) || !matches!(view.kind, Kind::Canvas) {
                    return true;
                }
                let state = self.state.borrow();
                view.gesture.is_some()
                    || view.organization_point_draft.is_some()
                    || view
                        .organization_region_draft
                        .as_ref()
                        .is_some_and(|draft| !draft.submitted)
                    || state.organization_layout.is_some()
                    || state.organization_properties.is_some()
                    || state.pending_move.is_some()
                    || state.pending_field.is_some()
                    || state.pending_wire.is_some()
                    || !state.edits.is_empty()
                    || !state.actions.is_empty()
                    || !state.selection_actions.is_empty()
                    || view.drag.is_some()
                    || view.field.is_some()
                    || view.marquee.is_some()
                    || !view.queued_drags.is_empty()
                    || view
                        .deferred_drag
                        .as_ref()
                        .is_some_and(|draft| !draft.released)
            })
            .unwrap_or(true)
    }

    pub fn has_active_interaction(&self, scene: &eui::UiScene) -> bool {
        self.state.borrow().view_ids.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget.as_any().downcast_ref::<View>().is_some_and(|view| {
                        view.gesture.is_some()
                            || view.organization_point_draft.is_some()
                            || view
                                .organization_region_draft
                                .as_ref()
                                .is_some_and(|draft| !draft.submitted)
                            || view.state.borrow().organization_layout.is_some()
                            || view.state.borrow().organization_properties.is_some()
                            || view.drag.is_some()
                            || view.field.is_some()
                            || view.marquee.is_some()
                            || !view.queued_drags.is_empty()
                            || view.deferred_drag.as_ref().is_some_and(|d| !d.released)
                    })
                })
                .unwrap_or(false)
        })
    }
    /// 激活属性面板使用的同一标题字段，不合成按键事件。
    pub fn begin_rename(&self, scene: &mut eui::UiScene) -> bool {
        let (ids, lease, title, declared_title) = {
            let s = self.state.borrow();
            if s.read_only
                || s.busy
                || (s.pending_move.is_some()
                    || s.pending_field.is_some()
                    || s.pending_wire.is_some())
            {
                return false;
            }
            let (Some(context), Some(node)) = (s.context, s.selected) else {
                return false;
            };
            let Some(node) = s.document.as_ref().and_then(|document| document.node(node)) else {
                return false;
            };
            (
                s.view_ids.clone(),
                FieldLease {
                    context,
                    node: node.id,
                    field: Field::Title,
                },
                node.title.clone(),
                s.inspector_title_widget,
            )
        };
        if let Some(id) = declared_title
            && scene
                .with_widget_mut_preserving_structure(id, |widget| {
                    let input = widget.as_any_mut().downcast_mut::<eui::TextInput>()?;
                    if input.bounds().width() <= 0. || input.bounds().height() <= 0. {
                        return None;
                    }
                    input.select_all();
                    Some(())
                })
                .flatten()
                .is_some()
        {
            scene.request_focus(id);
            return true;
        }
        for id in &ids {
            let focus = scene
                .with_widget_mut_preserving_structure(*id, |widget| {
                    let view = widget.as_any_mut().downcast_mut::<View>()?;
                    if view.bounds.width() <= 0.
                        || view.bounds.height() <= 0.
                        || !matches!(view.kind, Kind::Canvas)
                    {
                        return None;
                    }
                    let inline = {
                        let s = view.state.borrow();
                        let document = s.document.as_ref()?;
                        let node = document.node(lease.node)?;
                        let (origin, scale) = view.transform(document);
                        let rect = view.node_rect(node, origin, scale);
                        let rect = Rect::from_min_max(
                            rect.min + Vec2::new(30., 4.) * scale,
                            Vec2::new(rect.max.x - 8. * scale, rect.min.y + 29. * scale),
                        );
                        contains(view.bounds, (rect.min + rect.max) * 0.5).then_some(rect)?
                    };
                    view.release_pointer_pending |= view.gesture.is_some() || view.drag.is_some();
                    view.gesture = None;
                    view.drag = None;
                    Some(view.activate_field(lease, title.clone(), inline))
                })
                .flatten();
            if let Some(focus) = focus {
                scene.request_focus(focus);
                return true;
            }
        }
        false
    }
    /// 绑定此图携带的修订，而不是更新的命令上下文；文档 Host 须用此入口安装权威蓝图快照。
    pub fn sync_author_snapshot(
        &self,
        document: Arc<BlueprintEditor>,
        context: BlueprintEditContext,
        selected: Option<NodeId>,
        status: String,
    ) {
        // 作者缓存只有一个可变展示所有者；Project 来源保持不可变，此处只用弱引用备忘标识。
        // 冷安装/切图显式复制展示图；已接受几何改用下方 apply_author_geometry_receipt。
        let retained = {
            let state = self.state.borrow();
            state
                .author_context
                .is_some_and(|old| old.same_graph(context))
                && state.author_source.as_ref().is_some_and(|source| {
                    std::sync::Weak::ptr_eq(source, &Arc::downgrade(&document))
                })
        };
        let display = if retained {
            self.state.borrow().document.clone()
        } else {
            Some(Arc::new(document.as_ref().clone()))
        };
        self.sync(display, selected, status);
        let mut s = self.state.borrow_mut();
        s.author_source = Some(Arc::downgrade(&document));
        s.refresh_layout_basis(context, &document);
        s.refresh_organization_properties(context, &document);
        s.author_context = Some(context);
        // 新权威图原子替换预览；仅 Busy/上下文变化不能退役预览，只有图交付或关联拒绝才可以。
        if s.pending_wire
            .as_ref()
            .is_some_and(|p| p.context != context)
        {
            s.pending_wire = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if let Some(pending) = s.pending_field.as_ref()
            && pending.terminal_accepted
            && pending.view_generation == s.field_view_generation
            && s.applied_receipt
                == Some(BlueprintAppliedReceipt {
                    before: pending.lease.context,
                    after: context,
                })
        {
            s.field_ack = Some((
                s.applied_receipt.unwrap(),
                pending.view_generation,
                pending.draft_generation,
            ));
        }
        if s.pending_field
            .as_ref()
            .is_some_and(|p| p.lease.context != context)
        {
            s.pending_field = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending_move
            .as_ref()
            .is_some_and(|pending| pending.context != context)
        {
            s.pending_move = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn bind_author_root_source(
        &self,
        source: Option<(
            cell_project::ProjectEditCursor,
            cell_project::ProjectDocumentRootId,
        )>,
    ) {
        let mut state = self.state.borrow_mut();
        state.author_cursor = source.map(|value| value.0);
        state.author_root = source.map(|value| value.1);
    }

    /// 只修补此视图的可丢弃缓存；旧不可变展示租约会阻止修改并要求单独冷投影，不能克隆整图伪装热补丁成功。
    pub fn apply_author_geometry_receipt(
        &self,
        receipt: &crate::geometry_receipt::BlueprintGeometryReceipt,
        source: &Arc<BlueprintEditor>,
    ) -> bool {
        let mut state = self.state.borrow_mut();
        if state.context != Some(receipt.after) {
            return false;
        }
        // Undo 可复用作者修订；记录身份前，将完整 k 项后像与真实当前来源比较。
        if !receipt.nodes.iter().all(|patch| {
            source.node(patch.id).is_some_and(|node| {
                node.position == patch.after_position && node.size == patch.after_size
            }) && source.presentation.nodes.get(&patch.id) == patch.after_presentation.as_ref()
        }) || !receipt
            .groups
            .iter()
            .all(|patch| source.presentation.groups.get(&patch.id) == Some(&patch.after))
        {
            return false;
        }
        if state.author_context == Some(receipt.after) {
            return state
                .author_source
                .as_ref()
                .is_some_and(|old| std::sync::Weak::ptr_eq(old, &Arc::downgrade(source)))
                && state.author_cursor == Some(receipt.to)
                && state.author_root == Some(receipt.root);
        }
        if !state
            .author_source
            .as_ref()
            .is_some_and(|old| std::sync::Weak::ptr_eq(old, &receipt.before_source))
            || state
                .author_cursor
                .is_some_and(|cursor| cursor != receipt.from)
        {
            return false;
        }
        if state.author_context != Some(receipt.before) || !receipt.before.same_graph(receipt.after)
        {
            return false;
        }
        let Some(mut display) = state.document.take() else {
            return false;
        };
        let mut node_ids = BTreeSet::new();
        let mut group_ids = BTreeSet::new();
        let valid = receipt.nodes.iter().all(|patch| {
            display.node(patch.id).is_some_and(|node| {
                node.position == patch.before_position && node.size == patch.before_size
            }) && display.presentation.nodes.get(&patch.id) == patch.before_presentation.as_ref()
                && node_ids.insert(patch.id)
        }) && receipt.groups.iter().all(|patch| {
            display.presentation.groups.get(&patch.id) == Some(&patch.before)
                && group_ids.insert(patch.id)
        });
        if !valid
            || ((!receipt.nodes.is_empty() || !receipt.groups.is_empty())
                && Arc::strong_count(&display) != 1)
        {
            state.document = Some(display);
            return false;
        }
        if !receipt.nodes.is_empty() || !receipt.groups.is_empty() {
            let display = Arc::make_mut(&mut display);
            for patch in &receipt.nodes {
                let node = display.node_mut(patch.id).expect("checked node");
                node.position = patch.after_position;
                node.size = patch.after_size;
                if let Some(presentation) = &patch.after_presentation {
                    display
                        .presentation
                        .nodes
                        .insert(patch.id, presentation.clone());
                } else {
                    display.presentation.nodes.remove(&patch.id);
                }
            }
            for patch in &receipt.groups {
                display
                    .presentation
                    .groups
                    .insert(patch.id, patch.after.clone());
            }
        }
        let selected = state.selected;
        state.node_inspector.accept_geometry(selected, receipt);
        state.document = Some(display);
        state.inspector_values_receipt = Some(BlueprintAppliedReceipt {
            before: receipt.before,
            after: receipt.after,
        });
        state.author_context = Some(receipt.after);
        state.author_source = Some(Arc::downgrade(source));
        state.author_cursor = Some(receipt.to);
        state.author_root = Some(receipt.root);
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    pub fn apply_author_content_receipt(
        &self,
        receipt: &crate::content_receipt::BlueprintContentReceipt,
        source: &Arc<BlueprintEditor>,
    ) -> bool {
        let mut state = self.state.borrow_mut();
        let mut ids = BTreeSet::new();
        if state.context != Some(receipt.after)
            || !receipt.before.same_graph(receipt.after)
            || receipt.nodes.is_empty()
            || !receipt.nodes.iter().all(|patch| {
                ids.insert(patch.id)
                    && source
                        .node(patch.id)
                        .is_some_and(|node| patch.matches_after(node))
            })
        {
            return false;
        }
        if state.author_context == Some(receipt.after) {
            return state
                .author_source
                .as_ref()
                .is_some_and(|old| std::sync::Weak::ptr_eq(old, &Arc::downgrade(source)))
                && state.author_cursor == Some(receipt.to)
                && state.author_root == Some(receipt.root);
        }
        if !state
            .author_source
            .as_ref()
            .is_some_and(|old| std::sync::Weak::ptr_eq(old, &receipt.before_source))
            || state
                .author_cursor
                .is_some_and(|cursor| cursor != receipt.from)
        {
            return false;
        }
        if state.author_context != Some(receipt.before) {
            return false;
        }
        let Some(mut display) = state.document.take() else {
            return false;
        };
        if Arc::strong_count(&display) != 1
            || !receipt.nodes.iter().all(|patch| {
                display
                    .node(patch.id)
                    .is_some_and(|node| patch.matches_before(node))
            })
        {
            state.document = Some(display);
            return false;
        }
        let selected = state.selected;
        state
            .node_inspector
            .accept_content(selected, &display, source);
        let graph = Arc::make_mut(&mut display);
        for patch in &receipt.nodes {
            patch.apply(graph.node_mut(patch.id).expect("checked node"));
        }
        state.document = Some(display);
        state.author_source = Some(Arc::downgrade(source));
        state.author_cursor = Some(receipt.to);
        state.author_root = Some(receipt.root);
        state.inspector_values_receipt = Some(BlueprintAppliedReceipt {
            before: receipt.before,
            after: receipt.after,
        });
        state.author_context = Some(receipt.after);
        state.geometry = None;
        state.epoch = state.epoch.wrapping_add(1);
        true
    }
    /// 终态拒绝/失败时调用，即使作者修订未变；成功情况在图到达后由 sync_author_snapshot 退役。
    pub fn reject_submitted_move(&self) {
        self.reject_submitted_edits(false);
    }

    /// 连线、移动和组织保留原拒绝处理，属性反馈由匹配的请求回执退役。
    pub fn reject_submitted_pointer_edits(&self) {
        self.reject_submitted_edits(true);
    }

    fn reject_submitted_edits(&self, preserve_field: bool) {
        let mut s = self.state.borrow_mut();
        s.rejected_generation = s.rejected_generation.wrapping_add(1);
        s.epoch = s.epoch.wrapping_add(1);
        if s.pending_wire.take().is_some() {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if !preserve_field && s.pending_field.take().is_some() {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending_move.take().is_some() {
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn submitted_move_for_test(&self) -> Option<(NodeId, Vec2)> {
        self.state
            .borrow()
            .pending_move
            .as_ref()
            .map(|pending| (pending.node, pending.position))
    }
    /// 分派确认独立于 Busy 状态及图交付。
    pub fn move_submission_result(&self, action: &BlueprintEditAction, accepted: bool) {
        let mut s = self.state.borrow_mut();
        if s.context
            .or(s.author_context)
            .is_some_and(|current| !current.same_graph(action.context))
        {
            return;
        }
        s.pointer_submission_ack = Some((action.clone(), accepted));
        s.epoch = s.epoch.wrapping_add(1);
        s.wire_submission_result(action, accepted);
        if s.pending_field.as_ref().is_some_and(|p| {
            p.lease.context == action.context
                && field_feedback::same_field_edit(&p.kind, &action.kind)
        }) {
            if accepted {
                s.pending_field.as_mut().unwrap().accepted = true;
            } else {
                s.pending_field = None;
                s.epoch = s.epoch.wrapping_add(1);
            }
        }
        if s.pending_move
            .as_ref()
            .is_some_and(|pending| pending.matches(action))
        {
            if accepted {
                s.pending_move.as_mut().unwrap().accepted = true;
            } else {
                s.pending_move = None;
                s.epoch = s.epoch.wrapping_add(1);
            }
        }
    }
    /// 暂挂时保留已显示的控件与草稿，待恢复后由 Host 提供有效上下文。
    pub fn set_presentation_state(
        &self,
        presentation: crate::blueprint_actions::BlueprintPresentationState,
        read_only: bool,
        busy: bool,
    ) {
        use crate::blueprint_actions::BlueprintPresentationState as P;
        let retain_existing = !read_only && self.state.borrow().context.is_some();
        match presentation {
            P::Qualified(context) => self.set_edit_context(Some(context), read_only, busy),
            P::Invalid => {
                self.set_edit_context(None, read_only, busy);
                let mut state = self.state.borrow_mut();
                state.author_context = None;
                state.presentation_invalid = true;
            }
            P::BusySuspended if retain_existing => {
                let mut state = self.state.borrow_mut();
                state.presentation_invalid = false;
                if !state.presentation_suspended || !state.busy {
                    state.cancel_queued_canvas_move();
                    state.presentation_suspended = true;
                    state.busy = true;
                    state.epoch = state.epoch.wrapping_add(1);
                }
            }
            P::BusySuspended => {
                self.set_edit_context(None, read_only, true);
                let mut state = self.state.borrow_mut();
                state.author_context = None;
                state.presentation_invalid = true;
            }
        }
    }
    pub fn presentation_suspended(&self) -> bool {
        self.state.borrow().presentation_suspended
    }
    pub(crate) fn presentation_invalid(&self) -> bool {
        self.state.borrow().presentation_invalid
    }

    pub fn set_edit_context(
        &self,
        context: Option<BlueprintEditContext>,
        read_only: bool,
        busy: bool,
    ) {
        let mut s = self.state.borrow_mut();
        // Only moves still in the view's queue lose their admission with the old lease.
        // Once handed off, the Host still owns the result.
        if busy || read_only || s.context != context {
            s.cancel_queued_canvas_move();
        }
        s.presentation_invalid = false;
        if s.presentation_suspended {
            s.presentation_suspended = false;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if context.is_some_and(|next| s.graph_owner.is_some_and(|old| next.view_key() != old)) {
            s.field_view_generation = s.field_view_generation.wrapping_add(1);
            s.cancel_organization_properties();
            s.group_scope = None;
            s.selected_presentation = None;
            s.organization_controls = None;
            s.organization_menu = None;
            if s.author_context
                .is_some_and(|author| context.is_none_or(|next| !author.same_graph(next)))
            {
                s.author_context = None;
            }
            s.painted_canvas = None;
            s.requested_zoom = None;
            s.applied_receipt = None;
            s.pointer_submission_ack = None;
            s.field_select = None;
            s.field_checkbox = None;
            s.selected_wire = None;
        }
        if let Some(context) = context {
            s.graph_owner = Some(context.view_key());
        }
        // Busy 和暂时缺失的命令上下文使输入租约失效，不清除已提交编辑的展示。
        // 非活动文档 Host 显式传入 read_only；不同身份始终退役覆盖。
        if (read_only
            || s.pending_move.as_ref().is_some_and(|pending| {
                context.is_some_and(|current| !current.same_graph(pending.context))
            }))
            && s.pending_move.take().is_some()
        {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending_field.as_ref().is_some_and(|p| {
            read_only
                || s.selected != Some(p.lease.node)
                || context.is_some_and(|c| !c.same_graph(p.lease.context))
        }) {
            s.pending_field = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending_wire
            .as_ref()
            .is_some_and(|p| read_only || context.is_some_and(|c| !c.same_graph(p.context)))
        {
            s.pending_wire = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.context != context || s.read_only != read_only || s.busy != busy {
            if read_only
                || s.context
                    .zip(context)
                    .is_some_and(|(old, next)| !old.same_graph(next))
            {
                s.clear_queued_edits();
            }
            s.suppress_wheel = false;
            if s.context != context {
                s.selection_actions.clear();
                s.geometry = None;
            }
            s.context = context;
            if s.inspector_metadata.as_ref().is_some_and(|metadata| {
                context.is_none_or(|next| !metadata.context.same_graph(next))
            }) {
                s.inspector_metadata = None;
                s.inspector_metadata_epoch = s.inspector_metadata_epoch.saturating_add(1);
            }
            if context.is_none() || read_only || busy {
                s.disconnect_cursor = None;
            }
            s.read_only = read_only;
            s.busy = busy;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn begin_navigation_frame(&self) {
        self.state.borrow_mut().suppress_wheel = false;
    }

    pub fn tick_pan_inertia(&self, scene: &mut eui::UiScene, delta_seconds: f32) {
        let ids = self.state.borrow().view_ids.clone();
        let mut active = false;
        for id in ids {
            let has_inertia = scene
                .with_widget(id, |widget| {
                    widget.as_any().downcast_ref::<View>().is_some_and(|view| {
                        matches!(view.kind, Kind::Canvas) && view.pan_inertia.is_active()
                    })
                })
                .unwrap_or(false);
            if !has_inertia {
                continue;
            }
            if !delta_seconds.is_finite() || delta_seconds <= 0. {
                active = true;
                continue;
            }
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
                let delta = view.pan_inertia.advance(delta_seconds);
                if delta != Vec2::ZERO {
                    view.pan += delta;
                    view.clear_hover();
                    view.dirty = true;
                }
                active |= view.pan_inertia.is_active();
            });
        }
        self.state.borrow_mut().pan_inertia_active = active;
    }

    pub fn pan_inertia_active(&self) -> bool {
        self.state.borrow().pan_inertia_active
    }
    pub fn pan_counters_for_test(&self, scene: &eui::UiScene) -> (u64, u64, u64) {
        let Some(geometry) = self.state.borrow().painted_canvas else {
            return (0, 0, 0);
        };
        scene
            .with_widget(geometry.widget, |widget| {
                let view = widget.as_any().downcast_ref::<View>().unwrap();
                let cache = view.pan_cache.borrow();
                (cache.rebuilds, cache.hits, view.pan_gpu.borrow().uploads)
            })
            .unwrap_or_default()
    }
    pub fn reset_pan_gpu_for_test(&self, scene: &mut eui::UiScene) {
        let Some(geometry) = self.state.borrow().painted_canvas else {
            return;
        };
        scene.with_widget_mut_preserving_structure(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            *view.pan_gpu.get_mut() = Default::default();
            view.dirty = true;
        });
    }
    pub fn pan_gpu_stats_for_test(&self, scene: &eui::UiScene) -> Option<render::UiRenderStats> {
        let geometry = self.state.borrow().painted_canvas?;
        scene
            .with_widget(geometry.widget, |widget| {
                let view = widget.as_any().downcast_ref::<View>().unwrap();
                let gpu = view.pan_gpu.borrow();
                gpu.ready()
                    .then(|| gpu.renderer().current_frame_stats(false))
            })
            .flatten()
    }
    /// 提供指针前，由 Host 先解析可见性与浮层路由。
    pub fn update_disconnect_cursor(&self, point: Option<Vec2>) -> Option<eui::CursorIcon> {
        let mut s = self.state.borrow_mut();
        let before = s.disconnect_cursor;
        s.disconnect_cursor = point.filter(|_| {
            s.input_actions.disconnect
                && (!s.input_actions.author_shortcuts_managed
                    || s.input_actions.disconnect_modifiers.is_some())
                && s.context.is_some()
                && !s.read_only
                && !s.busy
        });
        if before != s.disconnect_cursor {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.disconnect_cursor.is_some() {
            Some(eui::CursorIcon::Hidden)
        } else if before.is_some() {
            Some(eui::CursorIcon::Default)
        } else {
            None
        }
    }

    pub fn set_input_actions(&self, actions: BlueprintInputActions) {
        let mut state = self.state.borrow_mut();
        if state.input_actions != actions {
            state.input_actions = actions;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// 最近已呈现画布的实际逻辑像素缩放，1 表示 100%（1:1）。
    /// 大图适配可低于 10%；排队请求尚未呈现，观察交接时使用 `requested_zoom_factor`。
    pub fn zoom_factor(&self) -> f32 {
        self.state
            .borrow()
            .painted_canvas
            .map_or(1., |geometry| geometry.scale)
    }

    /// 待处理视图意图，由 Host 失效通知或下一输入/帧投影。
    pub fn requested_zoom_factor(&self) -> Option<f32> {
        self.state
            .borrow()
            .requested_zoom
            .map(|request| request.factor)
    }

    /// 以画布中心排队绝对 10%–800% 视图缩放；无效输入、画布不可用或无实际变化返回 false。
    /// Host 接受请求后调用 `invalidate_changed_views` 让保留场景观察到变化；不使用作者数据、历史或写权限。
    pub fn set_zoom_factor(&self, factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0. {
            return false;
        }
        let mut state = self.state.borrow_mut();
        let Some(geometry) = state.geometry else {
            return false;
        };
        if geometry.bounds.width() <= 0. || geometry.bounds.height() <= 0. {
            return false;
        }
        let factor = factor.clamp(MIN_CANVAS_ZOOM, MAX_CANVAS_ZOOM);
        let current = state
            .requested_zoom
            .map_or(geometry.scale, |request| request.factor);
        if (current - factor).abs() <= f32::EPSILON {
            return false;
        }
        state.requested_zoom = Some(CanvasZoomRequest { geometry, factor });
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    /// 相对缩放与已排队请求组合，遵循相同绝对范围。
    pub fn zoom_by(&self, factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0. || (factor - 1.).abs() <= f32::EPSILON {
            return false;
        }
        let current = self
            .requested_zoom_factor()
            .unwrap_or_else(|| self.zoom_factor());
        self.set_zoom_factor((current * factor).clamp(MIN_CANVAS_ZOOM, MAX_CANVAS_ZOOM))
    }
    pub fn navigate_canvas(
        &self,
        scene: &mut eui::UiScene,
        point: Vec2,
        pan: Vec2,
        zoom_factor: f32,
        suppress_wheel: bool,
    ) -> bool {
        if !point.x.is_finite()
            || !point.y.is_finite()
            || !pan.x.is_finite()
            || !pan.y.is_finite()
            || !zoom_factor.is_finite()
            || zoom_factor <= 0.
        {
            return false;
        }
        let Some(geometry) = self.canvas_hit(point) else {
            return false;
        };
        fn visible(widget: &dyn Widget, target: WidgetId) -> bool {
            if widget.id() == target {
                return widget.bounds().width() > 0. && widget.bounds().height() > 0.;
            }
            let mut found = false;
            widget.visit_children(&mut |child| {
                if !found {
                    found = visible(child, target);
                }
            });
            found
        }
        if !visible(scene.root(), geometry.widget) {
            return false;
        }
        let moved = scene
            .with_widget_mut_preserving_structure(geometry.widget, |widget| {
                let Some(view) = widget.as_any_mut().downcast_mut::<View>() else {
                    return false;
                };
                if !matches!(view.kind, Kind::Canvas) || view.bounds != geometry.bounds {
                    return false;
                }
                let Some(document) = view.state.borrow().document.clone() else {
                    return false;
                };
                view.apply_requested_zoom();
                view.cancel_pointer_intents(false);
                view.release_pointer_pending |= view.gesture.is_some() || view.drag.is_some();
                view.gesture = None;
                view.drag = None;
                view.clear_hover();
                view.zoom_by(point, zoom_factor, &document);
                view.pan += pan;
                if pan != Vec2::ZERO {
                    view.pan_inertia.push(pan, 1. / 60.);
                }
                view.dirty = true;
                if suppress_wheel {
                    view.state.borrow_mut().suppress_wheel = true;
                }
                true
            })
            .unwrap_or(false);
        if moved && pan != Vec2::ZERO {
            self.state.borrow_mut().pan_inertia_active = true;
        }
        moved
    }
    pub fn invalidate_changed_views(&self, scene: &mut eui::UiScene) {
        let ids = self.state.borrow().view_ids.clone();
        for id in ids {
            if scene
                .with_widget(id, |widget| widget.is_dirty())
                .unwrap_or(false)
            {
                scene.with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(view) = widget.as_any_mut().downcast_mut::<View>() {
                        // Host 可在处理动作后、下一输入/更新前立即绘制；现在投影排队视图意图，避免绘制在尚未应用时清理其代际。
                        view.apply_requested_zoom();
                        view.cancel_stale();
                    }
                });
            }
        }
    }
    pub fn fit_canvas(&self, scene: &mut eui::UiScene) {
        self.state.borrow_mut().requested_zoom = None;
        let ids = self.state.borrow().view_ids.clone();
        for id in ids {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<View>()
                    && matches!(view.kind, Kind::Canvas)
                {
                    view.cancel_pointer_intents(false);
                    view.pan = Vec2::ZERO;
                    view.zoom = 1.;
                    view.fitted.set(None);
                    view.gesture = None;
                    view.drag = None;
                    view.clear_hover();
                    view.pan_inertia.cancel();
                    view.dirty = true;
                    view.state.borrow_mut().geometry = None;
                }
            });
        }
    }
    /// 仅移动本文档临时相机，使已有节点可见。
    pub fn focus_node(&self, scene: &mut eui::UiScene, node: NodeId) -> bool {
        let (document, ids) = {
            let s = self.state.borrow();
            (s.document.clone(), s.view_ids.clone())
        };
        let Some(document) = document else {
            return false;
        };
        let Some(target) = document.node(node) else {
            return false;
        };
        let center = target.position + target.size * 0.5;
        let mut focused = false;
        for id in ids {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let Some(view) = widget.as_any_mut().downcast_mut::<View>() else {
                    return;
                };
                if !matches!(view.kind, Kind::Canvas)
                    || view.bounds.width() <= 0.
                    || view.bounds.height() <= 0.
                {
                    return;
                }
                view.cancel_pointer_intents(false);
                view.release_pointer_pending |= view.gesture.is_some() || view.drag.is_some();
                view.gesture = None;
                view.drag = None;
                view.clear_hover();
                let mut scope = None;
                for _ in 0..64 {
                    let Some(group) =
                        crate::organization_view::group_for_node(&document, scope, node)
                    else {
                        break;
                    };
                    scope = Some(group.id);
                }
                view.state.borrow_mut().group_scope = scope;
                view.sync_organization_controls();
                let (origin, scale) = view.transform(&document);
                let visible_center =
                    (view.bounds.min + view.canvas_toolbar_offset() + view.bounds.max) * 0.5;
                view.pan += visible_center - (origin + center * scale);
                view.dirty = true;
                focused = true;
            });
        }
        if focused {
            let mut s = self.state.borrow_mut();
            if s.selected != Some(node) || s.selected_nodes.as_slice() != [node] {
                s.cancel_unsubmitted_move();
            }
            s.selected = Some(node);
            s.selected_nodes = vec![node];
            s.selection_actions.clear();
            s.actions.push(Some(node));
            s.geometry = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        focused
    }
    pub fn encode_grid(
        &self,
        scene: &eui::UiScene,
        frame: &mut eui_winit::UiGpuFrame<'_>,
    ) -> Result<bool, String> {
        let Some(geometry) = self.state.borrow().painted_canvas else {
            return Ok(false);
        };
        fn visible(widget: &dyn Widget, id: WidgetId) -> bool {
            if widget.id() == id {
                return widget.bounds().width() > 0. && widget.bounds().height() > 0.;
            }
            let mut found = false;
            widget.visit_children(&mut |child| {
                if !found {
                    found = visible(child, id);
                }
            });
            found
        }
        if !visible(scene.root(), geometry.widget)
            || !scene
                .with_widget(geometry.widget, |widget| widget.bounds() == geometry.bounds)
                .unwrap_or(false)
        {
            return Ok(false);
        }
        let font = scene.font_atlas();
        let images = scene.image_atlas();
        scene
            .with_widget(geometry.widget, |widget| -> Result<(), String> {
                let view = widget
                    .as_any()
                    .downcast_ref::<View>()
                    .ok_or("蓝图视图已变化")?;
                let mut gpu = view.pan_gpu.borrow_mut();
                let result = (|| {
                    if view.cache_presented.get() {
                        let outcome = gpu.prepare(
                            frame,
                            &font,
                            &images,
                            view.pan_cache.borrow().mesh(),
                            geometry.bounds.size(),
                            geometry.origin - geometry.bounds.min,
                        )?;
                        frame.resources.report_renderer_preparation(outcome);
                        if matches!(
                            outcome,
                            render::core::frame_resources::RendererPreparationOutcome::Deferred(_)
                        ) {
                            gpu.invalidate();
                            view.gpu_presented.set(false);
                            let mut state = self.state.borrow_mut();
                            frame.images.unregister(state.grid.image);
                            state.epoch = state.epoch.wrapping_add(1);
                            return Ok(());
                        }
                        if view.gpu_presented.get() {
                            gpu.renderer()
                                .pin_frame(frame.pins)
                                .map_err(|error| error.to_string())?;
                        }
                    }
                    self.state.borrow_mut().grid.encode_with_mesh(
                        frame,
                        geometry.bounds,
                        geometry.origin,
                        geometry.scale,
                        view.gpu_presented.get().then(|| gpu.renderer()),
                    )
                })();
                if result.is_err() {
                    // 目标或图集失败时，不能把旧节点留在网格目标内，影响下一帧 CPU 回退。
                    gpu.invalidate();
                    view.gpu_presented.set(false);
                    let mut state = self.state.borrow_mut();
                    frame.images.unregister(state.grid.image);
                    state.epoch = state.epoch.wrapping_add(1);
                }
                result
            })
            .unwrap_or(Ok(()))?;
        Ok(true)
    }
    pub fn take_edit_actions(&self) -> Vec<BlueprintEditAction> {
        let mut state = self.state.borrow_mut();
        let edits = std::mem::take(&mut state.edits);
        edits
            .into_iter()
            .filter(|edit| {
                let op = operation_for_edit(&edit.kind);
                if state.deny_operation(op) {
                    // 尚未交给 Host 的本地候选才退役；已提交回执不在此队列中。
                    if state
                        .pending_move
                        .as_ref()
                        .is_some_and(|p| !p.accepted && p.matches(edit))
                    {
                        state.pending_move = None;
                    }
                    if state.pending_wire.as_ref().is_some_and(|p| {
                        !p.accepted && p.context == edit.context && p.kind == edit.kind
                    }) {
                        state.pending_wire = None;
                    }
                    if state.pending_field.as_ref().is_some_and(|p| {
                        !p.accepted
                            && p.lease.context == edit.context
                            && field_feedback::same_field_edit(&p.kind, &edit.kind)
                    }) {
                        state.pending_field = None;
                    }
                    false
                } else {
                    true
                }
            })
            .collect()
    }
    pub fn take_event_once_requests(&self) -> Vec<EventOnceRequest> {
        std::mem::take(&mut self.state.borrow_mut().event_once_requests)
    }
    pub fn take_widget_getter_requests(&self) -> Vec<WidgetGetterRequest> {
        std::mem::take(&mut self.state.borrow_mut().widget_getter_requests)
    }
    pub fn has_pending_widget_getter_requests(&self) -> bool {
        !self.state.borrow().widget_getter_requests.is_empty()
    }
    pub fn set_widget_reference_capabilities(
        &self,
        context: Option<BlueprintEditContext>,
        capabilities: std::collections::BTreeMap<NodeId, (bool, bool)>,
    ) {
        let mut state = self.state.borrow_mut();
        if state.widget_reference_context != context
            || state.widget_reference_capabilities != capabilities
        {
            state.event_once_menu = None;
            state.widget_getter_requests.clear();
            state.widget_reference_context = context;
            state.widget_reference_capabilities = capabilities;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// 实时名称和就绪状态只是投影，作者标题与绑定身份保持不变。
    pub fn set_widget_reference_labels(
        &self,
        context: Option<BlueprintEditContext>,
        labels: std::collections::BTreeMap<NodeId, (String, bool)>,
    ) {
        let mut state = self.state.borrow_mut();
        let labels = if context.is_some() && state.context.or(state.author_context) == context {
            labels
        } else {
            Default::default()
        };
        if state.widget_reference_labels != labels
            || state.widget_reference_label_context != context
        {
            state.widget_reference_labels = labels;
            state.widget_reference_label_context = context;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// Host 隐藏逻辑表面时调用，不改变作者状态。
    pub fn retire_event_once_menu(&self) {
        let mut state = self.state.borrow_mut();
        let debug_menu = state.debug_menu.take().is_some();
        if state.event_once_menu.take().is_some() || debug_menu {
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// 选择控件表达设备无关选择，经与文字字段相同的版本绑定编辑意图转换。
    pub fn handle_action(&self, action: &UiAction) -> bool {
        if self.handle_organization_action(action) {
            return true;
        }
        let mut s = self.state.borrow_mut();
        if let Some(lease) = s.debug_menu.filter(|lease| lease.menu == action.source) {
            let selected = match &action.value {
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::StableId(id)),
                    ..
                } if action.kind == UiActionKind::SelectionChanged => Some(*id),
                _ => None,
            };
            let debug_action = selected.and_then(|id| {
                if id == lease.toggle_or_remove {
                    Some(if lease.remove {
                        BlueprintDebugAction::Remove
                    } else {
                        BlueprintDebugAction::Toggle
                    })
                } else {
                    lease
                        .enabled
                        .filter(|(item, _)| *item == id)
                        .map(|(_, enabled)| BlueprintDebugAction::SetEnabled(enabled))
                }
            });
            if let Some(debug_action) = debug_action {
                if lease.valid(&s) {
                    s.debug.enqueue(BlueprintDebugRequest {
                        context: lease.context,
                        node: lease.node,
                        action: debug_action,
                    });
                }
                s.debug_menu = None;
                s.event_once_menu = None;
                s.debug.epoch = s.debug.epoch.wrapping_add(1);
                return true;
            }
            if action.kind == UiActionKind::Dismissed || selected.is_some() {
                s.debug_menu = None;
                s.debug.epoch = s.debug.epoch.wrapping_add(1);
                if s.event_once_menu.is_none() {
                    return true;
                }
            }
        }
        if let Some(lease) = s
            .event_once_menu
            .filter(|lease| lease.menu == action.source)
        {
            if action.kind == UiActionKind::Dismissed {
                s.event_once_menu = None;
                s.epoch = s.epoch.wrapping_add(1);
                return true;
            }
            if action.kind == UiActionKind::SelectionChanged {
                let selected = matches!(&action.value,
                    UiActionValue::Selection { key: Some(UiSelectionKey::StableId(id)), .. }
                        if *id == lease.item);
                if selected
                    && lease.valid(&s)
                    && s.document.as_ref().is_some_and(|document| {
                        document.node(lease.request.node).is_some_and(|node| {
                            node.template == blueprint_editor::NodeTemplate::BeginPlay
                        })
                    })
                {
                    s.event_once_requests.push(lease.request);
                }
                if lease.valid(&s) {
                    let operation = match &action.value {
                        UiActionValue::Selection {
                            key: Some(UiSelectionKey::StableId(id)),
                            ..
                        } if Some(*id) == lease.get_value => Some(WidgetGetterOperation::Value),
                        UiActionValue::Selection {
                            key: Some(UiSelectionKey::StableId(id)),
                            ..
                        } if Some(*id) == lease.get_text => Some(WidgetGetterOperation::Text),
                        _ => None,
                    };
                    if let Some(operation) = operation {
                        s.widget_getter_requests.push(WidgetGetterRequest {
                            context: lease.request.context,
                            node: lease.request.node,
                            operation,
                            geometry: lease.geometry,
                        });
                    }
                }
                s.event_once_menu = None;
                s.epoch = s.epoch.wrapping_add(1);
                return true;
            }
        }
        let (source, lease, value) = match (&action.kind, &action.value) {
            (
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(value)),
                    ..
                },
            ) => {
                let Some((source, lease)) = s.field_select else {
                    return false;
                };
                (source, lease, value.clone())
            }
            (UiActionKind::ValueChanged, UiActionValue::Bool(value)) => {
                let Some((source, lease)) = s.field_checkbox else {
                    return false;
                };
                (source, lease, value.to_string())
            }
            _ => return false,
        };
        if source != action.source
            || s.context != Some(lease.context)
            || s.read_only
            || s.busy
            || s.pending_field.is_some()
            || s.pending_wire.is_some()
        {
            return false;
        }
        let Some(node) = s
            .document
            .as_ref()
            .and_then(|document| document.node(lease.node))
        else {
            if action.kind == UiActionKind::SelectionChanged {
                s.field_select = None;
            } else {
                s.field_checkbox = None;
            }
            return true;
        };
        match parse_field(node, lease.field, &value) {
            Ok(kind) => {
                if !field_feedback::unchanged(node, lease.field, &kind) {
                    s.queue_field(lease, value, kind);
                }
                if action.kind == UiActionKind::SelectionChanged {
                    s.field_select = None;
                } else {
                    s.field_checkbox = None;
                }
            }
            Err(_) => return false,
        }
        true
    }
    pub fn canvas_hit(&self, point: Vec2) -> Option<CanvasGeometry> {
        self.state
            .borrow()
            .geometry
            .filter(|g| g.screen_to_document(point).is_some())
    }
    pub fn canvas_geometry(&self) -> Option<CanvasGeometry> {
        self.state.borrow().geometry
    }
    pub fn take_actions(&self) -> Vec<Option<NodeId>> {
        std::mem::take(&mut self.state.borrow_mut().actions)
    }
}
