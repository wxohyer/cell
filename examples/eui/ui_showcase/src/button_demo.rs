//! An application-owned task timer exercises the real Button loading state.
use eui::{Button, DeclarativeUi, UiAction, UiActionKind, UiValue};

#[derive(Default)]
pub(crate) struct ButtonDemo {
    remaining: f32,
    started: usize,
    completed: usize,
}

pub(crate) fn initial_model() -> [(String, UiValue); 1] {
    [(
        "button.summary".into(),
        UiValue::Text("启动 0 · 完成 0".into()),
    )]
}

impl ButtonDemo {
    pub(crate) fn is_running(&self) -> bool {
        self.remaining > 0.0
    }

    pub(crate) fn advance(&mut self, ui: &mut DeclarativeUi, delta: f32) -> bool {
        if self.remaining <= 0.0 || !delta.is_finite() || delta <= 0.0 {
            return false;
        }
        self.remaining = (self.remaining - delta).max(0.0);
        if self.remaining > 0.0 {
            return false;
        }
        self.completed += 1;
        self.set_loading(ui, false);
        self.publish(ui);
        true
    }

    pub(crate) fn sync(&mut self, ui: &mut DeclarativeUi, actions: &[UiAction]) -> bool {
        let source = ui.output().id("button-demo-loading");
        if self.remaining > 0.0
            || !actions.iter().any(|action| {
                Some(action.source) == source && action.kind == UiActionKind::Activated
            })
        {
            return false;
        }
        self.started += 1;
        self.remaining = 1.5;
        self.set_loading(ui, true);
        self.publish(ui);
        true
    }

    fn set_loading(&self, ui: &mut DeclarativeUi, loading: bool) {
        if let Some(id) = ui.output().id("button-demo-loading") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Button>()
                        .unwrap()
                        .set_loading(loading);
                });
        }
    }

    fn publish(&self, ui: &mut DeclarativeUi) {
        ui.view_model_mut().insert(
            "button.summary".into(),
            UiValue::Text(format!("启动 {} · 完成 {}", self.started, self.completed)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{FontAtlas, Theme, WidgetFactoryRegistry};
    use std::collections::BTreeMap;

    #[test]
    fn reduced_motion_task_requests_frames_until_completion_and_can_restart() {
        let mut ui = DeclarativeUi::new_with_theme(
            r#"<Button id="button-demo-loading">Run</Button>"#,
            "",
            &WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            Theme::light().with_reduced_motion(true),
            FontAtlas::default(),
        )
        .unwrap();
        let id = ui.output().id("button-demo-loading").unwrap();
        let mut demo = ButtonDemo::default();
        assert!(!demo.is_running());
        ui.runtime_mut()
            .perform_semantics_action(eui::SemanticsActionRequest {
                target: id,
                action: eui::SemanticsAction::Activate,
            });
        let frame = ui.runtime_mut().update(math::Vec2::new(300., 100.));
        assert!(demo.sync(&mut ui, &frame.actions));
        assert!(demo.is_running(), "host must redraw while task timer runs");
        assert!(
            !demo.sync(&mut ui, &frame.actions),
            "stale/repeated action cannot start twice"
        );
        assert!(!demo.advance(&mut ui, 1.));
        assert!(demo.is_running());
        assert!(demo.advance(&mut ui, 0.5));
        assert!(
            !demo.is_running(),
            "host must return to dirty-only after task completes"
        );
        assert_eq!(demo.started, 1);
        assert_eq!(demo.completed, 1);
        assert!(!demo.advance(&mut ui, 10.));
        assert!(demo.sync(&mut ui, &frame.actions));
        assert!(demo.is_running());
    }
}
