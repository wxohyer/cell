use super::*;
use crate::widgets::widget::WidgetSurface;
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
    for overlay in [false, true] {
        let mut content = VBox::new();
        content.set_spacing(0.);
        let mut spacer = SizeBox::new().with_child(Label::new("Blank"));
        spacer.set_height(Some(80.));
        content.push(spacer);
        let button = content.push(Button::new("Scrolled action"));
        let mut scroll = ScrollView::with_content(Box::new(content));
        scroll.style_mut().scrollbar.overlay = overlay;
        let scroll_id = scroll.id();
        let mut viewport = SizeBox::new().with_child(scroll);
        viewport.set_width(Some(160.));
        viewport.set_height(Some(60.));
        let mut root = Panel::new();
        root.style_mut().scrollbar.overlay = overlay;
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
        let translation = scene.root().children_translation() + scroll.children_translation();
        let button_bounds = scene.widget(button).unwrap().bounds();
        let displayed = Rect::from_min_max(
            button_bounds.min + translation,
            button_bounds.max + translation,
        );
        let inner_clip = scroll.viewport_rect();
        let outer_clip = scene.root().hit_test_children_clip().unwrap();
        let visible = Rect::from_min_max(
            Vec2::new(
                displayed.min.x.max(inner_clip.min.x).max(outer_clip.min.x),
                displayed.min.y.max(inner_clip.min.y).max(outer_clip.min.y),
            ),
            Vec2::new(
                displayed.max.x.min(inner_clip.max.x).min(outer_clip.max.x),
                displayed.max.y.min(inner_clip.max.y).min(outer_clip.max.y),
            ),
        );
        // 仅选择实际绘制交集中的点。预留轨道后，按钮中心可能已被祖先或内层视口裁掉。
        assert!(visible.width() > 0. && visible.height() > 0.);
        let painted = center(visible);
        assert!(
            scene.blocks_host_pointer_at(painted),
            "overlay={overlay}, visible={visible:?}"
        );
        assert!(!scene.blocks_host_pointer_at(raw));
        let clipped = Vec2::new(painted.x, displayed.max.y - 1.);
        assert!(clipped.y > inner_clip.max.y || clipped.y > outer_clip.max.y);
        assert!(!scene.blocks_host_pointer_at(clipped));

        // 内层轨道可被祖先裁剪；在最外层 Panel 的真实轨道验证显式捕获，
        // 覆盖与预留两种模式分别从内容视口内侧、外侧计算位置。
        let root = scene.root().as_any().downcast_ref::<Panel>().unwrap();
        let viewport = root.viewport_rect();
        let chrome = root.style().scrollbar;
        let track_x = if overlay {
            viewport.max.x - chrome.padding - chrome.thickness * 0.5
        } else {
            viewport.max.x + chrome.padding + chrome.thickness * 0.5
        };
        let scrollbar = Vec2::new(track_x, viewport.min.y + 20.);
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
        assert!(scene.root().captures_pointer_before_children(scrollbar));
        assert!(scene.blocks_host_pointer_at(scrollbar));
    }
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
