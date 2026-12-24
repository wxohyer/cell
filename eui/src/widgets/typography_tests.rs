use super::*;
use crate::font::FontAtlas;
use crate::widgets::widget::{ClipboardWidget, WidgetExt, WidgetSurface};
use crate::widgets::{
    PointerButton, PointerEvent, PointerState, UiEventKind, UiImeEvent, UiInput, UiKeyEvent,
    UiScene, UiTextEvent,
};
use input::UiModifiers;

#[test]
fn slot_inline_typography_moves_actions_to_the_assigned_edge() {
    let mut text = Typography::text("Copy me");
    text.set_copyable(Some(TypographyCopyable::default()));
    let preferred = text.preferred_size();
    let origin = Vec2::new(10.0, 20.0);
    text.layout(origin, Vec2::new(400.0, 120.0));
    assert_eq!(
        text.bounds(),
        Rect::from_min_max(origin, origin + preferred)
    );
    let old_action = text.action_bounds[0].1;

    let slot = Rect::from_min_max(origin, origin + Vec2::new(400.0, 120.0));
    text.arrange_in_slot(slot);
    assert_eq!(text.bounds(), slot);
    let action = text.action_bounds[0].1;
    assert!(action.min.x > old_action.min.x);
    assert_eq!(action.max.x, slot.max.x - text.effective_padding().x - 4.0);
    assert_eq!(
        text.content_bounds.min.x,
        origin.x + text.effective_padding().x
    );
    assert_eq!(text.preferred_size(), preferred);
    assert_eq!(text.layout_support(), crate::layout::LayoutSupport::Slot);
}

#[test]
fn slot_paragraph_measurement_and_arrangement_use_the_same_wrapping_width() {
    let mut text = Typography::paragraph(
        "The paragraph must measure its automatic height using its final assigned width.",
    );
    let measure = |width| {
        text.measure_with(crate::layout::MeasureInput {
            constraints: LayoutConstraints::new(
                Vec2::new(width, 0.0),
                Vec2::new(width, f32::INFINITY),
            ),
            known_outer_size: [Some(width), None],
        })
    };
    let narrow = measure(120.0);
    let wide = measure(600.0);
    assert!(narrow.y > wide.y);
    let slot = Rect::from_min_max(Vec2::new(10.0, 15.0), Vec2::new(10.0, 15.0) + narrow);
    text.arrange_in_slot(slot);
    assert_eq!(text.bounds(), slot);
    assert_eq!(text.content_bounds.width(), narrow.x);
    assert!((text.content_bounds.height() - narrow.y).abs() < 0.001);
}

fn pointer_event(id: WidgetId, kind: PointerEventKind, position: Vec2) -> UiEvent {
    UiEvent {
        kind: UiEventKind::Pointer(PointerEvent {
            kind,
            button: PointerButton::Primary,
            position,
            pressed: kind == PointerEventKind::Down,
            modifiers: Default::default(),
        }),
        target: id,
    }
}

#[test]
fn title_levels_follow_antd_tokens() {
    let title = Typography::title(2, "Ant Design");
    assert_eq!(title.style().font_size, 30.0);
    assert!((title.style().line_height - 1.266_666_7).abs() < 1.0e-5);
    assert_eq!(title.variant(), TypographyVariant::Title(2));
}

#[test]
fn paragraph_wraps_to_available_width_and_decorations_render() {
    let mut paragraph = Typography::paragraph(
        "Typography provides a consistent hierarchy for long-form interface copy.",
    );
    paragraph.set_decorations(TypographyDecorations {
        mark: true,
        underline: true,
        ..TypographyDecorations::default()
    });
    let loose = paragraph.preferred_size();
    paragraph.layout(Vec2::ZERO, Vec2::new(180.0, 400.0));
    assert!(paragraph.bounds().width() <= 180.0);
    assert!(paragraph.bounds().height() > loose.y);

    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    paragraph.render(&mut renderer);
    let mesh = renderer.into_mesh();
    assert!(!mesh.vertices.is_empty());
    assert!(!mesh.glyphs.is_empty());
}

#[test]
fn semantic_tones_and_theme_switch_are_managed() {
    let mut text = Typography::text("Warning");
    text.set_tone(TypographyTone::Warning);
    assert_eq!(text.style().color, Theme::dark().palette.warning);
    text.apply_theme(&Theme::light());
    assert_eq!(text.style().color, Theme::light().palette.warning);
}

