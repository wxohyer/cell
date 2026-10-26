//! 展示控件公共契约：禁用退役、延后输入租约，以及 Paint/Layout 的实际度量边界。
use eui::*;
use input::{UiInputCollector, UiInputCommand};
use math::{Color32, Vec2};

const SIZE: Vec2 = Vec2::new(480., 240.);

fn typography_runtime() -> (UiRuntime, WidgetId, WidgetId) {
    let mut text = Typography::text("saved");
    text.set_editable(Some(TypographyEditable::default()));
    text.set_copyable(Some(TypographyCopyable::default()));
    let mut root = VBox::new();
    let id = root.push(text);
    let next = root.push(Button::new("next"));
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    (runtime, id, next)
}
fn change_text(runtime: &mut UiRuntime, id: WidgetId, f: impl FnOnce(&mut Typography)) {
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |widget| {
            f(widget.as_any_mut().downcast_mut::<Typography>().unwrap());
        })
        .unwrap();
}
fn inspect_text<R>(runtime: &UiRuntime, id: WidgetId, f: impl FnOnce(&Typography) -> R) -> R {
    runtime
        .scene()
        .with_widget(id, |widget| {
            f(widget.as_any().downcast_ref::<Typography>().unwrap())
        })
        .unwrap()
}
fn begin_edit(runtime: &mut UiRuntime, id: WidgetId) {
    runtime.focus_widget(id);
    change_text(runtime, id, |text| text.set_editing(true));
    runtime.update(SIZE);
    assert_eq!(runtime.scene().focused_widget(), Some(id));
    assert!(inspect_text(runtime, id, Typography::is_editing));
}
fn no_text_actions(frame: &UiFrame, id: WidgetId) {
    assert!(frame.actions.iter().all(|action| action.source != id));
}

#[test]
fn typography_disabled_retires_edit_and_ime_without_committing_and_can_be_enabled_again() {
    let (mut runtime, id, next) = typography_runtime();
    begin_edit(&mut runtime, id);
    runtime.insert_text(" draft");
    runtime.update(SIZE);
    let mut collector = UiInputCollector::default();
    collector.preedit_text("未确认", None);
    let composing = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.));
    assert!(composing.ime_position.is_some());
    assert_eq!(
        inspect_text(&runtime, id, |text| text.text_content().to_owned()),
        "saved"
    );

    change_text(&mut runtime, id, |text| text.set_disabled(true));
    let disabled = runtime.update(SIZE);
    no_text_actions(&disabled, id);
    assert_ne!(runtime.scene().focused_widget(), Some(id));
    assert!(disabled.ime_position.is_none());
    inspect_text(&runtime, id, |text| {
        assert!(!text.is_enabled());
        assert!(!text.is_focusable());
        assert_eq!(text.focus_policy(), FocusPolicy::None);
        assert!(!text.widget_state().enabled);
        assert!(!text.is_editing());
        assert!(text.clipboard_snapshot().is_none());
        assert!(text.ime_cursor_rect().is_none());
    });
    // 已经排队的后续输入与程序化重新开启，都不能复活禁用时退休的草稿。
    change_text(&mut runtime, id, |text| text.set_editing(true));
    runtime.focus_widget(id);
    runtime.insert_text(" late");
    runtime.submit_text();
    collector.preedit_text("迟到", None);
    collector.commit_text("迟到");
    let late = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.));
    no_text_actions(&late, id);
    assert_eq!(
        inspect_text(&runtime, id, |text| text.text_content().to_owned()),
        "saved"
    );
    runtime.focus_next();
    runtime.update(SIZE);
    assert_eq!(runtime.scene().focused_widget(), Some(next));

    change_text(&mut runtime, id, |text| text.set_disabled(false));
    begin_edit(&mut runtime, id);
    runtime.insert_text(" accepted");
    runtime.submit_text();
    let accepted = runtime.update(SIZE);
    let submits = accepted
        .actions
        .iter()
        .filter(|action| action.source == id && action.kind == UiActionKind::Submitted)
        .collect::<Vec<_>>();
    assert_eq!(submits.len(), 1);
    assert_eq!(
        submits[0].value,
        UiActionValue::Text("saved accepted".into())
    );
    assert_eq!(
        inspect_text(&runtime, id, |text| text.text_content().to_owned()),
        "saved accepted"
    );
}

