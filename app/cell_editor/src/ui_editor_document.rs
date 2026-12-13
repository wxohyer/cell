//! Composition of two independent author frontends for one UI asset.
//! ProjectSession remains the only owner of UI and behavior bytes.
use eui::{WidgetExt, WidgetSurface};
use blueprint_editor_frontend::document::BlueprintDocument;
use eui::{
    BuildOutput, LayoutConstraints, Renderer, Widget, WidgetId, WidgetRef, WidgetVisibility,
};
use math::{Rect, Vec2};
#[cfg(not(target_arch = "wasm32"))]
use std::{cell::Cell, rc::Rc};
use ui_editor_frontend::{UiAuthorViews, author_view::UiAuthorSurface, document::UiDocument};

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
        let root = Box::new(AuthorSurfaces {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            #[cfg(not(target_arch = "wasm32"))]
            layout_frame: Rc::clone(&layout_frame),
            children: [
                SurfaceLayer::new(layout_root, views.clone(), UiAuthorSurface::Layout),
                SurfaceLayer::new(logic_root, views, UiAuthorSurface::Logic),
            ],
        });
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
        let style = render::UiGridStyle {
            background: math::Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            minor_line: math::Color32::from_rgb(
                grid.minor_color.r(),
                grid.minor_color.g(),
                grid.minor_color.b(),
            ),
            major_line: math::Color32::from_rgb(
                grid.major_color.r(),
                grid.major_color.g(),
                grid.major_color.b(),
            ),
            axis_x: math::Color32::from_rgb(
                grid.axis_color.r(),
                grid.axis_color.g(),
                grid.axis_color.b(),
            ),
            axis_y: math::Color32::from_rgb(
                grid.axis_color.r(),
                grid.axis_color.g(),
                grid.axis_color.b(),
            ),
            minor_opacity: f32::from(grid.minor_color.a()) / 255.0,
            major_opacity: f32::from(grid.major_color.a()) / 255.0,
            axis_opacity: f32::from(grid.axis_color.a()) / 255.0,
            major_interval: 5.0,
            minor_line_width: 0.45,
            minor_line_total_width: 0.85,
            major_line_width: 0.65,
            major_line_total_width: 1.25,
            pattern: render::UiGridPattern::Lines,
        };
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
struct SurfaceLayer {
    id: WidgetId,
    child: WidgetRef,
    views: UiAuthorViews,
    surface: UiAuthorSurface,
    bounds: Rect,
    dirty: bool,
    last: UiAuthorSurface,
}
impl SurfaceLayer {
    fn new(child: WidgetRef, views: UiAuthorViews, surface: UiAuthorSurface) -> Self {
        let last = views.surface();
        Self {
            id: WidgetId::new_v4(),
            child,
            views,
            surface,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            last,
        }
    }
}
impl Widget for SurfaceLayer {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        self.child.preferred_size()
    }
    fn measure(&self, input: LayoutConstraints) -> Vec2 {
        if self.visibility().participates_in_layout() {
            self.child.measure(input)
        } else {
            Vec2::ZERO
        }
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn render(&self, renderer: &mut Renderer) {
        if self.visibility().is_visible() {
            renderer.render_widget(self.child.as_ref());
        }
    }
    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        if self.visibility().participates_in_layout() {
            visit(self.child.as_ref());
        }
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        if self.visibility().participates_in_layout() {
            visit(self.child.as_mut());
        }
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.last != self.views.surface() {
            // Showing/hiding a retained surface changes active geometry and focus.
            eui::WidgetInvalidation::Layout
        } else if self.dirty {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.last = self.views.surface();
        if self.visibility().participates_in_layout() {
            self.child.mark_clean();
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            visibility: {

        if self.views.surface() == self.surface {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        }
    
},
            hit_test_behavior: eui::HitTestBehavior::ChildrenOnly,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for SurfaceLayer {
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(1)
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        (index == 0).then_some(self.child.as_ref())
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0 {
            Some(self.child.as_mut())
        } else {
            None
        }
    }
}

impl eui::WidgetSurface for SurfaceLayer {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        self.child.arrange_in_slot(rect);
        self.dirty = true;
    }
    fn visit_all_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        visit(self.child.as_ref());
    }
    fn visit_all_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        visit(self.child.as_mut());
    }
}
struct AuthorSurfaces {
    id: WidgetId,
    bounds: Rect,
    children: [SurfaceLayer; 2],
    dirty: bool,
    #[cfg(not(target_arch = "wasm32"))]
    layout_frame: Rc<LayoutFrame>,
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod open_paint_tests {
    use super::*;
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
impl Widget for AuthorSurfaces {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(640., 480.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn render(&self, renderer: &mut Renderer) {
        for child in &self.children {
            if child.visibility().is_visible() {
                renderer.render_widget(child);
                #[cfg(not(target_arch = "wasm32"))]
                if child.surface == UiAuthorSurface::Layout
                    && child.bounds.width() > 0.0
                    && child.bounds.height() > 0.0
                    && child.views.geometry_generation().is_some()
                {
                    self.layout_frame
                        .painted_revision
                        .set(self.layout_frame.installed_revision.get());
                }
            }
        }
    }
    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        for child in &self.children {
            visit(child);
        }
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        for child in &mut self.children {
            visit(child);
        }
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        // Child invalidation is summarized through the active tree. In
        // particular, an unpainted hidden Blueprint must not become Layout here.
        if self.dirty {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
            child.mark_clean();
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            hit_test_behavior: eui::HitTestBehavior::ChildrenOnly,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for AuthorSurfaces {
    // Preserve the exact visit_children slots, including the collapsed layer.
    // EUI validates visibility on the real path before consuming an action.
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(self.children.len())
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        self.children.get(index).map(|child| child as &dyn Widget)
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        self.children
            .get_mut(index)
            .map(|child| child as &mut dyn Widget)
    }
}

impl eui::WidgetSurface for AuthorSurfaces {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        for child in &mut self.children {
            child.arrange_in_slot(rect);
        }
        self.dirty = true;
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
        let root = AuthorSurfaces {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            #[cfg(not(target_arch = "wasm32"))]
            layout_frame: Rc::new(LayoutFrame::default()),
            children: [
                SurfaceLayer::new(layout, views.clone(), UiAuthorSurface::Layout),
                SurfaceLayer::new(logic, views.clone(), UiAuthorSurface::Logic),
            ],
        };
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
