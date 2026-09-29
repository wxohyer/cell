use super::*;
use crate::widgets::{Button, Label, Modal, Panel, ScrollView, SizeBox, VBox};
fn center(rect: Rect) -> Vec2 {
    (rect.min + rect.max) * 0.5
}
#[test]
fn host_pointer_query_passes_paint_only_background_but_blocks_controls_and_disabled_barriers() {
    let mut root = Panel::new();
    root.set_padding(0.);
    let label = root.push(Label::new("Paint-only HUD"));
    let mut scene = UiScene::new(root);
    let size = Vec2::new(200., 100.);
    scene.update(size, UiInput::default());
    let point = center(scene.widget(label).unwrap().bounds());
    assert!(!scene.blocks_host_pointer_at(point));
    assert!(!scene.blocks_host_pointer_at(Vec2::new(180., 80.)));
    let mut root = Panel::new();
    root.set_padding(0.);
    let button = root.push(Button::new("Action"));
    let mut scene = UiScene::new(root);
    scene.update(size, UiInput::default());
    let point = center(scene.widget(button).unwrap().bounds());
    assert!(scene.blocks_host_pointer_at(point));
    scene.with_widget_mut(button, |w| {
        w.as_any_mut()
            .downcast_mut::<Button>()
            .unwrap()
            .set_enabled(false)
    });
    scene.update(size, UiInput::default());
    assert!(scene.blocks_host_pointer_at(point));
    assert!(!scene.blocks_host_pointer_at(Vec2::new(500., 500.)));
}
#[test]
fn host_pointer_query_respects_scroll_translation_clip_and_explicit_scrollbar_capture() {
    let mut content = VBox::new();
    content.set_spacing(0.);
    let mut spacer = SizeBox::new().with_child(Label::new("Blank"));
    spacer.set_height(Some(80.));
    content.push(spacer);
    let button = content.push(Button::new("Scrolled action"));
    let scroll = ScrollView::with_content(Box::new(content));
    let scroll_id = scroll.id();
    let mut viewport = SizeBox::new().with_child(scroll);
    viewport.set_width(Some(160.));
    viewport.set_height(Some(60.));
    let mut root = Panel::new();
    root.set_padding(0.);
    root.push(viewport);
    let mut scene = UiScene::new(root);
    let size = Vec2::new(160., 60.);
    scene.update(size, UiInput::default());
    let raw = center(scene.widget(button).unwrap().bounds());
    assert!(!scene.blocks_host_pointer_at(raw));
    scene.with_widget_mut(scroll_id, |w| {
        w.as_any_mut()
            .downcast_mut::<ScrollView>()
            .unwrap()
            .set_scroll_offset(Vec2::new(0., 80.))
    });
    scene.update(size, UiInput::default());
    let scroll = scene
        .widget(scroll_id)
        .unwrap()
        .as_any()
        .downcast_ref::<ScrollView>()
        .unwrap();
    let painted = center(scene.widget(button).unwrap().bounds()) - scroll.scroll_offset();
    assert!(scene.blocks_host_pointer_at(painted));
    assert!(!scene.blocks_host_pointer_at(raw));
    let scrollbar = Vec2::new(
        scroll.viewport_rect().max.x
            - scroll.style().scrollbar.padding
            - scroll.style().scrollbar.thickness * 0.5,
        scroll.viewport_rect().min.y + 20.,
    );
    // Chrome is only interactive after the canonical hover route reveals it.
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: painted,
                pressed: false,
                released: false,
            }),
            ..Default::default()
        },
    );
    assert!(scene.blocks_host_pointer_at(scrollbar));
}
#[test]
fn host_pointer_query_keeps_actual_capture_outside_bounds_and_modal_barriers() {
    let mut root = Panel::new();
    root.set_padding(0.);
    let button = root.push(Button::new("Drag"));
    let mut scene = UiScene::new(root);
    let size = Vec2::new(200., 100.);
    scene.update(size, UiInput::default());
    let point = center(scene.widget(button).unwrap().bounds());
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: point,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    let outside = Vec2::new(500., 500.);
    assert!(scene.blocks_host_pointer_at(outside));
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: outside,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        },
    );
    assert!(!scene.blocks_host_pointer_at(outside));
    let mut root = Panel::new();
    root.push(Modal::new(Box::new(Label::new("Modal"))));
    let mut scene = UiScene::new(root);
    scene.update(size, UiInput::default());
    assert!(scene.blocks_host_pointer_at(outside));
}