#[test]
fn copy_action_writes_clipboard_and_emits_completed() {
    let mut text = Typography::text("copy source");
    text.set_copyable(Some(TypographyCopyable::default()));
    text.layout(Vec2::ZERO, Vec2::new(240.0, 80.0));
    let bounds = text
        .action_bounds
        .iter()
        .find(|(action, _)| *action == TypographyAction::Copy)
        .unwrap()
        .1;
    let position = (bounds.min + bounds.max) * 0.5;
    let path = [text.id()];

    let mut down = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
    text.handle_event(
        &mut down,
        &pointer_event(text.id(), PointerEventKind::Down, position),
    );
    assert_eq!(text.pressed_action, Some(TypographyAction::Copy));
    assert_eq!(text.invalidation(), WidgetInvalidation::Paint);
    let mut up = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
    text.handle_event(
        &mut up,
        &pointer_event(text.id(), PointerEventKind::Up, position),
    );
    let (_, output) = up.finish();

    assert_eq!(output.clipboard_text.as_deref(), Some("copy source"));
    assert!(
        !output
            .actions
            .iter()
            .any(|action| action.kind == UiActionKind::Completed)
    );
    assert_eq!(text.copy_feedback_remaining, 0.0);
    let confirmed = text.clipboard_copy_completed("copy source");
    assert!(
        confirmed
            .actions
            .iter()
            .any(|action| action.kind == UiActionKind::Completed)
    );
    assert_eq!(text.copy_feedback_remaining, COPY_FEEDBACK_SECONDS);
    assert!(text.needs_frame());

    text.mark_clean();
    let mut frame_ctx = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
    text.handle_event(
        &mut frame_ctx,
        &UiEvent {
            kind: UiEventKind::Frame {
                delta_seconds: COPY_FEEDBACK_SECONDS,
            },
            target: text.id(),
        },
    );
    assert_eq!(text.copy_feedback_remaining, 0.0);
    assert!(!text.needs_frame());
    assert_eq!(text.invalidation(), WidgetInvalidation::Paint);
}

#[test]
fn scene_routes_copy_action_and_returns_clipboard_text() {
    let mut text = Typography::text("scene copy");
    text.set_copyable(Some(TypographyCopyable::default()));
    let mut scene = UiScene::new(text);
    let size = Vec2::new(240.0, 80.0);
    scene.update(size, UiInput::default());
    let position = {
        let text = scene.root().as_any().downcast_ref::<Typography>().unwrap();
        let bounds = text
            .action_bounds
            .iter()
            .find(|(action, _)| *action == TypographyAction::Copy)
            .unwrap()
            .1;
        (bounds.min + bounds.max) * 0.5
    };
    scene.update(
        size,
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
    let released = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );

    assert_eq!(released.clipboard_text.as_deref(), Some("scene copy"));
}

#[test]
fn editable_text_commits_on_enter_and_cancels_on_escape() {
    let mut text = Typography::text("before");
    text.set_editable(Some(TypographyEditable {
        max_length: Some(16),
    }));
    text.set_editing(true);
    let path = [text.id()];

    let insert = UiEvent {
        kind: UiEventKind::Text(UiTextEvent {
            text: " after".into(),
        }),
        target: text.id(),
    };
    let mut ctx = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
    text.handle_event(&mut ctx, &insert);
    let enter = UiEvent {
        kind: UiEventKind::Key(UiKeyEvent {
            key: UiKey::Enter,
            repeat_count: 1,
            modifiers: UiModifiers::default(),
        }),
        target: text.id(),
    };
    let mut ctx = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
    text.handle_event(&mut ctx, &enter);
    let (_, output) = ctx.finish();
    assert_eq!(text.text_content(), "before after");
    assert!(!text.is_editing());
    assert!(
        output
            .actions
            .iter()
            .any(|action| action.kind == UiActionKind::Submitted)
    );

    text.set_editing(true);
    text.edit_buffer.push_str(" changed");
    let escape = UiEvent {
        kind: UiEventKind::Key(UiKeyEvent {
            key: UiKey::Escape,
            repeat_count: 1,
            modifiers: UiModifiers::default(),
        }),
        target: text.id(),
    };
    let mut ctx = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
    text.handle_event(&mut ctx, &escape);
    assert_eq!(text.text_content(), "before after");
    assert!(!text.is_editing());
}

