use crate::widgets::widget::{BoundedSemanticsWidget, ClipboardWidget, WidgetExt, WidgetSurface};
use super::*;
fn edit(input: &mut TextInput, edit: TextEditState) -> WidgetUpdate {
    input.apply_event_state(
        EventState {
            focus: true,
            text_edit: Some(edit),
            ..Default::default()
        },
        0.0,
        MotionTheme::default(),
    )
}
#[test]
fn utf16_limit_is_shared_and_keeps_emoji_and_host_projection_intact() {
    let mut input = TextInput::new();
    input.set_max_length(Some(4));
    let out = edit(
        &mut input,
        TextEditState {
            insert: Some("A🔥中Z".into()),
            ..Default::default()
        },
    );
    assert_eq!(input.text(), "A🔥中");
    assert_eq!(input.count(), 4);
    assert_eq!(out.actions.len(), 1);
    input.set_text("host超限🔥");
    assert_eq!(input.text(), "host超限🔥");
    edit(
        &mut input,
        TextEditState {
            insert: Some("x".into()),
            ..Default::default()
        },
    );
    assert_eq!(input.text(), "host超限🔥");
    input.select_all();
    edit(
        &mut input,
        TextEditState {
            insert: Some("🔥中Z".into()),
            ..Default::default()
        },
    );
    assert_eq!(input.text(), "🔥中Z");
    let revision = input.clipboard_snapshot().unwrap().edit_revision;
    input.apply_clipboard_edit(&crate::ClipboardEdit {
        target: crate::ClipboardTarget {
            widget: input.id(),
            edit_revision: revision,
            focus_generation: 0,
        },
        operation: crate::ClipboardOperation::Paste,
        text: Some("x".into()),
    });
    assert_eq!(input.text(), "🔥中Z");
    input.set_count_mode(TextInputCountMode::Graphemes);
    input.set_count_max(Some(2));
    assert_eq!(input.count(), 3);
    assert!(input.count_exceeded());
}
#[test]
fn splice_recalculates_grapheme_cursor_and_selection_composition() {
    let mut input = TextInput::new();
    input.set_text("👩👧");
    input.set_cursor("👩".len());
    edit(
        &mut input,
        TextEditState {
            insert: Some("\u{200d}".into()),
            ..Default::default()
        },
    );
    assert_eq!(input.text(), "👩‍👧");
    assert_eq!(input.cursor(), input.text().len());
    edit(
        &mut input,
        TextEditState {
            backspace: 1,
            ..Default::default()
        },
    );
    assert_eq!(input.text(), "");
    input.set_text("one two");
    input.select_all();
    edit(
        &mut input,
        TextEditState {
            preedit: Some("新".into()),
            ..Default::default()
        },
    );
    assert_eq!(input.composition_range(), 0..7);
    let mut projection = input.text().to_owned();
    projection.replace_range(input.composition_range(), input.preedit());
    assert_eq!(projection, "新");
    let out = edit(
        &mut input,
        TextEditState {
            insert: Some("新".into()),
            submit: true,
            ..Default::default()
        },
    );
    assert_eq!(input.text(), "新");
    assert_eq!(
        out.actions
            .iter()
            .filter(|a| a.kind == UiActionKind::ValueChanged)
            .count(),
        1
    );
    assert!(
        !out.actions
            .iter()
            .any(|a| a.kind == UiActionKind::Submitted)
    );
}
#[test]
fn host_echo_preserves_live_edit_but_new_projection_retires_it() {
    let mut input = TextInput::new();
    input.set_text("value");
    input.select_all();
    edit(
        &mut input,
        TextEditState {
            preedit: Some("未确认".into()),
            ..Default::default()
        },
    );
    let selection = input.selection_range();
    let revision = input.edit.edit_revision;
    input.set_text("value");
    assert_eq!(input.selection_range(), selection);
    assert_eq!(input.preedit(), "未确认");
    assert_eq!(input.edit.edit_revision, revision);
    input.set_text("replacement");
    assert!(input.preedit().is_empty());
    assert!(input.selection_range().is_none());
    assert_ne!(input.edit.edit_revision, revision);
}
#[test]
fn noneditable_ime_and_single_line_newlines_share_admission() {
    let mut input = TextInput::new();
    input.set_text("host\r\nvalue");
    input.select_all();
    edit(
        &mut input,
        TextEditState {
            insert: Some("a\r\nb\u{2028}c\u{2029}".into()),
            ..Default::default()
        },
    );
    assert_eq!(input.text(), "abc");
    edit(
        &mut input,
        TextEditState {
            preedit: Some("未确认".into()),
            ..Default::default()
        },
    );
    input.set_read_only(true);
    assert!(input.preedit().is_empty());
    let out = edit(
        &mut input,
        TextEditState {
            preedit: Some("只读".into()),
            insert: Some("拒绝".into()),
            ..Default::default()
        },
    );
    assert!(input.preedit().is_empty());
    assert!(out.actions.is_empty());
    assert_eq!(input.text(), "abc");
    input.set_read_only(false);
    edit(
        &mut input,
        TextEditState {
            preedit: Some("旧".into()),
            ..Default::default()
        },
    );
    input.set_enabled(false);
    assert!(input.preedit().is_empty());
    assert!(input.ime_cursor_rect().is_none());
}
#[test]
fn clear_receipts_and_retirement_do_not_submit_or_leak_password() {
    let mut input = TextInput::new();
    input.set_password(true);
    input.set_password_reveal(true);
    input.set_allow_clear(true);
    input.set_text("secret🔥");
    input.select_all();
    let revision = input.edit.edit_revision;
    input.set_password_visible(true);
    assert_eq!(input.display_text(input.text()), input.text());
    assert!(input.semantics().value.is_none());
    assert!(input.clipboard_snapshot().unwrap().selected_text.is_none());
    assert!(!format!("{input:?}").contains("secret"));
    let target = crate::virtual_semantics_id(input.id(), "text-input-clear");
    let output = input
        .perform_semantics_action(target, &crate::SemanticsAction::Activate)
        .unwrap();
    assert_eq!(input.text(), "");
    assert_eq!(
        output.actions.iter().map(|a| a.kind).collect::<Vec<_>>(),
        vec![UiActionKind::ValueChanged, UiActionKind::Cleared]
    );
    assert!(input.edit.edit_revision > revision);
    assert!(output.actions.iter().all(|a| a.sensitive));
    assert!(
        input
            .perform_semantics_action(target, &crate::SemanticsAction::Activate)
            .is_none()
    );
}
#[test]
fn presets_change_dimensions_but_keep_explicit_ownership_and_declarative_final_layout() {
    let mut input = TextInput::with_style(TextInputStyle {
        min_size: Vec2::new(123.0, 99.0),
        ..Default::default()
    });
    input.set_size(TextInputSize::Small);
    assert_eq!(input.style().min_size, Vec2::new(123.0, 24.0));
    assert_eq!(input.style().font_size, 14.0);
    input.mark_clean();
    let mut style = TextInputStyle::from_theme_with(
        &Theme::default(),
        TextInputSize::Large,
        TextInputVariant::Filled,
    );
    style.min_size = Vec2::new(123.0, 24.0);
    style.font_size = 14.0;
    style.padding = input.style().padding;
    style.corner_radii = input.style().corner_radii;
    input.set_declarative_style_with(style, TextInputSize::Large, TextInputVariant::Filled);
    assert_eq!(input.invalidation(), WidgetInvalidation::Paint);
    assert_eq!(input.size(), TextInputSize::Large);
}
#[test]
fn retained_reveal_tab_and_reverse_tab_are_real_focus_and_do_not_submit_on_activation() {
    let mut input = TextInput::new();
    input.set_password(true);
    input.set_password_reveal(true);
    input.set_text("secret");
    let owner = input.id();
    let reveal = input.reveal_button.as_ref().unwrap().id();
    let next = crate::Button::new("next");
    let next_id = next.id();
    let mut root = crate::VBox::new();
    root.push(input);
    root.push(next);
    let mut runtime = crate::UiRuntime::new(crate::UiScene::new(root));
    let size = Vec2::new(360.0, 160.0);
    runtime.focus_widget(owner);
    runtime.update(size);
    assert_eq!(runtime.scene().focused_widget(), Some(owner));
    runtime.focus_next();
    runtime.update(size);
    assert_eq!(runtime.scene().focused_widget(), Some(reveal));
    runtime.perform_semantics_action(crate::SemanticsActionRequest {
        target: reveal,
        action: crate::SemanticsAction::Activate,
    });
    let frame = runtime.update(size);
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.source == owner && action.kind == UiActionKind::Submitted)
    );
    assert!(
        runtime
            .scene()
            .root()
            .as_any()
            .downcast_ref::<crate::VBox>()
            .is_some()
    );
    runtime.focus_next();
    runtime.update(size);
    assert_eq!(runtime.scene().focused_widget(), Some(next_id));
    runtime.focus_previous();
    runtime.update(size);
    assert_eq!(runtime.scene().focused_widget(), Some(reveal));
    runtime.focus_previous();
    runtime.update(size);
    assert_eq!(runtime.scene().focused_widget(), Some(owner));
}
#[test]
fn cloned_inputs_do_not_share_password_presentation_state() {
    let mut first = TextInput::new();
    first.set_password(true);
    first.set_password_reveal(true);
    first.set_text("secret");
    let mut second = first.clone();
    second.set_password_visible(true);
    assert!(!first.is_password_visible());
    assert!(second.is_password_visible());
    reveal::RevealButton::toggle(&first.model.password_visible);
    assert!(first.is_password_visible());
    second.set_password_visible(false);
    assert!(first.is_password_visible());
}
#[test]
fn decoration_changes_keep_widget_selection_composition_and_viewport_coherent() {
    let mut input = TextInput::new();
    input.set_text("long author value");
    input.select_all();
    edit(
        &mut input,
        TextEditState {
            preedit: Some("中文".into()),
            ..Default::default()
        },
    );
    let id = input.id();
    let selection = input.selection_range();
    input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(120.0, 32.0)));
    let before = input.content_rect();
    input.set_prefix("前缀");
    input.set_suffix("suffix");
    input.set_allow_clear(true);
    input.set_show_count(true);
    assert_eq!(input.id(), id);
    assert_eq!(input.selection_range(), selection);
    assert_eq!(input.preedit(), "中文");
    let after = input.content_rect();
    assert!(after.min.x >= before.min.x);
    assert!(after.max.x <= before.max.x);
    assert!(after.width() >= 0.0);
    input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 16.0)));
    assert!(input.content_rect().width() >= 0.0);
}
#[test]
fn large_paste_uses_cluster_prefix_and_preserves_the_unselected_host_suffix() {
    let mut input = TextInput::new();
    input.set_text("head tail");
    input.set_cursor("head ".len());
    input.set_max_length(Some(1024));
    let paste = "👩‍💻".repeat(20_000);
    let output = edit(
        &mut input,
        TextEditState {
            insert: Some(paste),
            ..Default::default()
        },
    );
    // 保留 9 个 UTF-16 单元；每个完整 Emoji 字素簇占 5 个单元。
    let expected = format!("head {}tail", "👩‍💻".repeat((1024 - 9) / 5));
    assert_eq!(input.text(), expected);
    assert_eq!(input.text().encode_utf16().count(), 1024);
    assert_eq!(
        output
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::ValueChanged)
            .count(),
        1
    );
    assert!(input.text().is_char_boundary(input.cursor()));
    assert_eq!(
        clamp_grapheme_index(input.text(), input.cursor()),
        input.cursor()
    );
}

