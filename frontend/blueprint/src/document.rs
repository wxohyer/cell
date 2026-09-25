//! Retained Blueprint document view and toolbar presentation, without author ownership.
use eui::{DeclarativeUi, UiAction, UiActionKind, Widget, WidgetId, WidgetRef};
use math::Vec2;

use crate::blueprint_surface::BlueprintViews;

pub struct BlueprintDocument {
    pub views: BlueprintViews,
    pub toolbar: WidgetId,
    status: WidgetId,
    commands: Vec<(WidgetId, &'static str)>,
}

pub struct BlueprintToolbarState<'a> {
    pub active: bool,
    pub ready: bool,
    pub running: bool,
    pub writable: bool,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub run_status: &'a str,
}

impl BlueprintDocument {
    pub fn new() -> (WidgetRef, Self) {
        let views = BlueprintViews::new();
        let mut row = eui::WrapBox::new();
        row.set_spacing(Vec2::new(4., 4.));
        row.set_padding(Vec2::new(4., 4.));
        let mut commands = Vec::new();
        for (label, command, icon) in [
            ("保存", "blueprint-save", "cell/actions/save"),
            ("撤销", "blueprint-undo", "cell/actions/undo"),
            ("重做", "blueprint-redo", "cell/actions/redo"),
            ("执行", "blueprint-run", "cell/actions/play"),
            ("终止", "blueprint-stop", "cell/actions/stop"),
            ("适应视图", "blueprint-fit", "cell/editor/axis"),
        ] {
            let mut button = eui_components::edit_toolbar_button(label, icon);
            button.style_mut().font_size = 11.;
            commands.push((button.id(), command));
            row.push(button);
        }
        let status = eui::Label::new("未运行");
        let status_id = status.id();
        row.push(status);
        let toolbar = eui_components::EditToolbar::new(Box::new(row));
        let toolbar_id = toolbar.id();
        let root = eui_components::ViewportTools::new(views.canvas_widget(), Box::new(toolbar))
            .expect("Blueprint toolbar");
        (
            Box::new(root),
            Self {
                views,
                toolbar: toolbar_id,
                status: status_id,
                commands,
            },
        )
    }

    pub fn command_for(&self, action: &UiAction) -> Option<&'static str> {
        (action.kind == UiActionKind::Activated)
            .then(|| {
                self.commands
                    .iter()
                    .find(|(id, _)| *id == action.source)
                    .map(|(_, command)| *command)
            })
            .flatten()
    }

    pub fn sync_toolbar(&self, ui: &mut DeclarativeUi, state: BlueprintToolbarState<'_>) {
        for &(id, command) in &self.commands {
            let enabled = match command {
                "blueprint-fit" => true,
                "blueprint-run" => state.ready && !state.running,
                "blueprint-stop" => state.active && state.running,
                "blueprint-save" => state.ready && state.writable && state.dirty,
                "blueprint-undo" => state.ready && state.writable && state.can_undo,
                "blueprint-redo" => state.ready && state.writable && state.can_redo,
                _ => false,
            };
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                    if button.is_enabled() != enabled {
                        button.set_enabled(enabled);
                    }
                });
        }
        let text = if state.active && !state.run_status.is_empty() {
            state.run_status
        } else {
            "未运行"
        };
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.status, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(text);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_ids_and_commands_are_local_to_each_document() {
        let (left_root, left) = BlueprintDocument::new();
        let (right_root, right) = BlueprintDocument::new();
        assert_ne!(left_root.id(), right_root.id());
        assert_ne!(left.toolbar, right.toolbar);
        assert_eq!(left.commands.len(), 6);
        for &(id, command) in &left.commands {
            assert_eq!(
                left.command_for(&UiAction::new(id, UiActionKind::Activated)),
                Some(command)
            );
            assert_eq!(
                right.command_for(&UiAction::new(id, UiActionKind::Activated)),
                None
            );
        }
    }
}