#[test]
fn typography_disabled_retires_a_captured_action_before_reenable_and_unmatched_release() {
    let (mut runtime, id, _) = typography_runtime();
    let point = runtime
        .scene()
        .with_widget(id, |text| {
            let bounds = text.bounds();
            Vec2::new(bounds.max.x - 10., (bounds.min.y + bounds.max.y) * 0.5)
        })
        .unwrap();
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    let pressed = runtime.update(SIZE);
    no_text_actions(&pressed, id);
    change_text(&mut runtime, id, |text| text.set_disabled(true));
    no_text_actions(&runtime.update(SIZE), id);
    change_text(&mut runtime, id, |text| text.set_disabled(false));
    runtime.update(SIZE);
    runtime.pointer_released();
    let released = runtime.update(SIZE);
    no_text_actions(&released, id);
    assert!(!inspect_text(&runtime, id, Typography::is_editing));
    runtime.pointer_pressed();
    runtime.pointer_released();
    let clicked = runtime.update(SIZE);
    assert_eq!(
        clicked
            .actions
            .iter()
            .filter(|action| action.source == id && action.kind == UiActionKind::Opened)
            .count(),
        1
    );
    assert!(inspect_text(&runtime, id, Typography::is_editing));
}

#[test]
fn typography_paste_lease_cannot_cross_disable_and_a_fresh_edit() {
    let (mut runtime, id, _) = typography_runtime();
    begin_edit(&mut runtime, id);
    let mut input = UiInputCollector::default();
    input.command(UiInputCommand::Paste);
    let mut requested = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    assert_eq!(requested.clipboard_requests.len(), 1);
    let request = requested.clipboard_requests.remove(0);
    change_text(&mut runtime, id, |text| text.set_disabled(true));
    no_text_actions(&runtime.update(SIZE), id);
    change_text(&mut runtime, id, |text| text.set_disabled(false));
    begin_edit(&mut runtime, id);
    runtime
        .scene_mut()
        .complete_clipboard(request.completion(Ok(Some("late paste".into()))));
    let late = runtime.update(SIZE);
    no_text_actions(&late, id);
    assert_eq!(late.clipboard_reports.len(), 1);
    assert!(matches!(
        late.clipboard_reports[0].status,
        ClipboardStatus::Rejected(_)
    ));
    assert_eq!(
        inspect_text(&runtime, id, |text| text
            .clipboard_snapshot()
            .unwrap()
            .selected_text),
        Some("saved".into())
    );
    runtime.insert_text(" fresh");
    runtime.submit_text();
    runtime.update(SIZE);
    assert_eq!(
        inspect_text(&runtime, id, |text| text.text_content().to_owned()),
        "saved fresh"
    );
}

#[test]
fn typography_tone_and_paint_decorations_preserve_scene_layout_and_pending_layout() {
    let text = Typography::text("display");
    let id = text.id();
    let mut runtime = UiRuntime::new(UiScene::new(text));
    let first = runtime.update(SIZE);
    let original = runtime.scene().with_widget(id, Widget::bounds).unwrap();
    change_text(&mut runtime, id, |text| {
        text.set_tone(TypographyTone::Success)
    });
    let colored = runtime.update(SIZE);
    assert_eq!(colored.timings.layout_passes, 0);
    assert_ne!(first.mesh.glyphs, colored.mesh.glyphs);
    assert_eq!(
        runtime.scene().with_widget(id, Widget::bounds).unwrap(),
        original
    );
    for decorations in [
        TypographyDecorations {
            underline: true,
            ..Default::default()
        },
        TypographyDecorations {
            delete: true,
            ..Default::default()
        },
        TypographyDecorations {
            mark: true,
            ..Default::default()
        },
    ] {
        change_text(&mut runtime, id, |text| text.set_decorations(decorations));
        let frame = runtime.update(SIZE);
        assert_eq!(frame.timings.layout_passes, 0);
        assert_eq!(
            runtime.scene().with_widget(id, Widget::bounds).unwrap(),
            original
        );
    }
    change_text(&mut runtime, id, |text| {
        text.set_text("genuinely longer content");
        text.set_tone(TypographyTone::Danger);
        assert_eq!(text.invalidation(), WidgetInvalidation::Layout);
    });
    assert!(runtime.update(SIZE).timings.layout_passes > 0);
}

