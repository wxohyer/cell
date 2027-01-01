use crate::widgets::widget::WidgetExt;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use super::*;
#[cfg(feature = "color-picker")]
use crate::ColorPicker;
#[cfg(feature = "retainer")]
use crate::RetainerPanel;
use crate::layout::{DockItem, DockPanel, DockSize};
use crate::renderer::Renderer;
use crate::{
    style::ThemeMode,
    widgets::{
        Button, ButtonStyle, Checkbox, Drawer, Dropdown, DropdownTrigger, Label, MenuEntry, Modal,
        Panel, Popover, ScrollView, Select, SizeBox, TabPage, TabView, TextInput, UiActionKind,
        UiActionValue, VBox,
        widget::{EventState, WidgetRef},
    },
};
use math::{Color32, Rect, Vec2};
use uuid::Uuid;

#[test]
fn overlay_composition_preserves_geometry_and_text_paint_order() {
    use cell_graphics::{GlyphQuad, UiDrawKind, UiMeshBuilder};

    let glyph = |x| GlyphQuad {
        min: Vec2::new(x, 12.0),
        max: Vec2::new(x + 12.0, 24.0),
        uv_min: Vec2::ZERO,
        uv_max: Vec2::new(1.0, 1.0),
        color: Color32::from_rgb(255, 255, 255),
        clip_min: Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
        clip_max: Vec2::new(f32::INFINITY, f32::INFINITY),
        clip_radius: 0.0,
    };
    let mut base_builder = UiMeshBuilder::new();
    base_builder.add_text_quad(glyph(12.0));
    let mut base = base_builder.finish();

    let mut overlay_builder = UiMeshBuilder::new();
    overlay_builder.add_rect(
        Rect::from_min_max(Vec2::new(10.0, 10.0), Vec2::new(50.0, 50.0)),
        Some(Color32::from_rgb(20, 20, 20)),
        None,
    );
    overlay_builder.add_text_quad(glyph(18.0));
    append_overlay_layer(&mut base, overlay_builder.finish(), &[]);

    let kinds = base
        .draw_ranges()
        .iter()
        .map(|range| range.kind)
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        vec![UiDrawKind::Glyph, UiDrawKind::Geometry, UiDrawKind::Glyph]
    );
    assert_eq!(base.glyphs.len(), 2);
}

#[test]
fn checkbox_scene_emits_one_widget_independent_action() {
    let mut root = Panel::new();
    root.set_padding(0.0);
    let checkbox_id = root.push(Checkbox::new("Protocol"));
    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(200.0, 80.0), UiInput::default());
    let position = Vec2::new(12.0, 12.0);

    scene.update(
        Vec2::new(200.0, 80.0),
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    let frame = scene.update(
        Vec2::new(200.0, 80.0),
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );

    assert_eq!(
        frame.actions,
        vec![
            UiAction::new(checkbox_id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Bool(true))
        ]
    );
}

#[test]
fn visible_transient_overlay_owns_outside_click_path() {
    let mut root = Panel::new();
    let button_id = root.push(Button::new("Underlying action"));
    let mut popover = Popover::new("Temporary overlay");
    let popover_id = popover.id();
    popover.set_visible(true);
    root.push(popover);
    root.layout(Vec2::ZERO, Vec2::new(320.0, 220.0));

    let button_bounds = find_widget(&root, button_id).unwrap().bounds();
    let point = Vec2::new(button_bounds.min.x + 4.0, button_bounds.min.y + 4.0);
    let path = blocking_overlay_path(&root, point).unwrap();

    assert!(path.contains(&popover_id));
    assert!(!path.contains(&button_id));
}

#[test]
fn escape_dismisses_the_topmost_popup_through_overlay_manager() {
    let mut root = Panel::new();
    let mut popover = Popover::new("Temporary overlay");
    let popover_id = popover.id();
    popover.set_visible(true);
    root.push(popover);
    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(320.0, 220.0), UiInput::default());

    let frame = scene.update(
        Vec2::new(320.0, 220.0),
        UiInput {
            cancel: true,
            ..UiInput::default()
        },
    );

    assert_eq!(
        frame.actions,
        vec![UiAction::new(popover_id, UiActionKind::Closed)]
    );
    assert_eq!(
        scene
            .widget(popover_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Popover>())
            .map(Popover::is_visible),
        Some(false)
    );
}

#[test]
fn outside_pointer_dismisses_popup_without_clicking_through() {
    let mut root = Panel::new();
    root.set_padding(0.0);
    let button_id = root.push(Button::new("Underlying action"));
    let mut popover = Popover::new("Temporary overlay");
    let popover_id = popover.id();
    popover.set_visible(true);
    root.push(popover);
    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(400.0, 300.0), UiInput::default());
    let button_bounds = scene.widget(button_id).expect("button exists").bounds();
    let position = button_bounds.min + Vec2::splat(4.0);

    let frame = scene.update(
        Vec2::new(400.0, 300.0),
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );

    assert_eq!(
        frame.actions,
        vec![UiAction::new(popover_id, UiActionKind::Closed)]
    );
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.source == button_id)
    );
}

#[test]
fn tab_navigation_wraps_and_pointer_focus_stays_invisible() {
    let mut root = Panel::new();
    let first = root.push(Button::new("First"));
    let second = root.push(Button::new("Second"));
    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(240.0, 160.0), UiInput::default());

    scene.request_focus_next();
    scene.update(Vec2::new(240.0, 160.0), UiInput::default());
    assert_eq!(scene.focused_widget(), Some(first));
    assert!(scene.is_focus_visible());
    let first_button = scene
        .widget(first)
        .and_then(|widget| widget.as_any().downcast_ref::<Button>())
        .unwrap();
    assert!(first_button.is_focused());
    assert!(first_button.is_focus_visible());

    scene.request_focus_previous();
    scene.update(Vec2::new(240.0, 160.0), UiInput::default());
    assert_eq!(scene.focused_widget(), Some(second));

    let first_bounds = scene.widget(first).unwrap().bounds();
    let pointer_position = Vec2::new(
        (first_bounds.min.x + first_bounds.max.x) * 0.5,
        (first_bounds.min.y + first_bounds.max.y) * 0.5,
    );
    scene.update(
        Vec2::new(240.0, 160.0),
        UiInput {
            pointer: Some(PointerState {
                position: pointer_position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    assert_eq!(scene.focused_widget(), Some(first));
    assert!(!scene.is_focus_visible());
    let first_button = scene
        .widget(first)
        .and_then(|widget| widget.as_any().downcast_ref::<Button>())
        .unwrap();
    assert!(first_button.is_focused());
    assert!(!first_button.is_focus_visible());
}

#[test]
fn modal_focus_scope_traps_navigation_and_restores_previous_focus() {
    let mut root = Panel::new();
    let outside = root.push(Button::new("Outside"));

    let mut modal_content = VBox::new();
    modal_content.set_spacing(8.0);
    let first_inside = modal_content.push(Button::new("First inside"));
    let second_inside = modal_content.push(Button::new("Second inside"));
    let mut modal = Modal::new(Box::new(modal_content));
    modal.set_visible(false);
    let modal_id = root.push(modal);

    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(320.0, 240.0), UiInput::default());
    scene.request_focus(outside);
    scene.update(Vec2::new(320.0, 240.0), UiInput::default());
    assert_eq!(scene.focused_widget(), Some(outside));

    scene
        .widget_mut(modal_id)
        .and_then(|widget| widget.as_any_mut().downcast_mut::<Modal>())
        .unwrap()
        .set_visible(true);
    scene.update(Vec2::new(320.0, 240.0), UiInput::default());
    assert_eq!(scene.focused_widget(), Some(first_inside));

    scene.request_focus_next();
    scene.update(Vec2::new(320.0, 240.0), UiInput::default());
    assert_eq!(scene.focused_widget(), Some(second_inside));

    scene.request_focus_previous();
    scene.update(Vec2::new(320.0, 240.0), UiInput::default());
    assert_eq!(scene.focused_widget(), Some(first_inside));

    scene.request_focus(outside);
    scene.update(Vec2::new(320.0, 240.0), UiInput::default());
    assert_eq!(scene.focused_widget(), Some(first_inside));

    let dismissed = scene.update(
        Vec2::new(320.0, 240.0),
        UiInput {
            cancel: true,
            ..UiInput::default()
        },
    );
    assert_eq!(
        dismissed.actions,
        vec![UiAction::new(modal_id, UiActionKind::Dismissed)]
    );
    assert_eq!(scene.focused_widget(), Some(outside));
    assert!(!scene.is_focus_visible());
}

#[test]
fn idle_frame_consumes_focus_after_host_renders_menu_action() {
    let size = Vec2::new(320., 160.);
    let mut root = Panel::new();
    let first = root.push(TextInput::new());
    let second = root.push(TextInput::new());
    let mut scene = UiScene::new(root);
    scene.update(size, UiInput::default());

    scene.request_focus(first);
    scene.render(size);
    assert!(scene.needs_frame());
    scene.update(size, UiInput::default());
    assert_eq!(scene.focused_widget(), Some(first));
    scene.request_focus_next();
    scene.render(size);
    scene.update(size, UiInput::default());
    assert_eq!(scene.focused_widget(), Some(second));
    assert!(scene.request_keyboard_focus(first));
    scene.render(size);
    scene.update(size, UiInput::default());
    assert_eq!(scene.focused_widget(), Some(first));
    assert!(!scene.has_pending_focus());
}

#[test]
fn pointer_focused_text_input_edits_without_showing_keyboard_focus() {
    let mut root = Panel::new();
    let input_id = root.push(TextInput::new());
    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(240.0, 100.0), UiInput::default());
    let bounds = scene.widget(input_id).unwrap().bounds();
    let position = Vec2::new(
        (bounds.min.x + bounds.max.x) * 0.5,
        (bounds.min.y + bounds.max.y) * 0.5,
    );

    scene.update(
        Vec2::new(240.0, 100.0),
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    scene.update(
        Vec2::new(240.0, 100.0),
        UiInput {
            text_edit: Some(TextEditState {
                insert: Some("abc".into()),
                ..TextEditState::default()
            }),
            ..UiInput::default()
        },
    );

    let input = scene
        .widget(input_id)
        .and_then(|widget| widget.as_any().downcast_ref::<TextInput>())
        .unwrap();
    assert_eq!(input.text(), "abc");
    assert!(input.is_focused());
    assert!(!input.is_focus_visible());
}

#[test]
fn pointer_down_event_captures_target_and_bubbles() {
    let mut root = Panel::new();
    let leaf = TestLeaf::default();
    let leaf_id = leaf.id();
    root.add_child(Box::new(leaf));
    let root_id = root.id();

    let mut scene = UiScene::new(root);
    let frame = scene.update(
        Vec2::new(200.0, 200.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20.0, 20.0),
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            secondary_pointer_pressed: false,
            secondary_pointer_released: false,
            middle_pointer: None,
            activate: false,
            cancel: false,
            text_edit: None,
            scroll_delta: Vec2::ZERO,
            touchpad_scroll: false,
            scroll_started: false,
            scroll_ended: false,
            scroll_touch_active: false,
            scroll_momentum: false,
            delta_seconds: 0.0,
            modifiers: UiModifiers::default(),
            window_focused: None,
        },
    );

    let phases = frame
        .ui_events
        .iter()
        .filter(|record| {
            matches!(
                record.event.kind,
                UiEventKind::Pointer(PointerEvent {
                    kind: PointerEventKind::Down,
                    ..
                })
            )
        })
        .map(|record| (record.phase, record.widget))
        .collect::<Vec<_>>();

    assert_eq!(phases.len(), 3);
    assert_eq!(phases[0], (UiEventPhase::Capture, root_id));
    assert_eq!(phases[1], (UiEventPhase::Target, leaf_id));
    assert_eq!(phases[2], (UiEventPhase::Bubble, root_id));
}

#[test]
fn capture_stop_prevents_target_and_bubble() {
    let mut root = Panel::new();
    let root_id = root.id();
    let mut interceptor = Interceptor::new(Some(UiEventPhase::Capture));
    let leaf_id = interceptor.push_child(Box::new(TestLeaf::default()));
    let interceptor_id = interceptor.id();
    root.add_child(Box::new(interceptor));

    let mut scene = UiScene::new(root);
    let frame = scene.update(
        Vec2::new(200.0, 200.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20.0, 20.0),
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            secondary_pointer_pressed: false,
            secondary_pointer_released: false,
            middle_pointer: None,
            activate: false,
            cancel: false,
            text_edit: None,
            scroll_delta: Vec2::ZERO,
            touchpad_scroll: false,
            scroll_started: false,
            scroll_ended: false,
            scroll_touch_active: false,
            scroll_momentum: false,
            delta_seconds: 0.0,
            modifiers: UiModifiers::default(),
            window_focused: None,
        },
    );

    let down_events: Vec<_> = frame
        .ui_events
        .iter()
        .filter(|record| {
            matches!(
                record.event.kind,
                UiEventKind::Pointer(PointerEvent {
                    kind: PointerEventKind::Down,
                    ..
                })
            )
        })
        .collect();
    assert_eq!(down_events.len(), 2);
    assert_eq!(down_events[0].phase, UiEventPhase::Capture);
    assert_eq!(down_events[0].widget, root_id);
    assert_eq!(down_events[1].phase, UiEventPhase::Capture);
    assert_eq!(down_events[1].widget, interceptor_id);
    assert!(down_events[1].propagation_stopped);
    assert_eq!(down_events[1].event.target, leaf_id);
}

