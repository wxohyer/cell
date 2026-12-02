//! The native picker owns its popup, presets, channel inputs and in-progress color.
//! Only an EditConfirmed event on the original field lease can change the document.
use super::*;
use editor_ui_shared::color_editor::{
    ColorEditController, ColorSourceFormat, normalized_to_color32, parse_normalized_rgba,
};

pub(super) struct ColorDraft {
    pub(super) key: Key,
    context: BlueprintEditContext,
    picker: WidgetId,
    pub(super) editing: bool,
}

impl BlueprintNodeInspector {
    pub(super) fn color_has_unconfirmed_draft(&self) -> bool {
        self.color_draft.as_ref().is_some_and(|draft| draft.editing)
    }

    fn restore_color(&self, ui: &mut DeclarativeUi, draft: &ColorDraft, close: bool) {
        let value = self
            .baseline_values
            .get(&draft.key)
            .and_then(|text| parse_normalized_rgba(text).ok())
            .map(normalized_to_color32);
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(draft.picker, |widget| {
                let picker = widget
                    .as_any_mut()
                    .downcast_mut::<eui::ColorPicker>()
                    .unwrap();
                picker.set_value(value);
                picker.retire_edit_candidate();
                if close {
                    picker.set_open(false);
                }
            });
    }

    pub(super) fn cancel_color_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        let Some(draft) = self.color_draft.take() else {
            return false;
        };
        self.restore_color(ui, &draft, true);
        true
    }

    pub(super) fn sync_color_draft(&mut self, ui: &mut DeclarativeUi) {
        let Some(draft) = &self.color_draft else {
            return;
        };
        if !self.current.contains(&draft.key) || !self.draft_editability.property {
            self.cancel_color_draft(ui);
        } else if let Some(frame) = &self.frame
            && frame.context != draft.context
        {
            let context = frame.context;
            if draft.editing {
                self.restore_color(ui, draft, false);
            }
            let draft = self.color_draft.as_mut().unwrap();
            draft.context = context;
            draft.editing = false;
        }
    }

    pub(super) fn handle_color_action(
        &mut self,
        action: &UiAction,
        key: &Key,
        spec: &FieldSpec,
        snapshot: &BlueprintInspectorSnapshot,
        views: &BlueprintViews,
        ui: &mut DeclarativeUi,
    ) -> Option<bool> {
        if key.variant != "color-v1"
            || self.rows.row(key)?.id("blueprint-row-color") != Some(action.source)
        {
            return None;
        }
        match action.kind {
            UiActionKind::Opened | UiActionKind::EditStarted => {
                if self
                    .color_draft
                    .as_ref()
                    .is_some_and(|draft| draft.key != *key)
                {
                    self.cancel_color_draft(ui);
                }
                let draft = self.color_draft.get_or_insert_with(|| ColorDraft {
                    key: key.clone(),
                    context: snapshot.context,
                    picker: action.source,
                    editing: false,
                });
                if action.kind == UiActionKind::EditStarted {
                    draft.editing = snapshot.editable;
                    draft.context = snapshot.context;
                }
            }
            UiActionKind::EditConfirmed => {
                let Some(draft) = self.color_draft.as_ref().filter(|d| d.key == *key) else {
                    return Some(true);
                };
                let UiActionValue::Color { rgba, .. } = &action.value else {
                    return Some(true);
                };
                let valid = draft.editing && draft.context == snapshot.context && snapshot.editable;
                if valid {
                    let mut editor = ColorEditController::new(
                        &spec.value,
                        ColorSourceFormat::NormalizedRgba,
                        &ui.theme(),
                    );
                    // A no-op confirmation keeps the exact float4, including legacy named colors.
                    if editor.color32().to_rgba() != *rgba {
                        editor.set_palette(*rgba);
                        if views
                            .submit_inspector_field(
                                draft.context,
                                snapshot.node,
                                spec.field,
                                editor.candidate,
                            )
                            .unwrap_or(false)
                        {
                            self.submitted = Some(key.clone());
                            self.submitted_generation = views.inspector_draft_generation();
                        } else {
                            self.restore_color(ui, draft, false);
                        }
                    }
                } else if draft.editing {
                    self.restore_color(ui, draft, false);
                }
                self.color_draft.as_mut().unwrap().editing = false;
            }
            UiActionKind::EditCancelled | UiActionKind::Closed => {
                if self
                    .color_draft
                    .as_ref()
                    .is_some_and(|draft| draft.key == *key)
                {
                    let mut draft = self.color_draft.take().unwrap();
                    if draft.editing {
                        self.restore_color(ui, &draft, false);
                    }
                    if action.kind == UiActionKind::EditCancelled {
                        draft.editing = false;
                        self.color_draft = Some(draft);
                    }
                }
            }
            _ => {}
        }
        Some(true)
    }
}