#[test]
fn typography_metric_decorations_layout_and_complete_custom_style_ownership_survive() {
    let mut text = Typography::text("display");
    for decorations in [
        TypographyDecorations {
            code: true,
            ..Default::default()
        },
        TypographyDecorations {
            strong: true,
            ..Default::default()
        },
        TypographyDecorations {
            italic: true,
            ..Default::default()
        },
    ] {
        text.set_decorations(Default::default());
        text.mark_clean();
        text.set_decorations(decorations);
        assert_eq!(text.invalidation(), WidgetInvalidation::Layout);
    }
    // code/keyboard 使用相同的 padding 和字体请求，切换只改变绘制装饰。
    text.set_decorations(TypographyDecorations {
        code: true,
        ..Default::default()
    });
    text.mark_clean();
    text.set_decorations(TypographyDecorations {
        keyboard: true,
        ..Default::default()
    });
    assert_eq!(text.invalidation(), WidgetInvalidation::Paint);
    let color = Color32::from_rgb(11, 22, 33);
    text.style_mut().color = color;
    text.style_mut().font_size = 27.;
    let style = text.style().clone();
    text.mark_clean();
    text.set_tone(TypographyTone::Warning);
    text.apply_theme(&Theme::light());
    assert_eq!(text.style(), &style);
    assert_eq!(text.invalidation(), WidgetInvalidation::Clean);
    text.set_variant(TypographyVariant::Paragraph);
    assert_eq!(text.invalidation(), WidgetInvalidation::Layout);
}

#[test]
fn badge_color_and_processing_ring_update_mesh_without_changing_layout_allocation() {
    let badge = Badge::status(BadgeStatus::Success, "Status");
    let id = badge.id();
    let mut runtime = UiRuntime::new(UiScene::new(badge));
    let mut previous = runtime.update(SIZE);
    let original = runtime.scene().with_widget(id, Widget::bounds).unwrap();
    for status in [
        BadgeStatus::Error,
        BadgeStatus::Processing,
        BadgeStatus::Warning,
    ] {
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                let badge = widget.as_any_mut().downcast_mut::<Badge>().unwrap();
                let size = badge.preferred_size();
                badge.set_status(status, "Status");
                assert_eq!(badge.preferred_size(), size);
                assert_eq!(badge.invalidation(), WidgetInvalidation::Paint);
            })
            .unwrap();
        let changed = runtime.update(SIZE);
        assert_eq!(changed.timings.layout_passes, 0);
        assert_eq!(
            runtime.scene().with_widget(id, Widget::bounds).unwrap(),
            original
        );
        assert_ne!(previous.mesh.vertices, changed.mesh.vertices);
        previous = changed;
    }
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Badge>()
                .unwrap()
                .set_status(BadgeStatus::Warning, "longer status text");
        })
        .unwrap();
    assert!(runtime.update(SIZE).timings.layout_passes > 0);
    let mut badge = Badge::dot();
    badge.mark_clean();
    badge.set_status(BadgeStatus::Success, "");
    assert_eq!(badge.invalidation(), WidgetInvalidation::Layout);
    badge.mark_clean();
    badge.set_status(BadgeStatus::Success, "");
    assert_eq!(badge.invalidation(), WidgetInvalidation::Clean);
}