#[test]
fn bubble_stop_prevents_ancestors_from_receiving_event() {
    let mut root = Panel::new();
    let root_id = root.id();
    let mut interceptor = Interceptor::new(Some(UiEventPhase::Bubble));
    let leaf_id = interceptor.push_child(Box::new(TestLeaf::default()));
    let interceptor_id = interceptor.id();
    root.add_child(Box::new(interceptor));

    let mut scene = UiScene::new(root);
    let frame = scene.update(
        Vec2::new(200.0, 200.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20.0, 20.0),
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            secondary_pointer_pressed: false,
            secondary_pointer_released: false,
            middle_pointer: None,
            activate: false,
            cancel: false,
            text_edit: None,
            scroll_delta: Vec2::ZERO,
            touchpad_scroll: false,
            scroll_started: false,
            scroll_ended: false,
            scroll_touch_active: false,
            scroll_momentum: false,
            delta_seconds: 0.0,
            modifiers: UiModifiers::default(),
            window_focused: None,
        },
    );

    let down_events = frame
        .ui_events
        .iter()
        .filter(|record| {
            matches!(
                record.event.kind,
                UiEventKind::Pointer(PointerEvent {
                    kind: PointerEventKind::Down,
                    ..
                })
            )
        })
        .collect::<Vec<_>>();
    // 预期根执行捕获、叶执行目标，冒泡仅到拦截器。
    assert_eq!(down_events.len(), 4);
    assert_eq!(down_events[0].phase, UiEventPhase::Capture);
    assert_eq!(down_events[0].widget, root_id);
    assert_eq!(down_events[1].phase, UiEventPhase::Capture);
    assert_eq!(down_events[1].widget, interceptor_id);
    assert_eq!(down_events[2].phase, UiEventPhase::Target);
    assert_eq!(down_events[2].widget, leaf_id);
    assert_eq!(down_events[3].phase, UiEventPhase::Bubble);
    assert_eq!(down_events[3].widget, interceptor_id);
    assert!(down_events[3].propagation_stopped);
}

#[test]
fn pointer_capture_keeps_drag_target_until_release() {
    let mut root = Panel::new();
    let leaf = TestLeaf::default();
    let leaf_id = leaf.id();
    root.add_child(Box::new(leaf));
    let mut scene = UiScene::new(root);

    scene.update(
        Vec2::new(200.0, 200.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20.0, 20.0),
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    let moved = scene.update(
        Vec2::new(200.0, 200.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(180.0, 180.0),
                pressed: true,
                released: false,
            }),
            ..Default::default()
        },
    );
    assert!(moved.ui_events.iter().any(|record| {
        record.event.target == leaf_id
            && matches!(
                record.event.kind,
                UiEventKind::Pointer(PointerEvent {
                    kind: PointerEventKind::Move,
                    ..
                })
            )
    }));

    let released = scene.update(
        Vec2::new(200.0, 200.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(180.0, 180.0),
                pressed: false,
                released: true,
            }),
            ..Default::default()
        },
    );
    assert!(released.ui_events.iter().any(|record| {
        record.event.target == leaf_id
            && matches!(
                record.event.kind,
                UiEventKind::Pointer(PointerEvent {
                    kind: PointerEventKind::Up,
                    ..
                })
            )
    }));
}

#[test]
fn wheel_scrolls_the_panel_below_the_pointer() {
    let mut root = Panel::new();
    for index in 0..20 {
        root.push(crate::widgets::Label::new(format!("row {index}")));
    }
    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(160.0, 100.0), UiInput::default());
    assert_eq!(
        scene
            .root()
            .as_any()
            .downcast_ref::<Panel>()
            .unwrap()
            .vertical_scroll_offset(),
        0.0
    );

    scene.update(
        Vec2::new(160.0, 100.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20.0, 20.0),
                pressed: false,
                released: false,
            }),
            scroll_delta: Vec2::new(0.0, 48.0),
            ..Default::default()
        },
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<Panel>()
            .unwrap()
            .vertical_scroll_offset()
            > 0.0
    );
}

#[test]
fn wheel_scrolls_a_scroll_view_inside_a_custom_container() {
    let mut content = SizeBox::new().with_child(crate::widgets::Label::new("tall content"));
    content.set_height(Some(640.0));
    let scroll = ScrollView::with_content(Box::new(content));
    let scroll_id = scroll.id();
    let custom = CountingContainer::new(Box::new(scroll), Rc::new(Cell::new(0)));
    let mut viewport = SizeBox::new().with_child(custom);
    viewport.set_width(Some(160.0));
    viewport.set_height(Some(100.0));
    let mut root = Panel::new();
    root.push(viewport);
    let mut scene = UiScene::new(root);

    scene.update(Vec2::new(160.0, 100.0), UiInput::default());
    let scroll = scene
        .widget(scroll_id)
        .and_then(|widget| widget.as_any().downcast_ref::<ScrollView>())
        .unwrap();
    assert!(scroll.vertical_scroll_range() > 0.0);
    assert_eq!(scroll.scroll_offset().y, 0.0);

    scene.update(
        Vec2::new(160.0, 100.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20.0, 20.0),
                pressed: false,
                released: false,
            }),
            scroll_delta: Vec2::new(0.0, 48.0),
            ..Default::default()
        },
    );

    let scroll = scene
        .widget(scroll_id)
        .and_then(|widget| widget.as_any().downcast_ref::<ScrollView>())
        .unwrap();
    assert!(scroll.scroll_offset().y > 0.0);
}

#[test]
fn button_hover_motion_requests_frames_until_it_finishes() {
    let mut root = Panel::new();
    root.push(Button::new("Hover"));
    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(200.0, 100.0), UiInput::default());

    let hovering = |delta_seconds| UiInput {
        pointer: Some(PointerState {
            position: Vec2::new(20.0, 20.0),
            ..Default::default()
        }),
        delta_seconds,
        ..Default::default()
    };

    let entered = scene.update(Vec2::new(200.0, 100.0), hovering(0.016));
    assert!(entered.animations_active);
    assert!(entered.mesh_changed);

    let settled = scene.update(Vec2::new(200.0, 100.0), hovering(0.2));
    assert!(!settled.animations_active);
    assert!(settled.mesh_changed);
    assert!(settled.timings.tree_nodes_visited < entered.timings.tree_nodes_visited);
    assert_eq!(settled.timings.widgets_advanced, 1);

    let idle = scene.update(Vec2::new(200.0, 100.0), hovering(0.016));
    assert!(!idle.animations_active);
    assert!(!idle.mesh_changed);
}

#[test]
fn paint_only_hover_motion_does_not_repeat_layout() {
    let layout_count = Rc::new(Cell::new(0));
    let mut root = Panel::new();
    root.add_child(Box::new(CountingContainer::new(
        Box::new(Button::new("Hover")),
        Rc::clone(&layout_count),
    )));
    let mut scene = UiScene::new(root);

    scene.update(Vec2::new(200.0, 100.0), UiInput::default());
    assert_eq!(layout_count.get(), 1);

    let frame = scene.update(
        Vec2::new(200.0, 100.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20.0, 20.0),
                ..Default::default()
            }),
            delta_seconds: 0.016,
            ..Default::default()
        },
    );

    assert!(frame.animations_active);
    assert!(frame.mesh_changed);
    assert_eq!(layout_count.get(), 1);
}

#[test]
fn portal_animation_reuses_the_static_scene_mesh() {
    let mut root = Panel::new();
    root.push(Button::new("Static background"));
    let drawer = Drawer::new(Box::new(Button::new("Animated portal")));
    let drawer_id = drawer.id();
    root.push(drawer);
    let mut scene = UiScene::new(root);
    let size = Vec2::new(640.0, 360.0);
    scene.update(size, UiInput::default());

    scene
        .widget_mut(drawer_id)
        .and_then(|widget| widget.as_any_mut().downcast_mut::<Drawer>())
        .expect("drawer")
        .set_open(true);
    let first = scene.update(
        size,
        UiInput {
            delta_seconds: 1.0 / 60.0,
            ..UiInput::default()
        },
    );
    assert!(first.mesh_changed);
    assert!(!first.timings.base_mesh_reused);

    let next = scene.update(
        size,
        UiInput {
            delta_seconds: 1.0 / 60.0,
            ..UiInput::default()
        },
    );
    assert!(next.mesh_changed);
    assert!(next.timings.base_mesh_reused);
}

#[test]
#[cfg(feature = "retainer")]
fn composite_protocol_reaches_retainer_and_scroll_children() {
    let button = Button::new("Nested");
    let button_id = button.id();
    let scroll = ScrollView::with_content(Box::new(button));
    let retainer = RetainerPanel::new(Box::new(scroll));
    let mut root = Panel::new();
    root.add_child(Box::new(retainer));
    let mut scene = UiScene::new(root);

    scene.update(Vec2::new(240.0, 140.0), UiInput::default());
    assert!(scene.widget(button_id).is_some());

    let frame = scene.update(
        Vec2::new(240.0, 140.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(24.0, 24.0),
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );

    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|action| action.source == button_id)
            .collect::<Vec<_>>(),
        vec![&UiAction::new(button_id, UiActionKind::Pressed)]
    );
    assert!(
        frame
            .ui_events
            .iter()
            .any(|record| { record.widget == button_id && record.phase == UiEventPhase::Target })
    );
}

#[test]
fn widget_index_rejects_duplicate_ids_instead_of_routing_ambiguously() {
    let first = TestLeaf::new();
    let duplicate_id = first.id;
    let mut second = TestLeaf::new();
    second.id = duplicate_id;
    let mut root = Panel::new();
    root.add_child(Box::new(first));
    root.add_child(Box::new(second));
    let mut scene = UiScene::new(root);

    scene.render(Vec2::new(240.0, 140.0));

    assert!(scene.duplicate_widget_ids().any(|id| id == duplicate_id));
    assert_eq!(scene.with_widget(duplicate_id, Widget::id), None);
}

#[test]
fn dirty_widget_index_rejects_duplicate_ids_for_read_and_mutation() {
    let first = TestLeaf::new();
    let duplicate_id = first.id;
    let mut second = TestLeaf::new();
    second.id = duplicate_id;
    let mut root = Panel::new();
    root.add_child(Box::new(first));
    root.add_child(Box::new(second));
    let mut scene = UiScene::new(root);

    // 尚未渲染时 widget_paths_dirty == true，读写都必须拒绝重复 ID。
    assert_eq!(scene.with_widget(duplicate_id, Widget::id), None);
    let mut mutated = false;
    assert_eq!(
        scene.with_widget_mut(duplicate_id, |_| {
            mutated = true;
        }),
        None
    );
    assert!(!mutated);

    // 渲染后再通过正常结构修改标脏索引，仍必须拒绝重复 ID。
    let root_id = scene.root().id();
    scene.render(Vec2::new(240.0, 140.0));
    assert!(scene.with_widget_mut(root_id, |_| ()).is_some());
    assert_eq!(scene.with_widget(duplicate_id, Widget::id), None);
    assert_eq!(
        scene.with_widget_mut(duplicate_id, |_| {
            mutated = true;
        }),
        None
    );
    assert!(!mutated);
    assert_eq!(
        scene.with_widget_mut_preserving_structure(duplicate_id, |_| {
            mutated = true;
        }),
        None
    );
    assert!(!mutated);
}