#[test]
fn disabled_reveal_accepts_host_projection_but_rejects_button_activation() {
    let mut input = TextInput::new();
    input.set_password(true);
    input.set_password_reveal(true);
    input.set_enabled(false);
    input.set_password_visible(true);
    assert!(input.is_password_visible());
    let id = input.reveal_button.as_ref().unwrap().id();
    let mut scene = crate::UiScene::new(input);
    let frame = scene.update_with_semantics_action(
        Vec2::new(240.0, 40.0),
        crate::UiInput::default(),
        crate::SemanticsActionRequest {
            target: id,
            action: crate::SemanticsAction::Activate,
        },
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<TextInput>()
            .unwrap()
            .is_password_visible()
    );
    assert!(frame.actions.is_empty());
}

#[test]
fn reveal_button_is_lazy_and_hiding_keeps_identity_but_retires_pressed_state() {
    let mut input = TextInput::new();
    assert!(input.reveal_button.is_none());
    assert_eq!(input.bounded_semantics_child_count(), Some(0));
    input.set_password_reveal(true);
    assert!(input.reveal_button.is_none());
    input.set_password(true);
    let id = input.reveal_button.as_ref().unwrap().id();
    assert_eq!(input.bounded_semantics_child_count(), Some(1));
    input.set_password_reveal(false);
    assert_eq!(input.reveal_button.as_ref().unwrap().id(), id);
    assert!(!input.reveal_button.as_ref().unwrap().is_enabled());
    assert!(input.bounded_semantics_child(0).is_none());
    let mut all = Vec::new();
    input.visit_all_children(&mut |child| all.push(child.id()));
    assert_eq!(all, vec![id]);
    input.set_password_reveal(true);
    assert_eq!(input.reveal_button.as_ref().unwrap().id(), id);
    assert!(input.reveal_button.as_ref().unwrap().is_enabled());
}
#[test]
fn clipboard_cut_revalidates_joined_grapheme_cursor_and_multiline_layout() {
    let mut input = TextInput::new();
    input.set_multiline(true);
    input.set_text("🇦x🇧");
    input.edit.selection_anchor = Some("🇦".len());
    input.edit.cursor = "🇦x".len();
    input.mark_clean();
    let snapshot = input.clipboard_snapshot().unwrap();
    let output = input
        .apply_clipboard_edit(&crate::ClipboardEdit {
            target: crate::ClipboardTarget {
                widget: input.id(),
                edit_revision: snapshot.edit_revision,
                focus_generation: 0,
            },
            operation: crate::ClipboardOperation::Cut,
            text: None,
        })
        .unwrap();
    assert_eq!(input.text(), "🇦🇧");
    assert_eq!(
        clamp_grapheme_index(input.text(), input.cursor()),
        input.cursor()
    );
    assert_eq!(input.invalidation(), WidgetInvalidation::Layout);
    assert_eq!(output.actions.len(), 1);
}

