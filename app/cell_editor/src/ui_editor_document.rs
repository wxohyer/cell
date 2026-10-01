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
    local_form: WidgetId,
    local_context: Option<crate::blueprint_actions::BlueprintEditContext>,
    local_choices: Vec<(String, cell_semantics::SemanticRef, bool, bool)>,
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
        let logic_root = crate::spatial_author_document::LocalReferenceForm::new_widget(logic_root);
        let local_form = logic_root.id();
        let views = layout.views.clone();
        let root = Box::new(AuthorSurfaces {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            children: [
                SurfaceLayer::new(layout_root, views.clone(), UiAuthorSurface::Layout),
                SurfaceLayer::new(Box::new(logic_root), views, UiAuthorSurface::Logic),
            ],
        });
        (
            root,
            Self {
                layout,
                logic,
                local_form,
                local_context: None,
                local_choices: Vec::new(),
            },
        )
    }
    pub fn sync_local_choices(
        &mut self,
        ui: &mut eui::DeclarativeUi,
        context: Option<crate::blueprint_actions::BlueprintEditContext>,
        choices: impl Iterator<Item = (String, cell_semantics::SemanticRef, bool, bool)>,
        writable: bool,
    ) {
        let choices: Vec<_> = choices.collect();
        let changed = self.local_context != context || self.local_choices != choices;
        self.local_context = context;
        self.local_choices = choices;
        let update = |widget: &mut dyn Widget| {
            let form = widget
                .as_any_mut()
                .downcast_mut::<crate::spatial_author_document::LocalReferenceForm>()
                .unwrap();
            if changed {
                form.choice.set_option_items(
                    self.local_choices
                        .iter()
                        .enumerate()
                        .map(|(i, (label, _, _, _))| {
                            eui::SelectOption::new(format!("local:{i}"), label)
                        })
                        .collect(),
                );
                form.choice.set_selected(None);
            }
            form.label.set_text(if !writable {
                "只读/忙碌"
            } else if self.local_choices.is_empty() {
                "没有宿主控件"
            } else {
                "宿主控件"
            });
            let ready = writable && context.is_some() && form.choice.selected().is_some();
            form.add.set_enabled(ready);
            let readable = form
                .choice
                .selected()
                .and_then(|i| self.local_choices.get(i))
                .is_some_and(|choice| match form.operation.selected() {
                    Some(0) => choice.2,
                    Some(1) => choice.3,
                    _ => false,
                });
            form.operation_add.set_enabled(ready && readable);
            if ready && form.operation.selected().is_some() && !readable {
                form.label.set_text("不支持此读取");
            }
            form.choice.set_enabled(writable && context.is_some());
            form.operation.set_enabled(writable && context.is_some());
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
    pub fn local_selection_action(
        &mut self,
        ui: &mut eui::DeclarativeUi,
        action: &eui::UiAction,
        writable: bool,
    ) -> bool {
        if self.layout.views.surface() != UiAuthorSurface::Logic
            || action.kind != eui::UiActionKind::SelectionChanged
        {
            return false;
        }
        let owns = ui
            .runtime()
            .scene()
            .with_widget(self.local_form, |widget| {
                let form = widget
                    .as_any()
                    .downcast_ref::<crate::spatial_author_document::LocalReferenceForm>()
                    .unwrap();
                action.source == form.choice.id() || action.source == form.operation.id()
            })
            .unwrap_or(false);
        if owns {
            let choices = self.local_choices.clone();
            self.sync_local_choices(ui, self.local_context, choices.into_iter(), writable);
        }
        owns
    }
    pub fn local_action(
        &self,
        ui: &eui::DeclarativeUi,
        action: &eui::UiAction,
    ) -> Option<(
        crate::blueprint_actions::BlueprintEditContext,
        String,
        cell_semantics::SemanticRef,
        Option<&'static str>,
    )> {
        if self.layout.views.surface() != UiAuthorSurface::Logic
            || action.kind != eui::UiActionKind::Activated
        {
            return None;
        }
        let (index, operation) = ui
            .runtime()
            .scene()
            .with_widget(self.local_form, |w| {
                let f = w
                    .as_any()
                    .downcast_ref::<crate::spatial_author_document::LocalReferenceForm>()?;
                let operation = if action.source == f.add.id() {
                    None
                } else if action.source == f.operation_add.id() {
                    Some(*["ui.get_value", "ui.get_text"].get(f.operation.selected()?)?)
                } else {
                    return None;
                };
                Some((f.choice.selected()?, operation))
            })
            .flatten()?;
        let (label, target, value, text) = self.local_choices.get(index)?;
        if operation == Some("ui.get_value") && !value || operation == Some("ui.get_text") && !text
        {
            return None;
        }
        Some((
            self.local_context?,
            label.clone(),
            target.clone(),
            operation,
        ))
    }
    #[cfg(test)]
    pub(crate) fn local_controls(
        &self,
        ui: &eui::DeclarativeUi,
    ) -> (WidgetId, WidgetId, WidgetId, WidgetId) {
        ui.runtime()
            .scene()
            .with_widget(self.local_form, |widget| {
                let form = widget
                    .as_any()
                    .downcast_ref::<crate::spatial_author_document::LocalReferenceForm>()
                    .unwrap();
                (
                    form.choice.id(),
                    form.add.id(),
                    form.operation.id(),
                    form.operation_add.id(),
                )
            })
            .unwrap()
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
        visit(self.child.as_ref());
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        visit(self.child.as_mut());
    }
    fn hit_test_behavior(&self) -> eui::HitTestBehavior {
        eui::HitTestBehavior::ChildrenOnly
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.last != self.views.surface() || self.child.is_dirty()
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.last = self.views.surface();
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
