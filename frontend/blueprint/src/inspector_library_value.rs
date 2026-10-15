//! Adapts the bounded Slot value form to one revision-bound library field.
//! Slot requests never escape this adapter; author writes use BlueprintViews.
use super::*;
use crate::blueprint_surface::BlueprintInspectorSnapshot;
use crate::slot_inspector::{SlotEditorKind, SlotEntry, SlotInspector, SlotTypes};
use blueprint_editor::{AuthorValue, NodeId};

pub(super) struct LibraryValueDraft {
    pub(super) key: FieldRowKey<Target>,
    pub(super) context: BlueprintEditContext,
    pub(super) node: NodeId,
    pub(super) field: Field,
    label: String,
    pub(super) form: SlotInspector,
    pub(super) dispatching: bool,
    /// A reset has no expected merged value: success removes the override.
    pub(super) submitted: Option<AuthorValue>,
    pub(super) error: Option<String>,
}

impl BlueprintInspectorRows {
    fn library_value_id(&mut self, key: &FieldRowKey<Target>, name: &str) -> Option<WidgetId> {
        self.rows.row(key)?.id(name)
    }

    fn show_library_value_modal(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &FieldRowKey<Target>,
        visible: bool,
    ) {
        if let Some(id) = self.library_value_id(key, "blueprint-value-modal") {
            ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                if let Some(modal) = widget.as_any_mut().downcast_mut::<eui::Modal>() {
                    modal.set_visible(visible);
                }
            });
        }
    }

    fn mount_library_value_form(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &FieldRowKey<Target>,
        root: eui::WidgetRef,
    ) -> Result<(), String> {
        let holder = self
            .library_value_id(key, "blueprint-value-holder")
            .ok_or("值编辑器已退休")?;
        let mut result = Err("值编辑器容器已退休".into());
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(holder, |widget| {
                let Some(panel) = widget.as_any_mut().downcast_mut::<eui::OverlayPanel>() else {
                    return;
                };
                let old = panel.children().map(|child| child.id()).collect::<Vec<_>>();
                for id in old {
                    panel.remove_child(id);
                }
                result = panel
                    .add_child(
                        root,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .map(|_| ())
                    .map_err(|error| error.to_string());
            });
        result
    }

    fn new_library_value_draft(
        &self,
        ui: &DeclarativeUi,
        views: &BlueprintViews,
        key: &FieldRowKey<Target>,
        spec: &blueprint_editor::inspector_schema::FieldSpec,
        snapshot: &BlueprintInspectorSnapshot,
    ) -> Result<(eui::WidgetRef, LibraryValueDraft), String> {
        let (ty, value, definition) =
            views.inspector_library_value_editor(snapshot.context, snapshot.node, spec.field)?;
        let types = SlotTypes::from_definition(&definition)?;
        // A missing default is only a local suggestion. No override exists until
        // the user confirms this form through the ordinary field queue.
        let value = match value {
            Some(value) => value,
            None => crate::slot_inspector::default_value(&types, ty, 0)?,
        };
        let target = blueprint_editor::node_semantic_ref(
            snapshot.context.asset.into_raw(),
            snapshot.context.graph,
            snapshot.node,
        );
        let (root, mut form) = SlotInspector::new(
            vec![SlotEntry {
                target,
                label: spec.label.to_string(),
                editor: SlotEditorKind::Value { ty, value, types },
            }],
            &ui.theme(),
        )?;
        form.set_declaration_mode();
        Ok((
            root,
            LibraryValueDraft {
                key: key.clone(),
                context: snapshot.context,
                node: snapshot.node,
                field: spec.field,
                label: spec.label.to_string(),
                form,
                dispatching: false,
                submitted: None,
                error: None,
            },
        ))
    }

    pub(super) fn library_value_has_unconfirmed_draft(&self, scene: &eui::UiScene) -> bool {
        self.library_value_draft
            .as_ref()
            .is_some_and(|draft| !draft.dispatching && draft.form.has_draft(scene))
    }

    pub(super) fn cancel_library_value_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        let Some(draft) = self.library_value_draft.take() else {
            return false;
        };
        self.show_library_value_modal(ui, &draft.key, false);
        // A dispatched command and its receipt remain in BlueprintViews even if
        // the user closes the local form before the authoritative graph arrives.
        true
    }

    pub(super) fn sync_library_value_draft(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &BlueprintViews,
    ) {
        let Some(mut draft) = self.library_value_draft.take() else {
            return;
        };
        let Some(snapshot) = views.inspector_snapshot() else {
            // Busy handoff may temporarily remove the command context. Preserve
            // the original lease and candidate rather than treating it as a new
            // selection or as a terminal write result.
            self.show_library_value_modal(ui, &draft.key, false);
            self.library_value_draft = Some(draft);
            return;
        };
        let target = (
            snapshot.context.project,
            snapshot.context.asset,
            snapshot.context.graph,
            snapshot.node,
        );
        if draft.key.targets != vec![target] {
            self.show_library_value_modal(ui, &draft.key, false);
            return;
        }
        if !self.current.contains(&draft.key) {
            draft.error = Some("字段声明已变化，原草稿仍可取消".into());
            self.show_library_value_modal(ui, &draft.key, false);
            self.library_value_draft = Some(draft);
            return;
        }

        if draft.dispatching && snapshot.pending.is_none() {
            let success = match &draft.submitted {
                Some(expected) => views
                    .inspector_library_value_editor(snapshot.context, draft.node, draft.field)
                    .is_ok_and(|(_, value, _)| value.as_ref() == Some(expected)),
                None => {
                    !views.inspector_field_has_override(snapshot.context, draft.node, draft.field)
                }
            };
            if success {
                self.show_library_value_modal(ui, &draft.key, false);
                if self.submitted.as_ref() == Some(&draft.key) {
                    self.submitted = None;
                }
                return;
            }
            if snapshot.editable {
                draft.dispatching = false;
                draft.error = Some("值确认未成功，原值未变；草稿保留原编辑基线".into());
            }
        }
        let same_lease = snapshot.context == draft.context;
        if !same_lease && !draft.dispatching {
            draft.error = Some("编辑基线已变化，原草稿不能自动使用新版本；请取消后重新编辑".into());
        }
        if let Some(root) = draft.form.take_rebuild(&ui.theme()) {
            if let Err(error) = self.mount_library_value_form(ui, &draft.key, root) {
                draft.error = Some(error);
            }
        }
        let enabled = same_lease && snapshot.editable && !draft.dispatching;
        let status = draft.error.as_deref().unwrap_or(if draft.dispatching {
            "正在等待原命令的确认结果"
        } else {
            "修改只保存在本地草稿，确认后提交一次字段修改"
        });
        draft.form.sync(ui, enabled, status);
        for (name, label) in [
            ("slot-apply", "确认值"),
            ("slot-reset", "恢复默认值"),
            ("slot-cancel", "取消"),
        ] {
            if let Some(id) = draft.form.output_mut().id(name) {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                        button.set_label(label);
                        if name == "slot-reset" {
                            button.set_enabled(
                                enabled
                                    && views.inspector_field_has_override(
                                        snapshot.context,
                                        draft.node,
                                        draft.field,
                                    ),
                            );
                        }
                    });
            }
        }
        if let Some(id) = draft.form.output_mut().id("slot-heading") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Label>()
                        .unwrap()
                        .set_text(&draft.label);
                });
        }
        self.show_library_value_modal(ui, &draft.key, true);
        self.library_value_draft = Some(draft);
    }

    fn dispatch_library_value_reset(
        &mut self,
        draft: &mut LibraryValueDraft,
        views: &BlueprintViews,
    ) {
        match views.reset_inspector_library_field(draft.context, draft.node, draft.field) {
            Ok(true) => {
                draft.dispatching = true;
                draft.submitted = None;
                draft.error = None;
                self.submitted = Some(draft.key.clone());
            }
            Ok(false) => {
                draft.error = Some("当前无法删除覆盖；草稿保留原编辑基线".into());
            }
            Err(error) => draft.error = Some(error),
        }
    }

    /// Dynamic form widgets are not owned by the retained static row output.
    /// Route them before KeyedFieldRows::owner_for_widget.
    pub(super) fn handle_library_value_form_action(
        &mut self,
        action: &UiAction,
        views: &BlueprintViews,
        ui: &mut DeclarativeUi,
    ) -> Option<bool> {
        let mut draft = self.library_value_draft.take()?;
        if !draft
            .form
            .output_mut()
            .source_widgets()
            .values()
            .any(|id| *id == action.source)
        {
            self.library_value_draft = Some(draft);
            return None;
        }
        let controls = ["slot-apply", "slot-reset", "slot-cancel"]
            .map(|name| draft.form.output_mut().id(name));
        let activated = action.kind == UiActionKind::Activated;
        if activated && controls[2] == Some(action.source) {
            self.show_library_value_modal(ui, &draft.key, false);
            return Some(true);
        }
        if let Some(snapshot) = views.inspector_snapshot() {
            if draft.key.targets
                != vec![(
                    snapshot.context.project,
                    snapshot.context.asset,
                    snapshot.context.graph,
                    snapshot.node,
                )]
            {
                self.show_library_value_modal(ui, &draft.key, false);
                return Some(true);
            }
        }
        if !draft.dispatching {
            if activated && controls[0] == Some(action.source) {
                if draft.form.has_composition(ui.runtime().scene()) {
                    draft.error = Some("请先完成输入法组合，再确认字段值".into());
                } else {
                    match draft.form.value_candidate().and_then(|value| {
                        views.submit_inspector_author_value(
                            draft.context,
                            draft.node,
                            draft.field,
                            value,
                        )
                    }) {
                        Ok(Some(value)) => {
                            draft.dispatching = true;
                            draft.submitted = Some(value);
                            draft.error = None;
                            self.submitted = Some(draft.key.clone());
                        }
                        Ok(None) => draft.error = Some("当前无法确认；草稿保留原编辑基线".into()),
                        Err(error) => draft.error = Some(error),
                    }
                }
            } else if activated && controls[1] == Some(action.source) {
                self.dispatch_library_value_reset(&mut draft, views);
            } else {
                let editable = views
                    .inspector_snapshot()
                    .is_some_and(|snapshot| snapshot.context == draft.context && snapshot.editable);
                if editable || draft.form.is_navigation(action) {
                    match draft.form.action(action) {
                        Ok(Some(Some(_))) => {
                            // The three buttons above own all confirmation/reset
                            // semantics. Never forward a Slot request as an edit.
                            draft.error = Some("此表单只能提交当前函数库字段".into());
                        }
                        Ok(_) => draft.error = None,
                        Err(error) => draft.error = Some(error),
                    }
                }
            }
        }
        self.library_value_draft = Some(draft);
        self.sync_library_value_draft(ui, views);
        Some(true)
    }

    /// Intercept value-row open, reset, and modal dismiss before the scalar reset
    /// branch, so a changed revision cannot replace an existing Draft's lease.
    pub(super) fn handle_library_value_row_action(
        &mut self,
        action: &UiAction,
        key: &FieldRowKey<Target>,
        spec: &blueprint_editor::inspector_schema::FieldSpec,
        snapshot: &BlueprintInspectorSnapshot,
        views: &BlueprintViews,
        ui: &mut DeclarativeUi,
    ) -> Option<bool> {
        if key.variant != "library-value-v1" {
            return None;
        }
        let open = self.library_value_id(key, "blueprint-row-value");
        let reset = self.library_value_id(key, "blueprint-row-reset");
        let modal = self.library_value_id(key, "blueprint-value-modal");
        if modal == Some(action.source) && action.kind == UiActionKind::Dismissed {
            if self
                .library_value_draft
                .as_ref()
                .is_some_and(|draft| draft.key == *key)
            {
                self.cancel_library_value_draft(ui);
            }
            return Some(true);
        }
        let opening = open == Some(action.source) && action.kind == UiActionKind::Activated;
        let resetting = reset == Some(action.source) && action.kind == UiActionKind::Pressed;
        if !opening && !resetting {
            return None;
        }
        if self.color_has_unconfirmed_draft() {
            self.library_value_errors.insert(
                key.clone(),
                "请先确认或取消当前颜色草稿，再编辑函数库字段".into(),
            );
            return Some(true);
        }
        if let Some(draft) = &mut self.library_value_draft {
            if draft.key != *key
                && !draft.dispatching
                && (draft.form.has_draft(ui.runtime().scene())
                    || draft.form.has_composition(ui.runtime().scene()))
            {
                let error = "请先确认或取消当前字段的草稿，再编辑其他字段".to_string();
                draft.error = Some(error.clone());
                self.library_value_errors.insert(key.clone(), error);
                self.sync_library_value_draft(ui, views);
                return Some(true);
            }
        }
        if !snapshot.editable || spec.editor != FieldEditorKind::AuthorValue {
            return Some(true);
        }
        if resetting
            && !views.inspector_field_has_override(snapshot.context, snapshot.node, spec.field)
        {
            return Some(true);
        }
        if opening
            && self
                .library_value_draft
                .as_ref()
                .is_some_and(|draft| draft.key == *key)
        {
            // Clicking the same row is not cancellation/reopen or a lease refresh.
            self.sync_library_value_draft(ui, views);
            return Some(true);
        }
        let same_draft = self
            .library_value_draft
            .as_ref()
            .is_some_and(|draft| draft.key == *key);
        if !same_draft {
            match self.new_library_value_draft(ui, views, key, spec, snapshot) {
                Ok((root, draft)) => {
                    self.cancel_library_value_draft(ui);
                    self.cancel_color_draft(ui);
                    if let Err(error) = self.mount_library_value_form(ui, key, root) {
                        self.library_value_errors.insert(key.clone(), error);
                        return Some(true);
                    }
                    self.library_value_errors.remove(key);
                    self.library_value_draft = Some(draft);
                }
                Err(error) => {
                    self.library_value_errors.insert(key.clone(), error);
                    return Some(true);
                }
            }
        }
        if resetting {
            let mut draft = self
                .library_value_draft
                .take()
                .expect("constructed current value form");
            if !draft.dispatching {
                self.dispatch_library_value_reset(&mut draft, views);
            }
            self.library_value_draft = Some(draft);
        }
        self.sync_library_value_draft(ui, views);
        Some(true)
    }
}
