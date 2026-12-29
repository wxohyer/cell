use crate::widgets::widget::WidgetSurface;
use std::{cell::RefCell, rc::Rc};

use super::*;

fn property_rows(count: usize) -> crate::VBox {
    let mut rows = crate::VBox::new();
    rows.set_padding(Vec2::ZERO);
    rows.set_spacing(2.0);
    for index in 0..count {
        let mut input = crate::TextInput::new();
        input.set_text(format!("属性 {index}"));
        rows.push(input);
    }
    rows
}

#[test]
fn default_scroll_view_keeps_real_property_rows_outside_the_scrollbar() {
    for slot_layout in [false, true] {
        let mut view = ScrollView::with_content(Box::new(property_rows(12)));
        view.set_padding(Vec2::ZERO);
        view.set_allow_horizontal_scroll(false);
        let rect = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(310.0, 140.0));
        if slot_layout {
            view.arrange_in_slot(rect);
        } else {
            view.layout(rect.min, rect.size());
        }

        assert!(!view.style().scrollbar.overlay);
        let viewport = view.viewport_rect();
        let track = view.vertical_scrollbar.track.expect("vertical scrollbar");
        let gutter = view.style().scrollbar.padding + view.style().scrollbar.thickness;
        assert_eq!(viewport.width(), rect.width() - gutter);
        assert!(track.min.x >= viewport.max.x);
        assert!(track.max.x <= rect.max.x);
        let rows = view
            .content()
            .unwrap()
            .as_any()
            .downcast_ref::<crate::VBox>()
            .unwrap();
        for row in rows.children() {
            assert!(row.bounds().max.x <= viewport.max.x);
            assert!(row.bounds().max.x <= track.min.x);
        }
        let last = rows.children().last().unwrap().bounds();
        view.set_scroll_offset(Vec2::new(0.0, f32::MAX));
        assert!((last.max.y + view.children_translation().y - viewport.max.y).abs() < 0.001);
        assert_eq!(view.hit_test_children_clip(), Some(viewport));

        // 悬停只影响轨道绘制；预留宽度与输入控件几何不发生往返变化。
        view.set_scrollbar_container_hovered(true);
        view.set_scrollbar_container_hovered(false);
        assert_eq!(view.viewport_rect(), viewport);
        if slot_layout {
            view.arrange_in_slot(rect);
        } else {
            view.layout(rect.min, rect.size());
        }
        assert_eq!(view.viewport_rect(), viewport);
        assert_eq!(view.vertical_scrollbar.track, Some(track));
    }
}

#[test]
fn default_scroll_view_releases_gutters_when_content_fits() {
    let mut view = ScrollView::with_content(Box::new(property_rows(12)));
    view.set_padding(Vec2::ZERO);
    view.set_allow_horizontal_scroll(false);
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(300.0, 120.0));
    view.arrange_in_slot(rect);
    assert!(view.vertical_scrollbar.track.is_some());
    view.set_scroll_offset(Vec2::new(0.0, f32::MAX));

    view.set_content(Box::new(property_rows(1)));
    view.arrange_in_slot(rect);
    assert_eq!(view.viewport_rect(), rect);
    assert!(view.vertical_scrollbar.track.is_none());
    assert!(view.horizontal_scrollbar.track.is_none());
    assert_eq!(view.scroll_offset(), Vec2::ZERO);

    view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
    assert_eq!(view.viewport_rect().size(), Vec2::ZERO);
    assert!(view.vertical_scrollbar.track.is_none());
    assert!(view.horizontal_scrollbar.track.is_none());
    assert!(view.scroll_offset().x.is_finite() && view.scroll_offset().y.is_finite());
}

#[test]
fn default_scroll_view_reserves_both_tracks_and_keeps_overlay_an_explicit_choice() {
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(120.0, 100.0));
    for slot_layout in [false, true] {
        let mut view = ScrollView::with_content(Box::new(LayoutProbe::new(Rc::default())));
        view.set_padding(Vec2::ZERO);
        if slot_layout {
            view.arrange_in_slot(rect);
        } else {
            view.layout(rect.min, rect.size());
        }
        let gutter = view.style().scrollbar.padding + view.style().scrollbar.thickness;
        let viewport = view.viewport_rect();
        assert_eq!(viewport.size(), rect.size() - Vec2::splat(gutter));
        let vertical = view.vertical_scrollbar.track.unwrap();
        let horizontal = view.horizontal_scrollbar.track.unwrap();
        assert!(vertical.min.x >= viewport.max.x);
        assert!(horizontal.min.y >= viewport.max.y);
        assert!(vertical.max.x <= rect.max.x && horizontal.max.y <= rect.max.y);

        view.style_mut().scrollbar.overlay = true;
        if slot_layout {
            view.arrange_in_slot(rect);
        } else {
            view.layout(rect.min, rect.size());
        }
        assert_eq!(view.viewport_rect(), rect);
    }
}

