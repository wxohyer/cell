//! Blueprint adapts the shared color candidate to its original graph/revision lease.
use super::*;
use editor_ui_shared::color_editor::{ColorEditController, ColorEditorControls, ColorSourceFormat};

pub(super) struct ColorDraft {
    key: FieldRowKey<Target>,
    context: BlueprintEditContext,
    node: blueprint_editor::NodeId,
    editor: ColorEditController,
    palette_baseline: Option<ColorEditController>,
    dispatching: bool,
}
impl BlueprintInspectorRows {
    fn color_id(&mut self, key: &FieldRowKey<Target>, name: &str) -> Option<WidgetId> {
        self.rows.row(key)?.id(name)
    }
    fn color_controls(&mut self, key: &FieldRowKey<Target>) -> ColorEditorControls {
        ColorEditorControls {
            palette: self.color_id(key, "blueprint-color-palette"),
            source: self.color_id(key, "blueprint-color-source"),
            channels: [
                "blueprint-color-r",
                "blueprint-color-g",
                "blueprint-color-b",
                "blueprint-color-a",
            ]
            .map(|name| self.color_id(key, name)),
            error: self.color_id(key, "blueprint-color-error"),
        }
    }
    pub(super) fn sync_color_row(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &FieldRowKey<Target>,
        value: &str,
        editable: bool,
    ) {
        let editor =
            ColorEditController::new(value, ColorSourceFormat::NormalizedRgba, &ui.theme());
        if let Some(id) = self.color_id(key, "blueprint-row-color") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let picker = widget
                        .as_any_mut()
                        .downcast_mut::<eui::ColorPicker>()
                        .unwrap();
                    picker.style_mut().trigger_size = math::Vec2::splat(26.);
                    picker.style_mut().swatch_size = 18.;
                    picker.set_color(editor.color32());
                    picker.set_enabled(editable);
                    picker.set_open(false);
                });
        }
        if let Some(id) = self.color_id(key, "blueprint-color-palette") {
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
            .is_some_and(|draft| draft.editor.modified && !draft.dispatching)
    }
    pub(super) fn cancel_color_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        let Some(draft) = self.color_draft.take() else {
            return false;
        };
        if let Some(id) = self.color_id(&draft.key, "blueprint-color-modal") {
            ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Modal>()
                    .unwrap()
                    .set_visible(false);
            });
        }
        // Already submitted commands remain in BlueprintViews and ProjectSession.
        true
    }
    pub(super) fn sync_color_draft(&mut self, ui: &mut DeclarativeUi, views: &BlueprintViews) {
        let Some(mut draft) = self.color_draft.take() else {
            return;
        };
        let snapshot = views.inspector_snapshot();
        let current = snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.context == draft.context && snapshot.node == draft.node
        }) && self.current.contains(&draft.key);
        if !current {
            self.color_draft = Some(draft);
            self.cancel_color_draft(ui);
            return;
        }
        let snapshot = snapshot.unwrap();
        if draft.dispatching && snapshot.pending.is_none() && snapshot.editable {
            // Same author revision plus a terminally retired pending field means rejection.
            // Never retry automatically or silently substitute a newer revision.
            draft.dispatching = false;
            draft.editor.error = Some("颜色确认未成功，原值未变；请重新确认".into());
        }
        self.color_controls(&draft.key)
            .sync(ui, &draft.editor, None);
        if let Some(id) = self.color_id(&draft.key, "blueprint-color-confirm") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Button>()
                        .unwrap()
                        .set_enabled(!draft.dispatching && snapshot.editable);
                });
        }
        self.color_draft = Some(draft);
    }
    pub(super) fn handle_color_action(
        &mut self,
        action: &UiAction,
        key: &FieldRowKey<Target>,
        spec: &blueprint_editor::inspector_schema::FieldSpec,
        snapshot: &crate::blueprint_surface::BlueprintInspectorSnapshot,
        views: &BlueprintViews,
        ui: &mut DeclarativeUi,
    ) -> Option<bool> {
        if key.variant != "color-v1" {
            return None;
        }
        if self.color_id(key, "blueprint-row-color") == Some(action.source) {
            if matches!(action.kind, UiActionKind::Opened | UiActionKind::Activated)
                && snapshot.editable
            {
                if self.library_value_has_unconfirmed_draft(ui.runtime().scene()) {
                    return Some(true);
                }
                self.cancel_library_value_draft(ui);
                self.cancel_color_draft(ui);
                let draft = ColorDraft {
                    key: key.clone(),
                    context: snapshot.context,
                    node: snapshot.node,
                    editor: ColorEditController::new(
                        &spec.value,
                        ColorSourceFormat::NormalizedRgba,
                        &ui.theme(),
                    ),
                    palette_baseline: None,
                    dispatching: false,
                };
                self.color_controls(key).sync(ui, &draft.editor, None);
                if let Some(id) = self.color_id(key, "blueprint-row-color") {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::ColorPicker>()
                                .unwrap()
                                .set_open(false);
                        });
                }
                if let Some(id) = self.color_id(key, "blueprint-color-modal") {
                    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Modal>()
                            .unwrap()
                            .set_visible(true);
                    });
                }
                self.color_draft = Some(draft);
            }
            return Some(true);
        }
        let mut draft = self.color_draft.take()?;
        if draft.key != *key {
            self.color_draft = Some(draft);
            return None;
        }
        let controls = self.color_controls(key);
        let modal = self.color_id(key, "blueprint-color-modal");
        let cancel = self.color_id(key, "blueprint-color-cancel");
        let confirm = self.color_id(key, "blueprint-color-confirm");
        let none = self.color_id(key, "blueprint-color-none");
        if (modal == Some(action.source) && action.kind == UiActionKind::Dismissed)
            || (cancel == Some(action.source) && action.kind == UiActionKind::Activated)
        {
            self.color_draft = Some(draft);
            self.cancel_color_draft(ui);
            return Some(true);
        }
        if confirm == Some(action.source) && action.kind == UiActionKind::Activated {
            if !draft.dispatching {
                let unchanged = draft.editor.valid
                    && editor_ui_shared::color_editor::parse_normalized_rgba(
                        &draft.editor.baseline,
                    )
                    .is_ok_and(|baseline| baseline == draft.editor.rgba);
                if !draft.editor.modified || unchanged {
                    self.color_draft = Some(draft);
                    self.cancel_color_draft(ui);
                    return Some(true);
                }
                if draft.editor.valid {
                    match views.submit_inspector_field(
                        draft.context,
                        draft.node,
                        Field::Value,
                        draft.editor.candidate.clone(),
                    ) {
                        Ok(true) => {
                            draft.dispatching = true;
                            self.submitted = Some(key.clone());
                        }
                        Ok(false) => {
                            draft.editor.error = Some("编辑基线已变化，请重新选择颜色".into())
                        }
                        Err(error) => draft.editor.error = Some(error),
                    }
                }
            }
        } else if controls.palette == Some(action.source) {
            if !draft.dispatching {
                match (&action.kind, &action.value) {
                    (UiActionKind::EditStarted, _) => {
                        draft.palette_baseline = Some(draft.editor.clone());
                    }
                    (UiActionKind::ValueChanged, UiActionValue::Color { rgba, .. }) => {
                        draft.editor.set_palette(*rgba);
                    }
                    (UiActionKind::EditCancelled, _) => {
                        if let Some(baseline) = draft.palette_baseline.take() {
                            // Preserve precise normalized Float4 source, not its 8-bit preview.
                            draft.editor = baseline;
                        }
                    }
                    (UiActionKind::EditConfirmed, _) => draft.palette_baseline = None,
                    _ => {}
                }
            }
            // Completed is only the end of a drag, never an author command.
        } else if controls.source == Some(action.source) {
            if !draft.dispatching
                && matches!(
                    action.kind,
                    UiActionKind::ValueChanged | UiActionKind::Submitted
                )
                && let UiActionValue::Text(source) = &action.value
            {
                draft.editor.set_source(source, &ui.theme());
            }
        } else if controls.channels.contains(&Some(action.source)) {
            if !draft.dispatching
                && matches!(
                    action.kind,
                    UiActionKind::ValueChanged | UiActionKind::Submitted
                )
            {
                let mut values = controls.channels.map(|id| {
                    id.and_then(|id| {
                        ui.runtime().scene().with_widget(id, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<eui::TextInput>()
                                .unwrap()
                                .text()
                                .to_owned()
                        })
                    })
                    .unwrap_or_default()
                });
                if let UiActionValue::Text(value) = &action.value
                    && let Some(index) = controls
                        .channels
                        .iter()
                        .position(|id| *id == Some(action.source))
                {
                    values[index] = value.clone();
                }
                draft
                    .editor
                    .set_numeric(values.each_ref().map(String::as_str));
            }
        } else if none == Some(action.source) && action.kind == UiActionKind::Activated {
            if !draft.dispatching {
                draft.editor.set_none();
            }
        } else {
            self.color_draft = Some(draft);
            return None;
        }
        controls.sync(ui, &draft.editor, Some(action.source));
        self.color_draft = Some(draft);
        Some(true)
    }
}
