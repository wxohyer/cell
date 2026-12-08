//! Shared regression exercise for App's two retained author-surface adapters.
use eui::{PointerState, UiInput, Widget, WidgetId, WidgetInvalidation, WidgetRef, WidgetSurface};
use math::{Rect, Vec2};
use std::{cell::Cell, rc::Rc};
struct Probe {
    id: WidgetId,
    bounds: Rect,
    debt: Rc<Cell<WidgetInvalidation>>,
    paints: Rc<Cell<u32>>,
    cancelled: Rc<Cell<u32>>,
}
impl Widget for Probe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(100., 100.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn render(&self, renderer: &mut eui::Renderer) {
        renderer.draw_rect(self.bounds, Some(math::Color32::white()), None);
        self.paints.set(self.paints.get() + 1);
        self.debt.set(WidgetInvalidation::Clean);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.debt.get()
    }
    // Like a Blueprint epoch, a retained paint is acknowledged only by render.
    fn mark_clean(&mut self) {}
    fn handle_event(&mut self, ctx: &mut eui::EventContext<'_>, event: &eui::UiEvent) {
        if let eui::UiEventKind::Pointer(pointer) = &event.kind {
            match pointer.kind {
                eui::PointerEventKind::Down if pointer.button == eui::PointerButton::Primary => {
                    ctx.capture_pointer();
                    ctx.request_focus();
                    ctx.stop_propagation();
                }
                eui::PointerEventKind::Cancel => {
                    self.cancelled.set(self.cancelled.get() + 1);
                }
                _ => {}
            }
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
            focus_policy: if true { eui::FocusPolicy::Strong } else { eui::FocusPolicy::None },
            layout_support: eui::layout::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for Probe {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        if self.debt.get() == WidgetInvalidation::Layout {
            self.debt.set(WidgetInvalidation::Paint);
        }
    }
}
pub(super) fn exercise(make: impl FnOnce(WidgetRef, WidgetRef) -> (WidgetRef, Box<dyn Fn(bool)>)) {
    let size = Vec2::new(400., 300.);
    let layout_id = WidgetId::new_v4();
    let logic_id = WidgetId::new_v4();
    let layout_debt = Rc::new(Cell::new(WidgetInvalidation::Paint));
    let logic_debt = Rc::new(Cell::new(WidgetInvalidation::Paint));
    let layout_paints = Rc::new(Cell::new(0));
    let logic_paints = Rc::new(Cell::new(0));
    let cancelled = Rc::new(Cell::new(0));
    let layout = Box::new(Probe {
        id: layout_id,
        bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        debt: layout_debt.clone(),
        paints: layout_paints.clone(),
        cancelled: cancelled.clone(),
    });
    let logic = Box::new(Probe {
        id: logic_id,
        bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        debt: logic_debt.clone(),
        paints: logic_paints.clone(),
        cancelled: Rc::new(Cell::new(0)),
    });
    let (root, switch) = make(layout, logic);
    let root_id = root.id();
    let mut scene = eui::UiScene::from_boxed(root);
    scene.update(size, UiInput::default());
    assert!(layout_paints.get() > 0);
    assert_eq!(logic_paints.get(), 0);
    assert_eq!(
        logic_debt.get(),
        WidgetInvalidation::Paint,
        "hidden paint must not be acknowledged by cleanup"
    );
    assert!(
        scene.with_widget(logic_id, |_| ()).is_some(),
        "full retained identity must survive hiding"
    );
    // A hidden geometry change is retained until that surface is shown.
    logic_debt.set(WidgetInvalidation::Layout);
    scene.with_widget_mut_preserving_structure(logic_id, |_| ());
    let frame = scene.update(size, UiInput::default());
    assert_eq!(frame.timings.layout_passes, 0);
    assert_eq!(logic_debt.get(), WidgetInvalidation::Layout);
    // Visible child paint must stay Paint through both wrapper levels.
    layout_debt.set(WidgetInvalidation::Paint);
    scene.with_widget_mut_preserving_structure(layout_id, |_| ());
    let frame = scene.update(size, UiInput::default());
    assert_eq!(frame.timings.layout_passes, 0);
    assert!(frame.mesh_changed);
    // Retire capture/focus when its old surface is hidden, retaining its IDs.
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20., 20.),
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    assert_eq!(scene.focused_widget(), Some(layout_id));
    switch(true);
    scene.with_widget_mut_preserving_structure(root_id, |_| ());
    let frame = scene.update(size, UiInput::default());
    assert!(frame.timings.layout_passes > 0);
    assert!(logic_paints.get() > 0);
    assert_eq!(logic_debt.get(), WidgetInvalidation::Clean);
    assert_ne!(scene.focused_widget(), Some(layout_id));
    assert!(cancelled.get() > 0);
    assert!(scene.with_widget(layout_id, |_| ()).is_some());
    layout_debt.set(WidgetInvalidation::Layout);
    scene.with_widget_mut_preserving_structure(layout_id, |_| ());
    assert_eq!(
        scene.update(size, UiInput::default()).timings.layout_passes,
        0
    );
    assert_eq!(layout_debt.get(), WidgetInvalidation::Layout);
    let prior = layout_paints.get();
    switch(false);
    scene.with_widget_mut_preserving_structure(root_id, |_| ());
    assert!(scene.update(size, UiInput::default()).timings.layout_passes > 0);
    assert!(layout_paints.get() > prior);
    assert_eq!(layout_debt.get(), WidgetInvalidation::Clean);
}
