use super::*;
use ui_editor::layout_document::EuiSlotExt;

impl UiWidgetInspector {
    /// 一个批次对应一个 Host 帧；即使首次分派同步失败，
    /// Enter 和失焦也不能在同批次重复确认同一候选值。
    pub fn begin_action_batch(&mut self, views: &UiAuthorViews) {
        self.batch_submissions.clear();
        let snapshot = views.inspector_frame();
        self.batch_lease = snapshot.as_ref().map(lease);
        self.batch_event_leases.clear();
        if let (Some(snapshot), Some(project_revision)) = (snapshot, self.author_project_revision) {
            for key in self.current.iter().filter(|key| key.variant == "event-v1") {
                let Some((project, asset, _)) = key.targets.first().copied() else {
                    continue;
                };
                let Some(event) = self.events.get(&key.field) else {
                    continue;
                };
                let Some(row) = self.rows.row(key) else {
                    continue;
                };
                for control in [
                    "ui-row-toggle",
                    "ui-row-bind",
                    "ui-row-unbind",
                    "ui-row-more",
                ] {
                    if let Some(id) = row.id(control) {
                        self.batch_event_leases.insert(
                            id,
                            UiEventHandlerIntent {
                                project,
                                asset,
                                project_revision,
                                root: snapshot.root,
                                revision: snapshot.revision,
                                target: event.target,
                                host_event: event.host_event.clone(),
                                action: crate::author_view::UiEventHandlerAction::Ensure,
                            },
                        );
                    }
                }
            }
        }
    }