#[test]
fn reserved_scrollbar_tracks_stay_inside_tiny_containers() {
    for padding in [Vec2::ZERO, Vec2::splat(8.0)] {
        for size in [
            Vec2::ZERO,
            Vec2::new(5.0, 100.0),
            Vec2::new(100.0, 5.0),
            Vec2::splat(5.0),
        ] {
            let mut view = ScrollView::with_content(Box::new(LayoutProbe::new(Rc::default())));
            view.set_padding(padding);
            let origin = Vec2::new(13.0, 17.0);
            view.arrange_in_slot(Rect::from_min_max(origin, origin + size));
            for track in [
                view.vertical_scrollbar.track,
                view.horizontal_scrollbar.track,
            ]
            .into_iter()
            .flatten()
            {
                assert!(track.min.x >= origin.x && track.min.y >= origin.y);
                assert!(track.max.x <= origin.x + size.x && track.max.y <= origin.y + size.y);
            }
        }
    }
}

/// 受宽度影响的测试内容：竖条挤窄内容后需要更多行，验证使用新视口重测。
struct WrappingRowsProbe {
    id: WidgetId,
    bounds: Rect,
}

impl Widget for WrappingRowsProbe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(120.0, 120.0)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, _: &mut Renderer) {}
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if false {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for WrappingRowsProbe {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let width = input.known_outer_size[0]
            .unwrap_or(input.constraints.max.x)
            .min(120.0);
        input
            .constraints
            .constrain(Vec2::new(width, if width < 115.0 { 240.0 } else { 120.0 }))
    }
}

#[test]
fn reserved_scrollbar_width_remeasures_wrapping_rows_without_layout_oscillation() {
    let mut view = ScrollView::with_content(Box::new(WrappingRowsProbe {
        id: Uuid::new_v4(),
        bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
    }));
    view.set_padding(Vec2::ZERO);
    view.set_allow_horizontal_scroll(false);
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(120.0, 100.0));
    for _ in 0..3 {
        view.arrange_in_slot(rect);
        assert_eq!(view.content_size.y, 240.0);
        assert_eq!(view.viewport_rect().width(), 109.0);
        assert_eq!(view.vertical.max_scroll, 140.0);
        assert!(view.horizontal_scrollbar.track.is_none());
    }
}

#[test]
fn managed_scroll_view_follows_theme_without_adding_a_shadow() {
    let light = Theme::light();
    let mut view = ScrollView::new();
    view.apply_theme(&light);

    assert_eq!(view.style().background, Some(light.palette.surface));
    assert_eq!(
        view.style().scrollbar.thumb_pressed_color,
        light.palette.accent.with_alpha(176)
    );
    assert!(view.style().shadow.is_none());
}

struct LayoutProbe {
    id: WidgetId,
    bounds: Rect,
    layouts: Rc<RefCell<Vec<Rect>>>,
    measures: Rc<RefCell<Vec<MeasureInput>>>,
}

impl LayoutProbe {
    fn new(layouts: Rc<RefCell<Vec<Rect>>>) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            layouts,
            measures: Rc::new(RefCell::new(Vec::new())),
        }
    }
}

impl Widget for LayoutProbe {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(240.0, 480.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        self.layouts.borrow_mut().push(self.bounds);
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, _renderer: &mut Renderer) {}

