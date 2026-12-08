//! 确定性的 CPU 工作计数，不宣称窗口或 GPU 耗时。
use super::*;
use crate::{Widget, WidgetInvalidation};
use std::{cell::Cell, rc::Rc};

struct PreparationProbe {
    id: WidgetId,
    bounds: Rect,
    preparations: Rc<Cell<usize>>,
    dirty: WidgetInvalidation,
}
impl PreparationProbe {
    fn new(preparations: Rc<Cell<usize>>) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            preparations,
            dirty: WidgetInvalidation::Layout,
        }
    }
}
impl Widget for PreparationProbe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(40., 24.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        let bounds = Rect::from_min_max(origin, origin + size);
        if bounds != self.bounds {
            self.bounds = bounds;
            self.dirty = WidgetInvalidation::Paint;
        }
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(math::Color32::from_rgb(20, 40, 60)), None);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.dirty
    }
    fn mark_clean(&mut self) {
        self.dirty = WidgetInvalidation::Clean;
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for PreparationProbe {
    fn prepare_overlay(&mut self, _: Rect) {
        self.preparations.set(self.preparations.get() + 1);
    }
}

#[test]
fn render_prepares_each_widget_once_after_layout_and_once_for_paint_changes() {
    let preparations = Rc::new(Cell::new(0));
    let probe = PreparationProbe::new(preparations.clone());
    let id = probe.id;
    let mut scene = UiScene::new(probe);
    let size = Vec2::new(320., 180.);
    let first = scene.render(size);
    eprintln!("EUI_AUDIT cold_render_preparations={}", preparations.get());
    assert_eq!(preparations.get(), 1);
    let second = scene.render(size);
    assert!(std::sync::Arc::ptr_eq(&first, &second));
    assert_eq!(preparations.get(), 1, "idle must not prepare again");
    scene.with_widget_mut_preserving_structure(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<PreparationProbe>()
            .unwrap()
            .dirty = WidgetInvalidation::Paint;
    });
    scene.render(size);
    assert_eq!(preparations.get(), 2);
    scene.render(Vec2::new(400., 240.));
    assert_eq!(
        preparations.get(),
        3,
        "resize must prepare once, before indexing"
    );
}

#[test]
fn explicit_mesh_snapshot_prepares_each_widget_once() {
    let preparations = Rc::new(Cell::new(0));
    let mut scene = UiScene::new(PreparationProbe::new(preparations.clone()));
    scene.mesh_snapshot(Vec2::new(320., 180.));
    eprintln!(
        "EUI_AUDIT cold_snapshot_preparations={}",
        preparations.get()
    );
    assert_eq!(preparations.get(), 1);
    scene.mesh_snapshot(Vec2::new(320., 180.));
    assert_eq!(preparations.get(), 2);
}

#[test]
fn resized_mesh_snapshot_does_not_leave_the_live_mesh_stale() {
    let preparations = Rc::new(Cell::new(0));
    let mut scene = UiScene::new(PreparationProbe::new(preparations));
    let first = scene.render(Vec2::new(320., 180.));
    let resized = Vec2::new(480., 260.);
    scene.mesh_snapshot(resized);
    let after = scene.render(resized);
    assert!(
        !std::sync::Arc::ptr_eq(&first, &after),
        "a diagnostic resize cannot qualify the old live mesh for reuse"
    );
    assert_eq!(
        after
            .vertices
            .iter()
            .map(|vertex| vertex.pos.x)
            .fold(0., f32::max),
        resized.x
    );
    assert_eq!(
        after
            .vertices
            .iter()
            .map(|vertex| vertex.pos.y)
            .fold(0., f32::max),
        resized.y
    );
    assert!(std::sync::Arc::ptr_eq(&after, &scene.render(resized)));
}

