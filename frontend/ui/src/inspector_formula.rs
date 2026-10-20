//! Formula editing is a local candidate plus preview. Only explicit confirmation
//! enters the Inspector's existing revision-bound text property command.
use super::*;
use eui::formula::{FormulaLimits, validate_formula_source};

#[cfg(test)]
#[path = "inspector_formula_tests.rs"]
mod tests;

pub(super) struct FormulaDraft {
    key: FieldRowKey<Target>,
    root: UiNodeId,
    lease: UiInspectorLease,
    baseline: String,
    // Oversized editor buffers are never copied into the retained candidate.
    candidate: Option<String>,
    modified: bool,
    source_error: Option<String>,
    dispatch_error: Option<String>,
    dispatching: bool,
    close_requested: bool,
}

pub(super) enum FormulaAction {
    Unhandled,
    Handled,
    Confirm(UiAction),
}

impl FormulaDraft {
    fn update_source(&mut self, source: &str) {
        self.modified = source != self.baseline;
        self.source_error = validate_formula_source(source, FormulaLimits::default())
            .err()
            .map(|error| error.to_string());
        self.candidate =
            (source.len() <= FormulaLimits::default().max_source_bytes).then(|| source.to_owned());
        self.dispatch_error = None;
    }
}

impl UiInspectorRows {
    fn formula_id(&mut self, key: &FieldRowKey<Target>, name: &str) -> Option<WidgetId> {
        self.rows.row(key)?.id(name)
    }

