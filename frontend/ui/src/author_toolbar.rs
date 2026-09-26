//! Six declaratively declared UI editor tools with the current compact layout.
use crate::author_view::State;
use cell_icons::IconRef;
use editor_ui_shared::input_intent as editor_input;
use eui::layout::LayoutSupport;
use eui::{EventContext, Renderer, UiEvent, UiEventPhase, Widget, WidgetId};
use math::{Color32, Rect, Vec2};
use std::{cell::RefCell, rc::Rc};

pub(super) struct AuthorToolbar {
    id: WidgetId,
    bounds: Rect,
    children: Vec<eui::WidgetRef>,
    state: Rc<RefCell<State>>,
    painted_epoch: u64,
    dirty: bool,
}

impl AuthorToolbar {
    pub(super) fn new(children: Vec<eui::WidgetRef>, state: Rc<RefCell<State>>) -> Self {
        assert_eq!(children.len(), 6);
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            children,
            state,
            painted_epoch: 0,
            dirty: true,
        }
    }
}

impl Widget for AuthorToolbar {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(450., 36.)
    }
    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        let width = rect.width().max(0.);
        let compact = width < 420.;
        let positions = [0., 56., 112., 172., 204., 236., width];
        for (index, child) in self.children.iter_mut().enumerate() {
            let (start, end) = if compact {
                (index as f32 * width / 6., (index + 1) as f32 * width / 6.)
            } else {
                (positions[index], positions[index + 1])
            };
            child
                .as_any_mut()
                .downcast_mut::<AuthorToolButton>()
                .expect("declared UI toolbar child")
                .compact = compact;
            child.arrange_in_slot(Rect::from_min_max(
                rect.min + Vec2::new(start, 0.),
                rect.min + Vec2::new(end, rect.height()),
            ));
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for child in &self.children {
            visitor(child.as_ref());
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for child in &mut self.children {
            visitor(child.as_mut());
        }
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.painted_epoch != self.state.borrow().toolbar_epoch()
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.painted_epoch = self.state.borrow().toolbar_epoch();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(Color32::from_rgb(28, 30, 35)), None);
        renderer.push_clip(self.bounds);
        for child in &self.children {
            renderer.render_widget(child.as_ref());
        }
        renderer.pop_clip();
    }
}

pub(super) struct AuthorToolButton {
    id: WidgetId,
    bounds: Rect,
    index: usize,
    label: String,
    icon: IconRef,
    state: Rc<RefCell<State>>,
    compact: bool,
    painted_epoch: u64,
    dirty: bool,
}

impl AuthorToolButton {
    pub(super) fn new(
        index: usize,
        label: String,
        icon: IconRef,
        state: Rc<RefCell<State>>,
    ) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            index,
            label,
            icon,
            state,
            compact: false,
            painted_epoch: 0,
            dirty: true,
        }
    }
    fn enabled(&self) -> bool {
        let state = self.state.borrow();
        self.index != 2 || state.toolbar_save_enabled()
    }
    fn icon_rect(&self) -> Rect {
        let x = if self.compact || matches!(self.index, 3 | 4) {
            (self.bounds.width() - 16.) * 0.5
        } else {
            4.
        };
        let min =
            self.bounds.min + Vec2::new(x.max(0.), ((self.bounds.height() - 16.) * 0.5).max(0.));
        Rect::from_min_max(min, min + Vec2::splat(16.))
    }
    fn activate(&self) {
        if self.enabled() {
            self.state.borrow_mut().toolbar_activate(self.index);
        }
    }
}

impl Widget for AuthorToolButton {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(50., 36.)
    }
    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }
    fn is_focusable(&self) -> bool {
        self.enabled()
    }
    fn is_enabled(&self) -> bool {
        self.enabled()
    }
    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics {
            role: eui::SemanticsRole::Button,
            label: Some(self.label.clone()),
            actions: if self.enabled() {
                vec![eui::SemanticsActionKind::Activate]
            } else {
                vec![]
            },
            ..Default::default()
        }
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &eui::SemanticsAction,
    ) -> Option<eui::WidgetUpdate> {
        if target != self.id || *action != eui::SemanticsAction::Activate || !self.enabled() {
            return None;
        }
        self.activate();
        Some(Default::default())
    }
    fn handle_event(&mut self, context: &mut EventContext<'_>, event: &UiEvent) {
        if context.phase() != UiEventPhase::Target {
            return;
        }
        if let Some(pointer) = editor_input::pointer(event) {
            if pointer.phase == editor_input::PointerPhase::Begin {
                context.request_focus();
                self.activate();
            }
            context.stop_propagation();
        } else if matches!(
            editor_input::key(event),
            Some(editor_input::KeyIntent::Confirm | editor_input::KeyIntent::Activate)
        ) {
            self.activate();
            context.stop_propagation();
        }
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.painted_epoch != self.state.borrow().toolbar_epoch()
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.painted_epoch = self.state.borrow().toolbar_epoch();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn collect_icon_requests(&self, collector: &mut eui::IconRequestCollector) {
        collector.request(&self.icon, self.icon_rect());
    }
    fn render(&self, renderer: &mut Renderer) {
        let state = self.state.borrow();
        let tint = if self.enabled() {
            Color32::from_rgb(211, 219, 232)
        } else {
            Color32::from_rgb(107, 118, 135)
        };
        renderer.push_clip(self.bounds);
        renderer.draw_icon(&self.icon, self.icon_rect(), tint);
        if !self.compact && !matches!(self.index, 3 | 4) {
            let label = if self.index == 5 {
                format!(
                    "{}×{} ▾",
                    state.toolbar_viewport().x as u32,
                    state.toolbar_viewport().y as u32
                )
            } else {
                self.label.clone()
            };
            renderer.draw_text(
                self.bounds.min + Vec2::new(26., 9.),
                &label,
                tint,
                12.,
                None,
            );
        }
        if self.index == if state.toolbar_is_design() { 0 } else { 1 } {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(self.bounds.min.x + 4., self.bounds.max.y - 2.),
                    Vec2::new(
                        (self.bounds.max.x - 4.).max(self.bounds.min.x + 4.),
                        self.bounds.max.y,
                    ),
                ),
                Some(Color32::from_rgb(86, 157, 255)),
                None,
            );
        }
        renderer.pop_clip();
    }
}