#[test]
fn host_retirement_cancels_clear_press_before_replacing_the_projection() {
    for silent in [false, true] {
        let mut input = TextInput::new();
        input.set_allow_clear(true);
        input.set_text("old");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(220.0, 32.0)));
        let pointer = crate::PointerState {
            position: Vec2::new(200.0, 16.0),
            pressed: true,
            released: false,
        };
        input.apply_event_state(
            EventState {
                focus: true,
                pointer: Some(pointer),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        assert_eq!(
            input.gesture.pressed_decoration(),
            Some(DecorationAction::Clear)
        );
        if silent {
            input.set_text_silent("new host");
        } else {
            input.set_text("new host");
        }
        let output = input.apply_event_state(
            EventState {
                focus: true,
                pointer: Some(crate::PointerState {
                    pressed: false,
                    released: true,
                    ..pointer
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        assert_eq!(input.text(), "new host");
        assert!(output.actions.is_empty());
    }
}

#[test]
fn length_truncation_uses_final_splice_graphemes_with_regional_indicator_parity() {
    let mut input = TextInput::new();
    input.set_text("🇦");
    input.set_max_length(Some(4));
    edit(
        &mut input,
        TextEditState {
            insert: Some("🇧🇨".into()),
            ..Default::default()
        },
    );
    assert_eq!(input.text(), "🇦🇧");
    assert_eq!(input.cursor(), input.text().len());
    input.set_text("👩");
    input.set_max_length(Some(4));
    edit(
        &mut input,
        TextEditState {
            insert: Some("\u{200d}👧".into()),
            ..Default::default()
        },
    );
    assert_eq!(input.text(), "👩");
}

#[test]
fn repeated_deletion_revalidates_the_cursor_after_each_neighbor_merge() {
    let mut input = TextInput::new();
    input.set_text("🇦x🇧");
    input.set_cursor("🇦x".len());
    edit(
        &mut input,
        TextEditState {
            backspace: 2,
            ..Default::default()
        },
    );
    assert_eq!(input.text(), "🇦🇧");
    assert_eq!(input.cursor(), 0);
    input.set_text("🇦x🇧");
    input.set_cursor("🇦".len());
    edit(
        &mut input,
        TextEditState {
            delete: 2,
            ..Default::default()
        },
    );
    assert_eq!(input.text(), "");
    assert_eq!(input.cursor(), 0);
}

#[test]
fn readonly_round_trip_retires_the_original_clear_press() {
    let mut input = TextInput::new();
    input.set_allow_clear(true);
    input.set_text("keep");
    input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(220.0, 32.0)));
    let pointer = crate::PointerState {
        position: Vec2::new(200.0, 16.0),
        pressed: true,
        released: false,
    };
    input.apply_event_state(
        EventState {
            focus: true,
            pointer: Some(pointer),
            ..Default::default()
        },
        0.0,
        MotionTheme::default(),
    );
    assert_eq!(
        input.gesture.pressed_decoration(),
        Some(DecorationAction::Clear)
    );
    input.set_read_only(true);
    input.set_read_only(false);
    let output = input.apply_event_state(
        EventState {
            focus: true,
            pointer: Some(crate::PointerState {
                pressed: false,
                released: true,
                ..pointer
            }),
            ..Default::default()
        },
        0.0,
        MotionTheme::default(),
    );
    assert_eq!(input.text(), "keep");
    assert!(output.actions.is_empty());
}
