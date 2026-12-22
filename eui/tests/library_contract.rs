//! 库维护的小范围行为回归；通过真实保留场景核对绘制和布局边界。
use eui::*;
use math::Vec2;

const SIZE: Vec2 = Vec2::new(480., 320.);

fn click(runtime: &mut UiRuntime, point: Vec2) -> UiFrame {
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    runtime.pointer_released();
    runtime.update(SIZE)
}

fn open_close(frame: &UiFrame, source: WidgetId) -> Vec<UiActionKind> {
    frame
        .actions
        .iter()
        .filter(|a| {
            a.source == source && matches!(a.kind, UiActionKind::Opened | UiActionKind::Closed)
        })
        .map(|a| a.kind)
        .collect()
}

#[test]
fn dropdown_visual_pointer_edges_do_not_layout_or_open_but_matching_click_does() {
    let mut dropdown = Dropdown::new("Actions");
    dropdown.push(MenuEntry::item("copy", "Copy")).unwrap();
    let id = dropdown.id();
    let mut runtime = UiRuntime::new(UiScene::new(dropdown));
    runtime.update(SIZE);
    let trigger = runtime
        .scene()
        .with_widget(id, |w| (w.bounds().min + w.bounds().max) * 0.5)
        .unwrap();
    let outside = Vec2::new(450., 300.);
    runtime.pointer_moved(trigger);
    let hovered = runtime.update(SIZE);
    assert_eq!(hovered.timings.layout_passes, 0);
    assert!(open_close(&hovered, id).is_empty());
    runtime.pointer_pressed();
    let pressed = runtime.update(SIZE);
    assert_eq!(pressed.timings.layout_passes, 0);
    assert!(open_close(&pressed, id).is_empty());
    runtime.pointer_moved(outside);
    let moved = runtime.update(SIZE);
    assert_eq!(moved.timings.layout_passes, 0);
    assert!(open_close(&moved, id).is_empty());
    runtime.pointer_released();
    let cancelled = runtime.update(SIZE);
    assert_eq!(cancelled.timings.layout_passes, 0);
    assert!(open_close(&cancelled, id).is_empty());
    assert!(runtime.scene().overlay_manager().entries().is_empty());
    let opened = click(&mut runtime, trigger);
    assert_eq!(open_close(&opened, id), vec![UiActionKind::Opened]);
    runtime
        .scene()
        .with_widget(id, |w| {
            assert!(w.as_any().downcast_ref::<Dropdown>().unwrap().is_open())
        })
        .unwrap();
    assert_eq!(runtime.scene().overlay_manager().entries().len(), 1);
    assert!(
        runtime.scene().overlay_manager().entries()[0]
            .bounds
            .width()
            > 0.
    );
    let closed = click(&mut runtime, outside);
    assert_eq!(open_close(&closed, id), vec![UiActionKind::Closed]);
    assert!(runtime.scene().overlay_manager().entries().is_empty());
}

#[test]
fn message_spinner_and_hover_only_paint_while_close_changes_geometry() {
    let mut host = Message::default();
    let message_id = host.open(MessageConfig::new("Loading", MessageKind::Loading).persistent());
    let id = host.id();
    let mut runtime = UiRuntime::new(UiScene::new(host));
    let first = runtime.update(SIZE);
    assert_eq!(open_close(&first, id), vec![UiActionKind::Opened]);
    let bounds = runtime.scene().overlay_manager().entries()[0].bounds;
    runtime.advance_time(0.2);
    let animated = runtime.update(SIZE);
    assert_eq!(animated.timings.layout_passes, 0);
    assert_ne!(
        first.compose_mesh().vertices,
        animated.compose_mesh().vertices,
        "spinner must really redraw"
    );
    runtime.pointer_moved((bounds.min + bounds.max) * 0.5);
    let hover = runtime.update(SIZE);
    assert_eq!(hover.timings.layout_passes, 0);
    assert!(open_close(&hover, id).is_empty());
    runtime.pointer_moved(Vec2::new(1., 300.));
    assert_eq!(runtime.update(SIZE).timings.layout_passes, 0);
    runtime.scene_mut().with_widget_mut(id, |w| {
        assert!(
            w.as_any_mut()
                .downcast_mut::<Message>()
                .unwrap()
                .close_id(message_id)
        );
    });
    let closed = runtime.update(SIZE);
    assert_eq!(open_close(&closed, id), vec![UiActionKind::Closed]);
    assert!(closed.timings.layout_passes > 0);
    assert!(runtime.scene().overlay_manager().entries().is_empty());
}