    fn mark_clean(&mut self) {}

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if false {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for LayoutProbe {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        self.measures.borrow_mut().push(input);
        input.constraints.constrain(self.preferred_size())
    }
}

#[test]
fn slot_scroll_remeasures_reserved_width_and_keeps_the_scrolling_axis_indefinite() {
    let layouts = Rc::new(RefCell::new(Vec::new()));
    let probe = LayoutProbe::new(layouts.clone());
    let measures = probe.measures.clone();
    let mut view = ScrollView::with_content(Box::new(probe));
    view.set_padding(Vec2::splat(10.0));
    view.set_allow_horizontal_scroll(false);
    view.style_mut().scrollbar.overlay = false;
    view.measure_with(MeasureInput::loose(Vec2::new(300.0, 200.0)));
    assert_eq!(measures.borrow()[0].known_outer_size, [None, None]);
    assert_eq!(
        measures.borrow()[0].constraints.max,
        Vec2::new(280.0, f32::INFINITY)
    );
    measures.borrow_mut().clear();

    let slot = Rect::from_min_max(Vec2::new(12.0, 18.0), Vec2::new(312.0, 218.0));
    view.arrange_in_slot(slot);
    assert_eq!(view.bounds(), slot);
    assert!(view.viewport.width() < 280.0);
    let records = measures.borrow();
    assert!(records.len() <= 3);
    assert_eq!(
        records.last().unwrap().known_outer_size,
        [Some(view.viewport.width()), None]
    );
    assert!(
        records
            .iter()
            .all(|input| input.constraints.max.y == f32::INFINITY)
    );
    drop(records);
    assert_eq!(
        view.content().unwrap().bounds().width(),
        view.viewport.width()
    );
    measures.borrow_mut().clear();
    layouts.borrow_mut().clear();
    view.set_scroll_offset(Vec2::new(0.0, 60.0));
    assert!(measures.borrow().is_empty());
    assert!(layouts.borrow().is_empty());
    assert_eq!(view.children_translation(), Vec2::new(0.0, -60.0));
}

#[test]
fn legacy_layout_reuses_arrangement_only_within_the_current_pass() {
    let layouts = Rc::new(RefCell::new(Vec::new()));
    let mut view = ScrollView::with_content(Box::new(LayoutProbe::new(layouts.clone())));
    view.set_padding(Vec2::ZERO);
    let origin = Vec2::new(10.0, 20.0);
    let size = Vec2::new(120.0, 100.0);
    let expected = Rect::from_min_max(origin, origin + Vec2::new(240.0, 480.0));
    view.layout(origin, size);
    view.layout(origin, size);
    assert_eq!(layouts.borrow().as_slice(), &[expected, expected]);
    assert_eq!(view.content_size, expected.size());
    assert!(view.vertical_scrollbar.track.is_some());
    assert!(view.horizontal_scrollbar.track.is_some());
}

#[test]
fn overlay_scrollbars_measure_once_at_the_full_slot_width() {
    let probe = LayoutProbe::new(Rc::default());
    let measures = probe.measures.clone();
    let mut view = ScrollView::with_content(Box::new(probe));
    view.set_padding(Vec2::ZERO);
    view.set_allow_horizontal_scroll(false);
    view.style_mut().scrollbar.overlay = true;
    view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(120.0, 100.0)));
    let records = measures.borrow();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].known_outer_size, [Some(120.0), None]);
    assert!(view.vertical_scrollbar.track.is_some());
    assert_eq!(view.vertical_scroll_range(), 380.0);
}

#[test]
fn scrolling_translates_content_without_measure_or_layout() {
    let layouts = Rc::new(RefCell::new(Vec::new()));
    let mut view = ScrollView::with_content(Box::new(LayoutProbe::new(layouts.clone())));
    view.set_padding(Vec2::ZERO);
    view.layout(Vec2::new(10.0, 20.0), Vec2::new(120.0, 100.0));
    let initial_bounds = view.content().unwrap().bounds();
    let initial_horizontal_thumb = view.horizontal_scrollbar.thumb.unwrap();
    let initial_vertical_thumb = view.vertical_scrollbar.thumb.unwrap();
    layouts.borrow_mut().clear();

    view.set_scroll_offset(Vec2::new(40.0, 60.0));

    let layouts = layouts.borrow();
    assert!(layouts.is_empty(), "scrolling must not arrange or layout");
    assert_eq!(view.content().unwrap().bounds(), initial_bounds);
    assert_eq!(view.content_size, Vec2::new(240.0, 480.0));
    assert_eq!(view.children_translation(), Vec2::new(-40.0, -60.0));
    assert!(view.horizontal_scrollbar.thumb.unwrap().min.x > initial_horizontal_thumb.min.x);
    assert!(view.vertical_scrollbar.thumb.unwrap().min.y > initial_vertical_thumb.min.y);
}

