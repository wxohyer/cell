//! UI 颜色属性直接复用 EUI 的组合触发器与锚定弹层。
//! 原生控件只管理颜色候选；确认动作仍进入属性面板的版本绑定命令路径。
use super::*;
use editor_ui_shared::color_editor::{ColorEditController, ColorSourceFormat};
use math::{Color32, Vec2};

/// 一次原生颜色交互的精确来源与版本；候选不写作者，已发送请求由原回执路径消费。
pub(super) struct ColorDraft {
    key: FieldRowKey<Target>,
    lease: UiInspectorLease,
    picker: WidgetId,
    editor: ColorEditController,
    dispatching: bool,
}

pub(super) enum ColorAction {
    Unhandled,
    Handled,
    Confirm(UiAction),
}

fn literal_color(value: &str, theme: &eui::Theme) -> Option<Color32> {
    editor_ui_shared::color_editor::css_color(value, theme)
}

pub(super) fn equivalent_color_values(a: &str, b: &str) -> bool {
    if a.trim() == b.trim() {
        return true;
    }
    // token 保留作者来源，不把颜色相同解释为来源相同。
    if a.trim().starts_with("token(") || b.trim().starts_with("token(") {
        return false;
    }
    literal_color(a, &eui::Theme::default())
        .zip(literal_color(b, &eui::Theme::default()))
        .is_some_and(|(a, b)| a == b)
}

#[cfg(test)]
fn numeric_rgba(values: [&str; 4]) -> Result<[u8; 4], String> {
    editor_ui_shared::color_editor::parse_channels(values, ColorSourceFormat::Css)
        .map(|rgba| editor_ui_shared::color_editor::normalized_to_color32(rgba).to_rgba())
}

impl UiInspectorRows {
    fn color_id(&mut self, key: &FieldRowKey<Target>, name: &str) -> Option<WidgetId> {
        self.rows.row(key)?.id(name)
    }