struct StaticPortalProbe {
    body: PreparationProbe,
    draws: Rc<Cell<usize>>,
    color: math::Color32,
    image: cell_graphics::paint_image::ExternalImageId,
    portal: bool,
    paint_on_move: bool,
}
impl Widget for StaticPortalProbe {
    fn id(&self) -> WidgetId {
        self.body.id()
    }
    fn preferred_size(&self) -> Vec2 {
        self.body.preferred_size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.body.layout(origin, size);
    }
    fn bounds(&self) -> Rect {
        self.body.bounds()
    }
    fn render(&self, renderer: &mut Renderer) {
        self.draws.set(self.draws.get() + 1);
        renderer.draw_rect(self.body.bounds(), Some(self.color), None);
        renderer.draw_text(
            self.body.bounds().min,
            "static portal",
            self.color,
            12.,
            None,
        );
        renderer.draw_external_image(self.image, self.body.bounds(), self.color);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.body.invalidation()
    }
    fn mark_clean(&mut self) {
        self.body.mark_clean();
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if self.paint_on_move
            && ctx.phase() == UiEventPhase::Target
            && matches!(&event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Move)
        {
            self.color = math::Color32::from_rgb(220, 30, 120);
            // 显式 EventContext 绘制请求已足够，不依赖持久脏标记。
            ctx.request_paint();
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for StaticPortalProbe {
    fn overlay_descriptor(&self) -> Option<crate::OverlayDescriptor> {
        self.portal.then_some(crate::OverlayDescriptor {
            kind: OverlayKind::CustomTransient,
            bounds: self.bounds(),
            pointer_policy: crate::OverlayPointerPolicy::PassThrough,
            dismiss_policy: crate::OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }
}

fn mesh_output_equal(a: &UiMesh, b: &UiMesh) -> bool {
    a.vertices == b.vertices
        && a.indices == b.indices
        && a.glyphs == b.glyphs
        && a.primitives == b.primitives
        && a.draw_ranges == b.draw_ranges
        && a.font_mapping == b.font_mapping
        && a.image_mapping == b.image_mapping
        && a.paint_images.len() == b.paint_images.len()
        && a.paint_images.iter().zip(&b.paint_images).all(|(a, b)| {
            use cell_graphics::paint_image::PaintImage;
            match (a, b) {
                (PaintImage::Vector(a), PaintImage::Vector(b)) => Arc::ptr_eq(a, b),
                (
                    PaintImage::Raster {
                        pixels: a,
                        width: aw,
                        height: ah,
                    },
                    PaintImage::Raster {
                        pixels: b,
                        width: bw,
                        height: bh,
                    },
                ) => aw == bw && ah == bh && Arc::ptr_eq(a, b),
                (PaintImage::External(a), PaintImage::External(b)) => a == b,
                _ => false,
            }
        })
}

#[test]
fn pointer_motion_with_static_portal_preserves_the_exact_final_renderer_output() {
    let draws = Rc::new(Cell::new(0));
    let portal = StaticPortalProbe {
        body: PreparationProbe::new(Rc::new(Cell::new(0))),
        draws: draws.clone(),
        color: math::Color32::from_rgb(20, 120, 220),
        image: cell_graphics::paint_image::ExternalImageId::new(),
        portal: true,
        paint_on_move: false,
    };
    let portal_id = portal.id();
    let mut rows = crate::VBox::new();
    rows.push(crate::Button::new("Focus target"));
    rows.push(portal);
    let mut scene = UiScene::new(rows);
    let size = Vec2::new(320., 180.);
    let first = scene.update(size, Default::default());
    let original = first.mesh.clone();
    let original_draws = draws.get();
    for step in 0..8 {
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(400. + step as f32, 220.),
                    pressed: false,
                    released: false,
                }),
                ..Default::default()
            },
        );
        assert!(
            mesh_output_equal(&original, &frame.mesh),
            "compare every Renderer output field before trusting a reuse flag"
        );
        eprintln!(
            "EUI_AUDIT static_portal_move step={step} same_output=true mesh_changed={} base_reused={} draws={}",
            frame.mesh_changed,
            frame.timings.base_mesh_reused,
            draws.get()
        );
        assert!(!frame.mesh_changed);
        assert!(!frame.timings.mesh_rebuilt);
        assert!(Arc::ptr_eq(&original, &frame.mesh));
        assert_eq!(draws.get(), original_draws);
        assert_eq!(frame.cursor_icon, Some(CursorIcon::Default));
    }
    scene.with_widget_mut_preserving_structure(portal_id, |widget| {
        let portal = widget
            .as_any_mut()
            .downcast_mut::<StaticPortalProbe>()
            .unwrap();
        portal.color = math::Color32::from_rgb(220, 120, 20);
        portal.body.dirty = WidgetInvalidation::Paint;
    });
    let changed = scene.update(size, Default::default());
    assert!(changed.mesh_changed);
    assert!(changed.timings.base_mesh_reused);
    assert!(!mesh_output_equal(&original, &changed.mesh));
    assert_eq!(draws.get(), original_draws + 1);

    // 真实描述/几何变化请求绘制，
    // 使 Scene 在新的世界坐标组合前刷新全局浮层栈。
    scene.with_widget_mut_preserving_structure(portal_id, |widget| {
        let portal = widget
            .as_any_mut()
            .downcast_mut::<StaticPortalProbe>()
            .unwrap();
        portal.body.bounds.min.x += 5.;
        portal.body.bounds.max.x += 5.;
        portal.body.dirty = WidgetInvalidation::Paint;
    });
    let moved = scene.update(size, Default::default());
    assert!(moved.mesh_changed);
    assert!(!mesh_output_equal(&changed.mesh, &moved.mesh));
}

#[test]
fn explicit_event_paint_without_dirty_flag_updates_base_or_portal_output() {
    for portal in [false, true] {
        let draws = Rc::new(Cell::new(0));
        let probe = StaticPortalProbe {
            body: PreparationProbe::new(Rc::new(Cell::new(0))),
            draws: draws.clone(),
            color: math::Color32::from_rgb(20, 120, 220),
            image: cell_graphics::paint_image::ExternalImageId::new(),
            portal,
            paint_on_move: true,
        };
        let mut scene = UiScene::new(probe);
        let size = Vec2::new(320., 180.);
        let first = scene.update(size, Default::default());
        let original_draws = draws.get();
        let changed = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20., 12.),
                    pressed: false,
                    released: false,
                }),
                ..Default::default()
            },
        );
        assert!(
            changed.mesh_changed,
            "an explicit paint intent cannot be treated as a conservative route observation"
        );
        assert_eq!(
            changed.timings.base_mesh_reused, portal,
            "Portal paint must retain static base, base paint must actually redraw it"
        );
        assert_eq!(draws.get(), original_draws + 1);
        assert!(
            !mesh_output_equal(&first.mesh, &changed.mesh),
            "actual color changes reach the real Renderer even without Widget::is_dirty"
        );
    }
}
