//! Retained Blueprint document view and toolbar presentation, without author ownership.
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{DeclarativeUi, Theme, UiAction, UiActionKind, WidgetId, WidgetRef};

use crate::blueprint_surface::BlueprintViews;

thread_local! {
    static DOCUMENT_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "document", 1,
        include_str!("../ui/document.eui.xml"),
        include_str!("../ui/document.eui.css"),
    ).expect("valid Blueprint document template");
}

pub struct BlueprintDocument {
    pub views: BlueprintViews,
    pub toolbar: WidgetId,
    commands: Vec<(WidgetId, &'static str)>,
    template: TemplateInstance,
}

pub struct BlueprintToolbarState<'a> {
    // Runtime fields remain compatible with the Host's presentation snapshot.
    // Runtime controls and status are presented by the window TitleBar.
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
        Self::new_with_theme(&Theme::default())
    }

    pub fn new_with_theme(theme: &Theme) -> (WidgetRef, Self) {
        let views = BlueprintViews::new();
        let mut factories = eui::WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories)
            .expect("Blueprint document factories");
        views
            .register_factories(&mut factories)
            .expect("Blueprint canvas factory");
        let mut template = DOCUMENT_TEMPLATE.with(|parsed| {
            parsed
                .instantiate(&factories, theme)
                .expect("Blueprint document build")
        });
        let mut commands = Vec::new();
        for command in [
            "blueprint-save",
            "blueprint-undo",
            "blueprint-redo",
            "blueprint-fit",
        ] {
            let id = template.id(command).expect("declared Blueprint command");
            assert_eq!(template.command_for(id), Some(command));
            commands.push((id, command));
        }
        let toolbar_id = template.id("blueprint-toolbar").unwrap();
        let root = template.take_root();
        assert!(root.as_any().is::<eui_components::ViewportTools>());
        (
            root,
            Self {
                views,
                toolbar: toolbar_id,
                commands,
                template,
            },
        )
    }

    pub fn template_output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }

    pub fn command_for(&self, action: &UiAction) -> Option<&'static str> {
        (action.kind == UiActionKind::Activated)
            .then(|| {
                self.commands
                    .iter()
                    .find(|(id, command)| {
                        *id == action.source && self.template.command_for(*id) == Some(*command)
                    })
                    .map(|(_, command)| *command)
            })
            .flatten()
    }

    pub fn sync_toolbar(&self, ui: &mut DeclarativeUi, state: BlueprintToolbarState<'_>) {
        for &(id, command) in &self.commands {
            let enabled = match command {
                "blueprint-fit" => true,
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
        assert_eq!(
            left.commands
                .iter()
                .map(|(_, command)| *command)
                .collect::<Vec<_>>(),
            vec![
                "blueprint-save",
                "blueprint-undo",
                "blueprint-redo",
                "blueprint-fit"
            ]
        );
        for &(id, command) in &left.commands {
            assert_ne!(Some(id), right.template.id(command));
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

    #[test]
    fn document_toolbar_leaves_runtime_controls_to_the_titlebar() {
        let (_, document) = BlueprintDocument::new();
        for name in ["blueprint-run", "blueprint-stop", "blueprint-run-status"] {
            assert_eq!(document.template.id(name), None);
        }
        let fit = document.template.id("blueprint-fit").unwrap();
        assert_eq!(
            document.command_for(&UiAction::new(fit, UiActionKind::ValueChanged)),
            None
        );
    }
}
