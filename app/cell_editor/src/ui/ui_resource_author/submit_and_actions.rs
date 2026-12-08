//! UI 资源编辑面板的草稿取消、表单校验提交、项目命令构建与交互动作分发。

use super::*;

impl CellEditor {
    pub(in super::super) fn cancel_ui_resource_author_draft(&mut self) {
        if self.ui_resource_author.submitted.is_some() {
            self.ui_resource_author.status =
                "The confirmed resource result is still pending; its source is retained".into();
            self.sync_ui_resource_form();
            return;
        }
        if !self.ui_resource_author.opened {
            return;
        }
        self.ui_resource_author.dirty = false;
        self.ui_resource_author.read = None;
        self.ui_resource_author.context = None;
        self.ui_resource_author.properties = None;
        if let Err(error) = self.refresh_ui_resource_author() {
            let _ = self.mount_ui_resource_form();
            self.ui_resource_author.status = error;
        }
    }
    pub(super) fn submit_ui_resource_form(
        &mut self,
        target: SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
        label: &str,
    ) -> Result<(), String> {
        if self.ui_resource_author.submitted.is_some() {
            return Err("The original resource submission is still pending; do not retry".into());
        }
        let context = self.ui_resource_author.context.ok_or("作者来源已退休")?;
        if !self.resource_context_current(context)
            || self.ui_resource_author.read.is_some()
            || self.ui_resource_author.verified != Some(context)
        {
            return Err("资源接口读取或作者来源已变化，请刷新".into());
        }
        let session = self.project_controller.ui_resource_author_source(context)?;
        let request = SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target,
            operation: key(operation),
            arguments,
            expected_revision: Some(context.document_revision),
            dry_run: false,
        };
        let outcome = self.project_controller.apply_ui_resource_author_request(
            context,
            request.clone(),
            label,
        );
        let failed = outcome.error_code.is_some();
        let status = outcome.status.clone();
        if !failed {
            self.ui_resource_author.submitted = Some(UiResourceSubmitted {
                context,
                session,
                request,
                unknown: false,
            });
        }
        self.apply_project_outcome(outcome);
        if failed {
            return Err(status);
        }
        // Dispatch is not acceptance. Keep the frozen draft until its real receipt.
        self.ui_resource_author.status = status;
        self.sync_ui_resource_form();
        Ok(())
    }
    pub(super) fn validate_resource_form_texts(&mut self) -> Result<(), String> {
        let mut texts = Vec::new();
        for key in [
            "resource-name",
            "resource-slot-name",
            "resource-row",
            "resource-column",
            "resource-dock-size",
        ] {
            let id = self
                .ui_resource_author
                .id(key)
                .ok_or("资源表单字段已退休")?;
            let text = self
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |w| {
                    w.as_any()
                        .downcast_ref::<TextInput>()
                        .map(|i| (i.text().to_string(), !i.preedit().is_empty()))
                })
                .flatten()
                .ok_or("资源表单字段已退休")?;
            if text.0.len() > 1024 || text.1 {
                self.ui_resource_author.dirty = true;
                return Err("请先完成输入；资源字段不可超过 1024 字节".into());
            }
            texts.push(text.0);
        }
        let mut texts = texts.into_iter();
        self.ui_resource_author.name = texts.next().unwrap();
        self.ui_resource_author.slot_name = texts.next().unwrap();
        self.ui_resource_author.row = texts.next().unwrap();
        self.ui_resource_author.column = texts.next().unwrap();
        self.ui_resource_author.dock_size = texts.next().unwrap();
        Ok(())
    }
    pub(super) fn resource_form_command(&mut self, command: &str) -> Result<(), String> {
        self.validate_resource_form_texts()?;
        let ctx = self
            .ui_resource_author
            .context
            .ok_or("请先读取 UI 资源接口")?;
        let selected = UiProjectAdapter::widget_reference(ctx.asset, ctx.node);
        let local_ref = |node| UiProjectAdapter::widget_reference(ctx.asset, node);
        let mut args = BTreeMap::new();
        match command {
            "resource-create" | "resource-rebind" => {
                let resource = self
                    .ui_resource_author
                    .resources
                    .get(
                        self.ui_resource_author
                            .resource
                            .ok_or("请选择授权 UI 资源")?,
                    )
                    .ok_or("资源选择已退休")?;
                let reference = cell_project::ProjectDomainAssetReference {
                    asset: resource.asset,
                    expected_kind: Some(db::AssetKind::Custom("ui".into())),
                    pinned_revision: None,
                };
                args.insert(
                    key("ui.resource"),
                    UiProjectAdapter::resource_reference_value(&reference)
                        .map_err(|e| e.to_string())?,
                );
                let (target, operation, label) = if command == "resource-create" {
                    args.insert(
                        key("ui.name"),
                        SemanticValue::Text(self.ui_resource_author.name.clone()),
                    );
                    let parent = self
                        .ui_resource_author
                        .parents
                        .get(self.ui_resource_author.parent.ok_or("请选择本界面容器")?)
                        .ok_or("容器选择已退休")?;
                    (
                        local_ref(parent.0),
                        "ui.resource_instance_create",
                        "插入 UI 资源实例",
                    )
                } else {
                    (
                        selected,
                        "ui.resource_instance_rebind",
                        "更换 UI 资源实例来源",
                    )
                };
                self.submit_ui_resource_form(target, operation, args, label)
            }
            "resource-slot-declare" => {
                args.insert(
                    key("ui.name"),
                    SemanticValue::Text(self.ui_resource_author.slot_name.clone()),
                );
                self.submit_ui_resource_form(
                    selected,
                    "ui.public_slot_declare",
                    args,
                    "公开 UI 内容槽",
                )
            }
            "resource-slot-remove" => {
                let slot = self
                    .ui_resource_author
                    .local_slots
                    .get(
                        self.ui_resource_author
                            .local_slot
                            .ok_or("请选择本界面公开槽")?,
                    )
                    .ok_or("公开槽已退休")?;
                args.insert(
                    key("ui.public_slot"),
                    SemanticValue::Reference(Box::new(UiProjectAdapter::public_slot_reference(
                        ctx.asset, slot.id,
                    ))),
                );
                let root = self
                    .project_controller
                    .ui_snapshot()
                    .and_then(|s| s.document.as_ref())
                    .ok_or("作者文档已退休")?
                    .root;
                self.submit_ui_resource_form(
                    local_ref(root),
                    "ui.public_slot_remove",
                    args,
                    "移除 UI 公开槽",
                )
            }
            "resource-content-attach" => {
                let child = self
                    .ui_resource_author
                    .contents
                    .get(self.ui_resource_author.content.ok_or("请选择调用者内容")?)
                    .ok_or("内容选择已退休")?
                    .0;
                let slot = self
                    .ui_resource_author
                    .child_slots
                    .get(
                        self.ui_resource_author
                            .child_slot
                            .ok_or("请选择子资源公开槽")?,
                    )
                    .ok_or("子资源公开槽已退休")?;
                let layout = public_slot_layout(
                    slot.declaration.layout,
                    &self.ui_resource_author.row,
                    &self.ui_resource_author.column,
                    self.ui_resource_author.dock,
                    &self.ui_resource_author.dock_size,
                )?;
                args.insert(
                    key("ui.child"),
                    SemanticValue::Reference(Box::new(local_ref(child))),
                );
                args.insert(
                    key("ui.public_slot"),
                    SemanticValue::Reference(Box::new(slot.reference.clone())),
                );
                args.insert(
                    key("ui.slot"),
                    UiProjectAdapter::slot_value(&layout).map_err(|e| e.to_string())?,
                );
                self.submit_ui_resource_form(
                    selected,
                    "ui.slot_content_attach",
                    args,
                    "确认调用者内容与槽布局",
                )
            }
            "resource-content-detach" => {
                let child = self
                    .ui_resource_author
                    .contents
                    .get(
                        self.ui_resource_author
                            .content
                            .ok_or("请选择要移回的内容")?,
                    )
                    .ok_or("内容选择已退休")?
                    .0;
                let parent = self
                    .ui_resource_author
                    .parents
                    .get(self.ui_resource_author.parent.ok_or("请选择本界面容器")?)
                    .ok_or("容器选择已退休")?
                    .0;
                let document = self
                    .project_controller
                    .ui_snapshot()
                    .and_then(|s| s.document.as_ref())
                    .ok_or("作者文档已退休")?;
                if document.parent_of(child) != Some(ctx.node) {
                    return Err("选中内容未挂在当前资源实例中".into());
                }
                let slot = document
                    .default_slot(parent, &WidgetFactoryRegistry::new())
                    .map_err(|e| e.to_string())?;
                args.insert(
                    key("ui.parent"),
                    SemanticValue::Reference(Box::new(local_ref(parent))),
                );
                args.insert(
                    key("ui.slot"),
                    UiProjectAdapter::slot_value(&slot).map_err(|e| e.to_string())?,
                );
                self.submit_ui_resource_form(
                    local_ref(child),
                    "ui.slot_content_detach",
                    args,
                    "移回 UI 调用者内容",
                )
            }
            _ => Err("未知 UI 资源表单操作".into()),
        }
    }
    pub(in super::super) fn handle_ui_resource_author_action(&mut self, action: &UiAction) -> bool {
        if self.ui_resource_author.submitted.is_some() {
            let property_cancel = self
                .ui_resource_author
                .properties
                .as_mut()
                .and_then(|properties| properties.output_mut().id("slot-cancel"));
            if self.ui_resource_author.id("resource-cancel") == Some(action.source)
                || property_cancel == Some(action.source)
            {
                self.ui_resource_author.status =
                    "Wait for the original confirmed resource result; no retry or draft loss"
                        .into();
                self.sync_ui_resource_form();
                return true;
            }
        }
        if !self.ui_resource_author.opened {
            return false;
        }
        if self.ui_resource_author.properties.is_some() {
            let result = self
                .ui_resource_author
                .properties
                .as_mut()
                .unwrap()
                .action(action);
            match result {
                Err(error) => {
                    self.ui_resource_author.status = error;
                    return true;
                }
                Ok(Some(Some(request))) => {
                    if self
                        .ui_resource_author
                        .has_resource_draft(self.declarative.runtime().scene())
                    {
                        self.ui_resource_author.status =
                            "请先确认或取消其它资源组合草稿，再确认构造属性".into();
                        return true;
                    }
                    let result = (|| {
                        let record = self
                            .ui_resource_author
                            .exports
                            .iter()
                            .find(|e| e.reference == request.target)
                            .ok_or("构造属性来源已退休")?
                            .clone();
                        let value = if request.operation.as_str() == "behavior.slot_initial_remove"
                        {
                            SemanticValue::Null
                        } else {
                            let value = blueprint_editor::behavior::parse_author_value(
                                request
                                    .arguments
                                    .get(&key("behavior.value"))
                                    .ok_or("构造属性值缺失")?,
                            )
                            .map_err(|e| e.to_string())?;
                            UiProjectAdapter::constructor_property_value(&UiConstructorProperty {
                                signature: record.signature,
                                value,
                            })
                            .map_err(|e| e.to_string())?
                        };
                        let ctx = self.ui_resource_author.context.ok_or("作者上下文已退休")?;
                        self.submit_ui_resource_form(
                            UiProjectAdapter::widget_reference(ctx.asset, ctx.node),
                            "ui.constructor_property_set",
                            BTreeMap::from([
                                (
                                    key("ui.export"),
                                    SemanticValue::Reference(Box::new(record.reference)),
                                ),
                                (key("ui.value"), value),
                            ]),
                            "修改 UI 资源构造属性",
                        )
                    })();
                    if let Err(error) = result {
                        self.ui_resource_author.status = error;
                    }
                    return true;
                }
                Ok(Some(None)) => {
                    if let Some(root) = self
                        .ui_resource_author
                        .properties
                        .as_mut()
                        .and_then(|p| p.take_rebuild(&self.declarative.theme()))
                        && let Some(id) = self.ui_resource_author.id("resource-properties")
                        && let Err(error) = self.replace_resource_panel(id, root)
                    {
                        self.ui_resource_author.status = error;
                    }
                    self.sync_ui_resource_form();
                    return true;
                }
                Ok(None) => {}
            }
        }
        let choices = [
            ("resource-choice", self.ui_resource_author.resources.len()),
            ("resource-parent", self.ui_resource_author.parents.len()),
            ("resource-content", self.ui_resource_author.contents.len()),
            (
                "resource-local-slot",
                self.ui_resource_author.local_slots.len(),
            ),
            (
                "resource-child-slot",
                self.ui_resource_author.child_slots.len(),
            ),
            ("resource-dock", 5),
        ];
        for (id, max) in choices {
            if Some(action.source) == self.ui_resource_author.id(id)
                && action.kind == UiActionKind::SelectionChanged
            {
                // Keep the exact guard, including its read short-circuit. Retain
                // the typed denial only to distinguish Busy feedback from a
                // genuinely retired/mismatched/unauthorized source.
                let qualification = self
                    .ui_resource_author
                    .read
                    .is_none()
                    .then(|| {
                        self.ui_resource_author
                            .context
                            .map(|context| self.resource_context_qualification(context))
                    })
                    .flatten();
                if !matches!(&qualification, Some(Ok(true))) {
                    #[cfg(test)]
                    eprintln!(
                        "UI_RESOURCE_SELECTION_REJECT field={id} read={} context={:?} verified={:?} indices=({:?},{:?},{:?},{:?},{:?})",
                        self.ui_resource_author.read.is_some(),
                        self.ui_resource_author.context,
                        self.ui_resource_author.verified,
                        self.ui_resource_author.resource,
                        self.ui_resource_author.parent,
                        self.ui_resource_author.content,
                        self.ui_resource_author.child_slot,
                        self.ui_resource_author.local_slot
                    );
                    self.ui_resource_author.status =
                        resource_selection_unavailable(qualification.as_ref()).into();
                    return true;
                }
                let value = selected(action, max);
                match id {
                    "resource-choice" => self.ui_resource_author.resource = value,
                    "resource-parent" => self.ui_resource_author.parent = value,
                    "resource-content" => self.ui_resource_author.content = value,
                    "resource-local-slot" => self.ui_resource_author.local_slot = value,
                    "resource-child-slot" => self.ui_resource_author.child_slot = value,
                    _ => self.ui_resource_author.dock = value.unwrap_or(4),
                }
                self.ui_resource_author.dirty = true;
                self.sync_ui_resource_form();
                return true;
            }
        }
        for id in [
            "resource-name",
            "resource-slot-name",
            "resource-row",
            "resource-column",
            "resource-dock-size",
        ] {
            if Some(action.source) == self.ui_resource_author.id(id)
                && matches!(
                    action.kind,
                    UiActionKind::ValueChanged | UiActionKind::Submitted
                )
            {
                if let UiActionValue::Text(value) = &action.value {
                    if value.len() > 1024 {
                        self.ui_resource_author.dirty = true;
                        self.ui_resource_author.status = "表单字段超过文本预算".into();
                        return true;
                    }
                    match id {
                        "resource-name" => self.ui_resource_author.name = value.clone(),
                        "resource-slot-name" => self.ui_resource_author.slot_name = value.clone(),
                        "resource-row" => self.ui_resource_author.row = value.clone(),
                        "resource-column" => self.ui_resource_author.column = value.clone(),
                        _ => self.ui_resource_author.dock_size = value.clone(),
                    }
                    self.ui_resource_author.dirty = true;
                }
                return true;
            }
        }
        if action.kind != UiActionKind::Activated {
            return false;
        }
        for id in [
            "resource-refresh",
            "resource-cancel",
            "resource-create",
            "resource-rebind",
            "resource-slot-declare",
            "resource-slot-remove",
            "resource-content-attach",
            "resource-content-detach",
        ] {
            if Some(action.source) == self.ui_resource_author.id(id) {
                let result = match id {
                    "resource-refresh" => {
                        if self
                            .ui_resource_author
                            .has_unconfirmed_draft(self.declarative.runtime().scene())
                        {
                            Err("请先确认或取消表单草稿，再刷新".into())
                        } else {
                            self.refresh_ui_resource_author()
                        }
                    }
                    "resource-cancel" => {
                        self.cancel_ui_resource_author_draft();
                        Ok(())
                    }
                    _ => self.resource_form_command(id),
                };
                if let Err(error) = result {
                    self.ui_resource_author.status = error;
                }
                self.sync_ui_resource_form();
                return true;
            }
        }
        false
    }
}