#[test]
fn host_wheel_query_blocks_nested_label_scrollers_without_reserving_pointer_background() {
    let mut tall = SizeBox::new().with_child(Label::new("Nested scroll content"));
    tall.set_height(Some(200.));
    let mut inner = ScrollView::with_content(Box::new(tall));
    inner.set_padding(Vec2::ZERO);
    let inner_id = inner.id();
    let mut inner_slot = SizeBox::new().with_child(inner);
    inner_slot.set_width(Some(140.));
    inner_slot.set_height(Some(60.));
    let mut content = VBox::new();
    content.set_spacing(0.);
    content.push(inner_slot);
    let mut tail = SizeBox::new().with_child(Label::new("More outer content"));
    tail.set_height(Some(150.));
    content.push(tail);
    let mut outer = ScrollView::with_content(Box::new(content));
    outer.set_padding(Vec2::ZERO);
    let outer_id = outer.id();
    let mut viewport = SizeBox::new().with_child(outer);
    viewport.set_width(Some(160.));
    viewport.set_height(Some(80.));
    let mut root = Panel::new();
    root.set_padding(0.);
    root.push(viewport);
    let mut scene = UiScene::new(root);
    let size = Vec2::new(160., 80.);
    scene.update(size, UiInput::default());
    let position = scene.widget(inner_id).unwrap().bounds().min + Vec2::new(15., 10.);
    let offset = |s: &UiScene, id| {
        s.widget(id)
            .unwrap()
            .as_any()
            .downcast_ref::<ScrollView>()
            .unwrap()
            .scroll_offset()
    };
    assert_eq!(offset(&scene, inner_id), Vec2::ZERO);
    assert_eq!(offset(&scene, outer_id), Vec2::ZERO);
    assert!(!scene.blocks_host_pointer_at(position));
    assert!(scene.blocks_host_wheel_at(position));
    assert_eq!(offset(&scene, inner_id), Vec2::ZERO);
    assert_eq!(offset(&scene, outer_id), Vec2::ZERO);
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: false,
            }),
            scroll_delta: Vec2::new(0., 25.),
            ..Default::default()
        },
    );
    assert_eq!(offset(&scene, inner_id).y, 25.);
    assert_eq!(offset(&scene, outer_id), Vec2::ZERO);
    scene.with_widget_mut(inner_id, |w| {
        let inner = w.as_any_mut().downcast_mut::<ScrollView>().unwrap();
        inner.set_scroll_offset(Vec2::new(0., inner.vertical_scroll_range()));
    });
    scene.update(size, UiInput::default());
    assert!(scene.blocks_host_wheel_at(position));
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: false,
            }),
            scroll_delta: Vec2::new(0., 25.),
            ..Default::default()
        },
    );
    assert_eq!(offset(&scene, outer_id).y, 25.);
    assert!(!scene.blocks_host_wheel_at(Vec2::new(180., 100.)));
}
#[test]
fn host_wheel_query_uses_real_panel_overflow_and_nonoverflow_labels_pass_through() {
    let mut tall = SizeBox::new().with_child(Label::new("Panel scroller"));
    tall.set_height(Some(200.));
    let mut root = Panel::new();
    root.set_padding(0.);
    root.push(tall);
    let panel = root.id();
    let mut scene = UiScene::new(root);
    let size = Vec2::new(160., 60.);
    scene.update(size, UiInput::default());
    let position = Vec2::new(15., 10.);
    assert!(!scene.blocks_host_pointer_at(position));
    assert!(scene.blocks_host_wheel_at(position));
    let before = scene
        .widget(panel)
        .unwrap()
        .as_any()
        .downcast_ref::<Panel>()
        .unwrap()
        .vertical_scroll_offset();
    assert_eq!(before, 0.);
    assert!(scene.blocks_host_wheel_at(position));
    assert_eq!(
        scene
            .widget(panel)
            .unwrap()
            .as_any()
            .downcast_ref::<Panel>()
            .unwrap()
            .vertical_scroll_offset(),
        before
    );
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: false,
            }),
            scroll_delta: Vec2::new(0., 25.),
            ..Default::default()
        },
    );
    assert_eq!(
        scene
            .widget(panel)
            .unwrap()
            .as_any()
            .downcast_ref::<Panel>()
            .unwrap()
            .vertical_scroll_offset(),
        25.
    );
    let mut root = Panel::new();
    root.set_padding(0.);
    root.push(Label::new("Small"));
    let mut scene = UiScene::new(root);
    scene.update(size, UiInput::default());
    assert!(!scene.blocks_host_pointer_at(position));
    assert!(!scene.blocks_host_wheel_at(position));
    let mut content = SizeBox::new().with_child(Label::new("No enabled axis"));
    content.set_height(Some(200.));
    let mut scroll = ScrollView::with_content(Box::new(content));
    scroll.set_allow_vertical_scroll(false);
    scroll.set_allow_horizontal_scroll(false);
    let mut scene = UiScene::new(scroll);
    scene.update(size, UiInput::default());
    assert!(!scene.blocks_host_wheel_at(position));
}
