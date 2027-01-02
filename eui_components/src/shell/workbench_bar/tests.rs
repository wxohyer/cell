use eui::{EventState, Label, WidgetId, WidgetInvalidation};
use uuid::Uuid;

use super::*;

#[test]
fn refresh_audit_bar_styles_skip_equal_values_and_preserve_geometry_changes() {
    let mut title = WorkbenchTitleBar::new();
    title.set_leading(Some(Box::new(eui::Button::new("Menu"))));
    title.layout(Vec2::ZERO, Vec2::new(1000., 35.));
    title.mark_clean();
    title.set_style(*title.style());
    assert_eq!(title.invalidation(), WidgetInvalidation::Clean);
    let before = title.leading().unwrap().bounds();
    let mut style = *title.style();
    style.background = Color32::from_rgb(77, 13, 24);
    title.set_style(style);
    assert_eq!(title.invalidation(), WidgetInvalidation::Paint);
    title.mark_clean();
    style.leading_inset += 20.;
    title.set_style(style);
    assert_eq!(title.invalidation(), WidgetInvalidation::Layout);
    title.layout(Vec2::ZERO, Vec2::new(1000., 35.));
    assert!(title.leading().unwrap().bounds().min.x > before.min.x);

    let mut bottom = WorkbenchBottomBar::new();
    bottom.layout(Vec2::ZERO, Vec2::new(1000., 22.));
    bottom.mark_clean();
    bottom.set_style(*bottom.style());
    assert_eq!(bottom.invalidation(), WidgetInvalidation::Clean);
    let mut style = *bottom.style();
    style.text = Color32::from_rgb(1, 201, 35);
    bottom.set_style(style);
    assert_eq!(bottom.invalidation(), WidgetInvalidation::Paint);
}

struct SlotProbe {
    id: WidgetId,
    bounds: Rect,
    measured: Vec2,
    child: Option<Box<SlotProbe>>,
    layout_dirty: bool,
}

impl SlotProbe {
    fn new(width: f32, height: f32) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: zero_rect(),
            measured: Vec2::new(width, height),
            child: None,
            layout_dirty: false,
        }
    }
}

impl Widget for SlotProbe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        // Deliberately differs from measure to detect preferred-size shortcuts.
        Vec2::new(2000.0, 200.0)
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.measured)
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        if let Some(child) = &mut self.child {
            child.layout(
                origin,
                LayoutConstraints::loose(max_size).constrain(child.measured),
            );
        }
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, _renderer: &mut Renderer) {}
    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.layout_dirty = false;
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(child) = &self.child {
            visitor(child.as_ref());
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
            hit_test_behavior: {
                if self.child.is_some() {
                    HitTestBehavior::ChildrenOnly
                } else {
                    HitTestBehavior::SelfAndChildren
                }
            },
            ..eui::WidgetPolicy::DEFAULT
        }
    }
}

#[test]
fn title_bar_controls_and_icons_stay_square_when_bar_height_changes() {
    for height in [35.0, 48.0, 64.0] {
        let mut bar = WorkbenchTitleBar::new();
        bar.layout(Vec2::new(20.0, 10.0), Vec2::new(1200.0, height));
        for bounds in bar.control_bounds() {
            assert_eq!(bounds.size(), Vec2::splat(26.0));
            assert_eq!((bounds.min.y + bounds.max.y) * 0.5, 10.0 + height * 0.5);
            let icon = title_bar_control_icon_bounds(*bounds, bar.style.control_inset);
            assert_eq!(icon.size(), Vec2::splat(16.0));
            assert_eq!((icon.min + icon.max) * 0.5, (bounds.min + bounds.max) * 0.5);
            for edge in [
                WorkbenchBarEdge::Left,
                WorkbenchBarEdge::Bottom,
                WorkbenchBarEdge::Right,
            ] {
                for expanded in [false, true] {
                    let geometry = layout_control_icon_geometry(icon, edge, expanded);
                    assert_eq!(geometry.outline.size(), Vec2::splat(16.0));
                }
            }
        }
    }
}

#[test]
fn title_bar_icon_fits_small_and_non_square_custom_control_bounds() {
    for size in [
        Vec2::new(26., 38.),
        Vec2::new(38., 26.),
        Vec2::new(14., 12.),
        Vec2::splat(4.),
    ] {
        let bounds = Rect::from_center_size(Vec2::new(50., 60.), size);
        let icon = title_bar_control_icon_bounds(bounds, 5.);
        assert_eq!(icon.width(), icon.height());
        assert!(icon.width() <= 16.);
        assert!(icon.min.x >= bounds.min.x && icon.max.x <= bounds.max.x);
        assert!(icon.min.y >= bounds.min.y && icon.max.y <= bounds.max.y);
    }
}