    fn update_formula_preview(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &FieldRowKey<Target>,
        source: &str,
    ) {
        if let Some(id) = self.formula_id(key, "ui-formula-preview") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::MathFormula>()
                        .unwrap()
                        .set_text(source);
                });
        }
    }

    fn sync_formula_feedback(&mut self, ui: &mut DeclarativeUi, draft: &FormulaDraft) {
        let message = draft
            .source_error
            .as_deref()
            .or(draft.dispatch_error.as_deref())
            .unwrap_or(if draft.dispatching {
                "正在确认公式…"
            } else {
                ""
            });
        if let Some(id) = self.formula_id(&draft.key, "ui-formula-error") {
            // Diagnostic messages are bounded; never reproduce the whole source.
            let message: String = message.chars().take(240).collect();
            let differs = ui.runtime().scene().with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Label>()
                    .is_some_and(|label| label.text() != message)
            }) == Some(true);
            if differs {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Label>()
                            .unwrap()
                            .set_text(message);
                    });
            }
        }
        if let Some(id) = self.formula_id(&draft.key, "ui-formula-confirm") {
            let enabled =
                !draft.dispatching && draft.source_error.is_none() && draft.candidate.is_some();
            if ui.runtime().scene().with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Button>()
                    .is_some_and(|button| button.is_enabled() != enabled)
            }) == Some(true)
            {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Button>()
                            .unwrap()
                            .set_enabled(enabled);
                    });
            }
        }
        if let Some(id) = self.formula_id(&draft.key, "ui-row-text") {
            if ui.runtime().scene().with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .is_some_and(|input| input.is_read_only() != draft.dispatching)
            }) == Some(true)
            {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::TextInput>()
                            .unwrap()
                            .set_read_only(draft.dispatching);
                    });
            }
        }
    }

    pub(super) fn sync_formula_row(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &FieldRowKey<Target>,
        editable: bool,
    ) {
        if let Some(id) = self.formula_id(key, "ui-formula-open") {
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

    pub(super) fn formula_has_unconfirmed_draft(&self) -> bool {
        self.formula_draft
            .as_ref()
            .is_some_and(|draft| draft.modified && !draft.dispatching)
    }

    pub(super) fn cancel_formula_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        let Some(draft) = self.formula_draft.take() else {
            return false;
        };
        if let Some(id) = self.formula_id(&draft.key, "ui-row-text") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let input = widget
                        .as_any_mut()
                        .downcast_mut::<eui::TextInput>()
                        .unwrap();
                    input.retire_edit_session(true);
                    input.set_text_silent(&draft.baseline);
                    input.clear_error();
                });
        }
        if let Some(id) = self.formula_id(&draft.key, "ui-formula-modal") {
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
        // Never erase or compensate a dispatched request, including after cancel.
        self.presentation = None;
        true
    }

    pub(super) fn sync_formula_draft(&mut self, ui: &mut DeclarativeUi, views: &UiAuthorViews) {
        let Some(mut draft) = self.formula_draft.take() else {
            return;
        };
        let snapshot = views.inspector_snapshot();
        let invalid = !self.current.contains(&draft.key)
            || snapshot.as_ref().is_none_or(|snapshot| {
                (!snapshot.editable && !snapshot.busy)
                    || draft.lease.revision != snapshot.revision
                    || draft.root != snapshot.root
                    || draft.lease.selected != snapshot.selected
            });
        if invalid || draft.close_requested {
            self.formula_draft = Some(draft);
            self.cancel_formula_draft(ui);
            return;
        }
        if draft.dispatching {
            if let Some((_, error)) = self
                .submitted
                .get(&draft.key)
                .and_then(|submission| submission.rejected.as_ref())
            {
                draft.dispatching = false;
                draft.dispatch_error = Some(error.clone());
            } else if self
                .submitted
                .get(&draft.key)
                .is_none_or(|submission| submission.pending.is_none())
            {
                self.formula_draft = Some(draft);
                self.cancel_formula_draft(ui);
                return;
            }
        }
        self.sync_formula_feedback(ui, &draft);
        self.formula_draft = Some(draft);
    }

    pub(super) fn finish_formula_dispatch(
        &mut self,
        source: WidgetId,
        result: &UiInspectorDispatchResult,
    ) {
        let Some(key) = self.rows.owner_for_widget(source) else {
            return;
        };
        let Some(draft) = self
            .formula_draft
            .as_mut()
            .filter(|draft| &draft.key == key)
        else {
            return;
        };
        match result {
            UiInspectorDispatchResult::Completed => draft.close_requested = true,
            UiInspectorDispatchResult::Pending => draft.dispatching = true,
            UiInspectorDispatchResult::Rejected(error) => {
                draft.dispatching = false;
                draft.dispatch_error = Some(format!("{error}；公式尚未接受，请重新确认"));
            }
        }
    }

    pub(super) fn handle_formula_action(
        &mut self,
        action: &UiAction,
        key: &FieldRowKey<Target>,
        spec: &UiInspectorFieldSpec,
        snapshot: &crate::author_view::UiInspectorSnapshot,
        ui: &mut DeclarativeUi,
    ) -> FormulaAction {
        if key.variant != "formula-v1" {
            return FormulaAction::Unhandled;
        }
        let open = self.formula_id(key, "ui-formula-open");
        if open == Some(action.source) {
            if action.kind == UiActionKind::Activated
                && snapshot.editable
                && self
                    .submitted
                    .get(key)
                    .is_none_or(|submission| submission.pending.is_none())
            {
                self.cancel_color_draft(ui);
                self.cancel_formula_draft(ui);
                let frozen = self.batch_lease.clone().unwrap_or_else(|| lease(snapshot));
                let mut draft = FormulaDraft {
                    key: key.clone(),
                    root: snapshot.root,
                    lease: frozen.clone(),
                    baseline: spec.value.clone(),
                    candidate: None,
                    modified: false,
                    source_error: None,
                    dispatch_error: None,
                    dispatching: false,
                    close_requested: false,
                };
                draft.update_source(&spec.value);
                self.draft_leases.insert(key.clone(), frozen);
                let input = self.formula_id(key, "ui-row-text");
                if let Some(id) = input {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            let input = widget
                                .as_any_mut()
                                .downcast_mut::<eui::TextInput>()
                                .unwrap();
                            input.set_text_silent(&spec.value);
                            input.clear_error();
                        });
                }
                self.update_formula_preview(ui, key, &spec.value);
                if let Some(id) = self.formula_id(key, "ui-formula-preview") {
                    let math_style =
                        if snapshot.fields.iter().any(|field| {
                            field.key == "attribute.math-style" && field.value == "text"
                        }) {
                            eui::MathStyle::Text
                        } else {
                            eui::MathStyle::Display
                        };
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::MathFormula>()
                                .unwrap()
                                .set_math_style(math_style);
                        });
                }
                self.sync_formula_feedback(ui, &draft);
                if let Some(id) = self.formula_id(key, "ui-formula-modal") {
                    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Modal>()
                            .unwrap()
                            .set_visible(true);
                    });
                }
                self.formula_draft = Some(draft);
                if let Some(id) = input {
                    ui.runtime_mut().scene_mut().request_focus(id);
                }
            }
            return FormulaAction::Handled;
        }
        let Some(mut draft) = self.formula_draft.take() else {
            // Retired modal input/blur actions can never become author submissions.
            return FormulaAction::Handled;
        };
        if draft.key != *key {
            self.formula_draft = Some(draft);
            return FormulaAction::Handled;
        }
        if draft.root != snapshot.root
            || draft.lease.selected != snapshot.selected
            || draft.lease.revision != snapshot.revision
            || (!snapshot.editable && !snapshot.busy)
        {
            self.formula_draft = Some(draft);
            self.cancel_formula_draft(ui);
            return FormulaAction::Handled;
        }
        let modal = self.formula_id(key, "ui-formula-modal");
        let cancel = self.formula_id(key, "ui-formula-cancel");
        if (modal == Some(action.source) && action.kind == UiActionKind::Dismissed)
            || (cancel == Some(action.source) && action.kind == UiActionKind::Activated)
        {
            self.formula_draft = Some(draft);
            self.cancel_formula_draft(ui);
            return FormulaAction::Handled;
        }
        if self.formula_id(key, "ui-row-text") == Some(action.source) {
            if !draft.dispatching
                && matches!(
                    action.kind,
                    UiActionKind::ValueChanged | UiActionKind::Submitted
                )
                && let UiActionValue::Text(value) = &action.value
            {
                draft.update_source(value);
                self.update_formula_preview(ui, key, value);
                self.sync_formula_feedback(ui, &draft);
            }
            self.formula_draft = Some(draft);
            return FormulaAction::Handled;
        }
        if self.formula_id(key, "ui-formula-confirm") == Some(action.source)
            && action.kind == UiActionKind::Activated
            && !draft.dispatching
        {
            let preedit = self
                .formula_id(key, "ui-row-text")
                .and_then(|id| {
                    ui.runtime().scene().with_widget(id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<eui::TextInput>()
                            .is_some_and(|input| !input.preedit().is_empty())
                    })
                })
                .unwrap_or(false);
            if preedit {
                draft.dispatch_error = Some("请先完成输入法组合文字，再确认公式".into());
            } else if !draft.modified {
                self.formula_draft = Some(draft);
                self.cancel_formula_draft(ui);
                return FormulaAction::Handled;
            } else if draft.source_error.is_none()
                && let Some(candidate) = &draft.candidate
            {
                self.draft_leases.insert(key.clone(), draft.lease.clone());
                draft.dispatch_error = None;
                let forwarded = UiAction::new(action.source, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text(candidate.clone()));
                draft.dispatching = true;
                self.sync_formula_feedback(ui, &draft);
                self.formula_draft = Some(draft);
                return FormulaAction::Confirm(forwarded);
            }
            self.sync_formula_feedback(ui, &draft);
        }
        self.formula_draft = Some(draft);
        FormulaAction::Handled
    }
}
