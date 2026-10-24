//! UI author document shell in the Workbench's one retained UiScene.
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{SharedFontAtlas, SharedImageAtlas, Theme, WidgetFactoryRegistry, WidgetRef};

use crate::author_view::UiAuthorSurface;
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
    author_cursor: Option<cell_project::ProjectEditCursor>,
}

impl UiDocument {
    pub fn new_with_theme(
        theme: &Theme,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
    ) -> (WidgetRef, Self) {
        let views = UiAuthorViews::new();
        views.set_theme(*theme).expect("validated Host theme");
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
        (
            root,
            Self {
                views,
                template,
                author_revision: None,
                author_cursor: None,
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

    pub fn sync_author_with_cursor(
        &mut self,
        document: Option<&LayoutDocument>,
        revision: u64,
        font_receipt: Option<&UiFontReceipt>,
        cursor: Option<cell_project::ProjectEditCursor>,
    ) {
        if self.author_cursor == cursor {
            self.sync_author(document, revision, font_receipt);
        } else {
            // A recurrent author revision is not a root identity. Without an
            // exact receipt edge, install the independently authorized source.
            self.views
                .set_document(document.cloned().map(Arc::new), revision);
            self.author_revision = Some(revision);
        }
        self.author_cursor = cursor;
        self.views.bind_author_cursor(cursor);
    }

    /// Install small slices only after the Host has consumed acceptance and
    /// obtained them from the exact new author root. A failed projection never
    /// causes another author command.
    pub fn sync_property_receipt(&mut self, receipt: &crate::UiPropertyReceipt) -> bool {
        if self.author_cursor == Some(receipt.after_cursor)
            && self.author_revision == Some(receipt.after_revision)
        {
            return self.views.apply_property_receipt(receipt);
        }
        if self.author_revision != Some(receipt.before_revision)
            || self
                .author_cursor
                .is_some_and(|cursor| cursor != receipt.before_cursor)
            || !self.views.apply_property_receipt(receipt)
        {
            return false;
        }
        self.author_revision = Some(receipt.after_revision);
        self.author_cursor = Some(receipt.after_cursor);
        true
    }
    pub fn sync_embedded_content_receipt(
        &mut self,
        receipt: &crate::UiEmbeddedContentReceipt,
    ) -> bool {
        if !self.views.apply_embedded_content_receipt(receipt) {
            return false;
        }
        self.author_revision = Some(receipt.after_revision);
        self.author_cursor = Some(receipt.after_cursor);
        true
    }

    pub fn template_output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }

    /// App owns the Layout/Logic canvas composition and final focus handoff.
    /// Call Inspector cancellation before this; no author request is discarded here.
    pub fn prepare_surface_change(
        &self,
        scene: &mut eui::UiScene,
        surface: UiAuthorSurface,
    ) -> bool {
        if !self.views.set_surface(surface) {
            return false;
        }
        self.views.cancel_canvas_drafts(scene);
        self.views.invalidate_changed_views(scene);
        true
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
    use crate::author_view::{UiAuthorMode, UiAuthorToolbarAction};

    #[test]
    fn two_ui_documents_have_distinct_canvas_ids_and_no_local_tools() {
        let font = eui::FontAtlas::default_shared();
        let images = eui::UiTextureAtlas::default_shared();
        let (_, first) = UiDocument::new_with_theme(&Theme::dark(), font.clone(), images.clone());
        let (_, second) = UiDocument::new_with_theme(&Theme::dark(), font, images);
        assert!(first.template.id("ui-author-canvas").is_some());
        assert_ne!(
            first.template.id("ui-author-canvas"),
            second.template.id("ui-author-canvas")
        );
        for name in [
            "ui-author-toolbar",
            "ui-main-tools",
            "ui-tool-layer",
            "ui-tool-design",
            "ui-tool-preview",
            "ui-tool-save",
            "ui-tool-zoom-out",
            "ui-tool-zoom-in",
            "ui-tool-viewport",
        ] {
            assert!(first.template.id(name).is_none());
            assert!(second.template.id(name).is_none());
        }
    }

    #[test]
    fn titlebar_save_retains_author_revision_and_original_capability_gates() {
        let (_, mut document) = UiDocument::new_with_theme(
            &Theme::dark(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
        );
        assert!(!document.views.toolbar_state().save_enabled);
        assert!(
            !document
                .views
                .activate_titlebar_action(UiAuthorToolbarAction::Save)
        );
        let author = LayoutDocument::new(
            "Panel",
            ui_editor::layout_document::UiLayoutNode::new("CanvasPanel"),
        );
        document.sync_author(Some(&author), 23, None);
        assert!(document.views.activate_titlebar_mode(UiAuthorMode::Preview));
        assert!(document.views.toolbar_state().save_enabled);
        assert!(
            document
                .views
                .activate_titlebar_action(UiAuthorToolbarAction::Save)
        );
        assert!(matches!(document.views.drain_actions().as_slice(),
            [crate::UiAuthorAction::Save { root, revision: 23 }] if *root == author.root));
        assert_eq!(document.views.mode(), UiAuthorMode::Preview);
        for (read_only, busy) in [(true, false), (false, true)] {
            document.views.set_read_only(read_only);
            document.views.set_busy(busy);
            assert!(!document.views.toolbar_state().save_enabled);
            assert!(
                !document
                    .views
                    .activate_titlebar_action(UiAuthorToolbarAction::Save)
            );
            assert!(document.views.drain_actions().is_empty());
        }
    }

    #[test]
    fn document_canvas_occupies_full_content_and_receives_former_toolbar_region_input() {
        let (root, document) = UiDocument::new_with_theme(
            &Theme::dark(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
        );
        let canvas = document.template.id("ui-author-canvas").unwrap();
        let mut scene = eui::UiScene::from_boxed(root);
        let size = math::Vec2::new(800., 600.);
        scene.update(size, eui::UiInput::default());
        assert_eq!(scene.root().id(), canvas);
        assert_eq!(
            scene.root().bounds(),
            math::Rect::from_min_max(math::Vec2::ZERO, size)
        );
        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: math::Vec2::new(24., 24.),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(scene.focused_widget(), Some(canvas));
    }
}
