use eui::*;
use math::{Rect, Vec2};
use std::{any::Any, cell::Cell, rc::Rc};
struct Work {
    id: WidgetId,
    bounds: Rect,
    remaining: usize,
    updates: Rc<Cell<usize>>,
    dirty: bool,
}
impl Work {
    fn new(remaining: usize) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            remaining,
            updates: Rc::new(Cell::new(0)),
            dirty: true,
        }
    }
}
impl Widget for Work {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(100., 40.)
    }
    fn layout(&mut self, o: Vec2, s: Vec2) {
        self.bounds = Rect::from_min_max(o, o + s);
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, _: &mut Renderer) {}
    fn mark_clean(&mut self) {
        self.dirty = false;
    }
    fn handle_event(&mut self, _ctx: &mut EventContext<'_>, event: &UiEvent) {
        if matches!(event.kind, UiEventKind::Frame { .. }) && self.remaining > 0 {
            self.remaining -= 1;
            self.updates.set(self.updates.get() + 1);
            self.dirty = true;
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            needs_frame: self.remaining > 0,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
}
#[test]
fn render_registers_new_work_without_executing_it_even_with_an_existing_animation() {
    for background_frames in [0, 16] {
        let background = Work::new(background_frames);
        let work = Work::new(0);
        let id = work.id;
        let count = work.updates.clone();
        let mut root = VBox::new();
        root.push(background);
        root.push(work);
        let mut runtime = UiRuntime::new(UiScene::new(root));
        let size = Vec2::new(300., 200.);
        runtime.update(size);
        runtime.render(size);
        if background_frames == 0 {
            assert!(!runtime.needs_frame());
        }
        assert_eq!(count.get(), 0);
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                let w = w.as_any_mut().downcast_mut::<Work>().unwrap();
                w.remaining = 3;
                w.dirty = true;
            })
            .unwrap();
        runtime.render(size);
        assert_eq!(
            count.get(),
            0,
            "render must collect demand without running work"
        );
        assert!(runtime.needs_frame());
        for _ in 0..3 {
            runtime.update(size);
            runtime.render(size);
        }
        assert_eq!(
            count.get(),
            3,
            "new work must run immediately, not wait for the existing animation to finish"
        );
        for _ in 0..32 {
            if !runtime.needs_frame() {
                break;
            }
            runtime.update(size);
            runtime.render(size);
        }
        assert!(!runtime.needs_frame());
        assert_eq!(
            count.get(),
            3,
            "completed work must stop receiving idle updates"
        );
    }
}
