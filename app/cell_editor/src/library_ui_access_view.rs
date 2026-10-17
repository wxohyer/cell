//! Read-only current Run/grant projection. Button events retain the displayed
//! identity across retirement; only the application Runtime control can revoke.
use crate::application_runtime_host::UiValueAccessSnapshot;
use blueprint::RunId;
use eui::{Button, DeclarativeUi, SizeBox, UiAction, UiActionKind, Widget, WidgetId, WidgetRef};
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct LibraryUiAccessView {
    labels: Option<(&'static str, &'static str)>,
    shown: Option<UiValueAccessSnapshot>,
    last: Option<UiValueAccessSnapshot>,
    button: Option<(WidgetId, RunId, u64)>,
    enabled: bool,
    retired: VecDeque<(WidgetId, RunId, u64)>,
    pending: Option<(RunId, u64)>,
    dirty: bool,
}
impl LibraryUiAccessView {
    pub(super) fn with_labels(enabled: &'static str, retired: &'static str) -> Self {
        Self {
            labels: Some((enabled, retired)),
            ..Default::default()
        }
    }
    pub(super) fn set(&mut self, mut snapshot: Option<UiValueAccessSnapshot>) {
        if let (Some(previous), Some(next)) = (self.last, snapshot.as_mut()) {
            if previous.run == next.run {
                if next.generation < previous.generation {
                    return;
                }
                if next.generation == previous.generation {
                    next.enabled &= previous.enabled;
                }
            }
        }
        if let Some(snapshot) = snapshot {
            self.last = Some(snapshot);
        }
        if self.shown != snapshot {
            self.shown = snapshot;
            self.dirty = true;
        }
    }
    pub(super) fn needs_frame(&self) -> bool {
        self.dirty
    }
    pub(super) fn take(&mut self) -> Option<(RunId, u64)> {
        self.pending.take()
    }
    pub(super) fn handle(&mut self, action: &UiAction) -> bool {
        if action.kind != UiActionKind::Activated {
            return false;
        }
        let identity = self
            .button
            .iter()
            .chain(self.retired.iter())
            .find(|(id, _, _)| *id == action.source)
            .map(|(_, run, grant)| (*run, *grant));
        if let Some(identity) = identity {
            if self.pending.is_none() {
                self.pending = Some(identity);
            }
            true
        } else {
            false
        }
    }
    pub(super) fn sync(&mut self, ui: &mut DeclarativeUi, slot: WidgetId, style_source: WidgetId) {
        if !self.dirty {
            return;
        }
        let identity = self
            .shown
            .map(|snapshot| (snapshot.run, snapshot.generation));
        let enabled = self.shown.is_some_and(|snapshot| snapshot.enabled);
        let scene = ui.runtime_mut().scene_mut();
        if self.button.map(|(_, run, grant)| (run, grant)) != identity || self.enabled != enabled {
            if let Some(old) = self.button.take() {
                if self.retired.len() == 8 {
                    self.retired.pop_front();
                }
                self.retired.push_back(old);
            }
            let button = identity.map(|(run, grant)| {
                let style = scene
                    .with_widget(style_source, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Button>()
                            .unwrap()
                            .style()
                            .clone()
                    })
                    .unwrap();
                let labels = self
                    .labels
                    .unwrap_or(("撤销对象函数权限", "对象函数权限已结束"));
                let mut button =
                    Button::new(if enabled { labels.0 } else { labels.1 }).with_style(style);
                button.set_enabled(enabled);
                button.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                self.button = Some((button.id(), run, grant));
                Box::new(button) as WidgetRef
            });
            scene.with_widget_mut(slot, |widget| {
                let slot = widget.as_any_mut().downcast_mut::<SizeBox>().unwrap();
                if let Some(button) = button {
                    slot.set_child(button);
                } else {
                    slot.clear_child();
                }
            });
            self.enabled = enabled;
        }
        self.dirty = false;
    }
    #[cfg(test)]
    pub(super) fn button_id(&self) -> Option<WidgetId> {
        self.button.map(|(id, _, _)| id)
    }
}
