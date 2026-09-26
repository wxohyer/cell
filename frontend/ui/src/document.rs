//! UI author document shell in the Workbench's one retained UiScene.
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{SharedFontAtlas, SharedImageAtlas, Theme, WidgetFactoryRegistry, WidgetRef};

use crate::UiAuthorViews;

thread_local! {
    static DOCUMENT_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "ui", "document", 1,
        include_str!("../ui/document.eui.xml"),
        include_str!("../ui/document.eui.css"),
    ).expect("valid UI author document template");
}

pub struct UiDocument {
    pub views: UiAuthorViews,
    template: TemplateInstance,
}

impl UiDocument {
    pub fn new_with_theme(
        theme: &Theme,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
    ) -> (WidgetRef, Self) {
        let views = UiAuthorViews::new();
        views.set_resources(font, images);
        let mut factories = WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories)
            .expect("UI document factories");
        views
            .register_factories(&mut factories)
            .expect("UI author view factories");
        let mut template = DOCUMENT_TEMPLATE.with(|parsed| {
            parsed
                .instantiate(&factories, theme)
                .expect("UI author document build")
        });
        let root = template.take_root();
        assert!(root.as_any().is::<eui_components::ViewportTools>());
        (root, Self { views, template })
    }

    pub fn template_output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_ui_documents_have_distinct_canvas_and_toolbar_ids() {
        let font = eui::FontAtlas::default_shared();
        let images = eui::UiTextureAtlas::default_shared();
        let (_, first) = UiDocument::new_with_theme(&Theme::dark(), font.clone(), images.clone());
        let (_, second) = UiDocument::new_with_theme(&Theme::dark(), font, images);
        for name in ["ui-author-canvas", "ui-author-toolbar", "ui-main-tools"] {
            assert_ne!(first.template.id(name), second.template.id(name));
        }
    }
}