#[cfg(feature = "date-picker")]
#[test]
fn date_picker_color_theme_is_paint_only_and_metric_theme_reflows_real_text() {
    let mut picker = DatePicker::new();
    let date = DateValue::from_ymd(2026, 10, 26).unwrap();
    picker.set_value(Some(date));
    let id = picker.id();
    let mut runtime = UiRuntime::new(UiScene::new(picker));
    let first = runtime.update(SIZE);
    let before = runtime
        .scene()
        .semantics_tree()
        .unwrap()
        .find(id)
        .unwrap()
        .semantics
        .value
        .clone();
    let mut color_theme = Theme::light();
    runtime.scene_mut().set_theme(color_theme).unwrap();
    let colored = runtime.update(SIZE);
    assert_eq!(colored.timings.layout_passes, 0);
    assert_ne!(
        first.mesh.glyphs, colored.mesh.glyphs,
        "inner input must use new text color"
    );
    runtime.scene_mut().set_theme(color_theme).unwrap();
    let same = runtime.update(SIZE);
    assert_eq!(same.timings.layout_passes, 0);
    assert!(std::sync::Arc::ptr_eq(&colored.mesh, &same.mesh));
    let old_bounds = runtime.scene().with_widget(id, Widget::bounds).unwrap();
    color_theme.typography.text.font_size += 4.;
    color_theme.metrics.control_height += 8.;
    runtime.scene_mut().set_theme(color_theme).unwrap();
    let resized = runtime.update(SIZE);
    assert!(resized.timings.layout_passes > 0);
    let bounds = runtime.scene().with_widget(id, Widget::bounds).unwrap();
    assert!(bounds.height() > old_bounds.height());
    assert_ne!(
        colored.mesh.glyphs, resized.mesh.glyphs,
        "font geometry must really update"
    );
    assert_eq!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(id)
            .unwrap()
            .semantics
            .value,
        before
    );
    runtime
        .scene()
        .with_widget(id, |w| {
            assert_eq!(
                w.as_any().downcast_ref::<DatePicker>().unwrap().value(),
                Some(date)
            )
        })
        .unwrap();
    let settled = runtime.update(SIZE);
    assert_eq!(settled.timings.layout_passes, 0);
    assert!(std::sync::Arc::ptr_eq(&resized.mesh, &settled.mesh));
}

#[cfg(feature = "date-picker")]
#[test]
fn date_picker_theme_preserves_live_text_focus_and_ime_until_escape() {
    let mut picker = DatePicker::new();
    let date = DateValue::from_ymd(2026, 10, 26).unwrap();
    picker.set_value(Some(date));
    let id = picker.id();
    let mut runtime = UiRuntime::new(UiScene::new(picker));
    runtime.update(SIZE);
    runtime.focus_widget(id);
    runtime.update(SIZE);
    runtime.select_all();
    runtime.insert_text("2027-");
    runtime.update(SIZE);
    let text = runtime
        .scene()
        .semantics_tree()
        .unwrap()
        .find(id)
        .unwrap()
        .semantics
        .value
        .clone();
    assert_eq!(text.as_deref(), Some("2027-"));
    let mut input = input::UiInputCollector::default();
    input.preedit_text("二", Some((0, 3)));
    let editing = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    assert!(editing.ime_position.is_some());
    runtime.scene_mut().set_theme(Theme::light()).unwrap();
    let colored = runtime.update(SIZE);
    assert_eq!(colored.timings.layout_passes, 0);
    assert_eq!(runtime.scene().focused_widget(), Some(id));
    assert_eq!(colored.ime_position, editing.ime_position);
    assert_eq!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(id)
            .unwrap()
            .semantics
            .value,
        text
    );
    runtime
        .scene()
        .with_widget(id, |w| {
            assert_eq!(
                w.as_any().downcast_ref::<DatePicker>().unwrap().value(),
                Some(date)
            )
        })
        .unwrap();
    input.key_input(input::UiInputKey::Escape, true, false);
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    assert_eq!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(id)
            .unwrap()
            .semantics
            .value
            .as_deref(),
        Some("2026-10-26")
    );
}

#[test]
fn message_add_and_expiry_still_layout_and_emit_original_identity() {
    let host = Message::default();
    let id = host.id();
    let mut runtime = UiRuntime::new(UiScene::new(host));
    runtime.update(SIZE);
    let mut message = None;
    runtime.scene_mut().with_widget_mut(id, |w| {
        message = Some(
            w.as_any_mut()
                .downcast_mut::<Message>()
                .unwrap()
                .open(MessageConfig::new("Saved", MessageKind::Success).with_duration(0.2)),
        );
    });
    let opened = runtime.update(SIZE);
    assert_eq!(open_close(&opened, id), vec![UiActionKind::Opened]);
    assert!(opened.timings.layout_passes > 0);
    runtime.advance_time(0.3);
    let expired = runtime.update(SIZE);
    assert_eq!(open_close(&expired, id), vec![UiActionKind::Closed]);
    // 核对到期后的实际几何和浮层拓扑，不以单个阶段的布局计数代替。
    let empty_bounds = runtime.scene().with_widget(id, Widget::bounds).unwrap();
    assert_eq!(empty_bounds.width(), 0.);
    assert_eq!(empty_bounds.height(), 0.);
    let event = expired
        .actions
        .iter()
        .find(|a| a.kind == UiActionKind::Closed)
        .unwrap();
    assert!(
        matches!(event.value, UiActionValue::Message {id: closed, ..} if closed == message.unwrap().get())
    );
    assert!(runtime.scene().overlay_manager().entries().is_empty());
}
