//! BlueprintViews 属性检查器快照、字段提交、选项与库值覆写方法。

use super::*;

pub(crate) fn input_device_icon(input: blueprint_editor::BlueprintInput) -> eui::IconRef {
    use blueprint_editor::BlueprintInput;
    use cell_icons::builtin::editor::{INPUT_GESTURE, INPUT_KEYBOARD, INPUT_MOUSE};
    match input {
        BlueprintInput::Gesture(_) => INPUT_GESTURE,
        BlueprintInput::Keyboard(_) => INPUT_KEYBOARD,
        BlueprintInput::Mouse(_) => INPUT_MOUSE,
    }
}

fn input_event_icons(
    definition: &blueprint_editor::BlueprintDefinition,
) -> BTreeMap<NodeId, eui::IconRef> {
    use blueprint_editor::BlueprintInputEvent;
    definition
        .handlers
        .iter()
        .filter_map(|handler| {
            let event = BlueprintInputEvent::from_host_event(&handler.host_event)?;
            Some((handler.entry, input_device_icon(event.input)))
        })
        .collect()
}

impl BlueprintViews {
    /// Project device icons from a frozen definition without an author inspector lease.
    pub fn sync_input_event_icons(&self, definition: &blueprint_editor::BlueprintDefinition) {
        let icons = input_event_icons(definition);
        let mut state = self.state.borrow_mut();
        if state.inspector.input_event_icons != icons {
            state.inspector.input_event_icons = icons;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    pub fn inspector_identity(&self) -> Option<(BlueprintEditContext, NodeId)> {
        let s = self.state.borrow();
        let context = s.author.context?;
        let node = s.selection.selected?;
        if s.author.author_context != Some(context) || s.selection.selected_nodes.as_slice() != [node] {
            return None;
        }
        s.author.document.as_ref()?.node(node)?;
        Some((context, node))
    }

    /// 推进本地输入代次，作者状态和原命令身份仍归项目会话。
    pub(crate) fn advance_inspector_draft(&self) {
        let mut s = self.state.borrow_mut();
        s.pending.field_draft_generation = s.pending.field_draft_generation.wrapping_add(1);
    }

    /// Inspector InputNumber 拖动期间更新暂态画布预览；不写作者文档、不入队列。
    pub(crate) fn set_inspector_number_preview(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
        value: f64,
    ) -> bool {
        if !value.is_finite() {
            return false;
        }
        let mut s = self.state.borrow_mut();
        if s.author.context != Some(context)
            || s.author.author_context != Some(context)
            || s.selection.selected != Some(node)
            || s.selection.selected_nodes.as_slice() != [node]
            || s.read_only
            || s.busy
        {
            return false;
        }
        let Some(author) = s.author.document.as_ref().and_then(|d| d.node(node)) else {
            return false;
        };
        let text = value.to_string();
        let valid = match s
            .inspector
            .inspector_metadata
            .as_ref()
            .filter(|m| m.context == context)
            .map(|m| m.declaration_context())
        {
            Some(declarations) => blueprint_editor::inspector_schema::parse_field_with_context(
                author,
                field,
                &text,
                &declarations,
            )
            .is_ok(),
            None => parse_field(author, field, &text).is_ok(),
        };
        if !valid {
            return false;
        }
        let next = InspectorNumberPreview {
            context,
            node,
            field,
            value,
            text,
        };
        if s.inspector.inspector_number_preview.as_ref() != Some(&next) {
            s.inspector.inspector_number_preview = Some(next);
            s.epoch = s.epoch.wrapping_add(1);
        }
        true
    }

    /// 清除 Inspector InputNumber 拖动暂态预览并触发画布重绘。
    pub(crate) fn clear_inspector_number_preview(
        &self,
        node: Option<NodeId>,
        field: Option<Field>,
    ) {
        let mut s = self.state.borrow_mut();
        let matches = s.inspector.inspector_number_preview.as_ref().is_some_and(|p| {
            node.is_none_or(|id| p.node == id) && field.is_none_or(|f| p.field == f)
        });
        if matches {
            s.inspector.inspector_number_preview = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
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
        if let Some(pending) = &mut s.pending.pending_field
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
        let Some(pending) = s.pending.pending_field.as_ref() else {
            return;
        };
        if pending.view_generation != s.pending.field_view_generation
            || !pending.submission.is_some_and(|(id, binding, view)| {
                id == request && binding == binding_generation && view == author_generation
            })
        {
            return;
        }
        if accepted {
            let pending = s.pending.pending_field.as_mut().unwrap();
            pending.accepted = true;
            pending.terminal_accepted = true;
        } else {
            s.pending.pending_field = None;
        }
        s.epoch = s.epoch.wrapping_add(1);
    }

    pub(crate) fn inspector_draft_generation(&self) -> u64 {
        self.state.borrow().pending.field_draft_generation
    }

    pub(crate) fn inspector_acknowledged_successor(
        &self,
        before: BlueprintEditContext,
    ) -> Option<BlueprintEditContext> {
        let s = self.state.borrow();
        if s.author.presentation_suspended {
            return None;
        }
        let (receipt, view, generation) = s.pending.field_ack?;
        (receipt.before == before
            && Some(receipt.after) == s.author.author_context
            && view == s.pending.field_view_generation
            && generation < s.pending.field_draft_generation)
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
                .author.context
                .is_some_and(|current| current.same_graph(context))
            && state.selection.selected == Some(node)
            && state.selection.selected_nodes.as_slice() == [node]
    }
    pub(crate) fn inspector_draft_editability(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
    ) -> InspectorEditability {
        let s = self.state.borrow();
        let editable = !s.read_only
            && s.author.context.is_some_and(|current| current.same_graph(context))
            && s.selection.selected == Some(node)
            && s.selection.selected_nodes.as_slice() == [node];
        if !editable {
            return InspectorEditability::default();
        }
        if s.availability
            .as_ref()
            .is_some_and(|availability| availability.pending)
        {
            // 保留同一图最近确认的草稿能力；提交仍核对当前能力及版本。
            return s
                .inspector.inspector_draft_grants
                .filter(|(previous, _)| previous.same_graph(context))
                .map(|(_, grants)| grants)
                .unwrap_or_default();
        }
        InspectorEditability::for_operations(|op| s.operation_reason(op).is_none())
    }

    /// 构造完整字段和选项投影，供结构挂载及显式查询使用。值刷新经选中节点游标读取可见字段。
    pub fn inspector_snapshot(&self) -> Option<BlueprintInspectorSnapshot> {
        let s = self.state.borrow();
        if s.author.presentation_suspended {
            return None;
        }
        let context = s.author.context?;
        let node = s.selection.selected?;
        let author = s.author.document.as_ref()?.node(node)?;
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
                .pending.pending_field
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
            .is_some_and(|metadata| Some(metadata.context) != state.author.context)
        {
            return Ok(false);
        }
        // 只有不可变声明分配及所属来源/操作目录/绑定作用域完全相同，才复用已完成校验；
        // Host 仍须为当前根提供新授权上下文。
        if let (Some(proof), Some(new)) = (&state.inspector.inspector_validation, &metadata) {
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
                    .inspector.inspector_metadata
                    .as_ref()
                    .is_none_or(|old| old.context.graph != new.context.graph);
                state.inspector.inspector_metadata = metadata;
                if changed_graph {
                    state.inspector.inspector_metadata_epoch =
                        state.inspector.inspector_metadata_epoch.saturating_add(1);
                    state.epoch = state.epoch.wrapping_add(1);
                }
                return Ok(true);
            }
        }
        if state.inspector.inspector_metadata.is_none() && metadata.is_none() {
            return Ok(true);
        }
        let preserve_choice_keys = state
            .inspector.inspector_metadata
            .as_ref()
            .zip(metadata.as_ref())
            .is_some_and(|(before, after)| {
                state.inspector.inspector_values_receipt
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
            state.inspector.inspector_validation = Some(InspectorValidation {
                context: metadata.context,
                definition: Arc::downgrade(&metadata.definition),
                host_specs: metadata.host_specs.clone(),
                bindings: metadata.library_bindings.clone(),
            });
        }
        let next_epoch = if preserve_choice_keys {
            state.inspector.inspector_metadata_epoch
        } else {
            state
                .inspector.inspector_metadata_epoch
                .checked_add(1)
                .ok_or_else(|| "属性选项租约已耗尽".to_owned())?
        };
        state.inspector.input_event_icons = metadata
            .as_ref()
            .map(|metadata| input_event_icons(&metadata.definition))
            .unwrap_or_default();
        let variable_titles = metadata
            .as_ref()
            .map(|metadata| {
                let blueprint_editor::GraphTarget::Definition { graph, .. } =
                    metadata.context.graph;
                variable_access::variable_access_titles(&metadata.definition, Some(graph))
            })
            .filter(|titles| !titles.is_empty());
        if state.inspector.variable_access_titles.as_deref() != variable_titles.as_ref() {
            state.inspector.variable_access_titles = variable_titles.map(Arc::new);
        }
        state.inspector.inspector_metadata = metadata;
        state.inspector.inspector_metadata_epoch = next_epoch;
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
        if state.author.context != Some(context)
            || state.author.author_context != Some(context)
            || state.selection.selected != Some(node)
            || state.selection.selected_nodes.as_slice() != [node]
            || state.read_only
            || state.busy
            || state.pending.pending_field.is_some()
            || state.pending.pending_wire.is_some()
            || state.pending.pending_move.is_some()
        {
            return Ok(false);
        }
        let operation = operation_for_inspector_field(field);
        if state.deny_operation(operation) {
            return Err(state.operation_reason(operation).unwrap());
        }
        let author = state
            .author.document
            .as_ref()
            .and_then(|document| document.node(node))
            .ok_or_else(|| "节点已失效".to_owned())?;
        let choices = state.inspector_choices(author, field);
        let Some(choice) = choices.into_iter().find(|choice| choice.key == key) else {
            return Ok(false);
        };
        let context_metadata = state
            .inspector.inspector_metadata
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
        self.state.borrow_mut().inspector.inspector_title_widget = id;
    }

    pub(crate) fn inspector_confirmation_pending(&self) -> bool {
        let s = self.state.borrow();
        s.busy || s.pending.pending_field.is_some() || s.pending.pending_wire.is_some() || s.pending.pending_move.is_some()
    }

    pub fn submit_inspector_field(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
        value: String,
    ) -> Result<bool, String> {
        let mut s = self.state.borrow_mut();
        if s.author.context != Some(context)
            || s.author.author_context != Some(context)
            || s.selection.selected != Some(node)
            || s.selection.selected_nodes.as_slice() != [node]
            || s.read_only
            || s.busy
            || s.pending.pending_field.is_some()
            || s.pending.pending_wire.is_some()
            || s.pending.pending_move.is_some()
        {
            return Ok(false);
        }
        let author = s
            .author.document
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
            .inspector.inspector_metadata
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
        if s.inspector
            .inspector_number_preview
            .as_ref()
            .is_some_and(|p| p.node == node && p.field == field)
        {
            s.inspector.inspector_number_preview = None;
            s.epoch = s.epoch.wrapping_add(1);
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
        if state.author.context != Some(context)
            || state.author.author_context != Some(context)
            || state.selection.selected != Some(node)
            || state.selection.selected_nodes.as_slice() != [node]
        {
            return Err("字段来源已变化，原草稿仍可取消".into());
        }
        let author = state
            .author.document
            .as_ref()
            .and_then(|d| d.node(node))
            .ok_or("节点已失效")?;
        let metadata = state
            .inspector.inspector_metadata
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
        if state.author.context != Some(context)
            || state.author.author_context != Some(context)
            || state.selection.selected != Some(node)
            || state.selection.selected_nodes.as_slice() != [node]
            || state.read_only
            || state.busy
            || state.pending.pending_field.is_some()
            || state.pending.pending_wire.is_some()
            || state.pending.pending_move.is_some()
        {
            return Ok(None);
        }
        if state.deny_operation("blueprint.property_set") {
            return Err(state.operation_reason("blueprint.property_set").unwrap());
        }
        let author = state
            .author.document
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
            .inspector.inspector_metadata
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
        if state.author.context != Some(context) || state.author.author_context != Some(context) {
            return false;
        }
        state
            .author.document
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
        if state.author.context != Some(context)
            || state.author.author_context != Some(context)
            || state.selection.selected != Some(node)
            || state.selection.selected_nodes.as_slice() != [node]
            || state.read_only
            || state.busy
            || state.pending.pending_field.is_some()
            || state.pending.pending_wire.is_some()
            || state.pending.pending_move.is_some()
        {
            return Ok(false);
        }
        let author = state
            .author.document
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
            .inspector.inspector_metadata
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
}