#[test]
fn title_bar_real_center_uses_measure_and_window_center() {
    let mut bar = WorkbenchTitleBar::new();
    bar.set_center(Some(Box::new(SlotProbe::new(160.0, 32.0))));
    bar.layout(Vec2::new(30.0, 10.0), Vec2::new(1440.0, 48.0));
    let center = bar.center().unwrap().bounds();
    assert_eq!(center.size(), Vec2::new(160.0, 32.0));
    assert_eq!((center.min + center.max) * 0.5, Vec2::new(750.0, 34.0));
    // This point was inside the old 480px fallback, but is now empty background.
    assert!(bar.is_drag_region(Vec2::new(570.0, 34.0)));
    assert_eq!(bar.command_bounds(), center);
}

#[test]
fn title_bar_center_shifts_only_when_side_content_requires_it() {
    for (leading_width, trailing_width) in [(540.0, 50.0), (50.0, 480.0)] {
        let mut bar = WorkbenchTitleBar::new();
        bar.set_leading(Some(Box::new(SlotProbe::new(leading_width, 28.0))));
        bar.set_center(Some(Box::new(SlotProbe::new(300.0, 32.0))));
        bar.set_trailing(Some(Box::new(SlotProbe::new(trailing_width, 28.0))));
        bar.layout(Vec2::ZERO, Vec2::new(1200.0, 48.0));
        let center = bar.center().unwrap().bounds();
        assert_eq!(center.width(), 300.0);
        assert!(center.min.x >= bar.leading().unwrap().bounds().max.x + 8.0);
        assert!(center.max.x <= bar.trailing().unwrap().bounds().min.x - 8.0);
        assert!(bar.trailing().unwrap().bounds().max.x < bar.control_bounds()[1].min.x);
        if leading_width > trailing_width {
            assert_eq!(center.min.x, bar.leading().unwrap().bounds().max.x + 8.0);
        } else {
            assert_eq!(center.max.x, bar.trailing().unwrap().bounds().min.x - 8.0);
        }
    }
}

#[test]
fn title_bar_large_center_is_bounded_in_narrow_windows() {
    for width in [180.0, 300.0, 900.0] {
        let mut bar = WorkbenchTitleBar::new();
        bar.set_leading(Some(Box::new(SlotProbe::new(24.0, 28.0))));
        bar.set_center(Some(Box::new(SlotProbe::new(1400.0, 100.0))));
        bar.set_trailing(Some(Box::new(SlotProbe::new(24.0, 28.0))));
        bar.layout(Vec2::ZERO, Vec2::new(width, 35.0));
        let center = bar.center().unwrap().bounds();
        assert!(center.min.x >= bar.leading().unwrap().bounds().max.x + 8.0);
        assert!(center.max.x <= bar.trailing().unwrap().bounds().min.x - 8.0);
        assert_eq!(center.height(), 35.0);
        assert_eq!(center.min.y, 0.0);
        assert!(center.width() >= 0.0);
    }
}

#[test]
fn title_bar_assigns_exact_slot_to_large_button() {
    let mut bar = WorkbenchTitleBar::new();
    let mut button = eui::Button::new("Run");
    button.style_mut().min_size = Vec2::new(900.0, 70.0);
    bar.set_center(Some(Box::new(button)));
    bar.layout(Vec2::ZERO, Vec2::new(300.0, 35.0));
    let center = bar.center().unwrap().bounds();
    assert_eq!(center.height(), 35.0);
    assert_eq!(center.min.x, bar.control_bounds()[0].max.x + 8.0);
    assert_eq!(center.max.x, bar.control_bounds()[1].min.x - 8.0);
}

#[test]
fn title_bar_fallback_keeps_legacy_search_size_and_drag_exclusion() {
    let mut bar = WorkbenchTitleBar::new();
    bar.layout(Vec2::new(30.0, 10.0), Vec2::new(1200.0, 35.0));
    assert_eq!(bar.command_bounds(), rect_xywh(426.0, 16.0, 408.0, 23.0));
    assert!(!bar.is_drag_region(Vec2::new(630.0, 27.5)));
    bar.set_center(Some(Box::new(SlotProbe::new(100.0, 28.0))));
    bar.layout(Vec2::new(30.0, 10.0), Vec2::new(1200.0, 35.0));
    assert!(bar.is_drag_region(Vec2::new(460.0, 27.5)));
}