#[test]
fn editable_exposes_caret_and_commits_chinese_ime_text() {
    let mut text = Typography::text("输入");
    text.set_editable(Some(TypographyEditable::default()));
    text.set_editing(true);
    text.layout(Vec2::ZERO, Vec2::new(240.0, 48.0));
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    text.render(&mut renderer);
    assert!(text.ime_cursor_rect().is_some());

    let path = [text.id()];
    let ime = UiEvent {
        kind: UiEventKind::Ime(UiImeEvent {
            preedit: "中文".into(),
            cursor: Some((0, 2)),
        }),
        target: text.id(),
    };
    let mut ctx = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
    text.handle_event(&mut ctx, &ime);
    assert_eq!(text.preedit, "中文");

    let committed = UiEvent {
        kind: UiEventKind::Text(UiTextEvent {
            text: "中文".into(),
        }),
        target: text.id(),
    };
    let mut ctx = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
    text.handle_event(&mut ctx, &committed);
    assert_eq!(text.edit_buffer, "输入中文");
    assert!(text.preedit.is_empty());
}

#[test]
fn scene_publishes_typography_ime_candidate_position() {
    let mut text = Typography::text("中文输入");
    text.set_editable(Some(TypographyEditable::default()));
    text.set_editing(true);
    let id = text.id();
    let mut scene = UiScene::new(text);
    scene.request_focus(id);
    let frame = scene.update(Vec2::new(240.0, 60.0), UiInput::default());

    assert_eq!(scene.focused_widget(), Some(id));
    assert!(frame.ime_position.is_some());
}

