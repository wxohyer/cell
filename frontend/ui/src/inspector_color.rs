//! Presentation-only color candidates. Author acceptance stays in Inspector's
//! existing revision-bound submission path; picker drag completion is never commit.
use super::*;
use editor_ui_shared::color_editor::{ColorEditController, ColorEditorControls, ColorSourceFormat};
use math::{Color32, Vec2};

pub(super) struct ColorDraft {
    key: FieldRowKey<Target>,
    lease: UiInspectorLease,
    editor: ColorEditController,
    palette_baseline: Option<ColorEditController>,
    dispatching: bool,
    close_requested: bool,
}
impl std::ops::Deref for ColorDraft {
    type Target = ColorEditController;
    fn deref(&self) -> &Self::Target {
        &self.editor
    }
}
impl std::ops::DerefMut for ColorDraft {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.editor
    }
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
    // Tokens retain their exact author source; literals compare RGBA bytes.
    if a.trim() == b.trim() {
        return true;
    }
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

    fn color_set_text(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &FieldRowKey<Target>,
        name: &str,
        value: &str,
    ) {
        if let Some(id) = self.color_id(key, name) {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(input) = widget.as_any_mut().downcast_mut::<eui::TextInput>() {
                        input.set_text_silent(value);
                        input.clear_error();
                    } else if let Some(label) = widget.as_any_mut().downcast_mut::<eui::Label>() {
                        label.set_text(value);
                    }
                });
        }
    }

    fn color_controls(
        &mut self,
        ui: &mut DeclarativeUi,
        draft: &ColorDraft,
        except: Option<WidgetId>,
    ) {
        let controls = ColorEditorControls {
            palette: self.color_id(&draft.key, "ui-color-palette"),
            source: self.color_id(&draft.key, "ui-color-hex"),
            channels: ["ui-color-r", "ui-color-g", "ui-color-b", "ui-color-a"]
                .map(|name| self.color_id(&draft.key, name)),
            error: self.color_id(&draft.key, "ui-color-error"),
        };
        controls.sync(ui, &draft.editor, except);
    }

    pub(super) fn sync_color_row(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &FieldRowKey<Target>,
        spec: &UiInspectorFieldSpec,
        editable: bool,
    ) {
        if let Some(id) = self.color_id(key, "ui-row-color") {
            let mut style = eui::ColorPickerStyle::from_theme(&ui.theme());
            style.trigger_size = Vec2::splat(24.0);
            style.swatch_size = 16.0;
            style.trigger_padding = Vec2::splat(4.0);
            let value = literal_color(&spec.value, &ui.theme());
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let picker = widget
                        .as_any_mut()
                        .downcast_mut::<eui::ColorPicker>()
                        .unwrap();
                    *picker.style_mut() = style;
                    picker.set_value(value);
                    picker.set_enabled(editable);
                    picker.set_open(false);
                });
        }
        // Configure the hidden palette before the modal is opened, so its first
        // preferred-size/layout pass already reserves the complete inline panel.
        if let Some(id) = self.color_id(key, "ui-color-palette") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::ColorPicker>()
                        .unwrap()
                        .set_inline_palette(true);
                });
        }
    }

    pub(super) fn color_has_unconfirmed_draft(&self) -> bool {
        self.color_draft
            .as_ref()
            .is_some_and(|draft| draft.modified && !draft.dispatching)
    }

    pub(super) fn cancel_color_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        let Some(draft) = self.color_draft.take() else {
            return false;
        };
        if let Some(id) = self.color_id(&draft.key, "ui-color-modal") {
            ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Modal>()
                    .unwrap()
                    .set_visible(false);
            });
        }
        self.draft_leases.remove(&draft.key);
        if let Some(submission) = self.submitted.get_mut(&draft.key) {
            submission.rejected = None;
        }
        self.submitted
            .retain(|_, submission| submission.pending.is_some() || submission.rejected.is_some());
        // A dispatched command remains in `submitted` and is consumed normally.
        true
    }

    pub(super) fn sync_color_draft(&mut self, ui: &mut DeclarativeUi, views: &UiAuthorViews) {
        let Some(mut draft) = self.color_draft.take() else {
            return;
        };
        let snapshot = views.inspector_snapshot();
        let invalid = !self.current.contains(&draft.key)
            || snapshot.as_ref().is_none_or(|snapshot| {
                !snapshot.editable && !snapshot.busy || draft.lease.revision != snapshot.revision
            });
        if draft.close_requested || invalid {
            self.color_draft = Some(draft);
            self.cancel_color_draft(ui);
            return;
        }
        if draft.dispatching {
            if let Some((_, error)) = self
                .submitted
                .get(&draft.key)
                .and_then(|submission| submission.rejected.as_ref())
            {
                draft.error = Some(error.clone());
                draft.dispatching = false;
            } else if self
                .submitted
                .get(&draft.key)
                .is_none_or(|submission| submission.pending.is_none())
            {
                self.color_draft = Some(draft);
                self.cancel_color_draft(ui);
                return;
            }
        }
        self.color_set_text(
            ui,
            &draft.key,
            "ui-color-error",
            draft.error.as_deref().unwrap_or(if draft.dispatching {
                "正在确认颜色…"
            } else {
                ""
            }),
        );
        if let Some(id) = self.color_id(&draft.key, "ui-color-confirm") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Button>()
                        .unwrap()
                        .set_enabled(!draft.dispatching);
                });
        }
        self.color_draft = Some(draft);
    }

    pub(super) fn finish_color_dispatch(
        &mut self,
        source: WidgetId,
        result: &UiInspectorDispatchResult,
    ) {
        let Some(key) = self.rows.owner_for_widget(source) else {
            return;
        };
        let Some(draft) = self.color_draft.as_mut().filter(|draft| &draft.key == key) else {
            return;
        };
        match result {
            UiInspectorDispatchResult::Completed => draft.close_requested = true,
            UiInspectorDispatchResult::Pending => draft.dispatching = true,
            UiInspectorDispatchResult::Rejected(error) => {
                draft.dispatching = false;
                draft.error = Some(format!("{error}；原颜色未变，请重新确认"));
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
        let swatch = self.color_id(key, "ui-row-color");
        if swatch == Some(action.source) {
            if matches!(action.kind, UiActionKind::Opened | UiActionKind::Activated)
                && snapshot.editable
            {
                self.cancel_color_draft(ui);
                let draft = ColorDraft {
                    key: key.clone(),
                    lease: self.batch_lease.clone().unwrap_or_else(|| lease(snapshot)),
                    editor: ColorEditController::new(
                        &spec.value,
                        ColorSourceFormat::Css,
                        &ui.theme(),
                    ),
                    palette_baseline: None,
                    dispatching: false,
                    close_requested: false,
                };
                self.draft_leases.insert(
                    key.clone(),
                    self.batch_lease.clone().unwrap_or_else(|| lease(snapshot)),
                );
                if let Some(id) = swatch {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::ColorPicker>()
                                .unwrap()
                                .set_open(false)
                        });
                }
                self.color_set_text(ui, key, "ui-color-title", &format!("选择{}", spec.label));
                self.color_controls(ui, &draft, None);
                if let Some(id) = self.color_id(key, "ui-color-modal") {
                    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Modal>()
                            .unwrap()
                            .set_visible(true)
                    });
                }
                self.color_draft = Some(draft);
            }
            return ColorAction::Handled;
        }
        if self
            .color_draft
            .as_ref()
            .is_none_or(|draft| &draft.key != key)
        {
            return ColorAction::Unhandled;
        }
        let Some(mut draft) = self.color_draft.take() else {
            return ColorAction::Unhandled;
        };
        let modal = self.color_id(key, "ui-color-modal");
        let cancel = self.color_id(key, "ui-color-cancel");
        if (modal == Some(action.source) && action.kind == UiActionKind::Dismissed)
            || (cancel == Some(action.source) && action.kind == UiActionKind::Activated)
        {
            self.color_draft = Some(draft);
            self.cancel_color_draft(ui);
            return ColorAction::Handled;
        }
        let confirm = self.color_id(key, "ui-color-confirm");
        if confirm == Some(action.source) && action.kind == UiActionKind::Activated {
            if draft.dispatching {
                self.color_draft = Some(draft);
                return ColorAction::Handled;
            }
            if !draft.modified || (draft.candidate == draft.baseline && draft.error.is_none()) {
                self.color_draft = Some(draft);
                self.cancel_color_draft(ui);
                return ColorAction::Handled;
            }
            if !draft.valid {
                self.color_set_text(ui, key, "ui-color-error", draft.error.as_deref().unwrap());
                self.color_draft = Some(draft);
                return ColorAction::Handled;
            }
            self.draft_leases.insert(key.clone(), draft.lease.clone());
            draft.error = None;
            let forwarded = UiAction::new(action.source, UiActionKind::Submitted)
                .with_value(UiActionValue::Text(draft.candidate.clone()));
            draft.dispatching = true;
            self.color_draft = Some(draft);
            return ColorAction::Confirm(forwarded);
        }
        let palette = self.color_id(key, "ui-color-palette");
        let input = self.color_id(key, "ui-color-hex");
        let numeric = ["ui-color-r", "ui-color-g", "ui-color-b", "ui-color-a"]
            .map(|name| self.color_id(key, name));
        let none = self.color_id(key, "ui-color-none");
        let mut changed = false;
        let mut restored_palette = false;
        if !draft.dispatching && palette == Some(action.source) {
            match (&action.kind, &action.value) {
                (UiActionKind::EditStarted, _) => {
                    draft.palette_baseline = Some(draft.editor.clone());
                }
                (UiActionKind::ValueChanged, UiActionValue::Color { rgba, .. }) => {
                    draft.editor.set_palette(*rgba);
                    changed = true;
                }
                (UiActionKind::EditCancelled, _) => {
                    if let Some(baseline) = draft.palette_baseline.take() {
                        // A token or precise source remains exact after cancelling its preview.
                        draft.editor = baseline;
                        changed = true;
                        restored_palette = true;
                    }
                }
                (UiActionKind::EditConfirmed, _) => draft.palette_baseline = None,
                _ => {}
            }
            // Completed marks the release of one slider drag, never author commit.
        } else if !draft.dispatching
            && input == Some(action.source)
            && matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::Submitted
            )
        {
            if let UiActionValue::Text(value) = &action.value {
                draft.editor.set_source(value, &ui.theme());
                changed = true;
            }
        } else if !draft.dispatching
            && numeric.contains(&Some(action.source))
            && matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::Submitted
            )
        {
            let mut values = [String::new(), String::new(), String::new(), String::new()];
            for (index, id) in numeric.into_iter().enumerate() {
                values[index] = id
                    .and_then(|id| {
                        ui.runtime().scene().with_widget(id, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<eui::TextInput>()
                                .unwrap()
                                .text()
                                .to_owned()
                        })
                    })
                    .unwrap_or_default();
            }
            if let UiActionValue::Text(value) = &action.value
                && let Some(index) = numeric.iter().position(|id| *id == Some(action.source))
            {
                values[index] = value.clone();
            }
            draft
                .editor
                .set_numeric(values.each_ref().map(String::as_str));
            changed = true;
        } else if !draft.dispatching
            && none == Some(action.source)
            && action.kind == UiActionKind::Activated
        {
            draft.editor.set_none();
            changed = true;
        } else if Some(action.source) != palette
            && Some(action.source) != input
            && !numeric.contains(&Some(action.source))
            && Some(action.source) != none
            && Some(action.source) != confirm
            && Some(action.source) != cancel
            && Some(action.source) != modal
        {
            self.color_draft = Some(draft);
            return ColorAction::Unhandled;
        }
        if changed {
            if !restored_palette {
                draft.modified = true;
            }
            // Invalid text remains in its source until repaired; it cannot confirm.
            if draft.error.is_none() {
                self.color_controls(ui, &draft, Some(action.source));
            } else {
                self.color_set_text(ui, key, "ui-color-error", draft.error.as_deref().unwrap());
            }
        }
        self.color_draft = Some(draft);
        let _ = views;
        ColorAction::Handled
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
