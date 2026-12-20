//! Composition of two independent author frontends for one UI asset.
//! ProjectSession remains the only owner of UI and behavior bytes.
use blueprint_editor_frontend::document::BlueprintDocument;
use eui::{BuildOutput, WidgetRef};
use eui_components::{ViewSwitcher, ViewSwitcherLayer};
#[cfg(not(target_arch = "wasm32"))]
use std::{cell::Cell, rc::Rc};
use ui_editor_frontend::{author_view::UiAuthorSurface, document::UiDocument};
#[cfg(test)]
use ui_editor_frontend::UiAuthorViews;

pub(crate) struct UiEditorDocument {
    pub layout: UiDocument,
    pub logic: BlueprintDocument,
    canvas_grid: render::UiGridTarget,
    #[cfg(not(target_arch = "wasm32"))]
    layout_frame: Rc<LayoutFrame>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct LayoutFrame {
    installed_revision: Cell<Option<u64>>,
    painted_revision: Cell<Option<u64>>,
}
impl std::ops::Deref for UiEditorDocument {
    type Target = UiDocument;
    fn deref(&self) -> &UiDocument {
        &self.layout
    }
}
impl std::ops::DerefMut for UiEditorDocument {
    fn deref_mut(&mut self) -> &mut UiDocument {
        &mut self.layout
    }
}
impl UiEditorDocument {
    pub fn new_with_theme(
        theme: &eui::Theme,
        font: eui::SharedFontAtlas,
        images: eui::SharedImageAtlas,
    ) -> (WidgetRef, Self) {
        let (layout_root, layout) = UiDocument::new_with_theme(theme, font, images);
        let (logic_root, logic) = BlueprintDocument::new_with_theme(theme);
        let views = layout.views.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let layout_frame = Rc::new(LayoutFrame::default());
        let layout_views = views.clone();
        let logic_views = views.clone();
        let switcher = ViewSwitcher::new(vec![
            ViewSwitcherLayer::new(layout_root, UiAuthorSurface::Layout, move || {
                layout_views.surface()
            }),
            ViewSwitcherLayer::new(logic_root, UiAuthorSurface::Logic, move || {
                logic_views.surface()
            }),
        ]);
        #[cfg(not(target_arch = "wasm32"))]
        let switcher = {
            let paint_frame = Rc::clone(&layout_frame);
            let paint_views = views;
            switcher.with_on_paint(move |surface, bounds| {
                if surface == UiAuthorSurface::Layout
                    && bounds.width() > 0.0
                    && bounds.height() > 0.0
                    && paint_views.geometry_generation().is_some()
                {
                    paint_frame
                        .painted_revision
                        .set(paint_frame.installed_revision.get());
                }
            })
        };
        let root: WidgetRef = Box::new(switcher);
        (
            root,
            Self {
                layout,
                logic,
                canvas_grid: render::UiGridTarget::default(),
                #[cfg(not(target_arch = "wasm32"))]
                layout_frame,
            },
        )
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn observe_layout_revision(&self, revision: u64) {
        self.layout_frame.installed_revision.set(Some(revision));
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn layout_painted(&self, revision: u64) -> bool {
        self.layout_frame.painted_revision.get() == Some(revision)
    }
    pub fn encode_layout_grid(
        &mut self,
        frame: &mut eui_winit::UiGpuFrame<'_>,
    ) -> Result<bool, String> {
        self.layout.views.enable_gpu_grid();
        let Some(grid) = self.layout.views.painted_canvas_grid() else {
            return Ok(false);
        };
        // 透明叠层：不能用蓝图的实底遮挡设计器的画板。
        let style = render::UiGridStyle::author_canvas(
            math::Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            grid.minor_color,
            grid.major_color,
            grid.axis_color,
        );
        self.canvas_grid.encode(
            frame.context,
            frame.encoder,
            frame.images,
            grid.image,
            frame.scale_factor,
            grid.bounds,
            grid.view_origin,
            grid.zoom,
            style,
            None,
        )
    }

    pub fn template_outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        vec![
            self.layout.template_output_mut(),
            self.logic.template_output_mut(),
        ]
    }
}
#[cfg(all(test, not(target_arch = "wasm32")))]
mod open_paint_tests {
    use super::*;
    use math::Vec2;
    use ui_editor::layout_document::{LayoutDocument, UiLayoutNode};

    #[test]
    fn document_open_paint_requires_the_rendered_layout() {
        let host = eui::UiScene::new(eui::Label::new("Host"));
        let font = host.font_atlas();
        let images = host.image_atlas();
        let (root, mut editor) =
            UiEditorDocument::new_with_theme(&host.theme(), font.clone(), images.clone());
        let mut scene = eui::UiScene::from_boxed_with_shared_resources(root, font, images);
        let revision = 1;
        let size = Vec2::new(900., 600.);
        editor.observe_layout_revision(revision);
        scene.render(size);
        assert!(!editor.layout_painted(revision));

        let mut node = UiLayoutNode::new("Label");
        node.text = "Main author layout".into();
        let layout = LayoutDocument::new("Main", node);
        editor.sync_author(Some(&layout), revision, None);
        assert!(!editor.layout_painted(revision));
        editor.views.invalidate_changed_views(&mut scene);
        scene.render(size);
        assert!(editor.layout_painted(revision));
        assert!(!editor.layout_painted(revision + 1));
    }
}

#[cfg(test)]
#[path = "ui/retained_surface_test_support.rs"]
mod retained_surface_test_support;
#[cfg(test)]
#[test]
fn retained_surface_invalidation_preserves_hidden_debt_and_active_child_paint() {
    retained_surface_test_support::exercise(|layout, logic| {
        let views = UiAuthorViews::new();
        let layout_views = views.clone();
        let logic_views = views.clone();
        let root = ViewSwitcher::new(vec![
            ViewSwitcherLayer::new(layout, UiAuthorSurface::Layout, move || {
                layout_views.surface()
            }),
            ViewSwitcherLayer::new(logic, UiAuthorSurface::Logic, move || {
                logic_views.surface()
            }),
        ]);
        (
            Box::new(root),
            Box::new(move |logic| {
                views.set_surface(if logic {
                    UiAuthorSurface::Logic
                } else {
                    UiAuthorSurface::Layout
                });
            }),
        )
    });
}
