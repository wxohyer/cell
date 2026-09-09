use eui::{layout::*, widgets::ScrollView, *};
use math::{Rect, Vec2};

fn fixed(child: impl Widget + 'static, size: Vec2) -> SizeBox {
    let mut host = SizeBox::new().with_child(child);
    host.set_padding(Vec2::ZERO);
    host.set_width(Some(size.x));
    host.set_height(Some(size.y));
    host
}

fn at(x: f32, y: f32, width: f32, height: f32) -> AnchorSlot {
    AnchorSlot {
        x: AnchorAxis::Point { at: 0.0, offset: x },
        y: AnchorAxis::Point { at: 0.0, offset: y },
        item: ItemLayout {
            size: LayoutSize {
                width: LayoutLength::Pixels(width),
                height: LayoutLength::Pixels(height),
            },
            ..Default::default()
        },
        ..Default::default()
    }
}

fn fill() -> OverlaySlot {
    OverlaySlot {
        horizontal: Align::Stretch,
        vertical: Align::Stretch,
        ..Default::default()
    }
}

fn click(scene: &mut UiScene, size: Vec2, position: Vec2) -> UiFrame {
    let down = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        },
    );
    down
}

fn targets(frame: &UiFrame) -> Vec<WidgetId> {
    frame.ui_events.iter().filter(|record| record.phase == UiEventPhase::Target && matches!(&record.event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Down)).map(|record| record.widget).collect()
}

#[test]
fn nested_scroll_dpi_and_zoom_keep_local_tools_text_hits_and_clip_in_agreement() {
    let mut text = TextInput::new();
    text.set_text("Layout 中 e\u{301}");
    let text_id = text.id();
    let mut content = AnchorPanel::new();
    content.push(text, at(40.0, 180.0, 180.0, 40.0)).unwrap();
    let mut canvas = Canvas::with_content(Box::new(content));
    canvas.set_padding(Vec2::ZERO);
    canvas.set_content_size(Vec2::new(1000.0, 800.0));
    let canvas_id = canvas.id();
    let mut tools = AnchorPanel::new();
    let tool_id = tools
        .push(Button::new("Local tool"), at(250.0, 150.0, 110.0, 36.0))
        .unwrap();
    let clipped_id = tools
        .push(Button::new("Clipped tool"), at(250.0, 430.0, 110.0, 36.0))
        .unwrap();
    let mut layers = OverlayPanel::new();
    layers.push(canvas, fill()).unwrap();
    layers.push(tools, fill()).unwrap();
    let mut inner = ScrollView::with_content(Box::new(fixed(layers, Vec2::new(700.0, 600.0))));
    inner.set_padding(Vec2::ZERO);
    let inner_id = inner.id();
    let mut outer = ScrollView::with_content(Box::new(fixed(inner, Vec2::new(500.0, 400.0))));
    outer.set_padding(Vec2::ZERO);
    let outer_id = outer.id();
    let mut scene = UiScene::new(outer);
    scene.set_root_slot_layout(true);
    let size = Vec2::new(400.0, 260.0);
    scene.update(size, UiInput::default());
    for (id, offset) in [(outer_id, 40.0), (inner_id, 60.0)] {
        let actual = scene
            .with_widget_mut_preserving_structure(id, |widget| {
                let scroll = widget.as_any_mut().downcast_mut::<ScrollView>().unwrap();
                scroll.set_scroll_offset(Vec2::new(0.0, offset));
                scroll.scroll_offset().y
            })
            .unwrap();
        assert_eq!(actual, offset, "both scroll ancestors must really scroll");
    }
    let translation = Vec2::new(0.0, -100.0);
    for zoom in [1.0, 1.5] {
        scene
            .with_widget_mut_preserving_structure(canvas_id, |widget| {
                let canvas = widget.as_any_mut().downcast_mut::<Canvas>().unwrap();
                canvas.set_view_zoom(zoom);
                canvas.set_view_origin(Vec2::new(0.0, 10.0));
            })
            .unwrap();
        let mut cursor_at_first_dpi = None;
        for dpi in [1.0, 2.0] {
            scene.set_scale_factor(dpi);
            let rendered = scene.update(size, UiInput::default());
            assert!(!rendered.mesh.vertices.is_empty());
            let text_bounds = scene
                .with_widget(text_id, |widget| widget.bounds())
                .unwrap();
            let text_screen =
                Rect::from_min_max(text_bounds.min + translation, text_bounds.max + translation);
            assert_eq!(text_bounds.size(), Vec2::new(180.0, 40.0));
            assert!(text_screen.min.y >= 0.0 && text_screen.max.y < size.y);
            let down = click(&mut scene, size, text_screen.min + Vec2::new(14.0, 15.0));
            assert_eq!(
                targets(&down),
                vec![text_id],
                "blank local overlay must pass through to the transformed editor"
            );
            assert_eq!(scene.focused_widget(), Some(text_id));
            let cursor = scene
                .with_widget(text_id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<TextInput>()
                        .unwrap()
                        .cursor()
                })
                .unwrap();
            if let Some(previous) = cursor_at_first_dpi {
                assert_eq!(
                    cursor, previous,
                    "the same logical pointer must select the same text boundary at both DPIs"
                );
            } else {
                cursor_at_first_dpi = Some(cursor);
            }

            let caret = scene
                .with_widget(text_id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<TextInput>()
                        .unwrap()
                        .caret_rect()
                })
                .flatten()
                .unwrap();
            let focused = scene.update(size, UiInput::default());
            let expected_ime = Vec2::new(caret.min.x, caret.max.y) + translation;
            let actual_ime = focused
                .ime_position
                .expect("focused editor must supply an IME position");
            assert!(
                (actual_ime - expected_ime).length() < 0.001,
                "platform IME position must include both ancestor scroll translations: actual={actual_ime:?} expected={expected_ime:?}"
            );
            assert!(caret.min.x.is_finite() && caret.min.y.is_finite());
            assert!(caret.min.x >= text_bounds.min.x && caret.max.x <= text_bounds.max.x);
            let tool_bounds = scene
                .with_widget(tool_id, |widget| widget.bounds())
                .unwrap();
            assert_eq!(tool_bounds.size(), Vec2::new(110.0, 36.0));
            let canvas_origin = scene
                .with_widget(canvas_id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Canvas>()
                        .unwrap()
                        .view_origin()
                })
                .unwrap();
            assert_eq!(
                targets(&click(
                    &mut scene,
                    size,
                    tool_bounds.min + translation + Vec2::splat(12.0)
                )),
                vec![tool_id]
            );
            assert_eq!(
                scene
                    .with_widget(canvas_id, |widget| widget
                        .as_any()
                        .downcast_ref::<Canvas>()
                        .unwrap()
                        .view_origin())
                    .unwrap(),
                canvas_origin,
                "tool interaction cannot pan the underlying canvas"
            );
            let clipped = scene
                .with_widget(clipped_id, |widget| widget.bounds())
                .unwrap()
                .min
                + translation
                + Vec2::splat(12.0);
            assert!(clipped.y > size.y);
            assert!(
                !targets(&click(&mut scene, size, clipped)).contains(&clipped_id),
                "clipped descendants cannot receive a pointer outside the outer viewport"
            );
        }
    }
}