#[test]
fn static_scene_invalidation_wakes_needs_frame_until_rendered() {
    let label = Label::new("initial");
    let label_id = label.id();
    let mut root = Panel::new();
    root.add_child(Box::new(label));
    let mut scene = UiScene::new(root);

    scene.render(Vec2::new(240.0, 140.0));
    assert!(!scene.needs_frame());

    scene
        .with_widget_mut(label_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Label>()
                .unwrap()
                .set_text("updated");
        })
        .unwrap();
    assert!(
        scene.needs_frame(),
        "static widget mutation must wake a dirty-only host for the next frame"
    );

    scene.render(Vec2::new(240.0, 140.0));
    assert!(
        !scene.needs_frame(),
        "static scene must return to idle after rendering the pending invalidation"
    );

    scene
        .with_widget_mut_preserving_structure(label_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Label>()
                .unwrap()
                .set_text("updated-again");
        })
        .unwrap();
    assert!(scene.needs_frame());

    scene.render(Vec2::new(240.0, 140.0));
    assert!(!scene.needs_frame());

    scene.set_theme(Theme::light()).unwrap();
    assert!(scene.needs_frame());

    scene.render(Vec2::new(240.0, 140.0));
    assert!(!scene.needs_frame());
}

#[test]
fn typed_widget_helpers_visit_matching_type_and_reject_mismatches() {
    let label = Label::new("hello");
    let label_id = label.id();
    let mut root = Panel::new();
    root.add_child(Box::new(label));
    let mut scene = UiScene::new(root);
    scene.render(Vec2::new(240.0, 140.0));

    assert_eq!(
        scene.with_widget_as::<Label, _>(label_id, |l| l.text().to_owned()),
        Some("hello".to_owned())
    );
    assert_eq!(scene.with_widget_as::<Panel, _>(label_id, Widget::id), None);

    scene
        .with_widget_mut_as::<Label, _>(label_id, |l| l.set_text("world"))
        .unwrap();
    assert_eq!(
        scene.with_widget_as::<Label, _>(label_id, |l| l.text().to_owned()),
        Some("world".to_owned())
    );

    scene.render(Vec2::new(240.0, 140.0));
    scene
        .with_widget_mut_preserving_structure_as::<Label, _>(label_id, |l| l.set_text("fast"))
        .unwrap();
    assert!(!scene.widget_index_dirty);
    assert_eq!(
        scene.with_widget_as::<Label, _>(label_id, |l| l.text().to_owned()),
        Some("fast".to_owned())
    );
}

#[test]
fn batch_leaf_with_widget_mut_preserves_widget_paths_without_rescanning() {
    let mut root = Panel::new();
    let root_id = root.id();
    let mut ids = Vec::with_capacity(64);
    for i in 0..64 {
        let label = Label::new(format!("init-{i}"));
        ids.push(label.id());
        root.add_child(Box::new(label));
    }
    let mut scene = UiScene::new(root);
    scene.render(Vec2::new(320.0, 240.0));
    assert!(!scene.widget_paths_dirty);

    for (i, &id) in ids.iter().enumerate() {
        scene
            .with_widget_mut_as::<Label, _>(id, |label| label.set_text(format!("next-{i}")))
            .unwrap();
        assert!(
            !scene.widget_paths_dirty,
            "leaf mutation #{i} must keep widget_paths_dirty false"
        );
    }
    assert_eq!(
        scene.with_widget_as::<Label, _>(ids[63], |l| l.text().to_owned()),
        Some("next-63".to_owned())
    );

    // 修改容器节点仍必须保守标脏路径索引。
    scene.with_widget_mut(root_id, |_| ()).unwrap();
    assert!(scene.widget_paths_dirty);
}

#[test]
fn structure_preserving_widget_mutation_reuses_the_widget_index() {
    let label = Label::new("before");
    let label_id = label.id();
    let mut root = Panel::new();
    root.add_child(Box::new(label));
    let mut scene = UiScene::new(root);
    scene.render(Vec2::new(240.0, 140.0));

    assert!(!scene.widget_index_dirty);
    scene.with_widget_mut_preserving_structure(label_id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Label>()
            .expect("label ID must still resolve")
            .set_text("after");
    });

    assert!(!scene.widget_index_dirty);
    scene.render(Vec2::new(240.0, 140.0));
    assert_eq!(
        scene.with_widget(label_id, |widget| {
            widget
                .as_any()
                .downcast_ref::<Label>()
                .expect("label type must remain stable")
                .text()
                .to_owned()
        }),
        Some("after".to_owned())
    );
}

#[test]
#[cfg(feature = "retainer")]
fn retainer_continuous_modes_keep_the_frame_scheduler_awake() {
    let mut retainer = RetainerPanel::new(Box::new(TestLeaf::default()));
    retainer.set_update_mode(crate::widgets::RetainerUpdateMode::Always);
    let mut root = Panel::new();
    root.add_child(Box::new(retainer));
    let mut scene = UiScene::new(root);

    scene.update(Vec2::new(160.0, 100.0), UiInput::default());
    let next = scene.update(Vec2::new(160.0, 100.0), UiInput::default());

    assert!(next.animations_active);
    assert!(next.mesh_changed);
}

#[test]
fn runtime_theme_switch_updates_managed_widgets_only() {
    let managed = Button::new("Managed");
    let managed_id = managed.id();
    let mut custom_style = ButtonStyle::default();
    custom_style.normal.background = Color32::from_rgb(255, 0, 255);
    let custom = Button::new("Custom").with_style(custom_style);
    let custom_id = custom.id();
    let mut root = Panel::new();
    root.add_child(Box::new(managed));
    root.add_child(Box::new(custom));
    let mut scene = UiScene::new(root);

    let light = Theme::light().with_reduced_motion(true);
    scene.set_theme(light).unwrap();

    let managed = scene
        .widget(managed_id)
        .unwrap()
        .as_any()
        .downcast_ref::<Button>()
        .unwrap();
    let custom = scene
        .widget(custom_id)
        .unwrap()
        .as_any()
        .downcast_ref::<Button>()
        .unwrap();
    assert_eq!(managed.style().normal.background, light.palette.surface);
    assert_eq!(
        custom.style().normal.background,
        Color32::from_rgb(255, 0, 255)
    );
    assert_eq!(scene.theme().mode, ThemeMode::Light);
    assert!(scene.motion_theme().reduced_motion);
}

#[test]
fn runtime_theme_switch_reaches_hidden_and_inactive_descendants_once() {
    let hidden_button = Button::new("Hidden");
    let hidden_button_id = hidden_button.id();
    let mut modal = Modal::new(Box::new(hidden_button));
    modal.set_visible(false);

    let active_button = Button::new("Active");
    let inactive_button = Button::new("Inactive");
    let inactive_button_id = inactive_button.id();
    let mut tabs = TabView::new();
    tabs.push_page(TabPage::with_widget("Active", Box::new(active_button)));
    tabs.push_page(TabPage::with_widget("Inactive", Box::new(inactive_button)));

    let mut root = Panel::new();
    root.add_child(Box::new(modal));
    root.add_child(Box::new(tabs));
    let mut scene = UiScene::new(root);
    let light = Theme::light();
    scene.set_theme(light).unwrap();

    for id in [hidden_button_id, inactive_button_id] {
        let button = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<Button>())
            .expect("all retained descendants stay indexed and themed");
        assert_eq!(button.style().normal.background, light.palette.surface);
    }
}

#[test]
fn semantics_tree_uses_scene_visibility_enabled_and_focus_state() {
    let button = Button::new("Run");
    let button_id = button.id();
    let mut hidden_modal = Modal::new(Box::new(Button::new("Hidden action")));
    let hidden_modal_id = hidden_modal.id();
    hidden_modal.set_visible(false);
    let mut root = Panel::new();
    root.add_child(Box::new(button));
    root.add_child(Box::new(hidden_modal));
    let mut scene = UiScene::new(root);
    scene.render(Vec2::new(320.0, 180.0));
    scene.request_focus(button_id);
    scene.update(Vec2::new(320.0, 180.0), UiInput::default());

    let tree = scene.semantics_tree().expect("visible root semantics");
    let button = tree.find(button_id).expect("button semantics");
    assert_eq!(button.semantics.role, crate::widgets::SemanticsRole::Button);
    assert_eq!(button.semantics.label.as_deref(), Some("Run"));
    assert!(button.enabled);
    assert!(button.focused);
    assert!(tree.find(hidden_modal_id).is_none());
}

#[test]
fn modal_overlay_is_arranged_against_the_scene_viewport_not_its_parent_stage() {
    let modal = Modal::new(Box::new(Button::new("Confirm")));
    let modal_id = modal.id();
    let mut local_stage = SizeBox::new().with_child(modal);
    local_stage.set_width(Some(180.0));
    local_stage.set_height(Some(90.0));
    let mut root = Panel::new();
    root.add_child(Box::new(local_stage));
    let mut scene = UiScene::new(root);
    let viewport = Vec2::new(640.0, 360.0);

    scene.render(viewport);

    let bounds = scene
        .with_widget(modal_id, Widget::bounds)
        .expect("visible modal remains in the scene index");
    assert_eq!(bounds, Rect::from_min_max(Vec2::ZERO, viewport));
    assert_eq!(scene.overlay_manager().entries().len(), 1);
    assert_eq!(scene.overlay_manager().entries()[0].bounds, bounds);
}

#[test]
fn window_focus_suspends_visual_semantic_and_ime_focus_without_losing_target() {
    let input = TextInput::new();
    let input_id = input.id();
    let mut root = Panel::new();
    root.add_child(Box::new(input));
    let mut scene = UiScene::new(root);
    scene.request_focus_next();
    let active = scene.update(Vec2::new(320.0, 180.0), UiInput::default());

    assert_eq!(scene.focused_widget(), Some(input_id));
    assert!(scene.is_focus_visible());
    assert!(active.ime_position.is_some());

    let inactive = scene.update(
        Vec2::new(320.0, 180.0),
        UiInput {
            window_focused: Some(false),
            ..UiInput::default()
        },
    );
    assert_eq!(scene.focused_widget(), Some(input_id));
    assert!(!scene.is_window_focused());
    assert!(!scene.is_focus_visible());
    assert!(inactive.ime_position.is_none());
    assert!(
        !scene
            .semantics_tree()
            .unwrap()
            .find(input_id)
            .unwrap()
            .focused
    );

    let restored = scene.update(
        Vec2::new(320.0, 180.0),
        UiInput {
            window_focused: Some(true),
            ..UiInput::default()
        },
    );
    assert!(scene.is_focus_visible());
    assert!(restored.ime_position.is_some());
}

#[test]
fn open_dropdown_overlay_blocks_hover_dropdown_below_it() {
    let mut first = Dropdown::new("一级菜单");
    first.push(MenuEntry::item("one", "菜单项一")).unwrap();
    first.push(MenuEntry::item("two", "菜单项二")).unwrap();
    first.set_open(true);
    let first_id = first.id();

    let mut below = Dropdown::new("下方菜单");
    below.set_trigger(DropdownTrigger::Hover);
    below.style_mut().text_color = Color32::from_rgb(255, 0, 0);
    let below_id = below.id();

    let mut root = Panel::new();
    root.set_padding(0.0);
    root.set_spacing(0.0);
    root.add_child(Box::new(first));
    root.add_child(Box::new(below));
    let mut scene = UiScene::new(root);
    let initial = scene.render(Vec2::new(320.0, 240.0));
    let popup = scene
        .widget(first_id)
        .and_then(|widget| widget.as_any().downcast_ref::<Dropdown>())
        .and_then(Dropdown::popup_bounds)
        .unwrap();
    let below_bounds = scene.widget(below_id).unwrap().bounds();
    let overlap = Vec2::new(
        popup.min.x + 12.0,
        (popup.min.y.max(below_bounds.min.y) + popup.max.y.min(below_bounds.max.y)) * 0.5,
    );
    assert!(rect_contains(popup, overlap));
    assert!(rect_contains(below_bounds, overlap));
    let red_glyph = initial
        .glyphs
        .iter()
        .position(|glyph| glyph.color == Color32::from_rgb(255, 0, 0))
        .expect("lower dropdown label is retained");
    let red_paint = initial
        .draw_ranges()
        .iter()
        .position(|range| {
            range.kind == cell_graphics::UiDrawKind::Glyph
                && (red_glyph as u32) >= range.start
                && (red_glyph as u32) < range.start + range.count
        })
        .expect("lower label participates in ordered painting");
    assert!(
        initial.draw_ranges()[red_paint + 1..]
            .iter()
            .any(|range| range.kind == cell_graphics::UiDrawKind::Geometry),
        "popup geometry must paint after the lower label"
    );

    scene.update(
        Vec2::new(320.0, 240.0),
        UiInput {
            pointer: Some(PointerState {
                position: overlap,
                ..Default::default()
            }),
            ..Default::default()
        },
    );

    let below = scene
        .widget(below_id)
        .and_then(|widget| widget.as_any().downcast_ref::<Dropdown>())
        .unwrap();
    assert!(!below.is_open());
}

