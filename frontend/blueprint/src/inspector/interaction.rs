use super::*;

impl BlueprintNodeInspector {
    /// 只取消当前聚焦的文字缓冲；已分派作者命令的待处理展示和回执仍归 BlueprintViews / ProjectSession。
    pub fn cancel_focused_draft(&mut self, ui: &mut DeclarativeUi, views: &BlueprintViews) -> bool {
        self.cancel_focused_draft_inner(ui, views, true)
    }

    /// 退役本地缓冲，但不转移内容焦点，也不取消已发送 Command。
    pub fn cancel_focused_draft_for_transition(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &BlueprintViews,
    ) -> bool {
        self.cancel_focused_draft_inner(ui, views, false)
    }

    fn cancel_focused_draft_inner(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &BlueprintViews,
        move_focus: bool,
    ) -> bool {
        if self.cancel_error_mode_draft() {
            // Escape/导航取消须将作者值投影回保留行，与明确 Cancel 按钮行为一致。
            let _ = self.sync(ui, views);
            return true;
        }
        if self.cancel_library_value_draft(ui) || self.cancel_color_draft(ui) {
            return true;
        }
        if ui
            .runtime()
            .scene()
            .overlay_manager()
            .focus_scopes()
            .next()
            .is_some()
        {
            return false;
        }
        let Some(source) = ui.runtime().scene().focused_widget() else {
            return false;
        };
        let Some(key) = self.rows.owner_for_widget(source).cloned() else {
            return false;
        };
        if key.variant == "number-v1" {
            self.cancel_number_draft(&key, views, ui);
            if move_focus && let Some(canvas) = views.canvas_widget_id(ui.runtime().scene()) {
                ui.runtime_mut().scene_mut().request_focus(canvas);
            }
            return true;
        }
        if !matches!(key.variant.as_str(), "text-v1" | "library-text-v1") {
            return false;
        }
        let Some(snapshot) = self.field_snapshot(views, &key) else {
            return false;
        };

        let Some(spec) = snapshot.fields.first() else {
            return false;
        };
        let pending = snapshot
            .pending
            .as_ref()
            .filter(|(field, _)| *field == spec.field)
            .map(|(_, value)| value.as_str());
        self.draft_leases.remove(&key);
        if let Some(hint) = self
            .rows
            .row(&key)
            .and_then(|row| row.id("blueprint-formula-hint"))
        {
            presentation::Updates::new(false).label(ui, hint, FORMULA_HINT, &key.field);
        }
        if pending.is_none() && self.submitted.as_ref() == Some(&key) {
            self.submitted = None;
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(source, |widget| {
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap();
                input.set_text_silent(pending.unwrap_or(&spec.value));
                input.retire_edit_session(true);
                input.clear_error();
            });
        if move_focus && let Some(canvas) = views.canvas_widget_id(ui.runtime().scene()) {
            ui.runtime_mut().scene_mut().request_focus(canvas);
        }
        true
    }

    /// 仅有焦点不算作者草稿；已提交/未知命令继续保留回执。
    pub fn has_unconfirmed_draft(&self, scene: &eui::UiScene) -> bool {
        if self.error_mode_has_unconfirmed_draft()
            || self.library_value_has_unconfirmed_draft(scene)
            || self.color_has_unconfirmed_draft()
        {
            return true;
        }
        let Some(source) = scene.focused_widget() else {
            return false;
        };
        let Some(key) = self.rows.owner_for_widget(source) else {
            return false;
        };
        if key.variant == "number-v1" {
            return scene
                .with_widget(source, Self::number_has_draft)
                .unwrap_or(false);
        }
        if !matches!(key.variant.as_str(), "text-v1" | "library-text-v1")
            || self.submitted.as_ref() == Some(key)
        {
            return false;
        }
        let Some(baseline) = self.baseline_values.get(key) else {
            return false;
        };
        scene
            .with_widget(source, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .is_some_and(|input| !input.preedit().is_empty() || input.text() != baseline)
            })
            .unwrap_or(false)
    }

