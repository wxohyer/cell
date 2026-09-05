use eui::*;
use math::Vec2;
fn edit(editor: &mut TextInput, text_edit: TextEditState) {
    editor.update_interaction(EventState {
        focus: true,
        text_edit: Some(text_edit),
        ..Default::default()
    });
}
#[test]
fn layout_roundtrips_grapheme_boundaries_across_font_fallback_and_lines() {
    let mut font = FontAtlas::default();
    for text in [
        "abc 中e\u{301}👨‍👩‍👧‍👦 end",
        "first\n第二行\n\nlast",
        "trailing \n",
    ] {
        let layout = font.layout_text(text, 16.0, Vec2::ZERO, Some(130.0));
        assert!(!layout.geometry.lines.is_empty());
        for line in &layout.geometry.lines {
            assert!(
                line.boundaries.windows(2).all(|p| p[0].x <= p[1].x),
                "{line:?}"
            );
            for boundary in &line.boundaries {
                assert!(text.is_char_boundary(boundary.byte));
                let caret = layout.geometry.caret(boundary.byte);
                // A wrapping boundary has downstream affinity; both APIs agree.
                assert_eq!(
                    layout
                        .geometry
                        .hit_test(Vec2::new(caret.min.x, caret.min.y + 1.0)),
                    boundary.byte,
                    "text={text:?} byte={}",
                    boundary.byte
                );
            }
        }
    }
}
#[test]
fn grapheme_navigation_shift_selection_and_deletion_keep_clusters_intact() {
    let mut editor = TextInput::new();
    editor.set_text("Ae\u{301}👨‍👩‍👧‍👦中");
    edit(
        &mut editor,
        TextEditState {
            move_left: 1,
            extend_selection: true,
            ..Default::default()
        },
    );
    assert_eq!(&editor.text()[editor.selection_range().unwrap()], "中");
    edit(
        &mut editor,
        TextEditState {
            move_left: 1,
            extend_selection: true,
            ..Default::default()
        },
    );
    assert_eq!(&editor.text()[editor.selection_range().unwrap()], "👨‍👩‍👧‍👦中");
    edit(
        &mut editor,
        TextEditState {
            backspace: 1,
            ..Default::default()
        },
    );
    assert_eq!(editor.text(), "Ae\u{301}");
    edit(
        &mut editor,
        TextEditState {
            backspace: 1,
            ..Default::default()
        },
    );
    assert_eq!(editor.text(), "A");
    editor.set_text("e\u{301}b");
    editor.set_cursor(1);
    assert_eq!(editor.cursor(), 0);
    edit(
        &mut editor,
        TextEditState {
            delete: 1,
            ..Default::default()
        },
    );
    assert_eq!(editor.text(), "b");
}
#[test]
fn multiline_vertical_navigation_retains_column_and_readonly_selection() {
    let mut editor = TextInput::new();
    editor.set_multiline(true);
    editor.style_mut().min_size = Vec2::new(400.0, 180.0);
    editor.set_text("abcdef\nx\nabcdef");
    editor.layout(Vec2::ZERO, Vec2::new(400.0, 180.0));
    editor.set_cursor(5);
    editor.set_read_only(true);
    edit(
        &mut editor,
        TextEditState {
            move_down: 1,
            extend_selection: true,
            ..Default::default()
        },
    );
    assert_eq!(editor.cursor(), 8);
    edit(
        &mut editor,
        TextEditState {
            move_down: 1,
            extend_selection: true,
            ..Default::default()
        },
    );
    assert_eq!(editor.cursor(), 14);
    assert_eq!(editor.selection_range(), Some(5..14));
    edit(
        &mut editor,
        TextEditState {
            insert: Some("blocked".into()),
            backspace: 1,
            ..Default::default()
        },
    );
    assert_eq!(editor.text(), "abcdef\nx\nabcdef");
}
#[test]
fn shift_modifier_reaches_text_navigation_event_state() {
    let event = UiEvent {
        target: WidgetId::new_v4(),
        kind: UiEventKind::Key(UiKeyEvent {
            key: UiKey::ArrowLeft,
            repeat_count: 1,
            modifiers: input::UiModifiers {
                shift: true,
                ..Default::default()
            },
        }),
    };
    let interaction = EventState::from_event(&event, true, true).unwrap();
    assert!(interaction.text_edit.as_ref().unwrap().extend_selection);
    let mut editor = TextInput::new();
    editor.set_text("abc中");
    editor.update_interaction(interaction);
    assert_eq!(editor.selection_range(), Some(3..6));
}

#[test]
fn ime_cursor_uses_the_composition_selection_boundary_and_multiline_click_uses_y() {
    let mut editor = TextInput::new();
    editor.set_multiline(true);
    editor.style_mut().min_size = Vec2::new(500.0, 180.0);
    editor.set_text("first\nsecond");
    editor.layout(Vec2::ZERO, Vec2::new(500.0, 180.0));
    editor.set_cursor(6);
    edit(
        &mut editor,
        TextEditState {
            preedit: Some("中文".into()),
            preedit_cursor: Some((0, 0)),
            ..Default::default()
        },
    );
    let mut font = FontAtlas::default();
    editor.render(&mut Renderer::new(&mut font, None));
    let start = editor.caret_rect().unwrap();
    edit(
        &mut editor,
        TextEditState {
            preedit: Some("中文".into()),
            preedit_cursor: Some((3, 3)),
            ..Default::default()
        },
    );
    editor.render(&mut Renderer::new(&mut font, None));
    let middle = editor.caret_rect().unwrap();
    assert!(middle.min.x > start.min.x);
    assert_eq!(middle.min.y, start.min.y);
    assert_eq!(editor.text(), "first\nsecond");
    edit(
        &mut editor,
        TextEditState {
            preedit: Some(String::new()),
            ..Default::default()
        },
    );
    editor.render(&mut Renderer::new(&mut font, None));
    editor.update_interaction(EventState {
        focus: true,
        pointer: Some(PointerState {
            position: Vec2::new(start.min.x, start.min.y + 2.0),
            pressed: true,
            released: false,
        }),
        ..Default::default()
    });
    assert_eq!(editor.cursor(), 6);
}

#[test]
fn single_line_scroll_keeps_caret_visible_after_long_trailing_whitespace() {
    let mut editor = TextInput::new();
    editor.style_mut().min_size = Vec2::new(100.0, 32.0);
    editor.set_text(format!("a{}", " ".repeat(100)));
    editor.layout(Vec2::ZERO, Vec2::new(100.0, 32.0));
    edit(&mut editor, TextEditState::default());
    let mut font = FontAtlas::default();
    editor.render(&mut Renderer::new(&mut font, None));
    let caret = editor.caret_rect().unwrap();
    assert!(
        caret.max.x <= editor.bounds().max.x - editor.style().padding.x + 0.01,
        "{caret:?}"
    );
    let layout = font.layout_text(editor.text(), 14.0, Vec2::ZERO, None);
    assert!(layout.bounds.max.x >= layout.geometry.caret(editor.text().len()).max.x);
}
