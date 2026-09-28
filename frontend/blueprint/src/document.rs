//! Retained Blueprint document canvas, without author ownership.
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{DeclarativeUi, Theme, UiAction, WidgetRef};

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
    template: TemplateInstance,
}

pub struct BlueprintToolbarState<'a> {
    // Compatibility snapshot for existing Host integrations. The document has
    // no local toolbar; all command presentation belongs to the window TitleBar.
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
        views
            .register_factories(&mut factories)
            .expect("Blueprint canvas factory");
        let mut template = DOCUMENT_TEMPLATE.with(|parsed| {
            parsed
                .instantiate(&factories, theme)
                .expect("Blueprint document build")
        });
        let root = template.take_root();
        assert_eq!(template.id("blueprint-canvas"), Some(root.id()));
        (root, Self { views, template })
    }

    pub fn template_output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }

    pub fn command_for(&self, _action: &UiAction) -> Option<&'static str> {
        None
    }

    pub fn sync_toolbar(&self, _ui: &mut DeclarativeUi, _state: BlueprintToolbarState<'_>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_canvas_ids_are_local_to_each_document() {
        let (left_root, left) = BlueprintDocument::new();
        let (right_root, right) = BlueprintDocument::new();
        assert_ne!(left_root.id(), right_root.id());
        assert_eq!(left.template.id("blueprint-canvas"), Some(left_root.id()));
        assert_eq!(right.template.id("blueprint-canvas"), Some(right_root.id()));
        assert_ne!(
            left.template.id("blueprint-canvas"),
            right.template.id("blueprint-canvas")
        );
    }

    #[test]
    fn document_is_a_canvas_without_local_tool_controls() {
        let (root, document) = BlueprintDocument::new();
        assert_eq!(root.semantics().label.as_deref(), Some("Blueprint 画布"));
        for name in [
            "blueprint-document",
            "blueprint-toolbar",
            "blueprint-main-tools",
            "blueprint-tool-layer",
            "blueprint-save",
            "blueprint-undo",
            "blueprint-redo",
            "blueprint-fit",
            "blueprint-run",
            "blueprint-stop",
            "blueprint-run-status",
        ] {
            assert_eq!(document.template.id(name), None);
        }
        assert_eq!(
            document.command_for(&UiAction::new(root.id(), eui::UiActionKind::Activated)),
            None
        );
    }
}
