//! A retained choice Draft; only explicit confirmation enters the author queue.
use super::*;
use crate::blueprint_surface::{BlueprintInspectorChoice, BlueprintInspectorSnapshot};
use blueprint_editor::inspector_schema::FieldSpec;
use cell_semantics::SemanticValue;

pub(super) struct ErrorModeDraft {
    pub(super) key: FieldRowKey<Target>,
    context: BlueprintEditContext,
    node: blueprint_editor::NodeId,
    choices: Vec<BlueprintInspectorChoice>,
    selected: BlueprintInspectorChoice,
    dispatching: bool,
    pub(super) error: Option<String>,
}

fn current_value(snapshot: &BlueprintInspectorSnapshot, spec: &FieldSpec) -> Option<SemanticValue> {
    snapshot
        .choices
        .iter()
        .find(|(field, _)| *field == Field::LibraryErrorMode)?
        .1
        .iter()
        .find(|choice| choice.key == spec.value)
        .map(|choice| choice.value.clone())
}

impl BlueprintInspectorRows {
    pub(super) fn error_mode_has_unconfirmed_draft(&self) -> bool {
        self.error_mode_draft
            .as_ref()
            .is_some_and(|draft| !draft.dispatching)
    }

    pub(super) fn cancel_error_mode_draft(&mut self) -> bool {
        let Some(draft) = self.error_mode_draft.take() else {
            return false;
        };
        self.library_value_errors.remove(&draft.key);
        // A dispatched action stays with BlueprintViews and its original receipt.
        if !draft.dispatching && self.submitted.as_ref() == Some(&draft.key) {
            self.submitted = None;
        }
        true
    }

    pub(super) fn handle_error_mode_cancel(
        &mut self,
        action: &UiAction,
        key: &FieldRowKey<Target>,
        views: &BlueprintViews,
        ui: &mut DeclarativeUi,
    ) -> bool {
        if key.field != Field::LibraryErrorMode.key()
            || action.kind != UiActionKind::Activated
            || self
                .rows
                .row(key)
                .and_then(|row| row.id("blueprint-error-mode-cancel"))
                != Some(action.source)
        {
            return false;
        }
        self.cancel_error_mode_draft();
        let latest = views.inspector_snapshot();
        let spec = latest.as_ref().and_then(|snapshot| {
            snapshot
                .fields
                .iter()
                .find(|spec| spec.field == Field::LibraryErrorMode)
        });
        self.sync_error_mode_row(ui, key, spec, latest.as_ref());
        let _ = self.sync(ui, views);
        true
    }