#[test]
fn dropdown_popup_selects_an_item_without_reflowing_later_siblings() {
    let mut dropdown = Dropdown::new("Actions");
    dropdown.push(MenuEntry::item("copy", "Copy")).unwrap();
    dropdown.push(MenuEntry::item("delete", "Delete")).unwrap();
    let dropdown_id = dropdown.id();

    let mut root = Panel::new();
    root.set_padding(0.0);
    root.set_spacing(8.0);
    root.add_child(Box::new(dropdown));
    let sibling_id = root.push(Button::new("Later sibling"));
    let mut scene = UiScene::new(root);
    let size = Vec2::new(320.0, 240.0);
    scene.update(size, UiInput::default());
    let sibling_before = scene.widget(sibling_id).unwrap().bounds();

    let trigger = scene.widget(dropdown_id).unwrap().bounds();
    let trigger_position = (trigger.min + trigger.max) * 0.5;
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: trigger_position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: trigger_position,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );

    let popup = scene
        .widget(dropdown_id)
        .and_then(|widget| widget.as_any().downcast_ref::<Dropdown>())
        .and_then(Dropdown::popup_bounds)
        .expect("dropdown opens into an overlay");
    assert_eq!(scene.widget(sibling_id).unwrap().bounds(), sibling_before);

    let item_position = Vec2::new(popup.min.x + 16.0, popup.min.y + 16.0);
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: item_position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    let selected = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: item_position,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );

    assert!(selected.actions.iter().any(|action| {
        action.source == dropdown_id
            && action.kind == UiActionKind::Activated
            && action.value == UiActionValue::Text("copy".to_owned())
    }));
    assert!(
        scene
            .widget(dropdown_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Dropdown>())
            .is_some_and(|dropdown| !dropdown.is_open())
    );
}

#[test]
fn stationary_pointer_frame_retains_the_splitter_cursor() {
    let mut dock = DockPanel::new();
    dock.style_mut().padding = Vec2::ZERO;
    dock.set_left(DockItem::new(Label::new("Explorer"), DockSize::Pixels(100.0)).resizable(true));
    dock.set_center(Label::new("Editor"));
    let mut scene = UiScene::new(dock);
    let size = Vec2::new(400.0, 240.0);
    scene.update(size, UiInput::default());
    let position = Vec2::new(101.0, 120.0);

    let entered = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                ..Default::default()
            }),
            ..UiInput::default()
        },
    );
    assert_eq!(entered.cursor_icon, Some(CursorIcon::EwResize));

    let stationary = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                ..Default::default()
            }),
            delta_seconds: 1.0 / 60.0,
            ..UiInput::default()
        },
    );
    assert_eq!(stationary.cursor_icon, None);

    let left = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(40.0, 120.0),
                ..Default::default()
            }),
            ..UiInput::default()
        },
    );
    assert_eq!(left.cursor_icon, Some(CursorIcon::Default));
}

struct TestLeaf {
    id: WidgetId,
    bounds: Rect,
}

impl TestLeaf {
    fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        }
    }
}

impl Widget for TestLeaf {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(40.0, 40.0)
    }

    fn layout(&mut self, origin: Vec2, _max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, Vec2::new(origin.x + 40.0, origin.y + 40.0));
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
}

impl Default for TestLeaf {
    fn default() -> Self {
        Self::new()
    }
}

struct ProtocolLeaf(TestLeaf);

impl Widget for ProtocolLeaf {
    fn id(&self) -> WidgetId {
        self.0.id()
    }