#[test]
fn title_bar_transparent_center_only_excludes_actual_children() {
    let mut probe = SlotProbe::new(300.0, 32.0);
    probe.child = Some(Box::new(SlotProbe::new(32.0, 32.0)));
    let mut bar = WorkbenchTitleBar::new();
    bar.set_center(Some(Box::new(probe)));
    bar.layout(Vec2::ZERO, Vec2::new(1200.0, 48.0));
    assert!(!bar.is_drag_region(Vec2::new(466.0, 24.0)));
    assert!(bar.is_drag_region(Vec2::new(600.0, 24.0)));
    for control in bar.control_bounds() {
        assert!(!bar.is_drag_region((control.min + control.max) * 0.5));
    }
}

#[test]
fn title_bar_child_measure_changes_propagate_layout_invalidation() {
    let mut bar = WorkbenchTitleBar::new();
    bar.set_center(Some(Box::new(SlotProbe::new(160.0, 32.0))));
    bar.layout(Vec2::ZERO, Vec2::new(1200.0, 48.0));
    bar.mark_clean();
    assert_eq!(bar.invalidation(), WidgetInvalidation::Clean);
    let child = bar
        .center
        .as_mut()
        .unwrap()
        .as_any_mut()
        .downcast_mut::<SlotProbe>()
        .unwrap();
    child.measured.x = 220.0;
    child.layout_dirty = true;
    assert_eq!(bar.invalidation(), WidgetInvalidation::Layout);
    bar.layout(Vec2::ZERO, Vec2::new(1200.0, 48.0));
    assert_eq!(bar.center().unwrap().bounds().width(), 220.0);
}

#[test]
fn title_bar_slots_avoid_center_and_system_layout_controls() {
    let mut bar = WorkbenchTitleBar::new();
    bar.set_leading(Some(Box::new(Label::new("menu"))));
    bar.set_center(Some(Box::new(Label::new("command"))));
    bar.set_trailing(Some(Box::new(Label::new("actions"))));
    bar.layout(Vec2::ZERO, Vec2::new(1200.0, 35.0));

    let leading = bar.leading().unwrap().bounds();
    let center = bar.center().unwrap().bounds();
    let trailing = bar.trailing().unwrap().bounds();
    assert!(leading.max.x <= center.min.x);
    assert!(center.max.x <= trailing.min.x);
    assert!(trailing.max.x <= bar.control_bounds()[1].min.x);
    assert!(bar.control_bounds()[0].max.x < leading.min.x);
    assert!(bar.control_bounds()[1].min.x > center.max.x);
    assert!(!bar.is_drag_region((leading.min + leading.max) * 0.5));
    assert!(!bar.is_drag_region((center.min + center.max) * 0.5));
    assert!(
        !bar.is_drag_region((bar.control_bounds()[0].min + bar.control_bounds()[0].max) * 0.5)
    );
}

#[test]
fn primary_control_replaces_application_name_after_native_window_buttons() {
    let mut bar = WorkbenchTitleBar::new();
    let mut style = *bar.style();
    style.leading_inset = 78.0;
    bar.set_style(style);
    bar.set_leading(Some(Box::new(Label::new("menu"))));
    bar.layout(Vec2::ZERO, Vec2::new(1200.0, 35.0));

    assert_eq!(bar.control_bounds()[0].min.x, 73.0);
    assert_eq!(bar.leading().unwrap().bounds().min.x, 107.0);
    assert!(bar.control_bounds()[1].min.x > 1100.0);
}

#[test]
fn control_hover_and_press_clear_on_pointer_leave() {
    let mut bar = WorkbenchTitleBar::new();
    bar.layout(Vec2::ZERO, Vec2::new(1200.0, 35.0));
    let right = (bar.control_bounds()[2].min + bar.control_bounds()[2].max) * 0.5;
    bar.update_controls(&EventState {
        pointer: Some(eui::PointerState {
            position: right,
            pressed: true,
            released: false,
        }),
        ..EventState::default()
    });
    assert!(bar.has_hovered_control());
    assert!(bar.has_pressed_control());

    bar.update_controls(&EventState::default());
    assert!(!bar.has_hovered_control());
    assert!(!bar.has_pressed_control());
}

#[test]
fn bottom_bar_slots_keep_left_center_and_right_alignment() {
    let mut bar = WorkbenchBottomBar::new();
    bar.set_left(Some(Box::new(Label::new("left"))));
    bar.set_center(Some(Box::new(Label::new("center"))));
    bar.set_right(Some(Box::new(Label::new("right"))));
    bar.layout(Vec2::ZERO, Vec2::new(900.0, 22.0));

    let left = bar.left().unwrap().bounds();
    let center = bar.center().unwrap().bounds();
    let right = bar.right().unwrap().bounds();
    assert!(left.min.x < center.min.x);
    assert!(center.max.x < right.max.x);
    assert!(((center.min.x + center.max.x) * 0.5 - 450.0).abs() < 0.01);
    assert!(right.max.x <= 892.0);
}