    fn color_source_visible(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &FieldRowKey<Target>,
        visible: bool,
    ) {
        if let Some(id) = self.color_id(key, "ui-color-source-editor") {
            let state = if visible {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Collapsed
            };
            if ui
                .runtime()
                .scene()
                .with_widget(id, |widget| widget.visibility())
                != Some(state)
            {
                self.presentation = None;
                ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(state);
                });
            }
        }
    }

    /// 只恢复可丢弃的控件候选；不撤销或补发任何项目请求。
    fn restore_color_picker(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &FieldRowKey<Target>,
        close: bool,
    ) {
        self.presentation = None;
        let value = self
            .projected_values
            .get(key)
            .and_then(|source| literal_color(source, &ui.theme()));
        if let Some(id) = self.color_id(key, "ui-row-color") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let picker = widget
                        .as_any_mut()
                        .downcast_mut::<eui::ColorPicker>()
                        .unwrap();
                    let _ = picker.cancel_edit();
                    picker.set_value(value);
                    picker.retire_edit_candidate();
                    if close {
                        picker.set_open(false);
                    }
                });
        }
    }

    pub(super) fn sync_color_row(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &FieldRowKey<Target>,
        spec: &UiInspectorFieldSpec,
        editable: bool,
    ) {
        let active = self.color_draft.as_ref().filter(|draft| draft.key == *key);
        let pending = active.is_some_and(|draft| draft.dispatching);
        let preserve_candidate = active.is_some();
        let source = active
            .map(|draft| draft.editor.candidate.as_str())
            .unwrap_or(&spec.value);
        let value = if spec.mixed && active.is_none() {
            None
        } else {
            literal_color(source, &ui.theme())
        };
        if let Some(id) = self.color_id(key, "ui-row-color") {
            let mut style = eui::ColorPickerStyle::from_theme(&ui.theme());
            style.trigger_size.y = 24.0;
            style.swatch_size = 16.0;
            style.trigger_padding = Vec2::splat(4.0);
            style.trigger_gap = 5.0;
            style.font_size = 12.0;
            style.popup_width = 288.0;
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let picker = widget
                        .as_any_mut()
                        .downcast_mut::<eui::ColorPicker>()
                        .unwrap();
                    if picker.style() != &style {
                        *picker.style_mut() = style;
                    }
                    // 活动交互保留原生 HSVA/文本候选；同值投影不会退役拖动。
                    if !preserve_candidate {
                        picker.set_value(value);
                    }
                    picker.set_enabled(editable || pending);
                });
        }
        if let Some(id) = self.color_id(key, "ui-color-source-toggle") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Button>()
                        .unwrap()
                        .set_enabled(editable);
                });
        }
    }

    /// 稳定拒绝只保留候选与诊断，可复用现有完整展示键；活动交互和请求仍须逐帧消费。
    pub(super) fn color_can_reuse_presentation(&self, scene: &eui::UiScene) -> bool {
        self.color_draft
            .as_ref()
            .is_none_or(|draft| !draft.dispatching && draft.editor.error.is_some())
            && !self.color_has_unconfirmed_native_edit(scene)
    }

    pub(super) fn color_has_unconfirmed_draft(&self) -> bool {
        self.color_draft
            .as_ref()
            .is_some_and(|draft| draft.editor.modified && !draft.dispatching)
    }

    pub(super) fn color_has_unconfirmed_native_edit(&self, scene: &eui::UiScene) -> bool {
        self.color_draft.as_ref().is_some_and(|draft| {
            !draft.dispatching
                && scene
                    .with_widget(draft.picker, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<eui::ColorPicker>()
                            .is_some_and(eui::ColorPicker::has_unconfirmed_edit)
                    })
                    .unwrap_or(false)
        })
    }

    pub(super) fn cancel_color_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        self.presentation = None;
        let draft = self.color_draft.take();
        let mut handled = draft.is_some();
        for key in self
            .current
            .clone()
            .into_iter()
            .filter(|key| key.variant == "color-v1")
        {
            let open = self.color_id(&key, "ui-row-color").is_some_and(|id| {
                ui.runtime()
                    .scene()
                    .with_widget(id, |widget| {
                        let picker = widget.as_any().downcast_ref::<eui::ColorPicker>().unwrap();
                        picker.is_popup_visible() || picker.has_unconfirmed_edit()
                    })
                    .unwrap_or(false)
            });
            if open || draft.as_ref().is_some_and(|draft| draft.key == key) {
                self.restore_color_picker(ui, &key, true);
                handled = true;
            }
        }
        if let Some(draft) = draft {
            self.draft_leases.remove(&draft.key);
        }
        // Pending/Rejected 属于原字段回执，不因关闭弹层而丢失。
        handled
    }

    pub(super) fn sync_color_draft(&mut self, ui: &mut DeclarativeUi, views: &UiAuthorViews) {
        let Some(draft) = self.color_draft.take() else {
            return;
        };
        let snapshot = views.inspector_snapshot();
        let current = self.current.contains(&draft.key);
        let invalid = !current
            || snapshot
                .as_ref()
                .is_none_or(|snapshot| !snapshot.editable && !snapshot.busy);
        if invalid {
            self.restore_color_picker(ui, &draft.key, true);
            self.draft_leases.remove(&draft.key);
            return;
        }
        let snapshot = snapshot.unwrap();
        if snapshot.revision != draft.lease.revision {
            // 接受后的新版本成为下一次明确手势的基线；不关闭同目标的原生弹层。
            // 外部修改也会退休当前候选，但绝不按新版本重发旧请求。
            self.restore_color_picker(ui, &draft.key, false);
            self.draft_leases.remove(&draft.key);
            return;
        }
        let mut draft = draft;
        if draft.dispatching
            && self
                .submitted
                .get(&draft.key)
                .is_none_or(|field| field.pending.is_none())
        {
            if let Some((_, error)) = self
                .submitted
                .get(&draft.key)
                .and_then(|field| field.rejected.as_ref())
            {
                draft.editor.error = Some(error.clone());
                draft.dispatching = false;
            } else {
                return;
            }
        }
        if let Some((_, error)) = self
            .submitted
            .get(&draft.key)
            .and_then(|field| field.rejected.as_ref())
        {
            draft.editor.error = Some(error.clone());
        }
        self.color_draft = Some(draft);
    }

    /// 拒绝反馈属于字段回执，不依赖弹层或局部 Draft 是否仍在。
    pub(super) fn sync_color_feedback(&mut self, ui: &mut DeclarativeUi) {
        for key in self
            .current
            .clone()
            .into_iter()
            .filter(|key| key.variant == "color-v1")
        {
            let Some((value, error)) = self
                .submitted
                .get(&key)
                .and_then(|field| field.rejected.clone())
            else {
                continue;
            };
            self.color_source_visible(ui, &key, true);
            if let Some(id) = self.color_id(&key, "ui-row-text") {
                let differs = ui
                    .runtime()
                    .scene()
                    .with_widget(id, |widget| {
                        let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                        (!input.is_focused() && input.text() != value)
                            || input.error() != Some(error.as_str())
                    })
                    .unwrap_or(false);
                if differs {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            let input = widget
                                .as_any_mut()
                                .downcast_mut::<eui::TextInput>()
                                .unwrap();
                            if !input.is_focused() {
                                input.set_text_silent(value);
                            }
                            input.set_error(error);
                        });
                }
            }
        }
    }

    pub(super) fn finish_color_dispatch(
        &mut self,
        source: WidgetId,
        result: &UiInspectorDispatchResult,
    ) {
        let Some(key) = self.rows.owner_for_widget(source) else {
            return;
        };
        let Some(draft) = self.color_draft.as_mut().filter(|draft| draft.key == *key) else {
            return;
        };
        match result {
            UiInspectorDispatchResult::Completed | UiInspectorDispatchResult::Pending => {
                draft.dispatching = true
            }
            UiInspectorDispatchResult::Rejected(error) => {
                draft.dispatching = false;
                draft.editor.error = Some(format!("{error}；原颜色未变，请重新确认"));
            }
        }
    }

    pub(super) fn handle_color_action(
        &mut self,
        action: &UiAction,
        key: &FieldRowKey<Target>,
        spec: &UiInspectorFieldSpec,
        snapshot: &crate::author_view::UiInspectorSnapshot,
        views: &UiAuthorViews,
        ui: &mut DeclarativeUi,
    ) -> ColorAction {
        if key.variant != "color-v1" {
            return ColorAction::Unhandled;
        }
        if self.color_id(key, "ui-color-source-toggle") == Some(action.source) {
            if action.kind == UiActionKind::Activated && snapshot.editable {
                self.cancel_color_draft(ui);
                let source = self.color_id(key, "ui-row-text");
                let closing = self
                    .color_id(key, "ui-color-source-editor")
                    .is_some_and(|id| {
                        ui.runtime()
                            .scene()
                            .with_widget(id, |widget| {
                                widget.visibility() == eui::WidgetVisibility::Visible
                            })
                            .unwrap_or(false)
                    });
                if closing {
                    self.cancel_focused_draft_for_transition(ui, views);
                }
                self.color_source_visible(ui, key, !closing);
                if !closing && let Some(source) = source {
                    ui.runtime_mut().scene_mut().request_focus(source);
                }
            }
            return ColorAction::Handled;
        }
        if self.color_id(key, "ui-row-color") != Some(action.source) {
            if self.color_id(key, "ui-row-text") == Some(action.source)
                && matches!(
                    action.kind,
                    UiActionKind::ValueChanged | UiActionKind::Submitted
                )
                && self
                    .color_draft
                    .as_ref()
                    .is_some_and(|draft| draft.key == *key && !draft.dispatching)
            {
                // 源码编辑是新的明确输入；旧颜色拒绝候选不覆盖其缓冲或租约。
                self.color_draft = None;
                self.draft_leases.remove(key);
            }
            return ColorAction::Unhandled;
        }
        match action.kind {
            UiActionKind::Opened | UiActionKind::Activated | UiActionKind::SelectionChanged => {
                return ColorAction::Handled;
            }
            UiActionKind::Closed | UiActionKind::EditCancelled => {
                if self
                    .color_draft
                    .as_ref()
                    .is_some_and(|draft| draft.key == *key)
                {
                    let draft = self.color_draft.take().unwrap();
                    self.draft_leases.remove(key);
                    if !draft.dispatching {
                        self.restore_color_picker(ui, key, action.kind == UiActionKind::Closed);
                    }
                }
                return ColorAction::Handled;
            }
            UiActionKind::EditStarted => {
                if self
                    .color_draft
                    .as_ref()
                    .is_some_and(|draft| draft.dispatching)
                    || !snapshot.editable
                {
                    return ColorAction::Handled;
                }
                if let Some(old) = self.color_draft.take()
                    && old.key != *key
                {
                    self.restore_color_picker(ui, &old.key, true);
                    self.draft_leases.remove(&old.key);
                }
                let frozen = self.batch_lease.clone().unwrap_or_else(|| lease(snapshot));
                self.draft_leases.insert(key.clone(), frozen.clone());
                self.color_draft = Some(ColorDraft {
                    key: key.clone(),
                    lease: frozen,
                    picker: action.source,
                    editor: ColorEditController::new(
                        &spec.value,
                        ColorSourceFormat::Css,
                        &ui.theme(),
                    ),
                    dispatching: false,
                });
                return ColorAction::Handled;
            }
            UiActionKind::ValueChanged | UiActionKind::Cleared | UiActionKind::EditConfirmed => {}
            _ => return ColorAction::Handled,
        }
        // 清空是原生控件的独立明确动作；多选混合值的控件本来就是空值，
        // 此时也必须能表达“全部设为 none”，而不是等待不会产生的值差异。
        if action.kind == UiActionKind::Cleared && self.color_draft.is_none() && snapshot.editable {
            let frozen = self.batch_lease.clone().unwrap_or_else(|| lease(snapshot));
            self.draft_leases.insert(key.clone(), frozen.clone());
            self.color_draft = Some(ColorDraft {
                key: key.clone(),
                lease: frozen,
                picker: action.source,
                editor: ColorEditController::new(&spec.value, ColorSourceFormat::Css, &ui.theme()),
                dispatching: false,
            });
        }
        let Some(mut draft) = self.color_draft.take() else {
            return ColorAction::Handled;
        };
        if draft.key != *key || draft.dispatching {
            self.color_draft = Some(draft);
            return ColorAction::Handled;
        }
        match (&action.kind, &action.value) {
            (UiActionKind::ValueChanged, UiActionValue::Color { rgba, .. }) => {
                draft.editor.set_palette(*rgba)
            }
            (UiActionKind::Cleared, _) => draft.editor.set_none(),
            (UiActionKind::ValueChanged, UiActionValue::Text(value)) if value.is_empty() => {
                draft.editor.set_none()
            }
            _ => {}
        }
        if action.kind == UiActionKind::EditConfirmed
            && let UiActionValue::Color { rgba, .. } = &action.value
            && (draft.editor.modified
                || literal_color(&spec.value, &ui.theme())
                    .is_some_and(|color| color.to_rgba() != *rgba))
        {
            // 重试同一候选也要求新的明确确认；未改动的 token/主题值不转成字面值。
            draft.editor.set_palette(*rgba);
        }
        if !matches!(
            action.kind,
            UiActionKind::EditConfirmed | UiActionKind::Cleared
        ) {
            self.color_draft = Some(draft);
            return ColorAction::Handled;
        }
        if !draft.editor.modified || !draft.editor.valid {
            self.draft_leases.remove(key);
            return ColorAction::Handled;
        }
        self.draft_leases.insert(key.clone(), draft.lease.clone());
        let forwarded = UiAction::new(action.source, UiActionKind::Submitted)
            .with_value(UiActionValue::Text(draft.editor.candidate.clone()));
        draft.dispatching = true;
        self.color_draft = Some(draft);
        ColorAction::Confirm(forwarded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspector_color_numeric_alpha_and_invalid_values() {
        assert_eq!(
            numeric_rgba(["17", "24", "39", "0.5"]).unwrap(),
            [17, 24, 39, 128]
        );
        assert_eq!(numeric_rgba(["0", "255", "0", "0"]).unwrap()[3], 0);
        assert_eq!(numeric_rgba(["0", "255", "0", "1"]).unwrap()[3], 255);
        for invalid in [
            ["256", "0", "0", "1"],
            ["0", "0", "0", "NaN"],
            ["0", "0", "0", "-0.1"],
            ["0.5", "0", "0", "1"],
        ] {
            assert!(numeric_rgba(invalid).is_err());
        }
    }

    #[test]
    fn inspector_color_literal_matching_keeps_token_sources() {
        assert!(equivalent_color_values("#11182780", "#11182780"));
        assert!(equivalent_color_values("#AaBbCc", "#aabbccFF"));
        assert!(!equivalent_color_values("token(color.accent)", "#1677FF"));
        assert!(literal_color("#abc", &eui::Theme::dark()).is_none());
        assert_eq!(
            literal_color("none", &eui::Theme::dark())
                .unwrap()
                .to_rgba()[3],
            0
        );
    }
}