#[test]
fn descendant_leave_inside_the_container_keeps_scrollbars_visible() {
    let mut view = ScrollView::new();
    view.layout(Vec2::ZERO, Vec2::new(120.0, 100.0));
    view.set_scrollbar_container_hovered(true);
    let child_id = Uuid::new_v4();
    let path = [view.id, child_id];
    let event = UiEvent {
        kind: UiEventKind::Pointer(PointerEvent {
            kind: PointerEventKind::Leave,
            button: Default::default(),
            position: Vec2::new(40.0, 40.0),
            pressed: false,
            modifiers: Default::default(),
        }),
        target: child_id,
    };
    let mut ctx = EventContext::new(UiEventPhase::Bubble, child_id, view.id, &path);

    view.handle_event(&mut ctx, &event);

    assert!(view.vertical_scrollbar.container_hovered);
    assert!(view.horizontal_scrollbar.container_hovered);
}

#[test]
fn owning_leave_clears_hover_even_inside_overlapping_chrome() {
    let mut view = ScrollView::new();
    view.layout(Vec2::ZERO, Vec2::new(120.0, 100.0));
    view.set_scrollbar_container_hovered(true);
    let path = [view.id];
    let event = UiEvent {
        kind: UiEventKind::Pointer(PointerEvent {
            kind: PointerEventKind::Leave,
            button: Default::default(),
            position: Vec2::new(118.0, 40.0),
            pressed: false,
            modifiers: Default::default(),
        }),
        target: view.id,
    };
    let mut ctx = EventContext::new(UiEventPhase::Target, view.id, view.id, &path);

    view.handle_event(&mut ctx, &event);

    assert!(!view.vertical_scrollbar.container_hovered);
    assert!(!view.horizontal_scrollbar.container_hovered);
}

#[test]
fn shift_vertical_wheel_scrolls_horizontally_in_scene() {
    use crate::widgets::scene::{UiInput, UiScene};
    use crate::widgets::widget::PointerState;
    use input::UiModifiers;

    let content = LayoutProbe::new(Rc::new(RefCell::new(Vec::new())));
    let mut view = ScrollView::with_content(Box::new(content));
    view.set_padding(Vec2::ZERO);
    view.layout(Vec2::ZERO, Vec2::new(120.0, 100.0));

    let mut scene = UiScene::new(view);
    let mut input = UiInput::default();
    input.pointer = Some(PointerState {
        position: Vec2::new(60.0, 50.0),
        pressed: false,
        released: false,
    });
    input.scroll_delta = Vec2::new(0.0, 48.0);
    input.modifiers = UiModifiers {
        shift: true,
        ..UiModifiers::default()
    };
    let frame = scene.update(Vec2::new(120.0, 100.0), input);
    assert!(frame.wheel_consumed);

    let scroll = scene
        .root()
        .as_any()
        .downcast_ref::<ScrollView>()
        .expect("root is ScrollView");
    assert_eq!(scroll.scroll_offset(), Vec2::new(48.0, 0.0));
}

struct SolidScrollContent {
    id: WidgetId,
    bounds: Rect,
    desired: Vec2,
    color: math::Color32,
    dirty: bool,
}

impl SolidScrollContent {
    fn new(desired: Vec2) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, desired),
            desired,
            color: math::Color32::from_rgb(40, 120, 220),
            dirty: false,
        }
    }
}