    fn preferred_size(&self) -> Vec2 {
        self.0.preferred_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.0.layout(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.0.bounds()
    }

    fn render(&self, renderer: &mut Renderer) {
        self.0.render(renderer);
    }

    fn mark_clean(&mut self) {
        self.0.mark_clean();
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target
            && let Some(interaction) =
                EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
            && interaction.pointer.is_some_and(|pointer| pointer.pressed)
        {
            ctx.emit_action(UiActionKind::Custom);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.0.is_dirty() {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
}

#[test]
fn custom_widget_emits_actions_without_scene_type_registration() {
    let leaf = ProtocolLeaf(TestLeaf::new());
    let leaf_id = leaf.id();
    let mut root = Panel::new();
    root.push(leaf);
    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(120.0, 80.0), UiInput::default());

    let frame = scene.update(
        Vec2::new(120.0, 80.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20.0, 20.0),
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );

    assert_eq!(
        frame.actions,
        vec![UiAction::new(leaf_id, UiActionKind::Custom)]
    );
}

#[derive(Clone, Copy)]
enum BoundaryRequest {
    CaptureOnEnter,
    ReleaseOnEnter,
    ReleaseOnLeave,
}

struct EventOutputProbe {
    leaf: TestLeaf,
    boundary_request: Option<BoundaryRequest>,
    pointer_events: Rc<RefCell<Vec<PointerEventKind>>>,
    layout_count: Rc<Cell<usize>>,
}

impl Widget for EventOutputProbe {
    fn id(&self) -> WidgetId {
        self.leaf.id()
    }

    fn preferred_size(&self) -> Vec2 {
        self.leaf.preferred_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.layout_count.set(self.layout_count.get() + 1);
        self.leaf.layout(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.leaf.bounds()
    }

    fn render(&self, renderer: &mut Renderer) {
        self.leaf.render(renderer);
    }

    fn mark_clean(&mut self) {
        self.leaf.mark_clean();
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if matches!(&event.kind, UiEventKind::Key(key) if key.key == super::super::widget::UiKey::Escape)
        {
            ctx.release_pointer();
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        self.pointer_events.borrow_mut().push(pointer.kind);
        match pointer.kind {
            PointerEventKind::Enter | PointerEventKind::Leave => {
                match (pointer.kind, self.boundary_request) {
                    (PointerEventKind::Enter, Some(BoundaryRequest::CaptureOnEnter)) => {
                        ctx.capture_pointer()
                    }
                    (PointerEventKind::Enter, Some(BoundaryRequest::ReleaseOnEnter))
                    | (PointerEventKind::Leave, Some(BoundaryRequest::ReleaseOnLeave)) => {
                        ctx.release_pointer()
                    }
                    _ => {}
                }
                ctx.request_paint();
            }
            PointerEventKind::Down => {
                ctx.emit_action_value(
                    UiActionKind::Custom,
                    UiActionValue::Text("pointer-down".into()),
                );
                ctx.request_focus();
                ctx.capture_pointer();
                ctx.request_layout();
                ctx.set_cursor_icon(CursorIcon::Default);
                ctx.set_clipboard_text("copied");
            }
            PointerEventKind::Move => ctx.request_paint(),
            PointerEventKind::Up => ctx.release_pointer(),
            PointerEventKind::Cancel => ctx.release_pointer(),
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.leaf.is_dirty() {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if true {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
}

fn assert_enter_request_preserves_capture(request: BoundaryRequest) {
    let leaf = TestLeaf::new();
    let entered_id = leaf.id();
    let mut root = VBox::new();
    let owner = root.push(TestLeaf::new());
    root.push(EventOutputProbe {
        boundary_request: Some(request),
        leaf,
        pointer_events: Default::default(),
        layout_count: Default::default(),
    });
    let mut scene = UiScene::new(root);
    let size = Vec2::new(180., 180.);
    scene.update(size, UiInput::default());
    let center = |id| {
        let bounds = scene.widget(id).unwrap().bounds();
        (bounds.min + bounds.max) * 0.5
    };
    let start = center(owner);
    let inside = center(entered_id);
    let feed = |scene: &mut UiScene, position, pressed, down, up| {
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed,
                    released: up,
                }),
                pointer_pressed: down,
                ..Default::default()
            },
        )
    };
    let delivered = |frame: &UiFrame, target, kind| {
        frame.ui_events.iter().any(|record|
        record.phase == UiEventPhase::Target && record.widget == target &&
        matches!(record.event.kind, UiEventKind::Pointer(pointer) if pointer.kind == kind))
    };
    assert!(delivered(
        &feed(&mut scene, start, true, true, false),
        owner,
        PointerEventKind::Down
    ));
    let crossing = feed(&mut scene, inside, true, false, false);
    assert!(delivered(&crossing, entered_id, PointerEventKind::Enter));
    assert!(delivered(&crossing, owner, PointerEventKind::Move));

    let next = inside + Vec2::new(2., 0.);
    let moving = feed(&mut scene, next, true, false, false);
    assert!(
        delivered(&moving, owner, PointerEventKind::Move),
        "a descendant's Enter request changed ownership of the next Move"
    );
    assert!(delivered(
        &feed(&mut scene, next, false, false, true),
        owner,
        PointerEventKind::Up
    ));
    assert!(scene.pointer_router.capture.is_none());
    assert!(delivered(
        &feed(&mut scene, inside, false, false, false),
        entered_id,
        PointerEventKind::Move
    ));
}

#[test]
fn pointer_enter_release_does_not_end_another_widgets_drag() {
    assert_enter_request_preserves_capture(BoundaryRequest::ReleaseOnEnter);
}

#[test]
fn pointer_enter_capture_does_not_take_another_widgets_drag() {
    assert_enter_request_preserves_capture(BoundaryRequest::CaptureOnEnter);
}

#[test]
fn pointer_leave_release_by_capture_owner_still_ends_its_drag() {
    let mut root = VBox::new();
    let owner = root.push(EventOutputProbe {
        leaf: TestLeaf::new(),
        boundary_request: Some(BoundaryRequest::ReleaseOnLeave),
        pointer_events: Default::default(),
        layout_count: Default::default(),
    });
    let next = root.push(TestLeaf::new());
    let mut scene = UiScene::new(root);
    let size = Vec2::new(180., 180.);
    scene.update(size, UiInput::default());
    let center = |id| {
        let bounds = scene.widget(id).unwrap().bounds();
        (bounds.min + bounds.max) * 0.5
    };
    let start = center(owner);
    let inside = center(next);
    let pointer = |position, down, up: bool| UiInput {
        pointer: Some(PointerState {
            position,
            pressed: !up,
            released: up,
        }),
        pointer_pressed: down,
        ..Default::default()
    };
    scene.update(size, pointer(start, true, false));
    assert_eq!(
        scene
            .pointer_router
            .capture
            .as_ref()
            .and_then(|path| path.last()),
        Some(&owner)
    );
    scene.update(size, pointer(inside, false, false));
    assert!(
        scene.pointer_router.capture.is_none(),
        "the owner released capture on Leave"
    );
    let up = scene.update(size, pointer(inside, false, true));
    assert!(up.ui_events.iter().any(|record| record.phase == UiEventPhase::Target && record.widget == next
        && matches!(record.event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Up)));
}

#[test]
fn routed_event_outputs_drive_scene_services_and_pointer_capture() {
    let pointer_events = Rc::new(RefCell::new(Vec::new()));
    let layout_count = Rc::new(Cell::new(0));
    let probe = EventOutputProbe {
        boundary_request: None,
        leaf: TestLeaf::new(),
        pointer_events: pointer_events.clone(),
        layout_count: layout_count.clone(),
    };
    let probe_id = probe.id();
    let mut root = Panel::new();
    root.set_padding(0.0);
    root.push(probe);
    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(120.0, 80.0), UiInput::default());
    assert_eq!(layout_count.get(), 1);

    let down = scene.update(
        Vec2::new(120.0, 80.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20.0, 20.0),
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    assert_eq!(scene.focused_widget(), Some(probe_id));
    assert_eq!(down.cursor_icon, Some(CursorIcon::Default));
    assert_eq!(down.clipboard_text.as_deref(), Some("copied"));
    assert_eq!(layout_count.get(), 2);
    assert_eq!(
        down.actions,
        vec![
            UiAction::new(probe_id, UiActionKind::Custom)
                .with_value(UiActionValue::Text("pointer-down".into()))
        ]
    );

    let moved = scene.update(
        Vec2::new(120.0, 80.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(100.0, 70.0),
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    assert!(moved.mesh_changed);

    scene.update(
        Vec2::new(120.0, 80.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(100.0, 70.0),
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    assert_eq!(
        *pointer_events.borrow(),
        vec![
            PointerEventKind::Enter,
            PointerEventKind::Down,
            PointerEventKind::Leave,
            PointerEventKind::Move,
            PointerEventKind::Up,
        ]
    );
    assert!(scene.pointer_router.capture.is_none());
}

#[test]
fn missing_pointer_cancels_capture_before_clearing_the_path() {
    let pointer_events = Rc::new(RefCell::new(Vec::new()));
    let probe = EventOutputProbe {
        boundary_request: None,
        leaf: TestLeaf::new(),
        pointer_events: pointer_events.clone(),
        layout_count: Rc::new(Cell::new(0)),
    };
    let mut root = Panel::new();
    root.set_padding(0.0);
    root.push(probe);
    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(120.0, 80.0), UiInput::default());

    scene.update(
        Vec2::new(120.0, 80.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20.0, 20.0),
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    scene.update(Vec2::new(120.0, 80.0), UiInput::default());

    assert!(pointer_events.borrow().contains(&PointerEventKind::Cancel));
    assert!(scene.pointer_router.capture.is_none());
}

#[test]
fn secondary_capture_survives_other_button_release_and_escape_clears_it() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let probe = EventOutputProbe {
        boundary_request: None,
        leaf: TestLeaf::new(),
        pointer_events: events.clone(),
        layout_count: Rc::new(Cell::new(0)),
    };
    let mut root = Panel::new();
    root.set_padding(0.);
    root.push(probe);
    let mut scene = UiScene::new(root);
    let size = Vec2::new(120., 80.);
    scene.update(size, UiInput::default());
    let mut input = UiInput {
        pointer: Some(PointerState {
            position: Vec2::new(20., 20.),
            pressed: false,
            released: false,
        }),
        secondary_pointer_pressed: true,
        ..UiInput::default()
    };
    scene.update(size, input.clone());
    assert!(scene.pointer_router.capture.is_some());
    assert_eq!(
        scene.pointer_router.capture_button,
        PointerButton::Secondary
    );
    input.secondary_pointer_pressed = false;
    input.pointer.as_mut().unwrap().position = Vec2::new(110., 70.);
    input.pointer.as_mut().unwrap().released = true;
    scene.update(size, input.clone());
    assert!(scene.pointer_router.capture.is_some());
    assert!(!events.borrow().contains(&PointerEventKind::Up));
    input.pointer.as_mut().unwrap().released = false;
    input.cancel = true;
    scene.update(size, input);
    assert!(scene.pointer_router.capture.is_none());
    events.borrow_mut().clear();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20., 20.),
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            secondary_pointer_pressed: true,
            ..UiInput::default()
        },
    );
    let gestures: Vec<_> = events
        .borrow()
        .iter()
        .copied()
        .filter(|kind| matches!(kind, PointerEventKind::Down | PointerEventKind::Cancel))
        .collect();
    assert_eq!(
        gestures,
        vec![
            PointerEventKind::Down,
            PointerEventKind::Cancel,
            PointerEventKind::Down
        ]
    );
    assert_eq!(
        scene.pointer_router.capture_button,
        PointerButton::Secondary
    );
}

struct CountingContainer {
    id: WidgetId,
    child: WidgetRef,
    bounds: Rect,
    layout_count: Rc<Cell<usize>>,
    dirty: bool,
}

impl CountingContainer {
    fn new(child: WidgetRef, layout_count: Rc<Cell<usize>>) -> Self {
        Self {
            id: Uuid::new_v4(),
            child,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            layout_count,
            dirty: true,
        }
    }
}

impl Widget for CountingContainer {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.child.preferred_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.layout_count.set(self.layout_count.get() + 1);
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        self.child.layout(origin, max_size);
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        self.child.render(renderer);
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.child.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.child.as_ref());
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.child.as_mut());
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[test]
fn select_popup_uses_scene_overlay_hit_path() {
    let mut select = Select::new(vec!["Desktop".into(), "Web".into()]);
    select.set_open(true);
    let id = select.id();
    let mut root = Panel::new();
    root.push(select);
    let mut scene = UiScene::new(root);
    scene.render(Vec2::new(320.0, 240.0));
    let popup = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<Select>())
        .and_then(Select::popup_bounds)
        .unwrap();
    let point = (popup.min + popup.max) * 0.5;
    let path = blocking_overlay_path(scene.root(), point).unwrap();
    assert!(path.contains(&id));
    let outside_path = blocking_overlay_path(scene.root(), Vec2::new(300.0, 20.0)).unwrap();
    assert!(outside_path.contains(&id));
}

#[test]
fn select_popup_escapes_compact_scroll_container_and_only_scrolls_when_viewport_is_short() {
    use crate::widgets::widget::BoundedSemanticsWidget;

    let options: Vec<String> = (1..=6).map(|i| format!("Option {i}")).collect();
    let mut select = Select::new(options);
    select.set_open(true);
    let id = select.id();

    // Put Select inside a compact 1-row-tall ScrollView that clips its children.
    let scroll = ScrollView::with_content(Box::new(select));
    let mut compact_box = SizeBox::new();
    compact_box.set_width(Some(220.0));
    compact_box.set_height(Some(36.0));
    compact_box.set_child(Box::new(scroll));

    let mut root = Panel::new();
    root.push(compact_box);
    let mut scene = UiScene::new(root);

    // Tall scene viewport: popup must escape the 36px ScrollView clip and show all 6 rows without scrolling.
    scene.render(Vec2::new(600.0, 480.0));
    let (tall_popup, tall_rows) = scene
        .widget(id)
        .and_then(|w| w.as_any().downcast_ref::<Select>())
        .map(|s| (s.popup_bounds().unwrap(), s.semantics_children().len()))
        .unwrap();
    assert_eq!(
        tall_rows, 6,
        "popup should not collapse to 1 row inside a compact clipping container"
    );
    assert!(
        tall_popup.height() > 180.0,
        "popup height should accommodate all 6 options, got {tall_popup:?}"
    );

    // Short scene viewport: popup must clamp within viewport height and enable scrolling.
    scene.render(Vec2::new(600.0, 140.0));
    let (short_popup, short_rows) = scene
        .widget(id)
        .and_then(|w| w.as_any().downcast_ref::<Select>())
        .map(|s| (s.popup_bounds().unwrap(), s.semantics_children().len()))
        .unwrap();
    assert!(
        short_rows < 6,
        "short viewport should clamp visible rows, got {short_rows}"
    );
    assert!(
        short_popup.max.y <= 140.0,
        "popup must fit inside short scene viewport, got {short_popup:?}"
    );
}

#[test]
#[cfg(feature = "color-picker")]
fn color_picker_popup_uses_scene_overlay_hit_path() {
    let mut picker = ColorPicker::new();
    picker.set_open(true);
    let id = picker.id();
    let mut root = Panel::new();
    root.push(picker);
    let mut scene = UiScene::new(root);
    scene.render(Vec2::new(420.0, 420.0));
    let popup = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<ColorPicker>())
        .and_then(ColorPicker::popup_bounds)
        .unwrap();
    let point = (popup.min + popup.max) * 0.5;
    let path = blocking_overlay_path(scene.root(), point).unwrap();
    assert!(path.contains(&id));
    let outside_path = blocking_overlay_path(scene.root(), Vec2::new(400.0, 20.0)).unwrap();
    assert!(outside_path.contains(&id));
}

#[test]
fn portal_modal_retargets_pointer_to_child_over_a_later_flow_sibling() {
    let confirm = Button::new("Confirm");
    let confirm_id = confirm.id();
    let modal = Modal::new(Box::new(confirm));
    let modal_id = modal.id();
    let mut cover = SizeBox::new();
    cover.set_width(Some(320.0));
    cover.set_height(Some(240.0));
    let cover_id = cover.id();
    let mut root = Panel::new();
    root.set_padding(0.0);
    root.set_spacing(0.0);
    root.add_child(Box::new(modal));
    root.add_child(Box::new(cover));
    let mut scene = UiScene::new(root);
    let size = Vec2::new(320.0, 240.0);
    scene.render(size);
    let confirm_bounds = scene.widget(confirm_id).unwrap().bounds();
    let point = (confirm_bounds.min + confirm_bounds.max) * 0.5;

    let normal_path = pointer_event_path(scene.root(), point);
    assert_eq!(normal_path.last(), Some(&cover_id));
    assert!(!normal_path.contains(&modal_id));
    let overlay_path = blocking_overlay_path(scene.root(), point).unwrap();
    assert!(overlay_path.contains(&modal_id));
    assert_eq!(overlay_path.last(), Some(&confirm_id));

    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: point,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    let clicked = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: point,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    assert!(
        clicked.actions.iter().any(|action| {
            action.source == confirm_id && action.kind == UiActionKind::Activated
        })
    );
}

#[test]
fn semantic_input_events_follow_focus_path_with_lossless_payloads() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let prepared_viewport = Rc::new(RefCell::new(None));
    let probe = EventProbe::new(events.clone(), prepared_viewport.clone());
    let probe_id = probe.id();
    let mut root = Panel::new();
    root.push(probe);
    let mut scene = UiScene::new(root);
    scene.request_focus(probe_id);

    scene.update(
        Vec2::new(320.0, 180.0),
        UiInput {
            activate: true,
            text_edit: Some(TextEditState {
                insert: Some("文".to_owned()),
                backspace: 2,
                select_all: true,
                submit: true,
                preedit: Some("拼".to_owned()),
                preedit_cursor: Some((0, 1)),
                paste: Some("贴".to_owned()),
                ..TextEditState::default()
            }),
            modifiers: UiModifiers {
                command: true,
                ..UiModifiers::default()
            },
            ..UiInput::default()
        },
    );

    let events = events.borrow();
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        UiEventKind::Focus(UiFocusEvent {
            kind: UiFocusEventKind::In,
            origin: FocusOrigin::Programmatic,
        })
    )));
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        UiEventKind::Key(UiKeyEvent {
            key: UiKey::Enter,
            repeat_count: 1,
            modifiers: UiModifiers { command: true, .. },
        })
    )));
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        UiEventKind::Key(UiKeyEvent {
            key: UiKey::Backspace,
            repeat_count: 2,
            ..
        })
    )));
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        UiEventKind::Command(UiCommandEvent {
            command: UiCommand::Paste,
            text: Some(text),
        }) if text == "贴"
    )));
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        UiEventKind::Text(UiTextEvent { text }) if text == "文"
    )));
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        UiEventKind::Ime(UiImeEvent {
            preedit,
            cursor: Some((0, 1)),
        }) if preedit == "拼"
    )));
    assert_eq!(
        *prepared_viewport.borrow(),
        Some(Rect::from_min_max(
            Vec2::new(12.0, 12.0),
            Vec2::new(308.0, 168.0),
        ))
    );
}

#[test]
fn clipped_container_scopes_descendant_overlay_viewport() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let prepared_viewport = Rc::new(RefCell::new(None));
    let probe = EventProbe::new(events, prepared_viewport.clone());
    let mut scroll = ScrollView::with_content(Box::new(probe));
    scroll.set_padding(Vec2::splat(12.0));
    let scroll_id = scroll.id();
    let mut root = Panel::new();
    root.set_padding(0.0);
    root.push(scroll);
    let mut scene = UiScene::new(root);

    scene.update(Vec2::new(320.0, 180.0), UiInput::default());

    let expected = scene
        .widget(scroll_id)
        .and_then(|widget| widget.as_any().downcast_ref::<ScrollView>())
        .map(ScrollView::viewport_rect)
        .unwrap();
    assert_eq!(*prepared_viewport.borrow(), Some(expected));
    assert_ne!(
        expected,
        Rect::from_min_max(Vec2::ZERO, Vec2::new(320.0, 180.0))
    );
}

#[test]
fn scene_lookup_reaches_inactive_tab_pages_without_exposing_them_to_focus() {
    let visible = TestLeaf::new();
    let hidden = TestLeaf::new();
    let hidden_id = hidden.id();
    let mut tabs = TabView::new();
    tabs.push_page(TabPage::new("Visible", visible));
    tabs.push_page(TabPage::new("Hidden", hidden));
    let mut root = Panel::new();
    root.push(tabs);
    let mut scene = UiScene::new(root);

    assert_eq!(scene.widget(hidden_id).map(Widget::id), Some(hidden_id));
    assert_eq!(
        scene.widget_mut(hidden_id).map(|widget| widget.id()),
        Some(hidden_id)
    );
    scene.request_focus(hidden_id);
    scene.update(Vec2::new(320.0, 180.0), UiInput::default());
    assert_ne!(scene.focused_widget(), Some(hidden_id));
}

#[test]
fn stopped_wheel_event_prevents_widget_scroll_fallback() {
    let scroll_calls = Rc::new(Cell::new(0));
    let blocker = WheelBlocker {
        leaf: TestLeaf::new(),
        scroll_calls: scroll_calls.clone(),
    };
    let blocker_id = blocker.id();
    let mut root = Panel::new();
    root.set_padding(0.0);
    root.push(blocker);
    let mut scene = UiScene::new(root);

    let frame = scene.update(
        Vec2::new(160.0, 100.0),
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20.0, 20.0),
                ..PointerState::default()
            }),
            scroll_delta: Vec2::new(0.0, 24.0),
            ..UiInput::default()
        },
    );

    assert_eq!(scroll_calls.get(), 0);
    assert!(frame.ui_events.iter().any(|record| {
        record.widget == blocker_id
            && record.phase == UiEventPhase::Target
            && record.propagation_stopped
            && matches!(&record.event.kind, UiEventKind::Wheel(_))
    }));
}

