//! Composition of two independent author frontends for one UI asset.
//! ProjectSession remains the only owner of UI and behavior bytes.
use blueprint_editor_frontend::document::BlueprintDocument;
use eui::{
    BuildOutput, LayoutConstraints, Renderer, Widget, WidgetId, WidgetRef, WidgetVisibility,
};
use math::{Rect, Vec2};
use ui_editor_frontend::{UiAuthorViews, author_view::UiAuthorSurface, document::UiDocument};

pub(crate) struct UiEditorDocument {
    pub layout: UiDocument,
    pub logic: BlueprintDocument,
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
        let root = Box::new(AuthorSurfaces {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            children: [
                SurfaceLayer::new(layout_root, views.clone(), UiAuthorSurface::Layout),
                SurfaceLayer::new(logic_root, views, UiAuthorSurface::Logic),
            ],
        });
        (root, Self { layout, logic })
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
    fn layout_support(&self) -> eui::layout::LayoutSupport {
        eui::layout::LayoutSupport::Slot
    }
    fn visibility(&self) -> WidgetVisibility {
        if self.views.surface() == self.surface {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        }
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        self.child.arrange_in_slot(rect);
        self.dirty = true;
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
    fn visit_all_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        visit(self.child.as_ref());
    }
    fn visit_all_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        visit(self.child.as_mut());
    }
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
    fn hit_test_behavior(&self) -> eui::HitTestBehavior {
        eui::HitTestBehavior::ChildrenOnly
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.last != self.views.surface()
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
}
struct AuthorSurfaces {
    id: WidgetId,
    bounds: Rect,
    children: [SurfaceLayer; 2],
    dirty: bool,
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
    fn layout_support(&self) -> eui::layout::LayoutSupport {
        eui::layout::LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        for child in &mut self.children {
            child.arrange_in_slot(rect);
        }
        self.dirty = true;
    }
    fn render(&self, renderer: &mut Renderer) {
        for child in &self.children {
            if child.visibility().is_visible() {
                renderer.render_widget(child);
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
    fn hit_test_behavior(&self) -> eui::HitTestBehavior {
        eui::HitTestBehavior::ChildrenOnly
    }
    fn is_dirty(&self) -> bool {
        self.dirty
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
