use eui::{layout::*, widgets::ScrollView, *};
use input::UiInputCollector;
use math::{Rect, Vec2};
use std::{any::Any, cell::RefCell, rc::Rc};
#[derive(Clone)]
struct Probe {
    id: WidgetId,
    bounds: Rect,
    seen: Rc<RefCell<Vec<(Vec2, f64)>>>,
    overlay: bool,
}
impl Probe {
    fn new() -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            seen: Rc::new(RefCell::new(Vec::new())),
            overlay: false,
        }
    }
}
impl Widget for Probe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(700., 600.)
    }
    fn layout(&mut self, o: Vec2, s: Vec2) {
        self.bounds = Rect::from_min_max(o, o + s);
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, _: &mut Renderer) {}
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, e: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Zoom { position, factor } = e.kind
        {
            self.seen.borrow_mut().push((position, factor));
            ctx.stop_propagation();
        }
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if false {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: FocusPolicy::Strong,
            layout_support: LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for Probe {
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.overlay
            .then(|| OverlayDescriptor::popup(OverlayKind::CustomPopup, self.bounds))
    }
}

impl eui::WidgetSurface for Probe {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
    }
}
fn at(x: f32) -> AnchorSlot {
    AnchorSlot {
        x: AnchorAxis::Point { at: 0., offset: x },
        item: ItemLayout {
            size: LayoutSize {
                width: LayoutLength::Pixels(150.),
                height: LayoutLength::Pixels(150.),
            },
            ..Default::default()
        },
        ..Default::default()
    }
}
fn zoom(runtime: &mut UiRuntime, size: Vec2, position: Vec2) -> UiFrame {
    let mut c = UiInputCollector::default();
    c.pointer_moved(position);
    c.pinch(0.25);
    runtime.update_with_input(size, &c.next_frame_with_delta(None, 0.0))
}
#[test]
fn zoom_targets_the_pointer_path_instead_of_keyboard_focus() {
    let left = Probe::new();
    let left_id = left.id;
    let left_seen = left.seen.clone();
    let right = Probe::new();
    let right_seen = right.seen.clone();
    let mut root = AnchorPanel::new();
    root.push(left, at(0.)).unwrap();
    root.push(right, at(200.)).unwrap();
    let mut scene = UiScene::new(root);
    scene.set_root_slot_layout(true);
    let mut runtime = UiRuntime::new(scene);
    let size = Vec2::new(400., 200.);
    runtime.update(size);
    runtime.focus_widget(left_id);
    let frame = zoom(&mut runtime, size, Vec2::new(220., 60.));
    assert!(left_seen.borrow().is_empty());
    assert_eq!(runtime.scene().focused_widget(), Some(left_id));
    assert_eq!(right_seen.borrow().len(), 1);
    assert!(frame.wheel_consumed);
    let (_, factor) = right_seen.borrow()[0];
    assert!((factor - 0.25_f64.exp()).abs() < 1e-8);
}
#[test]
fn zoom_coordinates_follow_scroll_translation() {
    let probe = Probe::new();
    let seen = probe.seen.clone();
    let mut fixed = SizeBox::new().with_child(probe);
    fixed.set_padding(Vec2::ZERO);
    fixed.set_width(Some(700.));
    fixed.set_height(Some(600.));
    let mut scroll = ScrollView::with_content(Box::new(fixed));
    scroll.set_padding(Vec2::ZERO);
    let inner_id = scroll.id();
    let mut host = SizeBox::new().with_child(scroll);
    host.set_padding(Vec2::ZERO);
    host.set_width(Some(500.));
    host.set_height(Some(400.));
    let mut outer = ScrollView::with_content(Box::new(host));
    outer.set_padding(Vec2::ZERO);
    let outer_id = outer.id();
    let mut scene = UiScene::new(outer);
    scene.set_root_slot_layout(true);
    let mut runtime = UiRuntime::new(scene);
    let size = Vec2::new(300., 200.);
    runtime.update(size);
    for (id, offset) in [
        (outer_id, Vec2::new(10., 20.)),
        (inner_id, Vec2::new(30., 40.)),
    ] {
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                let scroll = w.as_any_mut().downcast_mut::<ScrollView>().unwrap();
                scroll.set_scroll_offset(offset);
                assert_eq!(scroll.scroll_offset(), offset);
            })
            .unwrap();
    }
    zoom(&mut runtime, size, Vec2::new(50., 50.));
    let values = seen.borrow();
    assert_eq!(values.len(), 1);
    assert_eq!(values[0].0, Vec2::new(90., 110.));
}
#[test]
fn blocking_overlay_owns_zoom_even_when_pointer_is_outside_its_bounds() {
    let base = Probe::new();
    let base_seen = base.seen.clone();
    let mut overlay = Probe::new();
    overlay.overlay = true;
    let overlay_seen = overlay.seen.clone();
    let mut root = AnchorPanel::new();
    root.push(base, at(0.)).unwrap();
    root.push(overlay, at(200.)).unwrap();
    let mut scene = UiScene::new(root);
    scene.set_root_slot_layout(true);
    let mut runtime = UiRuntime::new(scene);
    let size = Vec2::new(400., 200.);
    runtime.update(size);
    let frame = zoom(&mut runtime, size, Vec2::new(20., 20.));
    assert!(base_seen.borrow().is_empty());
    assert_eq!(overlay_seen.borrow().len(), 1);
    assert!(frame.wheel_consumed);
}