struct EventProbe {
    leaf: TestLeaf,
    events: Rc<RefCell<Vec<UiEvent>>>,
    prepared_viewport: Rc<RefCell<Option<Rect>>>,
}

impl EventProbe {
    fn new(
        events: Rc<RefCell<Vec<UiEvent>>>,
        prepared_viewport: Rc<RefCell<Option<Rect>>>,
    ) -> Self {
        Self {
            leaf: TestLeaf::new(),
            events,
            prepared_viewport,
        }
    }
}

impl Widget for EventProbe {
    fn id(&self) -> WidgetId {
        self.leaf.id()
    }

    fn preferred_size(&self) -> Vec2 {
        self.leaf.preferred_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.leaf.layout(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.leaf.bounds()
    }

    fn render(&self, renderer: &mut Renderer) {
        self.leaf.render(renderer);
    }

    fn mark_clean(&mut self) {
        self.leaf.mark_clean();
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target {
            self.events.borrow_mut().push(event.clone());
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.leaf.is_dirty() {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if true {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for EventProbe {
    fn prepare_overlay(&mut self, viewport: Rect) {
        *self.prepared_viewport.borrow_mut() = Some(viewport);
    }
}

struct WheelBlocker {
    leaf: TestLeaf,
    scroll_calls: Rc<Cell<usize>>,
}

impl Widget for WheelBlocker {
    fn id(&self) -> WidgetId {
        self.leaf.id()
    }

    fn preferred_size(&self) -> Vec2 {
        self.leaf.preferred_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.leaf.layout(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.leaf.bounds()
    }

    fn render(&self, renderer: &mut Renderer) {
        self.leaf.render(renderer);
    }

    fn mark_clean(&mut self) {
        self.leaf.mark_clean();
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target && matches!(&event.kind, UiEventKind::Wheel(_)) {
            ctx.stop_propagation();
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.leaf.is_dirty() {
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

impl crate::widgets::widget::WidgetSurface for WheelBlocker {
    fn handle_scroll(&mut self, _delta: Vec2) -> bool {
        self.scroll_calls.set(self.scroll_calls.get() + 1);
        true
    }
}

struct Interceptor {
    panel: Panel,
    stop_phase: Option<UiEventPhase>,
}

impl Interceptor {
    fn new(stop_phase: Option<UiEventPhase>) -> Self {
        let mut panel = Panel::new();
        panel.set_padding(0.0);
        panel.set_spacing(0.0);
        Self { panel, stop_phase }
    }

    fn id(&self) -> WidgetId {
        self.panel.id()
    }

    fn push_child(&mut self, child: WidgetRef) -> WidgetId {
        self.panel.add_child(child)
    }
}

impl Widget for Interceptor {
    fn id(&self) -> WidgetId {
        self.panel.id()
    }

    fn preferred_size(&self) -> Vec2 {
        self.panel.preferred_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.panel.layout(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.panel.bounds()
    }

    fn render(&self, renderer: &mut Renderer) {
        self.panel.render(renderer);
    }

    fn mark_clean(&mut self) {
        self.panel.mark_clean();
    }

    fn invalidation(&self) -> WidgetInvalidation {
        self.panel.invalidation()
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.panel.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.panel.visit_children_mut(visitor);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self.panel.as_any()
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self.panel.as_any_mut()
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, _event: &UiEvent) {
        if Some(ctx.phase()) == self.stop_phase {
            ctx.stop_propagation();
        }
    }
}

#[test]
fn host_focus_transition_retires_old_edit_leases_without_user_submit_and_bad_target_is_noop() {
    let mut first = TextInput::new();
    first.set_submit_on_blur(true);
    let first_id = first.id();
    let second = TextInput::new();
    let second_id = second.id();
    let mut root = VBox::new();
    root.push(first);
    root.push(second);
    let mut scene = UiScene::new(root);
    let size = Vec2::new(300., 160.);
    scene.request_focus(first_id);
    scene.update(size, UiInput::default());
    let generation = scene.focus_generation();
    assert!(!scene.request_focus_silent(Uuid::new_v4()));
    assert!(scene.request_focus_silent(first_id));
    assert_eq!(scene.focus_generation(), generation);
    assert!(scene.request_focus_silent(second_id));
    assert!(scene.focus_generation() != generation);
    let frame = scene.update(size, UiInput::default());
    assert_eq!(scene.focused_widget(), Some(second_id));
    assert!(
        !frame
            .actions
            .iter()
            .any(|a| a.source == first_id && a.kind == UiActionKind::Submitted)
    );
    scene.request_focus(first_id);
    scene.update(size, UiInput::default());
    scene.request_focus(second_id);
    let user = scene.update(size, UiInput::default());
    assert_eq!(
        user.actions
            .iter()
            .filter(|a| a.source == first_id && a.kind == UiActionKind::Submitted)
            .count(),
        1
    );
}

#[test]
fn cancelling_queued_host_focus_preserves_next_real_user_blur_submission() {
    let mut first = TextInput::new();
    first.set_submit_on_blur(true);
    let a = first.id();
    let second = TextInput::new();
    let b = second.id();
    let mut root = VBox::new();
    root.push(first);
    root.push(second);
    let mut scene = UiScene::new(root);
    let size = Vec2::new(300., 160.);
    scene.request_focus(a);
    scene.update(size, UiInput::default());
    assert!(scene.request_focus_silent(b));
    assert!(scene.request_focus_silent(a));
    let cancelled = scene.update(size, UiInput::default());
    assert_eq!(scene.focused_widget(), Some(a));
    assert!(cancelled.actions.is_empty());
    scene.request_focus(b);
    let blur = scene.update(size, UiInput::default());
    assert_eq!(
        blur.actions
            .iter()
            .filter(|action| action.source == a && action.kind == UiActionKind::Submitted)
            .count(),
        1
    );
}

#[test]
fn host_hide_retires_pending_ime_clipboard_and_blur_then_reveal_accepts_fresh_user_edit() {
    use crate::layout::Visibility;
    let mut input = TextInput::new();
    input.set_text("initial");
    input.set_submit_on_blur(true);
    let source = input.id();
    let mut wrapper = Visibility::new(crate::WidgetVisibility::Visible);
    let owner = wrapper.id();
    wrapper.set_child(Box::new(input));
    let mut scene = UiScene::new(wrapper);
    let size = Vec2::new(300., 80.);
    scene.request_focus(source);
    scene.update(size, UiInput::default());
    let composing = scene.update(
        size,
        UiInput {
            text_edit: Some(TextEditState {
                preedit: Some("拼音".into()),
                preedit_cursor: Some((0, 6)),
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    assert!(composing.actions.is_empty());
    assert_eq!(
        scene.with_widget(source, |w| w
            .as_any()
            .downcast_ref::<TextInput>()
            .unwrap()
            .has_pending_composition()),
        Some(true)
    );
    let pending = scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Command(UiCommandEvent {
            command: UiCommand::Paste,
            text: None,
        }),
    );
    let request = pending.clipboard_requests.into_iter().next().unwrap();
    let generation = scene.focus_generation();
    assert!(scene.retire_widget_edit_session(source, true));
    assert!(scene.focus_generation() != generation);
    scene.with_widget_mut(owner, |w| {
        w.as_any_mut()
            .downcast_mut::<Visibility>()
            .unwrap()
            .set_visibility(crate::WidgetVisibility::Hidden)
    });
    let hidden = scene.update(size, UiInput::default());
    assert_eq!(scene.focused_widget(), None);
    assert!(
        !hidden
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::Submitted)
    );
    scene.complete_clipboard(request.completion(Ok(Some("late clipboard".into()))));
    let late = scene.update(size, UiInput::default());
    assert!(late.actions.is_empty());
    assert_eq!(
        scene.with_widget(source, |w| w
            .as_any()
            .downcast_ref::<TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("initial".into())
    );
    scene.with_widget_mut(owner, |w| {
        w.as_any_mut()
            .downcast_mut::<Visibility>()
            .unwrap()
            .set_visibility(crate::WidgetVisibility::Visible)
    });
    assert!(scene.request_focus_silent(source));
    scene.update(size, UiInput::default());
    let fresh = scene.update(
        size,
        UiInput {
            text_edit: Some(TextEditState {
                insert: Some("字".into()),
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    assert!(
        fresh
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::ValueChanged)
    );
    assert!(
        fresh
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::Submitted)
    );
}

#[test]
fn activation_focus_policy_preserves_editor_during_real_collector_down_up_and_default_still_blurs()
{
    for policy in [
        crate::ActivationFocusPolicy::Preserve,
        crate::ActivationFocusPolicy::Default,
    ] {
        let mut field = TextInput::new();
        field.set_text("unconfirmed draft");
        field.set_submit_on_blur(true);
        let editor = field.id();
        let mut button = Button::new("Switch surface");
        button.set_activation_focus_policy(policy);
        let action = button.id();
        let mut root = VBox::new();
        root.push(field);
        root.push(button);
        let mut runtime = crate::UiRuntime::new(UiScene::new(root));
        let size = Vec2::new(320., 160.);
        runtime.focus_widget(editor);
        runtime.update(size);
        let generation = runtime.scene().focus_generation();
        let bounds = runtime.scene().with_widget(action, |w| w.bounds()).unwrap();
        let position = (bounds.min + bounds.max) * 0.5;
        let mut collector = input::UiInputCollector::default();
        collector.pointer_moved(position);
        collector.primary_pressed();
        let down =
            runtime.update_with_input(size, &collector.next_frame_with_delta(Some(position), 0.0));
        let preserved = policy == crate::ActivationFocusPolicy::Preserve;
        assert_eq!(
            runtime.scene().focused_widget(),
            Some(if preserved { editor } else { action })
        );
        assert_eq!(
            down.actions
                .iter()
                .filter(|a| a.source == editor && a.kind == UiActionKind::Submitted)
                .count(),
            usize::from(!preserved)
        );
        if preserved {
            assert_eq!(runtime.scene().focus_generation(), generation);
        }
        collector.primary_released();
        let up =
            runtime.update_with_input(size, &collector.next_frame_with_delta(Some(position), 0.0));
        assert_eq!(
            up.actions
                .iter()
                .filter(|a| a.source == action && a.kind == UiActionKind::Activated)
                .count(),
            1
        );
        assert!(
            !up.actions
                .iter()
                .any(|a| a.source == editor && a.kind == UiActionKind::Submitted)
        );
    }
}

#[test]
fn activation_focus_policy_preserves_assistive_activation_but_not_explicit_focus_or_tab() {
    let mut field = TextInput::new();
    field.set_text("draft");
    field.set_submit_on_blur(true);
    let editor = field.id();
    let mut button = Button::new("Run");
    button.set_activation_focus_policy(crate::ActivationFocusPolicy::Preserve);
    let action = button.id();
    let mut root = VBox::new();
    root.push(field);
    root.push(button);
    let mut runtime = crate::UiRuntime::new(UiScene::new(root));
    let size = Vec2::new(320., 160.);
    runtime.focus_widget(editor);
    runtime.update(size);
    let generation = runtime.scene().focus_generation();
    runtime.perform_semantics_action(crate::SemanticsActionRequest {
        target: action,
        action: crate::SemanticsAction::Activate,
    });
    let activated = runtime.update(size);
    assert_eq!(runtime.scene().focused_widget(), Some(editor));
    assert_eq!(runtime.scene().focus_generation(), generation);
    assert_eq!(
        activated
            .actions
            .iter()
            .filter(|a| a.source == action && a.kind == UiActionKind::Activated)
            .count(),
        1
    );
    assert!(
        !activated
            .actions
            .iter()
            .any(|a| a.source == editor && a.kind == UiActionKind::Submitted)
    );
    runtime.perform_semantics_action(crate::SemanticsActionRequest {
        target: action,
        action: crate::SemanticsAction::Focus,
    });
    let explicit = runtime.update(size);
    assert_eq!(runtime.scene().focused_widget(), Some(action));
    assert_eq!(
        explicit
            .actions
            .iter()
            .filter(|a| a.source == editor && a.kind == UiActionKind::Submitted)
            .count(),
        1
    );
    runtime.focus_widget(editor);
    runtime.update(size);
    let mut collector = input::UiInputCollector::default();
    collector.key_input(input::UiInputKey::Tab, true, false);
    let tab = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.0));
    assert_eq!(runtime.scene().focused_widget(), Some(action));
    assert_eq!(
        tab.actions
            .iter()
            .filter(|a| a.source == editor && a.kind == UiActionKind::Submitted)
            .count(),
        1
    );
    // 向当前文本编辑器发送普通 Enter，不等同于辅助技术激活。
    runtime.focus_widget(editor);
    runtime.update(size);
    collector.key_input(input::UiInputKey::Enter, true, false);
    let enter = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.0));
    assert!(
        !enter
            .actions
            .iter()
            .any(|a| a.source == action && a.kind == UiActionKind::Activated)
    );
    assert!(
        enter
            .actions
            .iter()
            .any(|a| a.source == editor && a.kind == UiActionKind::Submitted)
    );
}

fn menu_draft_fixture(
    policy: crate::ActivationFocusPolicy,
) -> (crate::UiRuntime, WidgetId, WidgetId) {
    let mut field = TextInput::new();
    field.set_text("candidate draft");
    field.set_submit_on_blur(true);
    let editor = field.id();
    let mut menu = crate::Menu::new();
    menu.set_mode(crate::MenuMode::Horizontal);
    menu.set_selectable(false);
    menu.set_activation_focus_policy(policy);
    let owner = menu.id();
    menu.push(MenuEntry::SubMenu(
        crate::NavigationSubMenu::new("run_menu", "运行").with_children([
            MenuEntry::Item(crate::NavigationMenuItem::new("run_project", "运行项目")),
            MenuEntry::Item(crate::NavigationMenuItem::new("stop", "停止")),
        ]),
    ))
    .unwrap();
    let mut root = VBox::new();
    root.push(field);
    root.push(menu);
    let mut runtime = crate::UiRuntime::new(UiScene::new(root));
    runtime.focus_widget(editor);
    runtime.update(Vec2::new(480., 300.));
    (runtime, editor, owner)
}
fn open_fixture_menu(runtime: &mut crate::UiRuntime, owner: WidgetId) -> UiFrame {
    runtime.perform_semantics_action(crate::SemanticsActionRequest {
        target: crate::virtual_semantics_id(owner, "run_menu"),
        action: crate::SemanticsAction::Activate,
    });
    runtime.update(Vec2::new(480., 300.))
}
#[test]
fn preserving_menu_owns_keyboard_without_confirming_or_mutating_editor_and_escape_restores_draft() {
    let (mut runtime, editor, menu) = menu_draft_fixture(crate::ActivationFocusPolicy::Preserve);
    let size = Vec2::new(480., 300.);
    let generation = runtime.scene().focus_generation();
    let opened = open_fixture_menu(&mut runtime, menu);
    assert_eq!(runtime.scene().focused_widget(), Some(editor));
    assert!(runtime.scene().focus_generation() != generation);
    assert!(
        !opened
            .actions
            .iter()
            .any(|a| a.source == editor && a.kind == UiActionKind::Submitted)
    );
    assert!(runtime.update(size).actions.is_empty());
    assert!(runtime.scene().clipboard_offer().is_none());
    assert_eq!(runtime.scene().interaction_keyboard_owner(), Some(menu));
    assert!(runtime.scene().overlay_keyboard_owned());
    let leaf = crate::virtual_semantics_id(menu, "run_project");
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(leaf)
            .is_some()
    );
    let mut collector = input::UiInputCollector::default();
    collector.commit_text("must not enter editor");
    collector.preedit_text("must not become composition", None);
    collector.command(input::UiInputCommand::Paste);
    collector.command(input::UiInputCommand::Copy);
    collector.key_input(input::UiInputKey::ArrowDown, true, false);
    let routed = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.));
    assert!(!routed.actions.iter().any(|a| a.source == editor));
    assert!(routed.clipboard_requests.is_empty());
    assert_eq!(
        runtime.scene().with_widget(editor, |w| w
            .as_any()
            .downcast_ref::<TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("candidate draft".into())
    );
    assert_eq!(
        runtime.scene().with_widget(editor, |w| w
            .as_any()
            .downcast_ref::<TextInput>()
            .unwrap()
            .has_pending_composition()),
        Some(false)
    );
    assert_eq!(runtime.scene().focused_widget(), Some(editor));
    collector.key_input(input::UiInputKey::Escape, true, false);
    let escaped = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.));
    assert!(
        escaped
            .actions
            .iter()
            .any(|a| a.source == menu && a.kind == UiActionKind::Collapsed)
    );
    assert!(!escaped.actions.iter().any(|a| a.source == editor));
    assert_eq!(runtime.scene().focused_widget(), Some(editor));
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(leaf)
            .is_none()
    );
    assert!(runtime.scene().clipboard_offer().is_some());
    assert_eq!(runtime.scene().interaction_keyboard_owner(), None);
    assert!(!runtime.scene().overlay_keyboard_owned());
    collector.commit_text("新");
    let fresh = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.));
    assert!(
        fresh
            .actions
            .iter()
            .any(|a| a.source == editor && a.kind == UiActionKind::ValueChanged)
    );
}
#[test]
fn preserving_menu_popup_leaf_uses_stable_ax_identity_and_keyboard_run_does_not_submit_field() {
    let (mut runtime, editor, menu) = menu_draft_fixture(crate::ActivationFocusPolicy::Preserve);
    let size = Vec2::new(480., 300.);
    open_fixture_menu(&mut runtime, menu);
    let leaf = crate::virtual_semantics_id(menu, "run_project");
    runtime.update(size);
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(leaf)
            .is_some()
    );
    runtime.perform_semantics_action(crate::SemanticsActionRequest {
        target: leaf,
        action: crate::SemanticsAction::Activate,
    });
    let selected = runtime.update(size);
    assert_eq!(runtime.scene().focused_widget(), Some(editor));
    assert!(!selected.actions.iter().any(|a| a.source == editor));
    assert_eq!(
        selected
            .actions
            .iter()
            .filter(|a| a.source == menu
                && a.kind == UiActionKind::Activated
                && a.value == UiActionValue::Text("run_project".into()))
            .count(),
        1
    );
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(leaf)
            .is_none()
    );
    open_fixture_menu(&mut runtime, menu);
    let mut collector = input::UiInputCollector::default();
    collector.key_input(input::UiInputKey::ArrowDown, true, false);
    runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.));
    collector.key_input(input::UiInputKey::Enter, true, false);
    let run = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.));
    assert!(!run.actions.iter().any(|a| a.source == editor));
    assert_eq!(
        run.actions
            .iter()
            .filter(|a| a.source == menu
                && a.kind == UiActionKind::Activated
                && a.value == UiActionValue::Text("run_project".into()))
            .count(),
        1
    );
}
#[test]
fn default_menu_keeps_existing_blur_behavior_and_tab_menu_keyboard_is_reachable() {
    let (mut runtime, editor, menu) = menu_draft_fixture(crate::ActivationFocusPolicy::Default);
    let size = Vec2::new(480., 300.);
    let opened = open_fixture_menu(&mut runtime, menu);
    assert_eq!(runtime.scene().focused_widget(), Some(menu));
    assert_eq!(
        opened
            .actions
            .iter()
            .filter(|a| a.source == editor && a.kind == UiActionKind::Submitted)
            .count(),
        1
    );
    let (mut runtime, editor, menu) = menu_draft_fixture(crate::ActivationFocusPolicy::Preserve);
    let mut collector = input::UiInputCollector::default();
    collector.key_input(input::UiInputKey::Tab, true, false);
    let tab = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.));
    assert_eq!(runtime.scene().focused_widget(), Some(menu));
    assert!(
        tab.actions
            .iter()
            .any(|a| a.source == editor && a.kind == UiActionKind::Submitted)
    );
    collector.key_input(input::UiInputKey::ArrowDown, true, false);
    runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.));
    collector.key_input(input::UiInputKey::ArrowDown, true, false);
    runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.));
    collector.key_input(input::UiInputKey::Enter, true, false);
    let run = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.));
    assert!(run.actions.iter().any(|a| a.source == menu
        && a.kind == UiActionKind::Activated
        && a.value == UiActionValue::Text("run_project".into())));
}