    /// 有界语义属性输入的只读接入检查。已有模式候选可接收自己的选择/确认/取消；
    /// 改变选择（`target == None`）不能隐式丢弃任何候选。
    pub fn semantics_target_blocked_by_draft(
        &self,
        scene: &eui::UiScene,
        target: Option<WidgetId>,
        limits: eui::SemanticsLimits,
    ) -> bool {
        if self.current.len() > limits.nodes || self.submitted.is_some() {
            return true;
        }
        let owner = target.and_then(|target| self.rows.owner_for_widget(target));
        if target.is_some() && owner.is_none() {
            return true;
        }
        if self.library_value_draft.is_some() {
            return true;
        }
        if let Some(draft) = &self.color_draft
            && draft.editing
        {
            return owner != Some(&draft.key);
        }
        if let Some(draft) = &self.error_mode_draft {
            return owner != Some(&draft.key);
        }
        let Some(source) = scene.focused_widget() else {
            return false;
        };
        let Some(key) = self.rows.owner_for_widget(source) else {
            return false;
        };
        if key.variant == "number-v1" {
            return scene
                .with_widget_bounded(source, limits, Self::number_has_draft)
                .unwrap_or(true);
        }
        if !matches!(key.variant.as_str(), "text-v1" | "library-text-v1") {
            return false;
        }
        let Some(baseline) = self.baseline_values.get(key) else {
            return false;
        };
        scene
            .with_widget_bounded(source, limits, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .is_some_and(|input| !input.preedit().is_empty() || input.text() != baseline)
            })
            .unwrap_or(true)
    }

    // Checkbox 和 Select 先回显本地输入。拒绝或过期的动作只恢复对应行。
    fn restore_choice(&mut self, key: &Key, ui: &mut DeclarativeUi) {
        let Some(value) = self.baseline_values.get(key) else {
            return;
        };
        let Some(row) = self.rows.row(key) else {
            return;
        };
        if let Some(id) = row.id("blueprint-row-boolean") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Checkbox>()
                        .unwrap()
                        .set_checked(value == "true");
                });
        } else if let Some(id) = row.id("blueprint-row-choice") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Select>()
                        .unwrap()
                        .set_value(Some(value));
                });
        }
    }

    pub fn handle_action(
        &mut self,
        action: &UiAction,
        views: &BlueprintViews,
        ui: &mut DeclarativeUi,
    ) -> bool {
        if let Some(group) = self
            .group_controls
            .iter()
            .position(|id| *id == action.source)
        {
            let key = GROUP_KEYS[group];
            let UiActionValue::Expansion { key: requested, .. } = &action.value else {
                return true;
            };
            if requested != key
                || !matches!(
                    action.kind,
                    UiActionKind::Expanded | UiActionKind::Collapsed
                )
            {
                return true;
            }
            let expanded = action.kind == UiActionKind::Expanded;
            let enabled = self.frame.is_some()
                && !views.presentation_suspended()
                && !self.has_unconfirmed_draft(ui.runtime().scene());
            if enabled && self.expanded[group] != expanded {
                self.expanded[group] = expanded;
                self.structure_dirty = true;
                let _ = self.sync(ui, views);
            } else if !enabled {
                // 原生控件可能已回显本次动作，草稿保留原展开状态。
                presentation::Updates::new(false).collapse(
                    ui.runtime_mut().scene_mut(),
                    action.source,
                    key,
                    Some(self.expanded[group]),
                    false,
                );
            }
            return true;
        }
        if let Some(handled) = self.handle_library_value_form_action(action, views, ui) {
            return handled;
        }
        let Some(key) = self.rows.owner_for_widget(action.source).cloned() else {
            return false;
        };
        if key.variant == "number-v1" {
            return self.edit_number(action, key, views, ui);
        }
        // 取消本地草稿不要求当前作者上下文可用；实际模式确认仍须通过接入检查。
        if self.handle_error_mode_cancel(action, &key, views, ui) {
            return true;
        }
        let Some(snapshot) = self.field_snapshot(views, &key) else {
            if matches!(action.kind, UiActionKind::SelectionChanged)
                || matches!(action.value, UiActionValue::Bool(_))
            {
                self.restore_choice(&key, ui);
            }
            return true;
        };

        if key.field == Field::LibraryErrorMode.key() {
            return self.handle_error_mode_action(action, &key, &snapshot, views, ui);
        }
        if self.error_mode_has_unconfirmed_draft() {
            // 即使文字事件早于模式草稿禁用其它控件而迟到，也须保留原租约；
            // 模式确认后不能把旧缓冲绑定到更新作者修订。
            if matches!(
                (&action.kind, &action.value),
                (UiActionKind::ValueChanged, UiActionValue::Text(_))
            ) {
                self.draft_leases
                    .entry(key.clone())
                    .or_insert(snapshot.context);
            }
            if let Some(draft) = &mut self.error_mode_draft {
                draft.error = Some("请先确认或取消错误模式草稿，再编辑其它字段".into());
            }
            return true;
        }
        let Some(spec) = snapshot.fields.first() else {
            return true;
        };
        // 焦点转移可能重复发出已提交缓冲的 Submitted；原动作继续等待回执。
        if action.kind == UiActionKind::Submitted
            && self.submitted.as_ref() == Some(&key)
            && !self.draft_leases.contains_key(&key)
            && snapshot
                .pending
                .as_ref()
                .is_some_and(|(field, _)| *field == spec.field)
        {
            return true;
        }
        if let Some(handled) =
            self.handle_library_value_row_action(action, &key, spec, &snapshot, views, ui)
        {
            return handled;
        }
        if spec.editor == FieldEditorKind::Action {
            let button = self
                .rows
                .row(&key)
                .and_then(|row| row.id("blueprint-row-action"));
            if button == Some(action.source) && action.kind == UiActionKind::Activated {
                if spec.field == Field::Timeline {
                    views.request_timeline_editor(snapshot.context, snapshot.node);
                } else if snapshot.editable
                    && views
                        .submit_inspector_field(
                            snapshot.context,
                            snapshot.node,
                            spec.field,
                            "activate".into(),
                        )
                        .unwrap_or(false)
                {
                    self.submitted_generation = views.inspector_draft_generation();
                    self.submitted = Some(key);
                }
            }
            return true;
        }
        let reset = self
            .rows
            .row(&key)
            .and_then(|row| row.id("blueprint-row-reset"));
        if reset == Some(action.source) {
            if action.kind == UiActionKind::Activated && snapshot.editable {
                let context = self
                    .draft_leases
                    .get(&key)
                    .copied()
                    .unwrap_or(snapshot.context);
                if views
                    .reset_inspector_library_field(context, snapshot.node, spec.field)
                    .unwrap_or(false)
                {
                    self.draft_leases.remove(&key);
                    self.submitted_generation = views.inspector_draft_generation();
                    self.submitted = Some(key.clone());
                    if let Some(input) = self
                        .rows
                        .row(&key)
                        .and_then(|row| row.id("blueprint-row-text"))
                    {
                        ui.runtime_mut()
                            .scene_mut()
                            .with_widget_mut_preserving_structure(input, |widget| {
                                let input = widget
                                    .as_any_mut()
                                    .downcast_mut::<eui::TextInput>()
                                    .unwrap();
                                input.set_text_silent(&spec.value);
                                input.retire_edit_session(true);
                                input.clear_error();
                            });
                    }
                }
            }
            return true;
        }
        if let Some(handled) = self.handle_color_action(action, &key, spec, &snapshot, views, ui) {
            return handled;
        }
        if matches!(
            spec.editor,
            FieldEditorKind::Choice | FieldEditorKind::Reference
        ) && snapshot
            .choices
            .iter()
            .any(|(field, choices)| *field == spec.field && !choices.is_empty())
            && let (
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(choice)),
                    ..
                },
            ) = (&action.kind, &action.value)
        {
            if views
                .submit_inspector_choice(
                    snapshot.context,
                    snapshot.node,
                    spec.field,
                    choice.clone(),
                )
                .unwrap_or(false)
            {
                self.submitted_generation = views.inspector_draft_generation();
                self.submitted = Some(key);
            } else {
                self.restore_choice(&key, ui);
            }
            return true;
        }
        if matches!(
            spec.editor,
            FieldEditorKind::ReadOnly | FieldEditorKind::Reference
        ) {
            return true;
        }
        self.edit_scalar(action, key, spec, &snapshot, views, ui)
    }

    fn edit_scalar(
        &mut self,
        action: &UiAction,
        key: Key,
        spec: &FieldSpec,
        snapshot: &BlueprintInspectorSnapshot,
        views: &BlueprintViews,
        ui: &mut DeclarativeUi,
    ) -> bool {
        let input = self
            .rows
            .row(&key)
            .and_then(|row| row.id("blueprint-row-text"));
        let text_event = action.kind == UiActionKind::Submitted;
        let hint = self
            .rows
            .row(&key)
            .and_then(|row| row.id("blueprint-formula-hint"));
        let mut show_error = |error: Option<String>| {
            if let Some(id) = hint {
                let draft = match (&action.kind, &action.value) {
                    (UiActionKind::ValueChanged, UiActionValue::Text(text)) => {
                        views.formula_hint(snapshot.context, snapshot.node, text)
                    }
                    _ => None,
                };
                let message = error
                    .as_ref()
                    .or(draft.as_ref())
                    .map_or(FORMULA_HINT, String::as_str);
                presentation::Updates::new(false).label(ui, id, message, &spec.field.key());
            }
            if let Some(id) = input {
                let scene = ui.runtime_mut().scene_mut();
                scene.with_widget_mut_preserving_structure(id, |widget| {
                    let input = widget
                        .as_any_mut()
                        .downcast_mut::<eui::TextInput>()
                        .expect("declared text editor");
                    match &error {
                        Some(reason) => input.set_error(reason.as_str()),
                        None => input.clear_error(),
                    }
                });
                if error.is_some() {
                    scene.request_focus(id);
                }
            }
        };
        let candidate = match (&action.kind, &action.value, spec.editor) {
            (UiActionKind::ValueChanged, UiActionValue::Text(_), _) => {
                views.advance_inspector_draft();
                if self.submitted.as_ref() == Some(&key) {
                    self.submitted = None;
                }
                self.draft_leases.entry(key).or_insert(snapshot.context);
                show_error(None);
                return true;
            }
            (UiActionKind::Submitted, UiActionValue::Text(text), kind)
                if !matches!(kind, FieldEditorKind::Boolean | FieldEditorKind::Choice) =>
            {
                text.clone()
            }
            (UiActionKind::ValueChanged, UiActionValue::Bool(value), FieldEditorKind::Boolean) => {
                value.to_string()
            }
            (
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(value)),
                    ..
                },
                FieldEditorKind::Choice,
            ) => value.clone(),
            _ => return false,
        };
        let context = if text_event {
            *self
                .draft_leases
                .entry(key.clone())
                .or_insert(snapshot.context)
        } else {
            snapshot.context
        };
        let result = views.submit_inspector_field(context, snapshot.node, spec.field, candidate);
        if !text_event {
            if !matches!(result, Ok(true)) {
                self.restore_choice(&key, ui);
            }
            return true;
        }
        match result {
            Ok(true) => {
                self.draft_leases.remove(&key);
                self.submitted_generation = views.inspector_draft_generation();
                self.submitted = Some(key);
                show_error(None);
            }
            Ok(false) => show_error(Some(
                if views.inspector_confirmation_pending() {
                    "当前编辑仍在处理，请稍候确认"
                } else {
                    "编辑基线已变化，请取消后重新编辑"
                }
                .into(),
            )),
            Err(reason) => show_error(Some(reason)),
        }
        true
    }
}
