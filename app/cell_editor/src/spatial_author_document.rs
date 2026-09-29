//! App composition only: Scene/Prefab content and its owning author graph.
use blueprint_editor_frontend::document::BlueprintDocument;
use eui::{LayoutConstraints, Renderer, Widget, WidgetId, WidgetRef, WidgetVisibility};
use math::{Rect, Vec2};
use std::{cell::Cell, rc::Rc};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SceneAuthorSurface {
    Layout,
    Logic,
}
type SharedSurface = Rc<Cell<SceneAuthorSurface>>;
pub(crate) struct SpatialAuthorView {
    pub logic: BlueprintDocument,
    pub surface: SharedSurface,
    pub layout_root: WidgetId,
    local_form: WidgetId,
    local_context: Option<crate::blueprint_actions::BlueprintEditContext>,
    local_choices: Vec<(String, cell_semantics::SemanticRef)>,
}
impl SpatialAuthorView {
    pub fn wrap(layout: WidgetRef, theme: &eui::Theme) -> (WidgetRef, Self) {
        let layout_root = layout.id();
        let (logic_root, logic) = BlueprintDocument::new_with_theme(theme);
        let logic_root = LocalReferenceForm::new(logic_root);
        let local_form = logic_root.id();
        let surface = Rc::new(Cell::new(SceneAuthorSurface::Layout));
        let root = Box::new(AuthorSurfaces {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            children: [
                SurfaceLayer::new(layout, surface.clone(), SceneAuthorSurface::Layout),
                SurfaceLayer::new(
                    Box::new(logic_root),
                    surface.clone(),
                    SceneAuthorSurface::Logic,
                ),
            ],
        });
        (
            root,
            Self {
                logic,
                surface,
                layout_root,
                local_form,
                local_context: None,
                local_choices: Vec::new(),
            },
        )
    }
}
struct SurfaceLayer {
    id: WidgetId,
    child: WidgetRef,
    views: SharedSurface,
    surface: SceneAuthorSurface,
    bounds: Rect,
    dirty: bool,
    last: SceneAuthorSurface,
}
impl SurfaceLayer {
    fn new(child: WidgetRef, views: SharedSurface, surface: SceneAuthorSurface) -> Self {
        let last = views.get();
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
        if self.views.get() == self.surface {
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
        visit(self.child.as_ref());
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        visit(self.child.as_mut());
    }
    fn hit_test_behavior(&self) -> eui::HitTestBehavior {
        eui::HitTestBehavior::ChildrenOnly
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.last != self.views.get() || self.child.is_dirty()
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.last = self.views.get();
        self.child.mark_clean();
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
    fn hit_test_behavior(&self) -> eui::HitTestBehavior {
        eui::HitTestBehavior::ChildrenOnly
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.children.iter().any(Widget::is_dirty)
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

/// A local-reference form; selection is disposable view state, confirmation is one Command.
struct LocalReferenceForm {
    id: WidgetId,
    bounds: Rect,
    label: eui::Label,
    choice: eui::Select,
    add: eui::Button,
    canvas: WidgetRef,
}
impl LocalReferenceForm {
    fn new(canvas: WidgetRef) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            label: eui::Label::new("局部目标"),
            choice: eui::Select::new(Vec::new()),
            add: eui::Button::new("添加引用"),
            canvas,
        }
    }
}
impl Widget for LocalReferenceForm {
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
        let height = 36f32.min(rect.height().max(0.));
        let width = rect.width().max(0.);
        let label = 64f32.min(width * 0.2);
        let button = 84f32.min(width * 0.25);
        self.label.arrange_in_slot(Rect::from_min_max(
            rect.min,
            rect.min + Vec2::new(label, height),
        ));
        self.choice.arrange_in_slot(Rect::from_min_max(
            rect.min + Vec2::new(label, 0.),
            rect.min + Vec2::new(width - button, height),
        ));
        self.add.arrange_in_slot(Rect::from_min_max(
            rect.min + Vec2::new(width - button, 0.),
            rect.min + Vec2::new(width, height),
        ));
        self.canvas.arrange_in_slot(Rect::from_min_max(
            rect.min + Vec2::new(0., height),
            rect.max,
        ));
    }
    fn render(&self, r: &mut Renderer) {
        self.visit_children(&mut |child| r.render_widget(child));
    }
    fn visit_children(&self, f: &mut dyn FnMut(&dyn Widget)) {
        f(&self.label);
        f(&self.choice);
        f(&self.add);
        f(self.canvas.as_ref());
    }
    fn visit_children_mut(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.label);
        f(&mut self.choice);
        f(&mut self.add);
        f(self.canvas.as_mut());
    }
    fn hit_test_behavior(&self) -> eui::HitTestBehavior {
        eui::HitTestBehavior::ChildrenOnly
    }
    fn is_dirty(&self) -> bool {
        self.label.is_dirty()
            || self.choice.is_dirty()
            || self.add.is_dirty()
            || self.canvas.is_dirty()
    }
    fn mark_clean(&mut self) {
        self.label.mark_clean();
        self.choice.mark_clean();
        self.add.mark_clean();
        self.canvas.mark_clean();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
impl SpatialAuthorView {
    pub fn sync_local_choices(
        &mut self,
        ui: &mut eui::DeclarativeUi,
        context: Option<crate::blueprint_actions::BlueprintEditContext>,
        choices: impl Iterator<Item = (String, cell_semantics::SemanticRef)>,
        writable: bool,
    ) {
        let changed = self.local_context != context;
        self.local_context = context;
        if changed {
            self.local_choices = choices.collect();
        }
        let update = |widget: &mut dyn Widget| {
            let form = widget
                .as_any_mut()
                .downcast_mut::<LocalReferenceForm>()
                .unwrap();
            if changed {
                form.choice = eui::Select::from_options(
                    self.local_choices
                        .iter()
                        .enumerate()
                        .map(|(index, c)| {
                            eui::SelectOption::new(format!("local:{index}"), c.0.clone())
                        })
                        .collect(),
                );
                form.add = eui::Button::new("添加引用");
            }
            form.add
                .set_enabled(writable && context.is_some() && form.choice.selected().is_some());
        };
        if changed {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(self.local_form, update);
        } else {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.local_form, update);
        }
    }
    pub fn local_reference_action(
        &self,
        ui: &eui::DeclarativeUi,
        action: &eui::UiAction,
    ) -> Option<(
        crate::blueprint_actions::BlueprintEditContext,
        String,
        cell_semantics::SemanticRef,
    )> {
        if self.surface.get() != SceneAuthorSurface::Logic
            || action.kind != eui::UiActionKind::Activated
        {
            return None;
        }
        let context = self.local_context?;
        let index = ui
            .runtime()
            .scene()
            .with_widget(self.local_form, |w| {
                let f = w.as_any().downcast_ref::<LocalReferenceForm>()?;
                (action.source == f.add.id())
                    .then(|| f.choice.selected())
                    .flatten()
            })
            .flatten()?;
        let (name, target) = self.local_choices.get(index)?;
        Some((context, name.clone(), target.clone()))
    }
}

#[cfg(test)]
impl SpatialAuthorView {
    pub(crate) fn local_controls(&self, ui: &eui::DeclarativeUi) -> (WidgetId, WidgetId) {
        ui.runtime()
            .scene()
            .with_widget(self.local_form, |widget| {
                let form = widget
                    .as_any()
                    .downcast_ref::<LocalReferenceForm>()
                    .unwrap();
                (form.choice.id(), form.add.id())
            })
            .unwrap()
    }
}