    pub(super) fn sync_error_mode_row(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &FieldRowKey<Target>,
        spec: Option<&FieldSpec>,
        snapshot: Option<&BlueprintInspectorSnapshot>,
    ) {
        let mut draft = self.error_mode_draft.take();
        let own_pending = snapshot.is_some_and(|snapshot| {
            snapshot
                .pending
                .as_ref()
                .is_some_and(|(field, _)| *field == Field::LibraryErrorMode)
        });
        if let (Some(active), Some(snapshot), Some(spec)) = (&mut draft, snapshot, spec) {
            if active.dispatching && !own_pending {
                if current_value(snapshot, spec).as_ref() == Some(&active.selected.value) {
                    draft = None;
                    self.submitted = None;
                } else if snapshot.editable {
                    active.dispatching = false;
                    active.error =
                        Some("模式修改未被接受，原模式保持；草稿仍使用原编辑基线".into());
                }
            }
        }
        if let Some(active) = &mut draft {
            if spec.is_none() && snapshot.is_some() {
                active.error = Some("当前声明不再提供此设置；原草稿可取消".into());
            } else if snapshot.is_some_and(|snapshot| snapshot.context != active.context)
                && !active.dispatching
            {
                active.error =
                    Some("编辑基线已变化，请取消后重新选择；不会自动提交到新版本".into());
            }
        }
        let choices = draft
            .as_ref()
            .map(|draft| draft.choices.as_slice())
            .or_else(|| {
                snapshot?
                    .choices
                    .iter()
                    .find(|(field, _)| *field == Field::LibraryErrorMode)
                    .map(|(_, choices)| choices.as_slice())
            })
            .unwrap_or(&[]);
        let options: Vec<_> = choices
            .iter()
            .map(|choice| eui::SelectOption::new(choice.key.clone(), choice.label.clone()))
            .collect();
        let selected = draft
            .as_ref()
            .map(|draft| draft.selected.key.as_str())
            .or_else(|| {
                snapshot
                    .and_then(|snapshot| snapshot.pending.as_ref())
                    .filter(|(field, _)| *field == Field::LibraryErrorMode)
                    .map(|(_, value)| value.as_str())
            })
            .or_else(|| spec.map(|spec| spec.value.as_str()));
        let editable = snapshot.is_some_and(|snapshot| snapshot.editable)
            && spec.is_some()
            && draft.as_ref().is_none_or(|draft| {
                !draft.dispatching && snapshot.is_some_and(|s| s.context == draft.context)
            });
        let message = draft
            .as_ref()
            .and_then(|draft| draft.error.as_deref())
            .or_else(|| self.library_value_errors.get(key).map(String::as_str))
            .unwrap_or(
                if draft.as_ref().is_some_and(|draft| draft.dispatching) || own_pending {
                    "正在等待原命令结果；不会重复提交"
                } else if draft.is_some() {
                    "仅本地草稿，确认后一次提交\n业务错误输出 code / message / field"
                } else {
                    "仅捕获已声明业务错误\n输出 code / message / field；其它失败仍终止"
                },
            );
        if let Some(row) = self.rows.row(key) {
            if let Some(id) = row.id("blueprint-row-choice") {
                ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                    let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                    if select.options() != options.as_slice() {
                        select.set_option_items(options);
                    }
                    select.set_value(selected);
                    select.set_enabled(editable && !choices.is_empty());
                });
            }
            for (name, enabled) in [
                ("blueprint-error-mode-confirm", editable && draft.is_some()),
                ("blueprint-error-mode-cancel", draft.is_some()),
            ] {
                if let Some(id) = row.id(name) {
                    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Button>()
                            .unwrap()
                            .set_enabled(enabled);
                    });
                }
            }
            if let Some(id) = row.id("blueprint-error-mode-state") {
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
        if draft.is_none() && !own_pending && self.submitted.as_ref() == Some(key) {
            self.submitted = None;
        }
        self.error_mode_draft = draft;
    }

    pub(super) fn handle_error_mode_action(
        &mut self,
        action: &UiAction,
        key: &FieldRowKey<Target>,
        snapshot: &BlueprintInspectorSnapshot,
        views: &BlueprintViews,
        ui: &mut DeclarativeUi,
    ) -> bool {
        let spec = snapshot
            .fields
            .iter()
            .find(|spec| spec.field == Field::LibraryErrorMode);
        let Some(row) = self.rows.row(key) else {
            return true;
        };
        let select = row.id("blueprint-row-choice");
        let confirm = row.id("blueprint-error-mode-confirm");
        if select == Some(action.source)
            && action.kind == UiActionKind::SelectionChanged
            && let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(value)),
                ..
            } = &action.value
        {
            if !snapshot.editable
                || spec.is_none()
                || self
                    .error_mode_draft
                    .as_ref()
                    .is_some_and(|d| d.dispatching)
            {
                return true;
            }
            if self.error_mode_draft.is_none() && self.has_unconfirmed_draft(ui.runtime().scene()) {
                self.library_value_errors
                    .insert(key.clone(), "请先确认或取消其它字段的草稿".into());
            } else {
                let choices = self
                    .error_mode_draft
                    .as_ref()
                    .map(|d| d.choices.clone())
                    .unwrap_or_else(|| {
                        snapshot
                            .choices
                            .iter()
                            .find(|(field, _)| *field == Field::LibraryErrorMode)
                            .map(|(_, c)| c.clone())
                            .unwrap_or_default()
                    });
                if let Some(selected) = choices.iter().find(|choice| choice.key == *value).cloned()
                {
                    if spec.and_then(|spec| current_value(snapshot, spec)).as_ref()
                        == Some(&selected.value)
                        && self
                            .error_mode_draft
                            .as_ref()
                            .is_none_or(|d| d.context == snapshot.context)
                    {
                        self.cancel_error_mode_draft();
                    } else if let Some(draft) = &mut self.error_mode_draft {
                        draft.selected = selected;
                        draft.error = None;
                    } else {
                        self.library_value_errors.remove(key);
                        self.error_mode_draft = Some(ErrorModeDraft {
                            key: key.clone(),
                            context: snapshot.context,
                            node: snapshot.node,
                            choices,
                            selected,
                            dispatching: false,
                            error: None,
                        });
                    }
                }
            }
        } else if confirm == Some(action.source) && action.kind == UiActionKind::Activated {
            if let Some(draft) = &mut self.error_mode_draft {
                if !draft.dispatching && snapshot.editable && spec.is_some() {
                    match views.submit_inspector_choice(
                        draft.context,
                        draft.node,
                        Field::LibraryErrorMode,
                        draft.selected.key.clone(),
                    ) {
                        Ok(true) => {
                            draft.dispatching = true;
                            draft.error = None;
                            self.submitted = Some(key.clone());
                        }
                        Ok(false) => {
                            draft.error =
                                Some("当前无法确认；请取消后重新编辑，不会改用新的编辑基线".into())
                        }
                        Err(error) => draft.error = Some(error),
                    }
                }
            }
        } else {
            return true;
        }
        // Submission changes pending admission immediately. Never classify the
        // pre-action snapshot as a terminal rejection of the action just queued.
        let latest = views.inspector_snapshot();
        let latest_spec = latest.as_ref().and_then(|snapshot| {
            snapshot
                .fields
                .iter()
                .find(|spec| spec.field == Field::LibraryErrorMode)
        });
        self.sync_error_mode_row(ui, key, latest_spec, latest.as_ref());
        let _ = self.sync(ui, views);
        true
    }
}