    /// 仅有焦点不算草稿。已发送候选值保持 Pending/Unknown，
    /// 额外的本地编辑或输入法组合才属于尚未确认的内容。
    pub fn has_unconfirmed_draft(&self, scene: &eui::UiScene) -> bool {
        if self.formula_draft.is_some() || self.color_draft.is_some() {
            // 弹层编辑使用独立候选基线，聚焦 TextInput 仍可能保有未提交的 IME 组合。
            let modified = if self.formula_draft.is_some() {
                self.formula_has_unconfirmed_draft()
            } else {
                self.color_has_unconfirmed_draft() || self.color_has_unconfirmed_native_edit(scene)
            };
            return modified
                || scene.focused_widget().is_some_and(|id| {
                    scene
                        .with_widget(id, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<eui::TextInput>()
                                .is_some_and(|input| !input.preedit().is_empty())
                        })
                        .unwrap_or(false)
                });
        }
        let Some(id) = scene.focused_widget() else {
            return false;
        };
        let Some(key) = self.rows.owner_for_widget(id) else {
            return false;
        };
        if !self.current.contains(key) {
            return false;
        }
        scene
            .with_widget(id, |widget| {
                if let Some(input) = widget.as_any().downcast_ref::<eui::InputNumber>() {
                    return input.has_unconfirmed_edit();
                }
                let Some(input) = widget.as_any().downcast_ref::<eui::TextInput>() else {
                    return false;
                };
                if !input.preedit().is_empty() {
                    return true;
                }
                let baseline = self
                    .row_submitted(key)
                    .and_then(|submission| submission.pending.as_ref())
                    .map(|pending| pending.value.as_str());
                if let Some(baseline) = baseline {
                    return input.text() != baseline;
                }
                self.projected_value(key)
                    .is_some_and(|baseline| input.text() != baseline)
            })
            .unwrap_or(false)
    }

    /// Editor Input 的语义取消仅丢弃当前聚焦的本地候选值，
    /// 不取消或补偿任何已发送的命令。
    pub fn cancel_focused_draft(&mut self, ui: &mut DeclarativeUi, views: &UiAuthorViews) -> bool {
        if !self.cancel_focused_draft_for_transition(ui, views) {
            return false;
        }
        views.consume_inspector_cancel();
        if let Some(canvas) = views.canvas_widget_id(ui.runtime().scene()) {
            ui.runtime_mut().scene_mut().request_focus(canvas);
        }
        true
    }

    /// 先恢复缓冲并抑制取消引起的失焦提交，最终表面焦点交接由 App 完成。
    /// 已提交的 Pending/Unknown 展示状态及其 Project 请求保持完整。
    pub fn cancel_focused_draft_for_transition(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &UiAuthorViews,
    ) -> bool {
        if self.cancel_formula_draft(ui) || self.cancel_color_draft(ui) {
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
        if !matches!(
            key.variant.as_str(),
            "text-v1" | "color-v1" | "number-v1" | "slider-v1"
        ) || !self.current.contains(&key)
            || self.rows.row(&key).and_then(|row| row.id("ui-row-text")) != Some(source)
        {
            return false;
        }
        let Some(spec) = views.inspector_field(&key.field) else {
            return false;
        };
        let pending = self.row_submitted_mut(&key).and_then(|submission| {
            submission.rejected = None;
            submission
                .pending
                .as_ref()
                .map(|pending| pending.value.clone())
        });
        self.prune_empty_submitted();
        self.take_draft_lease(&key);
        if matches!(key.variant.as_str(), "number-v1" | "slider-v1") {
            views.clear_inspector_number_preview();
            views.invalidate_changed_views(ui.runtime_mut().scene_mut());
        }
        let value = pending.unwrap_or_else(|| {
            if spec.mixed {
                String::new()
            } else {
                spec.value.clone()
            }
        });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(source, |widget| {
                if let Some(input) = widget.as_any_mut().downcast_mut::<eui::InputNumber>() {
                    if let Ok(value) = value.parse() {
                        input.set_value(value);
                    }
                    input.cancel_edit();
                    input.clear_error();
                    return;
                }
                if let Some(input) = widget.as_any_mut().downcast_mut::<eui::TextInput>() {
                    input.set_text_silent(value);
                    // TextInput 自行抑制取消后的这一次失焦提交。
                    input.retire_edit_session(true);
                    input.clear_error();
                }
            });
        true
    }

    pub fn finish_dispatch(&mut self, source: WidgetId, result: UiInspectorDispatchResult) {
        self.finish_color_dispatch(source, &result);
        self.finish_formula_dispatch(source, &result);
        let Some(key) = self.rows.owner_for_widget(source).cloned() else {
            return;
        };
        self.repaint.insert(key.clone());
        let Some(submission) = self.row_submitted_mut(&key) else {
            return;
        };
        match result {
            UiInspectorDispatchResult::Pending => {
                if let Some(pending) = &mut submission.pending {
                    pending.saw_busy = true;
                }
            }
            UiInspectorDispatchResult::Completed => {
                submission.pending = None;
            }
            UiInspectorDispatchResult::Rejected(error) => {
                if let Some(pending) = submission.pending.take() {
                    submission.rejected.get_or_insert_with(|| {
                        (pending.value, format!("{error}；尚未接受，请重新确认"))
                    });
                } else if let Some((_, diagnostic)) = &mut submission.rejected {
                    // Host 的同步刷新可能已观察到不匹配；
                    // 优先使用它为此来源给出的精确分派原因。
                    *diagnostic = format!("{error}；尚未接受，请重新确认");
                }
            }
        }
    }

    pub fn handle_action(
        &mut self,
        action: &UiAction,
        views: &UiAuthorViews,
        ui: &mut DeclarativeUi,
    ) -> bool {
        // Enter 确认时编辑器仍保持焦点，失焦提交时焦点已离开；
        // 据此区分两者，Enter 成功后跳到下一可编辑字段（专业面板惯例）。
        let enter_confirm = matches!(
            action.kind,
            UiActionKind::Submitted | UiActionKind::EditConfirmed
        ) && ui.runtime().scene().focused_widget() == Some(action.source);
        let source = action.source;
        let owner = self.rows.owner_for_widget(source).cloned();
        let handled = self.handle_action_inner(action, views, ui);
        if handled
            && enter_confirm
            && let Some(key) = owner
            && self
                .row_submitted(&key)
                .is_none_or(|item| item.rejected.is_none())
        {
            self.focus_next_field(ui, &key, source);
        }
        handled
    }

    /// Enter 后焦点前进：向量行先走完四分量，其余按当前行序找下一可编辑行。
    fn focus_next_field(&mut self, ui: &mut DeclarativeUi, key: &Key, source: WidgetId) {
        if matches!(key.variant.as_str(), "vector-v1" | "vector2-v1")
            && let Some(row) = self.rows.row(key)
        {
            let components = if key.variant == "vector2-v1" { 2 } else { 4 };
            for index in 0..components - 1 {
                if row.id(&format!("ui-row-v{index}")) == Some(source)
                    && let Some(next) = row.id(&format!("ui-row-v{}", index + 1))
                {
                    ui.runtime_mut().scene_mut().request_focus(next);
                    return;
                }
            }
        }
        let Some(position) = self.current.iter().position(|item| item == key) else {
            return;
        };
        for next_key in self.current[position + 1..].to_vec() {
            if matches!(
                next_key.variant.as_str(),
                "label-v1" | "event-v1" | "toggle-v1"
            ) {
                continue;
            }
            let Some(row) = self.rows.row(&next_key) else {
                continue;
            };
            let editor = [
                "ui-row-text",
                "ui-row-v0",
                "ui-row-choice",
                "ui-row-boolean",
                "ui-row-segmented",
                "ui-row-alignment",
                "ui-row-anchor",
            ]
            .into_iter()
            .find_map(|name| row.id(name));
            if let Some(editor) = editor {
                ui.runtime_mut().scene_mut().request_focus(editor);
                return;
            }
        }
    }

    fn handle_action_inner(
        &mut self,
        action: &UiAction,
        views: &UiAuthorViews,
        ui: &mut DeclarativeUi,
    ) -> bool {
        if [
            self.chrome.slot_group,
            self.chrome.padding_group,
            self.chrome.coordinate_group,
            self.chrome.search_input,
        ]
        .contains(&action.source)
        {
            return true;
        }
        let Some(key) = self.rows.owner_for_widget(action.source).cloned() else {
            return false;
        };
        if !self.current.contains(&key) {
            return false;
        }
        if is_coordinate(&key.field) && !expanded(ui, self.chrome.coordinate_group, "coordinates") {
            return true;
        }
        self.repaint.insert(key.clone());
        let Some(snapshot) = views.inspector_frame() else {
            return true;
        };
        let mut current_nodes = if snapshot.selected_nodes.is_empty() {
            vec![snapshot.selected]
        } else {
            snapshot.selected_nodes.clone()
        };
        current_nodes.sort();
        current_nodes.dedup();
        let mut mounted_nodes = key
            .targets
            .iter()
            .map(|(_, _, node)| *node)
            .collect::<Vec<_>>();
        mounted_nodes.sort();
        mounted_nodes.dedup();
        if current_nodes != mounted_nodes {
            // 同帧选择切换可能先于属性行协调发生。
            // 旧 Widget 来源绝不能取得新选择的编辑租约。
            return true;
        }
        if key.variant == "event-v1" {
            let Some(event) = self.events.get(&key.field).cloned() else {
                return true;
            };
            let Some((project, asset, _)) = key.targets.first().copied() else {
                return true;
            };
            let menu_selection = if self.rows.row(&key).and_then(|row| row.id("ui-row-more"))
                == Some(action.source)
                && action.kind == UiActionKind::Activated
            {
                match &action.value {
                    UiActionValue::Selection {
                        key: Some(UiSelectionKey::Text(key)),
                        ..
                    } => Some(key.as_str()),
                    UiActionValue::Text(key) => Some(key.as_str()),
                    _ => None,
                }
            } else {
                None
            };
            if menu_selection == Some("bind-options") {
                if let Some(id) = self
                    .rows
                    .row(&key)
                    .and_then(|row| row.id("ui-row-bind-options"))
                {
                    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                        if let Some(vis) = widget.as_any_mut().downcast_mut::<eui::Visibility>() {
                            vis.set_visibility(eui::WidgetVisibility::Visible);
                        }
                    });
                }
                return true;
            }
            let captured = self
                .batch_event_leases
                .get(&action.source)
                .cloned()
                .or_else(|| {
                    self.author_project_revision
                        .map(|project_revision| UiEventHandlerIntent {
                            project,
                            asset,
                            project_revision,
                            root: snapshot.root,
                            revision: snapshot.revision,
                            target: event.target,
                            host_event: event.host_event.clone(),
                            action: crate::author_view::UiEventHandlerAction::Ensure,
                        })
                });
            let captured = captured.map(|mut intent| {
                if self.rows.row(&key).and_then(|row| row.id("ui-row-unbind"))
                    == Some(action.source)
                    || menu_selection == Some("unbind")
                {
                    intent.action = crate::author_view::UiEventHandlerAction::Unbind;
                } else if self.rows.row(&key).and_then(|row| row.id("ui-row-bind"))
                    == Some(action.source)
                    && let UiActionValue::Selection {
                        key: Some(UiSelectionKey::Text(option)),
                        ..
                    } = &action.value
                    && let Some((_, path, event_path)) = option
                        .strip_prefix("bind:")
                        .and_then(|payload| payload.split_once(':'))
                        .filter(|(revision, _)| {
                            revision.parse::<u64>().ok() == self.event_option_revision(&key)
                        })
                        .and_then(|(_, index)| index.parse::<usize>().ok())
                        .and_then(|i| event.candidates.get(i))
                {
                    let reference = |kind: &str, path: &cell_semantics::SemanticPath| {
                        cell_semantics::SemanticRef::document_path(
                            cell_semantics::SemanticName::new(kind).expect("static semantic kind"),
                            asset.into_raw(),
                            path.clone(),
                        )
                    };
                    intent.action = if let Some(event) = event_path {
                        crate::author_view::UiEventHandlerAction::BindEntry {
                            event: reference("blueprint.event", event),
                            entry: reference("blueprint.node", path),
                        }
                    } else {
                        crate::author_view::UiEventHandlerAction::Bind(reference(
                            "blueprint.handler",
                            path,
                        ))
                    };
                }
                intent
            });
            if action.kind == UiActionKind::SelectionChanged || menu_selection.is_some() {
                if let Some(intent) = captured.clone().filter(|i| {
                    matches!(
                        i.action,
                        crate::author_view::UiEventHandlerAction::Bind(_)
                            | crate::author_view::UiEventHandlerAction::BindEntry { .. }
                            | crate::author_view::UiEventHandlerAction::Unbind
                    )
                }) && let Err(error) = views.request_event_handler(intent)
                {
                    views.set_error(Some(error));
                }
                return true;
            }
            if !["ui-row-toggle", "ui-row-unbind"]
                .iter()
                .any(|name| self.rows.row(&key).and_then(|row| row.id(name)) == Some(action.source))
            {
                return true;
            }
            if action.kind == UiActionKind::Pressed {
                if let Some(intent) = captured {
                    self.event_leases.insert(action.source, intent);
                }
            } else if action.kind == UiActionKind::Released {
                self.event_leases.remove(&action.source);
            } else if action.kind == UiActionKind::Activated {
                let intent = self.event_leases.remove(&action.source).or(captured);
                if let Some(intent) = intent
                    && let Err(error) = views.request_event_handler(intent)
                {
                    views.set_error(Some(error));
                }
            }
            return true;
        }
        let Some(spec) = views.inspector_field(&key.field) else {
            return true;
        };
        // 向量行：任一分量确认时组合四值（上 右 下 左）一次提交。
        let vector_confirmation;
        let action = if matches!(key.variant.as_str(), "vector-v1" | "vector2-v1") {
            match (action.kind, &action.value) {
                (UiActionKind::EditStarted, _) => {
                    let frozen = self.batch_lease.clone().unwrap_or_else(|| lease(&snapshot));
                    self.ensure_draft_lease(&key, || frozen);
                    return true;
                }
                (UiActionKind::EditCancelled, _) => {
                    self.take_draft_lease(&key);
                    return true;
                }
                (UiActionKind::EditConfirmed, UiActionValue::Number(confirmed)) => {
                    let components = if key.variant == "vector2-v1" { 2 } else { 4 };
                    let mut values = vec![0.0f64; components];
                    for (index, slot) in values.iter_mut().enumerate() {
                        let id = self
                            .rows
                            .row(&key)
                            .and_then(|row| row.id(&format!("ui-row-v{index}")));
                        *slot = if id == Some(action.source) {
                            *confirmed
                        } else {
                            id.and_then(|id| {
                                ui.runtime().scene().with_widget(id, |widget| {
                                    widget
                                        .as_any()
                                        .downcast_ref::<eui::InputNumber>()
                                        .map(|input| input.value())
                                })
                            })
                            .flatten()
                            .unwrap_or(0.0)
                        };
                    }
                    let text = values
                        .iter()
                        .map(|value| {
                            if value.fract() == 0.0 {
                                format!("{}", *value as i64)
                            } else {
                                value.to_string()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    vector_confirmation = UiAction::new(action.source, UiActionKind::Submitted)
                        .with_value(UiActionValue::Text(text));
                    &vector_confirmation
                }
                // 复制/粘贴/重置钮与其它行共用下方统一处理，不得在此吞掉。
                (UiActionKind::Activated, _)
                    if ["ui-row-copy", "ui-row-paste", "ui-row-reset"]
                        .iter()
                        .any(|name| {
                            self.rows.row(&key).and_then(|row| row.id(name)) == Some(action.source)
                        }) =>
                {
                    action
                }
                _ => return true,
            }
        } else {
            action
        };
        let numeric_confirmation;
        let action = if matches!(key.variant.as_str(), "number-v1" | "slider-v1")
            && (self.rows.row(&key).and_then(|row| row.id("ui-row-text")) == Some(action.source)
                || self.rows.row(&key).and_then(|row| row.id("ui-row-slider"))
                    == Some(action.source))
        {
            match (action.kind, &action.value) {
                (UiActionKind::EditStarted, _) => {
                    if let Some(submission) = self.row_submitted_mut(&key) {
                        submission.rejected = None;
                    }
                    set_input_error(ui, action.source, None);
                    let frozen = self.batch_lease.clone().unwrap_or_else(|| lease(&snapshot));
                    self.ensure_draft_lease(&key, || frozen);
                    return true;
                }
                (
                    UiActionKind::ValueChanged
                    | UiActionKind::Incremented
                    | UiActionKind::Decremented,
                    UiActionValue::Number(value),
                ) => {
                    if let Some(submission) = self.row_submitted_mut(&key) {
                        submission.rejected = None;
                    }
                    set_input_error(ui, action.source, None);
                    let frozen = self.batch_lease.clone().unwrap_or_else(|| lease(&snapshot));
                    self.ensure_draft_lease(&key, || frozen.clone());
                    views.preview_inspector_number_field(&frozen, &spec.key, *value);
                    views.invalidate_changed_views(ui.runtime_mut().scene_mut());
                    return true;
                }
                (UiActionKind::EditCancelled, _) => {
                    self.take_draft_lease(&key);
                    views.clear_inspector_number_preview();
                    views.invalidate_changed_views(ui.runtime_mut().scene_mut());
                    return true;
                }
                (UiActionKind::EditConfirmed, UiActionValue::Number(value)) => {
                    numeric_confirmation = UiAction::new(action.source, UiActionKind::Submitted)
                        .with_value(UiActionValue::Text(value.to_string()));
                    &numeric_confirmation
                }
                _ => return true,
            }
        } else {
            action
        };
        let forwarded;
        let action = match self.handle_color_action(action, &key, &spec, &snapshot, views, ui) {
            color::ColorAction::Unhandled => action,
            color::ColorAction::Handled => return true,
            color::ColorAction::Confirm(candidate) => {
                forwarded = candidate;
                &forwarded
            }
        };
        let formula_forwarded;
        let action = match self.handle_formula_action(action, &key, &spec, &snapshot, ui) {
            formula::FormulaAction::Unhandled => action,
            formula::FormulaAction::Handled => return true,
            formula::FormulaAction::Confirm(candidate) => {
                formula_forwarded = candidate;
                &formula_forwarded
            }
        };
        // 字段级复制/粘贴：复制当前值到内部缓冲，粘贴经统一提交通道写回。
        if action.kind == UiActionKind::Activated
            && self.rows.row(&key).and_then(|row| row.id("ui-row-copy")) == Some(action.source)
        {
            if spec.mixed {
                views.set_error(Some(format!("{}：多个值不同，无法复制", spec.label)));
            } else {
                self.field_clipboard = Some((spec.key.clone(), spec.value.clone()));
                self.repaint.extend(self.current.iter().cloned());
            }
            return true;
        }
        if action.kind == UiActionKind::Activated
            && self.rows.row(&key).and_then(|row| row.id("ui-row-paste")) == Some(action.source)
        {
            match self.field_clipboard.clone() {
                Some((_, value)) => {
                    let frozen = self.batch_lease.clone().unwrap_or_else(|| lease(&snapshot));
                    match views.submit_inspector_field(frozen, &spec.key, &value) {
                        Ok(true) => {}
                        Ok(false) => views
                            .set_error(Some(format!("{}：粘贴值未被接受，原值未变", spec.label))),
                        Err(error) => {
                            views.set_error(Some(format!("{}：粘贴失败，{error}", spec.label)))
                        }
                    }
                }
                None => views.set_error(Some("尚未复制任何字段值".into())),
            }
            return true;
        }
        if action.kind == UiActionKind::Activated
            && self.rows.row(&key).and_then(|row| row.id("ui-row-reset")) == Some(action.source)
            && (spec.attribute.is_some() || spec.default_value.is_some())
        {
            let frozen = self.batch_lease.clone().unwrap_or_else(|| lease(&snapshot));
            // attribute 重置删覆盖；其余字段提交默认值，走同一统一通道。
            let reset = if spec.attribute.is_some() {
                views.reset_inspector_attribute(frozen, &spec.key)
            } else {
                views.submit_inspector_field(
                    frozen,
                    &spec.key,
                    spec.default_value.as_deref().unwrap_or_default(),
                )
            };
            match reset {
                Ok(true) => {
                    let text = self.rows.row(&key).and_then(|row| row.id("ui-row-text"));
                    if text.is_some() && ui.runtime().scene().focused_widget() == text {
                        self.cancel_focused_draft(ui, views);
                    }
                    self.remove_row_submitted(&key);
                    self.take_draft_lease(&key);
                }
                Ok(false) => {
                    views.set_error(Some(format!("{}：重置未被接受，原值未变", spec.label)))
                }
                Err(error) => views.set_error(Some(format!("{}：重置失败，{error}", spec.label))),
            }
            return true;
        }
        let value = match (&action.kind, &action.value) {
            (UiActionKind::Submitted, UiActionValue::Text(value))
                if matches!(
                    key.variant.as_str(),
                    "text-v1"
                        | "color-v1"
                        | "formula-v1"
                        | "number-v1"
                        | "slider-v1"
                        | "vector-v1"
                        | "vector2-v1"
                ) =>
            {
                value.clone()
            }
            (UiActionKind::ValueChanged, UiActionValue::Text(_))
                if matches!(key.variant.as_str(), "text-v1" | "color-v1") =>
            {
                if let Some(submission) = self.row_submitted_mut(&key) {
                    submission.rejected = None;
                }
                let frozen = self.batch_lease.clone().unwrap_or_else(|| lease(&snapshot));
                self.ensure_draft_lease(&key, || frozen);
                if let Some(id) = self.rows.row(&key).and_then(|row| row.id("ui-row-text")) {
                    set_input_error(ui, id, None);
                }
                return true;
            }
            (UiActionKind::ValueChanged, UiActionValue::Bool(value))
                if key.variant == "boolean-v1" =>
            {
                value.to_string()
            }
            (
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(value)),
                    ..
                },
            ) if matches!(key.variant.as_str(), "choice-v1" | "icon-v1") => value.clone(),
            (
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(value)),
                    ..
                },
            ) if key.variant == "font-family-v1" => {
                if value == font_catalog::INHERIT_THEME_VALUE {
                    if spec
                        .attribute
                        .as_ref()
                        .is_some_and(|attribute| attribute.resettable)
                    {
                        let frozen = self.batch_lease.clone().unwrap_or_else(|| lease(&snapshot));
                        match views.reset_inspector_attribute(frozen, &spec.key) {
                            Ok(true) => {}
                            Ok(false) => views
                                .set_error(Some(format!("{}：重置未被接受，原值未变", spec.label))),
                            Err(error) => {
                                views.set_error(Some(format!("{}：重置失败，{error}", spec.label)))
                            }
                        }
                    }
                    return true;
                }
                value.clone()
            }
            (UiActionKind::SelectionChanged, UiActionValue::Text(value))
                if matches!(
                    key.variant.as_str(),
                    "alignment-v1" | "anchor-v1" | "segmented-v1"
                ) =>
            {
                value.clone()
            }
            (UiActionKind::SelectionChanged, UiActionValue::Selection { index, .. })
                if key.variant == "segmented-v1" =>
            {
                let Some(option) = choices(&spec).into_iter().nth(*index) else {
                    return true;
                };
                option.value().to_owned()
            }
            (UiActionKind::Activated, _) if key.variant == "toggle-v1" => String::new(),
            _ => return false,
        };
        // 即时提交类控件选回当前值是无操作（如父容器选择器重选当前父级），
        // 不发命令也不报错。
        if action.kind != UiActionKind::Submitted && !spec.mixed && value == spec.value {
            return true;
        }
        if action.kind == UiActionKind::Submitted {
            // 混合文本用空缓冲显示占位；仅聚焦后失焦并非清空作品字段。
            // 真正修改过的空串仍按原租约校验，不丢弃已有的待处理或拒绝状态。
            if key.variant == "text-v1"
                && spec.mixed
                && value.is_empty()
                && !self.has_draft_lease(&key)
                && self.row_submitted(&key).is_none()
            {
                return true;
            }
            if self.batch_submissions.get(&action.source) == Some(&value)
                || self
                    .row_submitted(&key)
                    .and_then(|item| item.pending.as_ref())
                    .is_some_and(|pending| pending.value == value)
            {
                return true;
            }
            self.batch_submissions.insert(action.source, value.clone());
            let touched = self.has_draft_lease(&key);
            let unchanged = if spec.attribute.as_ref().is_some_and(|attribute| {
                !touched
                    && (spec.mixed
                        || attribute.source
                            != crate::inspector_schema::UiInspectorValueSource::Literal
                            && attribute.source
                                != crate::inspector_schema::UiInspectorValueSource::Token)
            }) {
                true
            } else if spec.attribute.as_ref().is_some_and(|attribute| {
                touched
                    && (attribute.source
                        == crate::inspector_schema::UiInspectorValueSource::CssLiteral
                        || attribute.source
                            == crate::inspector_schema::UiInspectorValueSource::CssToken
                        || attribute.source
                            == crate::inspector_schema::UiInspectorValueSource::Default)
            }) {
                false
            } else if spec.key == "widget.text"
                || spec
                    .attribute
                    .as_ref()
                    .is_some_and(|attribute| attribute.literal_text)
            {
                value == spec.value
            } else {
                matches_field_value(&spec, &value) || value.trim() == spec.value.trim()
            };
            if unchanged
                && self
                    .row_submitted(&key)
                    .is_none_or(|item| item.pending.is_none())
            {
                self.take_draft_lease(&key);
                self.remove_row_submitted(&key);
                if matches!(key.variant.as_str(), "number-v1" | "slider-v1") {
                    views.clear_inspector_number_preview();
                    views.invalidate_changed_views(ui.runtime_mut().scene_mut());
                }
                return true;
            }
            if self.submitted_count() >= MAX_SUBMISSION_FIELDS && self.row_submitted(&key).is_none()
            {
                if matches!(key.variant.as_str(), "number-v1" | "slider-v1") {
                    views.clear_inspector_number_preview();
                    views.invalidate_changed_views(ui.runtime_mut().scene_mut());
                }
                if let Some(id) = self.rows.row(&key).and_then(|row| row.id("ui-row-text")) {
                    set_input_error(ui, id, Some("待处理字段数量超过预算；此字段尚未接受"));
                    ui.runtime_mut().scene_mut().request_focus(id);
                }
                return true;
            }
        }
        let frozen = if action.kind == UiActionKind::Submitted {
            self.take_draft_lease(&key)
                .unwrap_or_else(|| self.batch_lease.clone().unwrap_or_else(|| lease(&snapshot)))
        } else {
            lease(&snapshot)
        };
        match views.submit_inspector_field(frozen.clone(), &spec.key, &value) {
            Ok(true) if action.kind == UiActionKind::Submitted => {
                let submission = self.row_submitted_or_default(&key);
                submission.rejected = None;
                submission.pending = Some(PendingField {
                    revision: frozen.revision,
                    value,
                    baseline_error: snapshot.error.clone(),
                    saw_busy: false,
                });
                if let Some(id) = self.rows.row(&key).and_then(|row| row.id("ui-row-text")) {
                    set_input_error(ui, id, None);
                }
            }
            result @ (Ok(false) | Err(_)) if action.kind == UiActionKind::Submitted => {
                if matches!(key.variant.as_str(), "number-v1" | "slider-v1") {
                    views.clear_inspector_number_preview();
                    views.invalidate_changed_views(ui.runtime_mut().scene_mut());
                }
                let error = if snapshot.busy {
                    "项目正在处理前一笔修改；此字段尚未接受，请稍后重新确认".to_owned()
                } else if !snapshot.editable {
                    "当前界面不可编辑；此字段尚未接受".to_owned()
                } else if frozen.revision != snapshot.revision {
                    "编辑基线已变化；此字段尚未接受，请重新确认".to_owned()
                } else if let Err(error) = result {
                    format!("{error}；此字段尚未接受")
                } else if spec.key == "slot.item.margin" {
                    "请输入一个数或左、上、右、下四个逗号分隔的数；原值未变".to_owned()
                } else {
                    "字段格式或目标无效；原值未变，请重新确认".to_owned()
                };
                self.row_submitted_or_default(&key).rejected = Some((value.clone(), error.clone()));
                if let Some(id) = self.rows.row(&key).and_then(|row| row.id("ui-row-text")) {
                    set_input_error(ui, id, Some(&error));
                    ui.runtime_mut().scene_mut().request_focus(id);
                }
            }
            // 即时提交类控件（布尔/Select/对齐/锚点/分段/开关）失败不得静默：
            // 记录 Rejected 回执并上抛宿主错误，值回弹时用户能看到原因。
            Ok(true) => {
                if let Some(submission) = self.row_submitted_mut(&key) {
                    submission.rejected = None;
                }
                self.prune_empty_submitted();
            }
            result @ (Ok(false) | Err(_)) => {
                let error = if snapshot.busy {
                    "项目正在处理前一笔修改；此字段尚未接受，请稍后重试".to_owned()
                } else if !snapshot.editable {
                    "当前界面不可编辑；此字段尚未接受".to_owned()
                } else if frozen.revision != snapshot.revision {
                    "编辑基线已变化；此字段尚未接受，请重试".to_owned()
                } else if let Err(error) = result {
                    format!("{error}；此字段尚未接受")
                } else {
                    "字段格式或目标无效；原值未变".to_owned()
                };
                self.row_submitted_or_default(&key).rejected = Some((value.clone(), error.clone()));
                self.repaint.insert(key.clone());
                views.set_error(Some(format!("{}：{error}", spec.label)));
            }
        }
        true
    }
}