#[test]
fn keyboard_context_query_reports_focus_scopes_without_redirecting_their_focused_descendant() {
    let input = TextInput::new();
    let field = input.id();
    let modal = Modal::new(Box::new(input));
    let owner = modal.id();
    let mut runtime = crate::UiRuntime::new(UiScene::new(modal));
    let size = Vec2::new(480., 300.);
    runtime.update(size);
    assert_eq!(runtime.scene().interaction_keyboard_owner(), Some(owner));
    assert!(runtime.scene().overlay_keyboard_owned());
    runtime.focus_widget(field);
    runtime.update(size);
    runtime.insert_text("scope input");
    let frame = runtime.update(size);
    assert!(
        frame
            .actions
            .iter()
            .any(|a| a.source == field && a.kind == UiActionKind::ValueChanged)
    );
    assert_eq!(runtime.scene().focused_widget(), Some(field));
}

#[test]
fn overlay_clear_and_updates_preserve_shared_base_mesh_without_corrupting_retained_frame() {
    let mut root = Panel::new();
    root.push(Button::new("Base button"));
    let drawer = Drawer::new(Box::new(Button::new("Animated portal")));
    let drawer_id = drawer.id();
    root.push(drawer);
    let mut scene = UiScene::new(root);
    scene.set_split_mesh_output(false);
    let size = Vec2::new(640.0, 360.0);
    scene.update(size, UiInput::default());

    scene
        .widget_mut(drawer_id)
        .and_then(|widget| widget.as_any_mut().downcast_mut::<Drawer>())
        .expect("drawer")
        .set_open(true);
    let first = scene.update(
        size,
        UiInput {
            delta_seconds: 1.0 / 60.0,
            ..UiInput::default()
        },
    );
    let base_ptr = Arc::clone(&scene.cached_base_mesh);
    assert!(!first.timings.base_mesh_reused);
    assert!(!Arc::ptr_eq(&first.mesh, &base_ptr));

    let next = scene.update(
        size,
        UiInput {
            delta_seconds: 1.0 / 60.0,
            ..UiInput::default()
        },
    );
    assert!(next.timings.base_mesh_reused);
    assert!(Arc::ptr_eq(&scene.cached_base_mesh, &base_ptr));
    assert!(!Arc::ptr_eq(&next.mesh, &first.mesh));
    assert!(!Arc::ptr_eq(&next.mesh, &base_ptr));
    assert!(next.mesh.vertices.len() >= base_ptr.vertices.len());
}

#[test]
fn split_mesh_overlay_animation_reuses_base_arc_with_zero_clone() {
    let mut root = Panel::new();
    root.push(Button::new("Base button"));
    let drawer = Drawer::new(Box::new(Button::new("Animated portal")));
    let drawer_id = drawer.id();
    root.push(drawer);
    let mut scene = UiScene::new(root);
    assert!(scene.split_mesh_output());
    let size = Vec2::new(640.0, 360.0);
    scene.update(size, UiInput::default());

    scene
        .widget_mut(drawer_id)
        .and_then(|widget| widget.as_any_mut().downcast_mut::<Drawer>())
        .expect("drawer")
        .set_open(true);
    let first = scene.update(
        size,
        UiInput {
            delta_seconds: 1.0 / 60.0,
            ..UiInput::default()
        },
    );
    assert!(first.overlay_mesh.is_some());
    assert!(!first.timings.base_mesh_reused);

    // Hold `first` alive across the next overlay animation frame; `mesh` (base)
    // must remain pointer-identical with zero CPU clone.
    let next = scene.update(
        size,
        UiInput {
            delta_seconds: 1.0 / 60.0,
            ..UiInput::default()
        },
    );
    assert!(next.timings.base_mesh_reused);
    assert!(Arc::ptr_eq(&first.mesh, &next.mesh));
    assert!(next.overlay_mesh.is_some());
    assert!(!Arc::ptr_eq(
        first.overlay_mesh.as_ref().unwrap(),
        next.overlay_mesh.as_ref().unwrap()
    ));

    let composed = next.compose_mesh();
    let expected_vertices =
        next.mesh.vertices.len() + next.overlay_mesh.as_ref().unwrap().vertices.len();
    assert_eq!(composed.vertices.len(), expected_vertices);
}

#[test]
fn noop_pointer_move_inside_same_widget_does_not_dirty_widget_index() {
    let mut root = Panel::new();
    let button_id = root.push(Button::new("Target"));
    let mut scene = UiScene::new(root);
    let size = Vec2::new(320.0, 200.0);
    scene.update(size, UiInput::default());
    let bounds = scene.widget(button_id).expect("button exists").bounds();
    let inside_a = bounds.min + Vec2::new(4.0, 4.0);
    let inside_b = bounds.min + Vec2::new(8.0, 4.0);

    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: inside_a,
                pressed: false,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    assert!(!scene.widget_index_dirty);

    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: inside_b,
                pressed: false,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    assert!(!scene.widget_index_dirty);
}