#[test]
fn scene_click_focuses_editor_and_routes_chinese_composition() {
    let mut text = Typography::text("输入");
    text.set_editable(Some(TypographyEditable::default()));
    text.set_editing(true);
    let id = text.id();
    let mut scene = UiScene::new(text);
    let size = Vec2::new(240.0, 60.0);
    scene.update(size, UiInput::default());
    let position = {
        let text = scene.root().as_any().downcast_ref::<Typography>().unwrap();
        text.content_bounds.min + Vec2::new(4.0, 8.0)
    };
    scene.update(
        size,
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
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    assert_eq!(scene.focused_widget(), Some(id));

    let preedit = scene.update(
        size,
        UiInput {
            text_edit: Some(crate::widgets::TextEditState {
                preedit: Some("中".into()),
                preedit_cursor: Some((0, 1)),
                ..Default::default()
            }),
            ..UiInput::default()
        },
    );
    assert!(preedit.ime_position.is_some());
    assert_eq!(
        scene
            .root()
            .as_any()
            .downcast_ref::<Typography>()
            .unwrap()
            .preedit,
        "中"
    );

    scene.update(
        size,
        UiInput {
            text_edit: Some(crate::widgets::TextEditState {
                insert: Some("中".into()),
                ..Default::default()
            }),
            ..UiInput::default()
        },
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<Typography>()
            .unwrap()
            .edit_buffer
            .contains('中')
    );
}

#[test]
fn multiline_ellipsis_expands_and_collapses_without_losing_text() {
    let mut paragraph = Typography::paragraph(
        "A retained paragraph with enough content to span several rows in a narrow viewport. \
         Expansion must reveal the original text and collapse back to the configured row count.",
    );
    paragraph.set_ellipsis(Some(TypographyEllipsis {
        rows: 2,
        expandable: true,
        collapsible: true,
        suffix: " [doc]".into(),
        ..TypographyEllipsis::default()
    }));
    paragraph.layout(Vec2::ZERO, Vec2::new(180.0, 500.0));
    let collapsed_height = paragraph.bounds().height();
    assert!(paragraph.is_ellipsized());
    assert!(paragraph.display_text.contains('…'));
    assert!(paragraph.display_text.ends_with("[doc]"));

    paragraph.set_expanded(true);
    paragraph.layout(Vec2::ZERO, Vec2::new(180.0, 500.0));
    assert!(!paragraph.is_ellipsized());
    assert!(paragraph.bounds().height() > collapsed_height);
    assert_eq!(paragraph.display_text, paragraph.text_content());
}

#[test]
fn inline_edit_and_copyable_context_menu_cut_copy_paste_in_runtime() {
    let mut text = Typography::text("inline note");
    text.set_editable(Some(TypographyEditable::default()));
    text.set_copyable(Some(TypographyCopyable::default()));
    let id = text.id();
    let mut runtime = crate::UiRuntime::new(UiScene::new(text));
    let size = Vec2::new(360.0, 200.0);
    runtime.update(size);

    let content_center = |runtime: &crate::UiRuntime| {
        runtime
            .scene()
            .with_widget(id, |w| {
                let t = w.as_any().downcast_ref::<Typography>().unwrap();
                (t.content_bounds.min + t.content_bounds.max) * 0.5
            })
            .unwrap()
    };
    let menu_item_center = |runtime: &crate::UiRuntime, key: &str| {
        runtime
            .scene()
            .with_widget(id, |w| {
                let t = w.as_any().downcast_ref::<Typography>().unwrap();
                let menu = t.context_menu().expect("context menu created");
                assert!(menu.is_visible());
                let idx = menu
                    .items()
                    .iter()
                    .position(|item| item.key.as_deref() == Some(key))
                    .expect("menu item exists");
                let rect = menu.item_bounds(idx).expect("menu item bounds");
                (rect.min + rect.max) * 0.5
            })
            .unwrap()
    };

    // 1. 非编辑态 copyable 右键 -> 仅展示“复制”并触发复制
    let mut collector = input::UiInputCollector::default();
    let center = content_center(&runtime);
    collector.pointer_moved(center);
    collector.secondary_pressed();
    collector.secondary_released();
    runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.016));
    runtime.scene().with_widget(id, |w| {
        let t = w.as_any().downcast_ref::<Typography>().unwrap();
        let menu = t.context_menu().unwrap();
        assert_eq!(menu.items().len(), 1);
        assert_eq!(menu.items()[0].key.as_deref(), Some("copy"));
    });
    let copy_pos = menu_item_center(&runtime, "copy");
    collector.pointer_moved(copy_pos);
    collector.primary_pressed();
    collector.primary_released();
    let frame = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.016));
    assert_eq!(frame.clipboard_text.as_deref(), Some("inline note"));

    // 2. 进入行内编辑 -> 右键剪切 -> 平台确认清空 -> 右键粘贴
    runtime.scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<Typography>()
            .unwrap()
            .set_editing(true);
    });
    runtime.focus_widget(id);
    runtime.update(size);

    let center = content_center(&runtime);
    collector.pointer_moved(center);
    collector.secondary_pressed();
    collector.secondary_released();
    runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.016));
    let cut_pos = menu_item_center(&runtime, "cut");
    collector.pointer_moved(cut_pos);
    collector.primary_pressed();
    collector.primary_released();
    let frame = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.016));
    assert_eq!(frame.clipboard_requests.len(), 1);
    assert_eq!(
        frame.clipboard_requests[0].operation,
        crate::ClipboardOperation::Cut
    );
    assert_eq!(
        frame.clipboard_requests[0].text.as_deref(),
        Some("inline note")
    );
    runtime
        .scene_mut()
        .complete_clipboard(frame.clipboard_requests[0].completion(Ok(None)));
    runtime.update(size);
    runtime.scene().with_widget(id, |w| {
        let t = w.as_any().downcast_ref::<Typography>().unwrap();
        assert_eq!(t.edit_buffer, "");
    });

    let center = content_center(&runtime);
    collector.pointer_moved(center);
    collector.secondary_pressed();
    collector.secondary_released();
    runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.016));
    let paste_pos = menu_item_center(&runtime, "paste");
    collector.pointer_moved(paste_pos);
    collector.primary_pressed();
    collector.primary_released();
    let frame = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.016));
    assert_eq!(frame.clipboard_requests.len(), 1);
    assert_eq!(
        frame.clipboard_requests[0].operation,
        crate::ClipboardOperation::Paste
    );
    runtime
        .scene_mut()
        .complete_clipboard(frame.clipboard_requests[0].completion(Ok(Some("pasted note".into()))));
    runtime.update(size);
    runtime.scene().with_widget(id, |w| {
        let t = w.as_any().downcast_ref::<Typography>().unwrap();
        assert_eq!(t.edit_buffer, "pasted note");
    });
}