impl Widget for SolidScrollContent {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.desired
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.desired)
    }
    fn layout(&mut self, origin: Vec2, _max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + self.desired);
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.color), None);
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.dirty {
            crate::widgets::widget::WidgetInvalidation::Paint
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[test]
fn pure_scroll_uses_transform_only_fast_path_and_matches_hit_test() {
    use crate::layout::panel::SCROLL_TRANSFORM_OVERSCAN;
    use crate::widgets::scene::{UiInput, UiScene};
    use crate::widgets::widget::WidgetSurface;
    use cell_graphics::UiTransformSlot;

    let content = SolidScrollContent::new(Vec2::new(200.0, 1000.0));
    let content_id = content.id();
    let mut view = ScrollView::with_content(Box::new(content));
    view.set_padding(Vec2::ZERO);
    view.set_allow_horizontal_scroll(false);
    // Keep border radius 0 so content uses a single rectangular viewport clip.
    view.style_mut().corner_radii = math::CornerRadii::ZERO;
    view.style_mut().border_width = 0.0;

    let mut scene = UiScene::new(view);
    let viewport = Vec2::new(200.0, 200.0);
    // Frame 1: initial full bake allocates a transform slot for the ScrollView content.
    let first = scene.update(viewport, UiInput::default());
    assert!(first.mesh_changed);
    assert!(!scene.last_frame_transform_only());
    assert!(first.mesh.transform_slots.len() >= 2);
    assert!(scene.take_pending_transform_updates().is_empty());

    // Frame 2: pure scroll within overscan -> ZERO mesh rebuild, exact GPU offset delta.
    let scroll_step_1 = 40.0;
    {
        let sv = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<ScrollView>()
            .unwrap();
        assert!(sv.scroll_by(Vec2::new(0.0, scroll_step_1)));
    }
    let second = scene.update(viewport, UiInput::default());
    assert!(!second.mesh_changed, "pure scroll must not rebuild UiMesh");
    assert!(scene.last_frame_transform_only());
    let updates_1 = scene.take_pending_transform_updates();
    assert!(!updates_1.is_empty());
    let (slot_id, slot_1) = updates_1[0];
    assert!(slot_id >= 1);
    assert_eq!(slot_1, UiTransformSlot::translation(0.0, -scroll_step_1));

    // Verify CPU hit-test translation matches GPU transform slot exactly.
    let sv = scene.root().as_any().downcast_ref::<ScrollView>().unwrap();
    let cpu_translation = sv.children_translation();
    assert_eq!(cpu_translation, Vec2::new(slot_1.offset[0], slot_1.offset[1]));
    let hit = scene.hit_test_widget(Vec2::new(100.0, 50.0));
    assert_eq!(hit, Some(content_id));

    // Frame 3: second pure scroll still within overscan -> cumulative delta from baked baseline.
    let scroll_step_2 = 50.0;
    {
        let sv = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<ScrollView>()
            .unwrap();
        assert!(sv.scroll_by(Vec2::new(0.0, scroll_step_2)));
    }
    let third = scene.update(viewport, UiInput::default());
    assert!(!third.mesh_changed, "consecutive scroll must stay on fast path");
    assert!(scene.last_frame_transform_only());
    let updates_2 = scene.take_pending_transform_updates();
    assert_eq!(
        updates_2,
        vec![(
            slot_id,
            UiTransformSlot::translation(0.0, -(scroll_step_1 + scroll_step_2))
        )]
    );

    // Frame 4: scrolling past SCROLL_TRANSFORM_OVERSCAN safely falls back to full rebuild.
    {
        let sv = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<ScrollView>()
            .unwrap();
        assert!(sv.scroll_by(Vec2::new(0.0, SCROLL_TRANSFORM_OVERSCAN)));
    }
    let fourth = scene.update(viewport, UiInput::default());
    assert!(
        fourth.mesh_changed,
        "crossing overscan boundary must fall back to full mesh rebuild"
    );
    assert!(!scene.last_frame_transform_only());
    assert!(scene.take_pending_transform_updates().is_empty());

    // Frame 5: small scroll after rebake re-engages the fast path around the new baseline.
    {
        let sv = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<ScrollView>()
            .unwrap();
        assert!(sv.scroll_by(Vec2::new(0.0, 24.0)));
    }
    let fifth = scene.update(viewport, UiInput::default());
    assert!(!fifth.mesh_changed);
    assert!(scene.last_frame_transform_only());
    assert_eq!(
        scene.take_pending_transform_updates()[0].1,
        UiTransformSlot::translation(0.0, -24.0)
    );
}

#[test]
fn non_scroll_dirty_update_bypasses_transform_only_fast_path() {
    use crate::widgets::scene::{UiInput, UiScene};

    let content = SolidScrollContent::new(Vec2::new(200.0, 800.0));
    let mut view = ScrollView::with_content(Box::new(content));
    view.set_padding(Vec2::ZERO);
    view.set_allow_horizontal_scroll(false);
    view.style_mut().corner_radii = math::CornerRadii::ZERO;
    view.style_mut().border_width = 0.0;

    let mut scene = UiScene::new(view);
    let viewport = Vec2::new(200.0, 200.0);
    let _ = scene.update(viewport, UiInput::default());

    // Mutate content color (non-scroll visual dirty) alongside a small scroll offset.
    {
        let sv = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<ScrollView>()
            .unwrap();
        let content = sv
            .content_mut_preserving_layout()
            .unwrap()
            .as_any_mut()
            .downcast_mut::<SolidScrollContent>()
            .unwrap();
        content.color = math::Color32::from_rgb(220, 80, 40);
        content.dirty = true;
        assert!(sv.scroll_by(Vec2::new(0.0, 16.0)));
    }
    let frame = scene.update(viewport, UiInput::default());
    assert!(
        frame.mesh_changed,
        "content dirty update must fall back to full mesh rebuild"
    );
    assert!(!scene.last_frame_transform_only());
    assert!(scene.take_pending_transform_updates().is_empty());
}