fn set_input_error(ui: &mut DeclarativeUi, id: WidgetId, error: Option<&str>) {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |widget| {
            if let Some(input) = widget.as_any_mut().downcast_mut::<eui::InputNumber>() {
                if let Some(error) = error {
                    input.set_error(error);
                } else {
                    input.clear_error();
                }
            } else if let Some(input) = widget.as_any_mut().downcast_mut::<eui::TextInput>() {
                if let Some(error) = error {
                    input.set_error(error);
                } else {
                    input.clear_error();
                }
            }
        });
}

/// 使用同一个纯 Slot 解析器比较字段投影，统一单位、浮点格式和单值边距展开。
/// 文本字段保持精确比较。
pub(super) fn matches_field_value(spec: &UiInspectorFieldSpec, candidate: &str) -> bool {
    if spec.value == candidate {
        return true;
    }
    if spec.editor == UiInspectorEditorKind::Color {
        return color::equivalent_color_values(&spec.value, candidate);
    }
    if let Some(key) = spec.key.strip_prefix("slot.") {
        use ui_editor::layout_document::{StoredDockRegion, StoredSlot};
        let bases = [
            StoredSlot::from_eui(eui::layout::OverlaySlot::default()),
            StoredSlot::from_eui(eui::layout::AnchorSlot::default()),
            StoredSlot::from_eui(eui::layout::LinearSlot::default()),
            StoredSlot::grid(0, 0),
            StoredSlot::Wrap {
                item: Default::default(),
            },
            StoredSlot::dock(StoredDockRegion::Left),
        ];
        for base in bases {
            if let (Some(actual), Some(requested)) = (
                ui_editor::slot_inspector::parse_slot_field(base, key, &spec.value),
                ui_editor::slot_inspector::parse_slot_field(base, key, candidate),
            ) {
                return actual == requested;
            }
        }
        return false;
    }
    if spec.editor == UiInspectorEditorKind::Number {
        return spec
            .value
            .parse::<f64>()
            .ok()
            .zip(candidate.trim().parse::<f64>().ok())
            .is_some_and(|(actual, requested)| actual.is_finite() && actual == requested);
    }
    if spec.key == "container.cell_size" {
        if spec.value.eq_ignore_ascii_case("auto") && candidate.trim().eq_ignore_ascii_case("auto")
        {
            return true;
        }
        let parse = |value: &str| {
            value
                .split_whitespace()
                .map(str::parse::<f32>)
                .collect::<Result<Vec<_>, _>>()
                .ok()
        };
        return parse(&spec.value)
            .zip(parse(candidate))
            .is_some_and(|(actual, requested)| actual.len() == 2 && actual == requested);
    }
    false
}

