//! UI author document shell in the Workbench's one retained UiScene.
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{SharedFontAtlas, SharedImageAtlas, Theme, WidgetFactoryRegistry, WidgetRef};

use crate::{UiAuthorViews, UiFontReceipt};
use std::sync::Arc;
use ui_editor::layout_document::LayoutDocument;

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
    author_revision: Option<u64>,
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
        (
            root,
            Self {
                views,
                template,
                author_revision: None,
            },
        )
    }

    /// The Host supplies an authorized body and an identity-checked receipt.
    /// Sidebar rebinding and tab activation never install a second author body.
    pub fn sync_author(
        &mut self,
        document: Option<&LayoutDocument>,
        revision: u64,
        font_receipt: Option<&UiFontReceipt>,
    ) {
        if self.author_revision == Some(revision) {
            return;
        }
        let patched = font_receipt.is_some_and(|receipt| {
            self.author_revision == Some(receipt.before_revision)
                && revision == receipt.after_revision
                && self.views.apply_font_receipt(receipt)
        });
        if !patched {
            self.views
                .set_document(document.cloned().map(Arc::new), revision);
        }
        self.author_revision = Some(revision);
    }

    pub fn template_output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }
}

impl Drop for UiDocument {
    fn drop(&mut self) {
        // Sidebar handles may outlive the tab, but must not keep its preview or
        // unsent actions alive after the owning document is removed.
        self.views.set_document(None, 0);
        self.views.set_read_only(true);
        self.views.drain_actions();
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
        for name in ["ui-tool-save", "ui-tool-viewport"] {
            assert_ne!(first.template.id(name), second.template.id(name));
        }
    }

    #[test]
    fn local_save_retains_author_revision_and_titlebar_mode_has_no_local_duplicate() {
        let (root, mut document) = UiDocument::new_with_theme(
            &Theme::dark(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
        );
        assert!(document.template.id("ui-tool-design").is_none());
        assert!(document.template.id("ui-tool-preview").is_none());
        let save = document.template.id("ui-tool-save").unwrap();
        let mut scene = eui::UiScene::from_boxed(root);
        let size = math::Vec2::new(800., 600.);
        scene.update(size, eui::UiInput::default());
        assert!(
            !scene
                .with_widget(save, |widget| widget.is_enabled())
                .unwrap()
        );
        let author = LayoutDocument::new(
            "Panel",
            ui_editor::layout_document::UiLayoutNode::new("CanvasPanel"),
        );
        document.sync_author(Some(&author), 23, None);
        assert!(
            document
                .views
                .activate_titlebar_mode(crate::author_view::UiAuthorMode::Preview)
        );
        scene.update(size, eui::UiInput::default());
        let bounds = scene.with_widget(save, |widget| widget.bounds()).unwrap();
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: (bounds.min + bounds.max) * 0.5,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        assert!(matches!(document.views.drain_actions().as_slice(),
            [crate::UiAuthorAction::Save { root, revision: 23 }] if *root == author.root));
        assert_eq!(
            document.views.mode(),
            crate::author_view::UiAuthorMode::Preview
        );
        for (read_only, busy) in [(true, false), (false, true)] {
            document.views.set_read_only(read_only);
            document.views.set_busy(busy);
            assert!(
                scene
                    .with_widget_mut(save, |widget| widget
                        .perform_semantics_action(save, &eui::SemanticsAction::Activate))
                    .flatten()
                    .is_none()
            );
            assert!(document.views.drain_actions().is_empty());
        }
    }

    #[test]
    fn declared_toolbar_preserves_four_local_cells_at_compact_widths() {
        let (root, document) = UiDocument::new_with_theme(
            &Theme::dark(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
        );
        let toolbar = document.template.id("ui-author-toolbar").unwrap();
        let buttons = [
            "ui-tool-save",
            "ui-tool-zoom-out",
            "ui-tool-zoom-in",
            "ui-tool-viewport",
        ]
        .map(|name| document.template.id(name).unwrap());
        let mut scene = eui::UiScene::from_boxed(root);
        for width in [338., 307., 240., 150.] {
            let bounds = math::Rect::from_min_max(
                math::Vec2::new(30., 20.),
                math::Vec2::new(30. + width, 56.),
            );
            scene.with_widget_mut_preserving_structure(toolbar, |widget| {
                widget.arrange_in_slot(bounds);
            });
            for id in buttons {
                let cell = scene.with_widget(id, |widget| widget.bounds()).unwrap();
                assert!(cell.min.x >= bounds.min.x && cell.max.x <= bounds.max.x);
                assert_eq!(cell.height(), 36.);
            }
            let first = scene
                .with_widget(buttons[0], |widget| widget.bounds())
                .unwrap();
            assert_eq!(first.width(), if width < 308. { width / 4. } else { 60. });
        }
    }
}
