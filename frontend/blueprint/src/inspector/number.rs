use super::*;

#[cfg(test)]
#[path = "number_tests.rs"]
mod tests;

impl BlueprintNodeInspector {
    pub(super) fn number_has_draft(widget: &dyn eui::Widget) -> bool {
        widget
            .as_any()
            .downcast_ref::<eui::InputNumber>()
            .is_some_and(eui::InputNumber::has_unconfirmed_edit)
    }

    pub(super) fn cancel_number_draft(
        &mut self,
        key: &Key,
        views: &BlueprintViews,
        ui: &mut DeclarativeUi,
    ) {
        self.draft_leases.remove(key);
        views.clear_inspector_number_preview(
            self.frame.as_ref().map(|frame| frame.node),
            self.field_for.get(key).copied(),
        );
        self.restore_number(key, self.field_snapshot(views, key).as_ref(), None, ui);
        views.invalidate_changed_views(ui.runtime_mut().scene_mut());
    }

    pub(super) fn edit_number(
        &mut self,
        action: &UiAction,
        key: Key,
        views: &BlueprintViews,
        ui: &mut DeclarativeUi,
    ) -> bool {
        if self.rows.number(&key) != Some(action.source) {
            return false;
        }
        let Some(&field) = self.field_for.get(&key) else {
            return false;
        };
        match (&action.kind, &action.value) {
            (UiActionKind::EditStarted, _) => {
                if self.draft_editability.allows(field)
                    && let Some(frame) = &self.frame
                    && views
                        .inspector_draft_editability(frame.context, frame.node)
                        .allows(field)
                {
                    views.advance_inspector_draft();
                    self.draft_leases.insert(key, frame.context);
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(action.source, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::InputNumber>()
                                .unwrap()
                                .clear_error();
                        });
                }
            }
            (
                UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented,
                UiActionValue::Number(value),
            ) => {
                if let Some(&context) = self.draft_leases.get(&key)
                    && let Some(frame) = &self.frame
                    && views.set_inspector_number_preview(context, frame.node, field, *value)
                {
                    views.invalidate_changed_views(ui.runtime_mut().scene_mut());
                }
            }
            (UiActionKind::EditCancelled, _) => self.cancel_number_draft(&key, views, ui),
            (UiActionKind::EditConfirmed, UiActionValue::Number(value)) => {
                let Some(context) = self.draft_leases.remove(&key) else {
                    return true;
                };
                views.clear_inspector_number_preview(
                    self.frame.as_ref().map(|frame| frame.node),
                    Some(field),
                );
                let snapshot = self.field_snapshot(views, &key);
                let result = snapshot.as_ref().map_or(Ok(false), |snapshot| {
                    views.submit_inspector_field(context, snapshot.node, field, value.to_string())
                });
                match result {
                    Ok(true) => {
                        self.submitted_generation = views.inspector_draft_generation();
                        self.submitted = Some(key);
                    }
                    Ok(false) => {
                        let error = if views.inspector_confirmation_pending() {
                            "当前编辑仍在处理，请稍候确认"
                        } else {
                            "编辑基线已变化，请重新编辑"
                        };
                        self.restore_number(&key, snapshot.as_ref(), Some(error), ui);
                    }
                    Err(error) => self.restore_number(&key, snapshot.as_ref(), Some(&error), ui),
                }
                views.invalidate_changed_views(ui.runtime_mut().scene_mut());
            }
            // 同次确认还可能发出 Submitted；作品事务由编辑生命周期触发。
            _ => {}
        }
        true
    }

    fn restore_number(
        &mut self,
        key: &Key,
        snapshot: Option<&BlueprintInspectorSnapshot>,
        error: Option<&str>,
        ui: &mut DeclarativeUi,
    ) {
        let field = self.field_for.get(key);
        let value = snapshot
            .and_then(|snapshot| {
                snapshot
                    .pending
                    .as_ref()
                    .filter(|(pending, _)| Some(pending) == field)
                    .map(|(_, value)| value)
                    .or_else(|| snapshot.fields.first().map(|spec| &spec.value))
            })
            .or_else(|| self.baseline_values.get(key))
            .and_then(|value| value.parse::<f64>().ok());
        let Some(id) = self.rows.number(key) else {
            return;
        };
        let scene = ui.runtime_mut().scene_mut();
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let input = widget
                .as_any_mut()
                .downcast_mut::<eui::InputNumber>()
                .unwrap();
            if let Some(value) = value {
                input.set_value(value);
            }
            input.cancel_edit();
            input.set_error(error.unwrap_or_default());
        });
        scene.retire_widget_edit_session(id, true);
    }
}