pub(super) fn lease(snapshot: &UiInspectorFrame) -> UiInspectorLease {
    UiInspectorLease {
        revision: snapshot.revision,
        selected: snapshot.selected,
        selected_nodes: snapshot.selected_nodes.clone(),
        geometry: snapshot.geometry,
    }
}

pub(super) fn variant(field: &UiInspectorFieldSpec, single_selection: bool) -> &'static str {
    match field.editor {
        UiInspectorEditorKind::Formula => "formula-v1",
        UiInspectorEditorKind::Color => "color-v1",
        UiInspectorEditorKind::Boolean => "boolean-v1",
        UiInspectorEditorKind::Alignment(_) => "alignment-v1",
        UiInspectorEditorKind::AnchorPreset => "anchor-v1",
        UiInspectorEditorKind::Choice
        | UiInspectorEditorKind::DockRegion
        | UiInspectorEditorKind::Unit => "choice-v1",
        UiInspectorEditorKind::FontFamily => "font-family-v1",
        UiInspectorEditorKind::Segmented => "segmented-v1",
        UiInspectorEditorKind::Toggle => "toggle-v1",
        UiInspectorEditorKind::Vector4 => "vector-v1",
        UiInspectorEditorKind::Vector2 => "vector2-v1",
        UiInspectorEditorKind::IconRef => "icon-v1",
        UiInspectorEditorKind::ReadOnly | UiInspectorEditorKind::Heading => "label-v1",
        UiInspectorEditorKind::Number
            if single_selection && field.min.is_some() && field.max.is_some() =>
        {
            "slider-v1"
        }
        UiInspectorEditorKind::Number if single_selection => "number-v1",
        _ => "text-v1",
    }
}

pub(super) fn choices(field: &UiInspectorFieldSpec) -> Vec<eui::SelectOption> {
    if !field.choices.is_empty() {
        return field
            .choices
            .iter()
            .map(|(value, label)| eui::SelectOption::new(value, label))
            .collect();
    }
    if let Some(attribute) = &field.attribute {
        return attribute
            .choices
            .iter()
            .map(|(value, label)| eui::SelectOption::new(value, label))
            .collect();
    }
    let values: &[&str] = match field.editor {
        UiInspectorEditorKind::DockRegion => &["Top", "Bottom", "Left", "Right", "Center"],
        UiInspectorEditorKind::Unit => &["px", "%", "Auto"],
        _ => &[],
    };
    values
        .iter()
        .map(|value| eui::SelectOption::new(*value, *value))
        .collect()
}