#[test]
fn ellipsis_truncation_keeps_grapheme_clusters_intact() {
    use unicode_segmentation::UnicodeSegmentation;
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
    let combining = "e\u{301}";
    let flag = "\u{1F1E8}\u{1F1F3}";
    let mut text = String::new();
    for _ in 0..12 {
        text.push_str(family);
        text.push(' ');
        text.push_str(combining);
        text.push_str(flag);
        text.push_str(" ab ");
    }
    let boundaries: Vec<usize> = text
        .grapheme_indices(true)
        .map(|(index, _)| index)
        .chain([text.len()])
        .collect();
    let mut paragraph = Typography::paragraph(text.clone());
    paragraph.set_ellipsis(Some(TypographyEllipsis {
        rows: 2,
        ..TypographyEllipsis::default()
    }));
    let mut checked = 0;
    for width in [60.0_f32, 90.0, 130.0, 200.0] {
        paragraph.layout(Vec2::ZERO, Vec2::new(width, 500.0));
        if !paragraph.is_ellipsized() {
            continue;
        }
        let display = paragraph.display_text.clone();
        let prefix = display
            .strip_suffix('…')
            .unwrap_or_else(|| panic!("ellipsis marker missing in {display:?}"));
        assert!(
            boundaries
                .iter()
                .any(|&boundary| text[..boundary].trim_end() == prefix),
            "truncation split a grapheme cluster: {prefix:?}"
        );
        checked += 1;
    }
    assert!(checked > 0, "at least one width should ellipsize");
}

#[test]
fn cursor_from_pointer_matches_linear_scan_for_varied_text() {
    for content in [
        "",
        "abc",
        "Hello, world! Wide WWW iii",
        "中文字符 mixed テスト",
        "a\u{301}b\u{301}c ffi",
        "\u{1F468}\u{200D}\u{1F469}xyz",
    ] {
        let mut text = Typography::text(content);
        text.set_editable(Some(TypographyEditable::default()));
        text.set_editing(true);
        text.layout(Vec2::new(5.0, 7.0), Vec2::new(600.0, 80.0));
        let left = text.content_bounds.min.x;
        let right = text.content_bounds.max.x;
        let mut x = left - 12.0;
        while x <= right + 12.0 {
            let position = Vec2::new(x, text.content_bounds.min.y + 2.0);
            let target_x = (position.x - left).max(0.0);
            let mut best = 0usize;
            let mut best_distance = target_x;
            for (index, _) in text
                .edit_buffer
                .char_indices()
                .chain([(text.edit_buffer.len(), '\0')])
            {
                let width = text.measure_text(&text.edit_buffer[..index], None).x;
                let distance = (width - target_x).abs();
                if distance <= best_distance {
                    best = index;
                    best_distance = distance;
                }
                if width > target_x && distance > best_distance {
                    break;
                }
            }
            assert_eq!(
                text.cursor_from_pointer(position),
                best,
                "content {content:?} at x={x}"
            );
            x += 0.75;
        }
    }
}

#[test]
fn measure_then_layout_reuses_cached_layout_and_tracks_changes() {
    let mut paragraph = Typography::paragraph(
        "Cached measurement should produce exactly the same layout as a fresh computation.",
    );
    let constraints = LayoutConstraints::loose(Vec2::new(140.0, 400.0));
    let measured = paragraph.measure(constraints);
    assert!(paragraph.measured_layout.borrow().is_some());
    let origin = Vec2::new(12.0, 34.0);
    paragraph.layout(origin, constraints.max);
    let cached_bounds = paragraph.bounds();
    let cached_content = paragraph.content_bounds;
    let cached_display = paragraph.display_text.clone();
    assert!(
        (cached_bounds.size() - measured).length() < 1e-4,
        "cached bounds {:?} diverged from measured {:?} beyond float rounding",
        cached_bounds.size(),
        measured
    );

    let mut fresh = paragraph_clone_for_test(&paragraph);
    let layout = fresh.compute_layout_with_width(origin, constraints.max, false);
    fresh.apply_layout(Rect::from_min_max(origin, origin + layout.size), layout);
    assert_eq!(fresh.bounds(), cached_bounds);
    assert_eq!(fresh.content_bounds, cached_content);
    assert_eq!(fresh.display_text, cached_display);

    paragraph.set_text("Short");
    paragraph.layout(origin, constraints.max);
    assert_eq!(paragraph.display_text, "Short");
}

fn paragraph_clone_for_test(source: &Typography) -> Typography {
    let mut copy = Typography::paragraph(source.text.clone());
    copy.variant = source.variant;
    copy.ellipsis = source.ellipsis.clone();
    copy.style = source.style.clone();
    copy.theme = source.theme.clone();
    copy
}