#[test]
fn window_blur_dispatches_leave_and_clears_hover_path() {
    let mut scene = UiScene::new(crate::widgets::Button::new("Hover me"));
    let size = Vec2::new(160.0, 48.0);
    // Frame 1: pointer hovers over the button.
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(40.0, 24.0),
                pressed: false,
                released: false,
            }),
            window_focused: Some(true),
            ..UiInput::default()
        },
    );
    assert!(!scene.pointer_router.hover_path.is_empty());

    // Frame 2: window loses focus (pointer leaves / blur).
    scene.update(
        size,
        UiInput {
            pointer: None,
            window_focused: Some(false),
            ..UiInput::default()
        },
    );
    assert!(
        scene.pointer_router.hover_path.is_empty(),
        "hover_path must be cleared on window blur"
    );
}

#[test]
fn window_blur_cancels_active_pointer_capture() {
    let mut slider = crate::widgets::Slider::new(0.0, 100.0);
    slider.set_default_value(Some(50.0));
    let mut scene = UiScene::new(slider);
    let size = Vec2::new(200.0, 48.0);
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(100.0, 24.0),
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            window_focused: Some(true),
            ..UiInput::default()
        },
    );
    assert!(scene.pointer_router.capture.is_some());

    // Losing window focus must cancel active pointer capture so non-focusable drags never stick.
    scene.update(
        size,
        UiInput {
            pointer: None,
            window_focused: Some(false),
            ..UiInput::default()
        },
    );
    assert!(
        scene.pointer_router.capture.is_none(),
        "pointer capture must be cancelled on window blur"
    );
}

#[test]
fn select_popup_wheel_never_scrolls_ancestor_scroll_view_even_at_bounds_or_without_pointer() {
    use crate::widgets::widget::BoundedSemanticsWidget;

    let options: Vec<String> = (1..=20).map(|i| format!("Option {i}")).collect();
    let mut select = Select::new(options);
    select.set_popup_row_limit(Some(5));
    select.set_open(true);
    let select_id = select.id();

    let mut tall_spacer = SizeBox::new().with_child(Label::new("Spacer"));
    tall_spacer.set_height(Some(800.0));
    let mut content = VBox::new();
    content.push(select);
    content.push(tall_spacer);

    let scroll = ScrollView::with_content(Box::new(content));
    let scroll_id = scroll.id();
    let mut scene = UiScene::new(scroll);
    let size = Vec2::new(360.0, 260.0);
    scene.update(size, UiInput::default());

    let outer_range = scene
        .widget(scroll_id)
        .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
        .unwrap()
        .vertical_scroll_range();
    assert!(outer_range > 0.0, "outer ScrollView should be scrollable");

    let popup = scene
        .widget(select_id)
        .and_then(|w| w.as_any().downcast_ref::<Select>())
        .and_then(Select::popup_bounds)
        .expect("select popup should be open");
    let popup_center = (popup.min + popup.max) * 0.5;

    let first_option_label = |scene: &UiScene| {
        scene
            .widget(select_id)
            .and_then(|w| w.as_any().downcast_ref::<Select>())
            .and_then(|s| s.semantics_children().into_iter().next())
            .and_then(|child| child.semantics.label)
    };
    assert_eq!(first_option_label(&scene).as_deref(), Some("Option 1"));

    // Scroll popup down mid-list (Select::scroll_popup scrolls down when delta.y < 0).
    let mid = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: popup_center,
                ..Default::default()
            }),
            scroll_delta: Vec2::new(0.0, -40.0),
            ..Default::default()
        },
    );
    assert!(mid.wheel_consumed);
    assert_ne!(
        first_option_label(&scene).as_deref(),
        Some("Option 1"),
        "popup should have scrolled down"
    );
    assert_eq!(
        scene
            .widget(scroll_id)
            .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
            .unwrap()
            .scroll_offset()
            .y,
        0.0,
        "outer ScrollView must not move while scrolling Select popup"
    );

    // Scroll far past the bottom and far past the top of the popup.
    for delta_y in [-400.0, -400.0, 400.0, 400.0] {
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: popup_center,
                    ..Default::default()
                }),
                scroll_delta: Vec2::new(0.0, delta_y),
                ..Default::default()
            },
        );
        assert!(frame.wheel_consumed);
        assert_eq!(
            scene
                .widget(scroll_id)
                .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
                .unwrap()
                .scroll_offset()
                .y,
            0.0,
            "outer ScrollView must not scroll when Select popup hits bounds (delta_y={delta_y})"
        );
    }

    // Wheel event arriving with pointer: None (falling back to last_position inside popup).
    let no_pointer = scene.update(
        size,
        UiInput {
            pointer: None,
            scroll_delta: Vec2::new(0.0, 120.0),
            ..Default::default()
        },
    );
    assert!(no_pointer.wheel_consumed);
    assert_eq!(
        scene
            .widget(scroll_id)
            .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
            .unwrap()
            .scroll_offset()
            .y,
        0.0,
        "outer ScrollView must not scroll on wheel with pointer=None while Select popup is open"
    );

    // Once Select closes, wheel at the same position scrolls the outer ScrollView normally.
    scene
        .with_widget_mut_as::<Select, _>(select_id, |s| s.set_open(false))
        .unwrap();
    scene.update(size, UiInput::default());
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: popup_center,
                ..Default::default()
            }),
            scroll_delta: Vec2::new(0.0, 80.0),
            ..Default::default()
        },
    );
    assert!(
        scene
            .widget(scroll_id)
            .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
            .unwrap()
            .scroll_offset()
            .y
            > 0.0,
        "outer ScrollView should scroll normally after Select closes"
    );
}

#[test]
fn blocking_overlays_block_ancestor_scroll_view_and_allow_inner_scroll_view() {
    // 1. Open Popover inside a ScrollView must block wheel events from reaching the ScrollView.
    let mut popover = Popover::new("Floating details");
    popover.set_visible(true);
    let mut tall_bg = SizeBox::new().with_child(Label::new("Background content"));
    tall_bg.set_height(Some(900.0));
    let mut pop_content = VBox::new();
    pop_content.push(popover);
    pop_content.push(tall_bg);
    let outer_pop_scroll = ScrollView::with_content(Box::new(pop_content));
    let outer_pop_scroll_id = outer_pop_scroll.id();

    let mut pop_scene = UiScene::new(outer_pop_scroll);
    let size = Vec2::new(480.0, 360.0);
    pop_scene.update(size, UiInput::default());
    assert!(
        pop_scene
            .widget(outer_pop_scroll_id)
            .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
            .unwrap()
            .vertical_scroll_range()
            > 0.0,
        "outer ScrollView behind Popover should be scrollable"
    );
    let pop_frame = pop_scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(120.0, 120.0),
                ..Default::default()
            }),
            scroll_delta: Vec2::new(0.0, 80.0),
            ..Default::default()
        },
    );
    assert!(pop_frame.wheel_consumed);
    assert_eq!(
        pop_scene
            .widget(outer_pop_scroll_id)
            .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
            .unwrap()
            .scroll_offset()
            .y,
        0.0,
        "open Popover must block wheel from scrolling ancestor ScrollView"
    );

    // 2. Modal with an inner ScrollView inside an outer ScrollView:
    //    inner ScrollView scrolls normally, and hitting its bottom never leaks to outer ScrollView.
    let mut inner_tall = SizeBox::new().with_child(Label::new("Modal tall body"));
    inner_tall.set_height(Some(600.0));
    let inner_scroll = ScrollView::with_content(Box::new(inner_tall));
    let inner_scroll_id = inner_scroll.id();
    let mut inner_box = SizeBox::new().with_child(inner_scroll);
    inner_box.set_width(Some(240.0));
    inner_box.set_height(Some(120.0));
    let mut modal = Modal::new(Box::new(inner_box));
    modal.set_visible(true);

    let mut outer_tall = SizeBox::new().with_child(Label::new("Outer tall body"));
    outer_tall.set_height(Some(900.0));
    let mut outer_content = VBox::new();
    outer_content.push(modal);
    outer_content.push(outer_tall);
    let outer_scroll = ScrollView::with_content(Box::new(outer_content));
    let outer_scroll_id = outer_scroll.id();

    let mut scene = UiScene::new(outer_scroll);
    scene.update(size, UiInput::default());
    assert!(
        scene
            .widget(outer_scroll_id)
            .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
            .unwrap()
            .vertical_scroll_range()
            > 0.0,
        "outer ScrollView behind Modal should be scrollable"
    );

    let inner_bounds = scene.widget(inner_scroll_id).unwrap().bounds();
    let inner_center = (inner_bounds.min + inner_bounds.max) * 0.5;

    let first = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: inner_center,
                ..Default::default()
            }),
            scroll_delta: Vec2::new(0.0, 60.0),
            ..Default::default()
        },
    );
    assert!(first.wheel_consumed);
    assert!(
        scene
            .widget(inner_scroll_id)
            .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
            .unwrap()
            .scroll_offset()
            .y
            > 0.0,
        "ScrollView inside Modal should scroll"
    );
    assert_eq!(
        scene
            .widget(outer_scroll_id)
            .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
            .unwrap()
            .scroll_offset()
            .y,
        0.0,
        "outer ScrollView behind Modal must not scroll"
    );

    // Push inner ScrollView past its bottom bound; outer ScrollView must still stay at 0.
    for _ in 0..3 {
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: inner_center,
                    ..Default::default()
                }),
                scroll_delta: Vec2::new(0.0, 2000.0),
                ..Default::default()
            },
        );
        assert!(frame.wheel_consumed);
        assert_eq!(
            scene
                .widget(outer_scroll_id)
                .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
                .unwrap()
                .scroll_offset()
                .y,
            0.0,
            "outer ScrollView behind Modal must not scroll even when inner ScrollView hits bottom"
        );
    }
}

#[test]
fn auto_complete_popup_wheel_scrolls_options_without_leaking_to_ancestor_scroll_view() {
    use crate::widgets::{AutoComplete, AutoCompleteOption};

    let mut ac = AutoComplete::new();
    let options: Vec<AutoCompleteOption> = (0..15)
        .map(|i| AutoCompleteOption::from_value(format!("item-{i}")))
        .collect();
    ac.set_options(options);
    ac.set_open(true);
    let ac_id = ac.id();

    let mut tall_spacer = SizeBox::new().with_child(Label::new("Spacer"));
    tall_spacer.set_height(Some(800.0));
    let mut content = VBox::new();
    content.push(ac);
    content.push(tall_spacer);

    let scroll = ScrollView::with_content(Box::new(content));
    let scroll_id = scroll.id();

    let mut scene = UiScene::new(scroll);
    let size = Vec2::new(360.0, 320.0);
    scene.update(size, UiInput::default());
    assert!(
        scene
            .widget(scroll_id)
            .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
            .unwrap()
            .vertical_scroll_range()
            > 0.0,
        "outer ScrollView behind AutoComplete should be scrollable"
    );

    let popup = scene
        .overlay_manager()
        .entries()
        .iter()
        .find(|entry| entry.owner == ac_id)
        .map(|entry| entry.bounds)
        .expect("AutoComplete popup should have overlay bounds");
    let popup_center = (popup.min + popup.max) * 0.5;

    let scrolled = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: popup_center,
                ..Default::default()
            }),
            scroll_delta: Vec2::new(0.0, 60.0),
            ..Default::default()
        },
    );
    assert!(scrolled.wheel_consumed);
    assert!(
        scrolled.mesh_changed,
        "scrolling AutoComplete popup should repaint with shifted visible options"
    );
    assert_eq!(
        scene
            .widget(scroll_id)
            .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
            .unwrap()
            .scroll_offset()
            .y,
        0.0,
        "outer ScrollView must not move while scrolling AutoComplete popup"
    );

    // Scroll far past bottom and top bounds; outer ScrollView must never move.
    for delta_y in [2000.0, 2000.0, -2000.0, -2000.0] {
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: popup_center,
                    ..Default::default()
                }),
                scroll_delta: Vec2::new(0.0, delta_y),
                ..Default::default()
            },
        );
        assert!(frame.wheel_consumed);
        assert_eq!(
            scene
                .widget(scroll_id)
                .and_then(|w| w.as_any().downcast_ref::<ScrollView>())
                .unwrap()
                .scroll_offset()
                .y,
            0.0,
            "outer ScrollView must not scroll when AutoComplete hits bounds (delta_y={delta_y})"
        );
    }
}
