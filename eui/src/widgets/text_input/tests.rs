use crate::widgets::widget::{BoundedSemanticsWidget, ClipboardWidget, WidgetExt, WidgetSurface};
use super::*;
use crate::{
    font::FontAtlas,
    widgets::{EventState, PointerState, TextEditState},
};

#[test]
fn optional_blur_submission_skips_uncommitted_ime_text() {
    let mut input = TextInput::new();
    input.set_text("cell");
    input.apply_event_state(
        EventState {
            focus: true,
            ..Default::default()
        },
        0.,
        MotionTheme::default(),
    );
    let output = input.apply_event_state(EventState::default(), 0., MotionTheme::default());
    assert!(
        !output
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::Submitted)
    );

    input.set_submit_on_blur(true);
    input.apply_event_state(
        EventState {
            focus: true,
            ..Default::default()
        },
        0.,
        MotionTheme::default(),
    );
    input.edit.preedit = "未确认".into();
    let output = input.apply_event_state(EventState::default(), 0., MotionTheme::default());
    assert!(
        !output
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::Submitted)
    );

    input.apply_event_state(
        EventState {
            focus: true,
            ..Default::default()
        },
        0.,
        MotionTheme::default(),
    );
    let output = input.apply_event_state(EventState::default(), 0., MotionTheme::default());
    assert!(output.actions.iter().any(|a| {
        a.kind == UiActionKind::Submitted && a.value == UiActionValue::Text("cell".into())
    }));
}

#[test]
fn slot_input_expands_its_field_and_repositions_text_without_changing_legacy_size() {
    let mut input = TextInput::new();
    input.set_text("hello");
    input.set_error("An error");
    let preferred = input.preferred_size();
    input.layout(Vec2::ZERO, Vec2::new(480.0, 180.0));
    assert_eq!(input.bounds().size(), preferred);
    assert_eq!(input.geometry.field_bounds.height(), input.style.min_size.y);
    let (_, old_text_origin) = input.geometry();

    let slot = Rect::from_min_max(Vec2::new(30.0, 40.0), Vec2::new(510.0, 220.0));
    input.arrange_in_slot(slot);
    assert_eq!(input.bounds(), slot);
    assert_eq!(input.geometry.field_bounds.min, slot.min);
    assert_eq!(input.geometry.field_bounds.max.x, slot.max.x);
    assert!((input.geometry.field_bounds.height() - (slot.height() - input.error_height())).abs() < 0.001);
    let (_, text_origin) = input.geometry();
    assert_eq!(text_origin.x, slot.min.x + input.style.padding.x);
    assert!(text_origin.y > old_text_origin.y + slot.min.y);
    assert_eq!(input.preferred_size(), preferred);
    assert_eq!(input.layout_support(), crate::layout::LayoutSupport::Slot);
}

#[test]
fn compact_error_slot_preserves_the_editable_field() {
    let mut input = TextInput::new();
    input.set_error("Expected one or four numbers");
    let slot = Rect::from_min_max(Vec2::ZERO, Vec2::new(180., 24.));
    input.arrange_in_slot(slot);
    assert_eq!(input.geometry.field_bounds, slot);
    assert_eq!(
        input.semantics().description.as_deref(),
        Some("Expected one or four numbers")
    );
}

#[test]
fn slot_multiline_measure_uses_known_width_for_auto_height() {
    let mut input = TextInput::new();
    input.set_multiline(true);
    input.set_text("A long editable paragraph wraps to several lines when its slot is narrow.");
    let measure = |width| {
        input.measure_with(crate::layout::MeasureInput {
            constraints: crate::LayoutConstraints::new(
                Vec2::new(width, 0.0),
                Vec2::new(width, f32::INFINITY),
            ),
            known_outer_size: [Some(width), None],
        })
    };
    let narrow = measure(100.0);
    let wide = measure(600.0);
    assert_eq!(narrow.x, 100.0);
    assert!(narrow.y > wide.y);
    assert_eq!(input.preferred_size().y, input.style.min_size.y);
    let slot = Rect::from_min_max(Vec2::ZERO, narrow);
    input.arrange_in_slot(slot);
    assert_eq!(input.geometry.field_bounds, slot);
}

#[test]
fn paste_filters_before_replacing_selection_or_recording_undo() {
    for (multiline, pasted, expected) in [
        (false, "\r\n", "abc"),
        (false, "\u{2028}\u{2029}", "abc"),
        (false, "x\r\ny", "xy"),
        (true, "\n", "\n"),
    ] {
        let mut input = TextInput::new();
        input.set_multiline(multiline);
        input.set_text("abc");
        input.select_all();
        let target = crate::ClipboardTarget {
            widget: input.id(),
            edit_revision: input.edit.edit_revision,
            focus_generation: 0,
        };
        let update = input
            .apply_clipboard_edit(&crate::ClipboardEdit {
                target,
                operation: crate::ClipboardOperation::Paste,
                text: Some(pasted.into()),
            })
            .unwrap();
        assert_eq!(input.text(), expected);
        let changed = expected != "abc";
        assert_eq!(input.can_undo(), changed);
        assert_eq!(update.actions.len(), usize::from(changed));
        if !changed {
            assert_eq!(input.selection_range(), Some(0..3));
            assert_eq!(input.edit.edit_revision, target.edit_revision);
        }
    }
}

#[test]
fn filtered_insert_is_not_a_delete_but_explicit_empty_value_clears() {
    let mut input = TextInput::new();
    input.set_text("abc");
    input.select_all();
    let event = input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            insert: Some("\n".into()),
            ..Default::default()
        }),
        ..Default::default()
    });
    assert!(!event.changed);
    assert_eq!(input.text(), "abc");
    assert_eq!(input.selection_range(), Some(0..3));
    assert!(!input.can_undo());
    input
        .perform_semantics_action(input.id(), &crate::SemanticsAction::SetValue(String::new()))
        .unwrap();
    assert_eq!(input.text(), "");
    assert!(input.can_undo());
}

#[test]
fn selected_text_is_replaced_by_insert() {
    let mut input = TextInput::new();
    input.set_text("中文 abc");
    input.select_all();

    let event = input.update_interaction(EventState {
        focus: true,
        focus_visible: true,
        text_edit: Some(TextEditState {
            insert: Some("新内容".into()),
            ..Default::default()
        }),
        ..Default::default()
    });

    assert!(event.changed);
    assert_eq!(input.text(), "新内容");
    assert!(input.selection_range().is_none());
}

#[test]
fn copy_cut_and_ime_preedit_keep_clipboard_and_committed_text_separate() {
    let mut input = TextInput::new();
    input.set_text("hello");

    let copied = input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            select_all: true,
            copy: true,
            preedit: Some("拼音".into()),
            ..TextEditState::default()
        }),
        ..EventState::default()
    });
    assert_eq!(copied.clipboard_text.as_deref(), Some("hello"));
    assert_eq!(input.text(), "hello");
    assert_eq!(input.preedit(), "拼音");

    let cut = input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            cut: true,
            ..TextEditState::default()
        }),
        ..EventState::default()
    });
    assert_eq!(cut.clipboard_text.as_deref(), Some("hello"));
    assert!(!cut.changed);
    assert_eq!(input.text(), "hello");
    assert_eq!(
        cut.clipboard_intents[0].operation,
        crate::ClipboardOperation::Cut
    );
    let edit = crate::ClipboardEdit {
        target: crate::ClipboardTarget {
            widget: input.id(),
            edit_revision: input.edit.edit_revision,
            focus_generation: 0,
        },
        operation: crate::ClipboardOperation::Cut,
        text: None,
    };
    assert!(input.apply_clipboard_edit(&edit).is_some());
    assert_eq!(input.text(), "");
}

fn render_caret(input: &TextInput) -> Rect {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    input.render(&mut renderer);
    input
        .caret_rect()
        .expect("focused input should draw a caret")
}

#[test]
fn trailing_space_advances_caret_by_its_layout_width() {
    let mut input = TextInput::new();
    input.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));
    input.update_interaction(EventState {
        focus: true,
        focus_visible: true,
        ..Default::default()
    });

    input.set_text("Cell");
    let before = render_caret(&input);
    input.set_text("Cell ");
    let after = render_caret(&input);

    assert!(after.min.x > before.min.x);
}

#[test]
fn caret_uses_stable_line_height_instead_of_glyph_bitmap_height() {
    let mut input = TextInput::new();
    input.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));
    input.update_interaction(EventState {
        focus: true,
        focus_visible: true,
        ..Default::default()
    });

    input.set_text("A");
    let uppercase = render_caret(&input);
    input.set_text("g");
    let descender = render_caret(&input);
    input.set_text("中");
    let cjk = render_caret(&input);

    let expected = input.style().font_size * 1.15;
    assert!((uppercase.height() - expected).abs() < 0.01);
    assert!((descender.height() - expected).abs() < 0.01);
    assert!((cjk.height() - expected).abs() < 0.01);
}

#[test]
fn pointer_drag_creates_a_selection() {
    let mut input = TextInput::new();
    input.set_text("abcdef");
    input.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));

    input.update_interaction(EventState {
        pointer: Some(PointerState {
            position: Vec2::new(9.0, 16.0),
            pressed: true,
            released: false,
        }),
        ..Default::default()
    });
    input.update_interaction(EventState {
        pointer: Some(PointerState {
            position: Vec2::new(180.0, 16.0),
            pressed: true,
            released: false,
        }),
        focus: true,
        focus_visible: true,
        ..Default::default()
    });

    assert_eq!(input.selection_range(), Some(0..6));
}

#[test]
fn read_only_and_disabled_inputs_reject_edits() {
    let mut input = TextInput::new();
    input.set_text("stable");
    input.set_read_only(true);
    let event = input.update_interaction(EventState {
        focus: true,
        focus_visible: true,
        text_edit: Some(TextEditState {
            insert: Some(" changed".into()),
            ..Default::default()
        }),
        ..Default::default()
    });
    assert!(!event.changed);
    assert_eq!(input.text(), "stable");

    input.set_enabled(false);
    assert!(!input.is_focusable());
    assert!(!input.is_focused());
}

#[test]
fn text_input_theme_motion_and_error_layout_are_distinct() {
    let mut input = TextInput::new();
    assert_eq!(input.style().background, Theme::dark().palette.field);
    input.layout(Vec2::ZERO, Vec2::new(300.0, 100.0));
    input.mark_clean();

    input.update_interaction(EventState {
        focus: true,
        focus_visible: true,
        ..Default::default()
    });
    input.advance_motion(0.06, MotionTheme::default());
    assert!(input.motion.focus() > 0.0);
    assert!(input.needs_frame());
    assert_eq!(input.invalidation(), WidgetInvalidation::Paint);

    input.set_error("请输入名称");
    assert_eq!(input.invalidation(), WidgetInvalidation::Layout);
    assert!(input.preferred_size().y > input.style().min_size.y);
    input.layout(Vec2::ZERO, Vec2::new(300.0, 100.0));

    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    input.render(&mut renderer);
    let mesh = renderer.into_mesh();
    assert!(
        mesh.vertices
            .iter()
            .any(|vertex| vertex.color.a() == 0 || vertex.mode < 0.0)
    );
}

#[test]
fn managed_text_input_follows_runtime_theme() {
    let mut managed = TextInput::new();
    managed.apply_theme(&Theme::light());
    assert_eq!(managed.style().background, Theme::light().palette.field);

    let custom = TextInputStyle {
        background: Color32::from_rgb(1, 2, 3),
        ..TextInputStyle::default()
    };
    let mut explicit = TextInput::with_style(custom);
    explicit.apply_theme(&Theme::light());
    assert_eq!(explicit.style().background, custom.background);
}

#[test]
fn themed_customization_survives_variants_until_explicit_style_takes_over() {
    let mut input = TextInput::new();
    input.set_text("未提交草稿");
    input.set_theme_style(|theme, style| {
        style.background = theme.palette.surface;
        style.min_size.y = 27.;
    });
    input.apply_theme(&Theme::light());
    input.set_variant(TextInputVariant::Filled);
    input.set_size(TextInputSize::Small);
    assert_eq!(input.style().background, Theme::light().palette.surface);
    assert_eq!(input.style().min_size.y, 27.);
    input.apply_theme(&Theme::dark());
    assert_eq!(input.style().background, Theme::dark().palette.surface);
    let own_color = Color32::from_rgb(1, 2, 3);
    input.style_mut().background = own_color;
    input.apply_theme(&Theme::light());
    assert_eq!(input.style().background, own_color);
    assert_eq!(input.text(), "未提交草稿");
}

#[cfg(test)]
mod password_tests {
    use crate::widgets::widget::{BoundedSemanticsWidget, ClipboardWidget, WidgetSurface};
    use super::super::*;
    use crate::FontAtlas;

    #[test]
    fn password_unicode_editing_masks_geometry_and_protects_observers() {
        let mut input = TextInput::new();
        input.set_password(true);
        let secret = "W中e\u{301}👩‍💻";
        input.set_text(secret);
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(80., 36.)));
        assert_eq!(input.display_text(input.text()), "••••");
        for (index, (source, _)) in secret.grapheme_indices(true).enumerate() {
            assert_eq!(input.display_byte(secret, source), index * 3);
            assert_eq!(input.source_byte(secret, index * 3), source);
        }
        input.select_all();
        let snapshot = input.clipboard_snapshot().unwrap();
        assert!(snapshot.selected_text.is_none());
        assert!(!snapshot.can_cut);
        assert!(snapshot.can_paste);
        let semantics = input.semantics();
        assert!(semantics.sensitive);
        assert!(semantics.value.is_none() && semantics.text_selection.is_none());
        assert!(!format!("{input:?}").contains(secret));
        let output = input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    copy: true,
                    cut: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        assert!(output.clipboard_intents.is_empty());
        assert_eq!(input.text(), secret);
        let mut atlas = FontAtlas::default();
        let mut renderer = Renderer::new(&mut atlas, None);
        input.render(&mut renderer);
        let cache = input.geometry.editing_geometry.borrow();
        assert_eq!(cache.as_ref().unwrap().text, "••••");
        assert!(input.geometry.text_scroll.get().x >= 0.);
        assert!(input.caret_rect().is_some());
        drop(cache);
        input.set_cursor(secret.len());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                backspace: 1,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(input.text(), "W中e\u{301}");
    }

    #[test]
    fn password_ime_is_masked_and_trusted_actions_are_sensitive() {
        let mut input = TextInput::new();
        input.set_password(true);
        input.set_text("密");
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                preedit: Some("拼音".into()),
                preedit_cursor: Some((0, 6)),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(input.text(), "密");
        assert!(!format!("{input:?}").contains("拼音"));
        let output = input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    insert: Some("碼".into()),
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        assert_eq!(input.text(), "密碼");
        // 确认当前组合输入不能同时提交表单。
        assert_eq!(output.actions.len(), 1);
        assert_eq!(output.actions[0].kind, UiActionKind::ValueChanged);
        for action in &output.actions {
            assert!(action.sensitive);
            assert_eq!(action.value, UiActionValue::Text("密碼".into()));
            assert!(!format!("{action:?}").contains("密碼"));
        }
        let submitted = input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        assert_eq!(submitted.actions.len(), 1);
        assert_eq!(submitted.actions[0].kind, UiActionKind::Submitted);
        assert!(submitted.actions[0].sensitive);
        assert!(!format!("{:?}", submitted.actions[0]).contains("密碼"));
    }

    #[test]
    fn password_hit_testing_uses_masks_instead_of_secret_glyph_widths() {
        let mut narrow = TextInput::new();
        let mut wide = TextInput::new();
        for input in [&mut narrow, &mut wide] {
            input.set_password(true);
            input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(80., 36.)));
        }
        narrow.set_text("iii");
        wide.set_text("WWW");
        let (left, _) = narrow.geometry();
        let (right, _) = wide.geometry();
        for index in 0..=3 {
            assert_eq!(left.caret(index * 3), right.caret(index * 3));
        }
    }
    #[test]
    fn password_paste_preserves_unicode_and_stale_or_cut_edits_are_rejected() {
        let mut input = TextInput::new();
        input.set_password(true);
        input.set_text("old");
        input.select_all();
        let target = crate::ClipboardTarget {
            widget: input.id(),
            edit_revision: input.edit.edit_revision,
            focus_generation: 0,
        };
        let edit = crate::ClipboardEdit {
            target,
            operation: crate::ClipboardOperation::Paste,
            text: Some("密👩‍💻".into()),
        };
        let update = input.apply_clipboard_edit(&edit).unwrap();
        assert_eq!(input.text(), "密👩‍💻");
        assert!(update.actions.iter().all(|action| action.sensitive));
        assert!(input.apply_clipboard_edit(&edit).is_none());
        input.select_all();
        let cut = crate::ClipboardEdit {
            target: crate::ClipboardTarget {
                widget: input.id(),
                edit_revision: input.edit.edit_revision,
                focus_generation: 0,
            },
            operation: crate::ClipboardOperation::Cut,
            text: None,
        };
        assert!(input.apply_clipboard_edit(&cut).is_none());
        assert_eq!(input.text(), "密👩‍💻");
    }
}

#[cfg(test)]
mod host_edit_tests {
    use crate::widgets::widget::ClipboardWidget;
    use super::super::*;
    fn focused(input: &mut TextInput, edit: Option<TextEditState>) -> WidgetUpdate {
        input.apply_event_state(
            EventState {
                focus: true,
                text_edit: edit,
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        )
    }
    #[test]
    fn locking_edits_retires_ime_and_clipboard_but_only_disable_clears_selection() {
        for disable in [false, true] {
            let mut input = TextInput::new();
            input.set_text("abc");
            focused(
                &mut input,
                Some(TextEditState {
                    preedit: Some("拼音".into()),
                    preedit_cursor: Some((0, 6)),
                    select_all: true,
                    ..Default::default()
                }),
            );
            assert!(input.has_pending_composition());
            let pending = crate::ClipboardEdit {
                target: crate::ClipboardTarget {
                    widget: input.id(),
                    edit_revision: input.clipboard_snapshot().unwrap().edit_revision,
                    focus_generation: 0,
                },
                operation: crate::ClipboardOperation::Paste,
                text: Some("late".into()),
            };
            if disable {
                input.set_enabled(false);
            } else {
                input.set_read_only(true);
            }
            assert!(!input.has_pending_composition());
            assert_eq!(input.edit.preedit_cursor, None);
            assert_eq!(input.selection_range(), (!disable).then_some(0..3));
            assert!(!input.clipboard_snapshot().unwrap().can_paste);
            input.set_enabled(true);
            input.set_read_only(false);
            assert!(input.apply_clipboard_edit(&pending).is_none());
            assert_eq!(input.text(), "abc");
        }
    }

    #[test]
    fn silent_write_clears_same_value_composition_and_retires_selection_clipboard_without_actions()
    {
        for text in ["old", "新值"] {
            let mut input = TextInput::new();
            input.set_text("old");
            focused(
                &mut input,
                Some(TextEditState {
                    preedit: Some("拼音".into()),
                    preedit_cursor: Some((0, 6)),
                    select_all: true,
                    ..Default::default()
                }),
            );
            assert!(input.has_pending_composition());
            input.gesture = GestureState::SelectingText;
            let lease = input.clipboard_snapshot().unwrap().edit_revision;
            input.set_text_silent(text);
            assert_eq!(input.text(), text);
            assert!(input.preedit().is_empty());
            assert!(!input.has_pending_composition());
            assert_eq!(input.edit.preedit_cursor, None);
            assert_eq!(input.selection_range(), None);
            assert!(!input.gesture.is_selecting());
            assert!(input.is_focused());
            assert!(input.clipboard_snapshot().unwrap().edit_revision != lease);
            let old = crate::ClipboardEdit {
                target: crate::ClipboardTarget {
                    widget: input.id(),
                    edit_revision: lease,
                    focus_generation: 0,
                },
                operation: crate::ClipboardOperation::Paste,
                text: Some("late".into()),
            };
            assert!(input.apply_clipboard_edit(&old).is_none());
            assert!(focused(&mut input, None).actions.is_empty());
            assert_eq!(input.text(), text);
        }
    }
    #[test]
    fn programmatic_blur_suppression_is_once_and_real_user_confirmation_is_preserved() {
        let mut input = TextInput::new();
        input.set_submit_on_blur(true);
        input.set_text("author");
        focused(&mut input, None);
        input.retire_edit_session(true);
        assert!(
            input
                .apply_event_state(EventState::default(), 0., MotionTheme::default())
                .actions
                .is_empty()
        );
        assert!(input.model.submit_on_blur);
        focused(&mut input, None);
        let blur = input.apply_event_state(EventState::default(), 0., MotionTheme::default());
        assert_eq!(
            blur.actions
                .iter()
                .filter(|a| a.kind == UiActionKind::Submitted)
                .count(),
            1
        );
        focused(&mut input, None);
        input.retire_edit_session(true);
        let edit = focused(
            &mut input,
            Some(TextEditState {
                insert: Some("文字".into()),
                submit: true,
                ..Default::default()
            }),
        );
        assert_eq!(
            edit.actions
                .iter()
                .filter(|a| a.kind == UiActionKind::ValueChanged)
                .count(),
            1
        );
        assert_eq!(
            edit.actions
                .iter()
                .filter(|a| a.kind == UiActionKind::Submitted)
                .count(),
            1
        );
        let blur = input.apply_event_state(EventState::default(), 0., MotionTheme::default());
        assert!(
            blur.actions
                .iter()
                .any(|a| a.kind == UiActionKind::Submitted)
        );
    }
}

#[cfg(test)]
mod measurement_context_tests {
    use crate::widgets::widget::{ClipboardWidget, WidgetSurface};
    use super::super::*;
    use crate::font::{FontAtlas, FontManager, TextBoundary};
    use crate::widgets::widget::with_font_measurement_context;

    #[test]
    fn editing_geometry_is_pixel_free_and_requalified_before_paint() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = TextInput::new();
        input.set_text("office e\u{301} 中文");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 36.)));
        with_font_measurement_context(&atlas, || {
            let version = atlas.borrow().texture_version();
            let rasterizations = atlas.borrow().glyph_rasterizations();
            let (geometry, _) = input.geometry();
            assert!(!geometry.lines.is_empty());
            assert_eq!(atlas.borrow().texture_version(), version);
            assert_eq!(atlas.borrow().glyph_rasterizations(), rasterizations);

            // 使误用旧缓存可被观察到，不依赖此字体的小数度量在 2x 下是否变化。
            let old_stamp = input.geometry.editing_geometry.borrow().as_ref().unwrap().stamp;
            {
                let mut cache = input.geometry.editing_geometry.borrow_mut();
                let cache = cache.as_mut().unwrap();
                let mut poisoned = (*cache.geometry).clone();
                poisoned.lines[0].boundaries = vec![TextBoundary {
                    byte: input.text().len(),
                    x: 0.,
                }];
                cache.geometry = Arc::new(poisoned);
            }
            atlas.borrow_mut().set_scale_factor(2.);
            assert_eq!(input.cursor_from_pointer(Vec2::new(-10000., 0.)), 0);
            let new_stamp = input.geometry.editing_geometry.borrow().as_ref().unwrap().stamp;
            assert_ne!(old_stamp, new_stamp);
            assert_eq!(atlas.borrow().glyph_rasterizations(), rasterizations);

            let old_stamp = new_stamp;
            // 取得公开 manager 可变入口即使字体目录失效，
            // 即使调用方最终没有修改注册内容也是如此。
            let _ = atlas.borrow_mut().font_manager_mut();
            with_font_measurement_context(&atlas, || {
                input.geometry();
                assert_ne!(
                    input.geometry.editing_geometry.borrow().as_ref().unwrap().stamp,
                    old_stamp
                );
                assert_eq!(atlas.borrow().glyph_rasterizations(), rasterizations);
            });
        });
    }

    #[test]
    fn ime_caret_from_previous_font_metrics_is_ineligible_before_repaint() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = TextInput::new();
        input.set_text("office 中文");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 36.)));
        input.update_interaction(EventState {
            focus: true,
            ..Default::default()
        });
        with_font_measurement_context(&atlas, || {
            {
                let mut font = atlas.borrow_mut();
                let mut renderer = Renderer::new(&mut font, None);
                input.render(&mut renderer);
            }
            assert!(input.ime_cursor_rect().is_some());
            atlas.borrow_mut().set_scale_factor(1.5);
            assert_eq!(input.ime_cursor_rect(), None);
        });
    }

    #[test]
    fn transient_source_geometry_is_not_cached_and_recovers_with_the_same_stamp() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = TextInput::new();
        input.set_text("office e\u{301} 中文");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 36.)));
        with_font_measurement_context(&atlas, || {
            let primary = crate::widgets::widget::editing_text_layout_with_request(
                input.text(),
                input.style.font_size,
                None,
                &crate::FontRequest::default().with_weight(input.style.font_weight),
            )
            .unwrap();
            let stamp = primary.stamp;
            let rasterizations = atlas.borrow().glyph_rasterizations();
            let version = atlas.borrow().texture_version();
            input.cache_geometry(&primary, input.text_origin(&primary));
            assert!(input.geometry.editing_geometry.borrow().is_some());

            // 只向派生结果注入临时诊断；服务仍保留正常结果，
            // 模拟来源恢复而文本、目录身份与度量戳均不变。
            let mut degraded = (*primary).clone();
            degraded
                .source_diagnostics
                .push(crate::font::MeasuredSourceDiagnostic {
                    font: crate::font::FontId::default(),
                    source: uuid::Uuid::nil(),
                    error: crate::font::FontLoadError::Invalid(
                        "injected transient source access failure",
                    ),
                });
            let mut poisoned = (*degraded.geometry).clone();
            poisoned.lines[0].boundaries = vec![TextBoundary {
                byte: input.text().len(),
                x: 0.,
            }];
            degraded.geometry = Arc::new(poisoned);
            assert!(!degraded.is_reusable());
            input.cache_geometry(&degraded, input.text_origin(&degraded));
            assert!(input.geometry.editing_geometry.borrow().is_none());

            assert_eq!(input.cursor_from_pointer(Vec2::new(-10000., 0.)), 0);
            let cache = input.geometry.editing_geometry.borrow();
            let recovered = cache.as_ref().unwrap();
            assert_eq!(recovered.stamp, stamp);
            assert!(Arc::ptr_eq(&recovered.geometry, &primary.geometry));
            assert_eq!(atlas.borrow().glyph_rasterizations(), rasterizations);
            assert_eq!(atlas.borrow().texture_version(), version);
        });
    }

    #[test]
    fn painted_fallback_hit_geometry_survives_source_recovery_until_repaint() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = TextInput::new();
        input.set_text("office");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 36.)));
        with_font_measurement_context(&atlas, || {
            let primary = crate::widgets::widget::editing_text_layout_with_request(
                input.text(),
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            let mut fallback = (*primary).clone();
            fallback
                .source_diagnostics
                .push(crate::font::MeasuredSourceDiagnostic {
                    font: crate::font::FontId::default(),
                    source: uuid::Uuid::nil(),
                    error: crate::font::FontLoadError::Invalid("injected transient source"),
                });
            let mut wide = (*fallback.geometry).clone();
            for boundary in wide.lines.iter_mut().flat_map(|line| &mut line.boundaries) {
                boundary.x *= 3.;
            }
            fallback.geometry = Arc::new(wide);
            let point = (0..1000)
                .map(|x| Vec2::new(x as f32 * 0.25, 1.))
                .find(|p| primary.geometry.hit_test(*p) != fallback.geometry.hit_test(*p))
                .unwrap();
            input.cache_geometry(&fallback, Vec2::ZERO);
            assert!(input.geometry.editing_geometry.borrow().is_none());
            // 只注入已完成的 CPU 候选快照；同一度量戳下服务已恢复正常，
            // 输入仍须遵循该显示快照。
            input.cache_painted_geometry(&fallback, Vec2::ZERO, input.text());
            assert_eq!(
                input.cursor_from_pointer(point),
                fallback.geometry.hit_test(point)
            );
            assert_eq!(
                crate::widgets::widget::font_measurement_stamp(),
                primary.stamp
            );
            input.cache_painted_geometry(&primary, Vec2::ZERO, input.text());
            assert_eq!(
                input.cursor_from_pointer(point),
                primary.geometry.hit_test(point)
            );
        });
    }

    #[test]
    fn painted_composition_hit_bytes_project_to_committed_graphemes_and_password_masks() {
        for password in [false, true] {
            let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
            let mut input = TextInput::new();
            input.set_text("A中B");
            input.set_password(password);
            input.set_cursor(1);
            input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(300., 36.)));
            input.update_interaction(EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    preedit: Some("拼音".into()),
                    preedit_cursor: Some((0, 6)),
                    ..Default::default()
                }),
                ..Default::default()
            });
            with_font_measurement_context(&atlas, || {
                {
                    let mut font = atlas.borrow_mut();
                    let mut renderer = Renderer::new(&mut font, None);
                    input.render(&mut renderer);
                }
                let composed = "A拼音中B";
                let display = input.display_text(composed);
                let measured = crate::widgets::widget::editing_text_layout_with_request(
                    &display,
                    input.style.font_size,
                    None,
                    &crate::FontRequest::default(),
                )
                .unwrap();
                let origin = input
                    .geometry
                    .painted_geometry
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .editing
                    .origin;
                // 在组合文本内部、组合文本之后、下一个源 CJK 字素之后及源末尾，
                // 均保留源文本字节。
                for (composed_byte, expected) in [(4, 1), (7, 1), (10, 4), (11, 5)] {
                    let caret = measured
                        .geometry
                        .caret(input.display_byte(composed, composed_byte));
                    let point = origin + Vec2::new(caret.min.x, caret.min.y + caret.height() * 0.5);
                    assert_eq!(input.cursor_from_pointer(point), expected);
                }
                assert_eq!(input.text(), "A中B");
                assert_eq!(input.preedit(), "拼音");
                if password {
                    let cache = input.geometry.painted_geometry.borrow();
                    let cache = cache.as_ref().unwrap();
                    assert_eq!(cache.editing.text, "•••");
                    // 上面已命中测试真实组合掩码几何；此缓存只保留源文本，
                    // 用于判定该次绘制是否匹配。
                    assert!(cache.editing.masked);
                    assert_eq!(cache.source_preedit, "拼音");
                }
            });
        }
    }

    #[test]
    fn failed_text_paint_retires_the_previous_cpu_hit_candidate() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = TextInput::new();
        input.set_text("AB");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 36.)));
        with_font_measurement_context(&atlas, || {
            let measured = crate::widgets::widget::editing_text_layout_with_request(
                input.text(),
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            input.cache_painted_geometry(&measured, Vec2::ZERO, input.text());
            assert!(input.geometry.painted_geometry.borrow().is_some());
            atlas
                .borrow_mut()
                .set_limits(crate::font::FontAtlasLimits {
                    max_glyphs: 1,
                    ..Default::default()
                })
                .unwrap();
            {
                let mut font = atlas.borrow_mut();
                let mut renderer = Renderer::new(&mut font, None);
                input.render(&mut renderer);
            }
            assert!(atlas.borrow().last_error().is_some());
            assert!(input.geometry.painted_geometry.borrow().is_none());
            assert!(input.caret_rect().is_none());
        });
    }

    #[test]
    fn widget_capture_restores_held_text_editing_projections() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = TextInput::new();
        input.set_text("office");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 36.)));
        with_font_measurement_context(&atlas, || {
            let measured = crate::widgets::widget::editing_text_layout_with_request(
                input.text(),
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            let held_origin = Vec2::new(77., 4.);
            let held_scroll = Vec2::new(9., 3.);
            let held_caret = Rect::from_min_max(Vec2::new(17., 4.), Vec2::new(18., 24.));
            input.cache_painted_geometry(&measured, held_origin, input.text());
            input.geometry.editing_geometry.borrow_mut().take();
            input.geometry.text_scroll.set(held_scroll);
            input.geometry.caret_rect.set(Some(held_caret));
            input.geometry.caret_stamp.set(Some(measured.stamp));
            {
                let mut font = atlas.borrow_mut();
                let mut capture = Renderer::new_with_widget_capture(&mut font, None);
                input.render(&mut capture);
            }
            let snapshot = input.geometry.painted_geometry.borrow();
            let snapshot = snapshot.as_ref().unwrap();
            assert!(Arc::ptr_eq(&snapshot.editing.geometry, &measured.geometry));
            assert_eq!(snapshot.editing.origin, held_origin);
            assert!(input.geometry.editing_geometry.borrow().is_none());
            assert_eq!(input.geometry.text_scroll.get(), held_scroll);
            assert_eq!(input.caret_rect(), Some(held_caret));
            assert_eq!(input.geometry.caret_stamp.get(), Some(measured.stamp));
        });
    }
}

#[cfg(test)]
mod clipboard_and_context_menu_tests {
    use super::super::*;
    use crate::{ClipboardOperation, UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputCommand};

    fn scene_size() -> Vec2 {
        Vec2::new(480.0, 320.0)
    }

    fn right_click(collector: &mut UiInputCollector, pos: Vec2) {
        collector.pointer_moved(pos);
        collector.secondary_pressed();
        collector.secondary_released();
    }

    fn left_click(collector: &mut UiInputCollector, pos: Vec2) {
        collector.pointer_moved(pos);
        collector.primary_pressed();
        collector.primary_released();
    }

    fn menu_item_center(runtime: &UiRuntime, input_id: WidgetId, key: &str) -> Vec2 {
        runtime
            .scene()
            .with_widget(input_id, |w| {
                let input = w.as_any().downcast_ref::<TextInput>().unwrap();
                let menu = input.context_menu().expect("context menu created");
                assert!(menu.is_visible(), "context menu should be visible");
                let idx = menu
                    .items()
                    .iter()
                    .position(|item| item.key.as_deref() == Some(key))
                    .expect("menu item exists");
                let rect = menu.item_bounds(idx).expect("menu item bounds");
                (rect.min + rect.max) * 0.5
            })
            .expect("input widget exists")
    }

    #[test]
    fn right_click_opens_context_menu_with_accurate_item_states_and_preserves_selection() {
        let mut input = TextInput::new();
        input.set_text("hello world");
        let id = input.id();
        let mut runtime = UiRuntime::new(UiScene::new(input));
        runtime.update(scene_size());

        // 无选区右键：剪切/复制禁用，粘贴/全选启用
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));

        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<TextInput>().unwrap();
            let menu = input.context_menu().expect("context menu opened");
            assert!(menu.is_visible());
            let enabled_of = |key: &str| {
                menu.items()
                    .iter()
                    .find(|i| i.key.as_deref() == Some(key))
                    .unwrap()
                    .enabled
            };
            assert!(!enabled_of("cut"));
            assert!(!enabled_of("copy"));
            assert!(enabled_of("paste"));
            assert!(enabled_of("select_all"));
        });

        // 选中文本后右键：保留选区，且剪切/复制均启用
        runtime.scene_mut().with_widget_mut(id, |w| {
            w.as_any_mut()
                .downcast_mut::<TextInput>()
                .unwrap()
                .select_all();
        });
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));

        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<TextInput>().unwrap();
            assert_eq!(input.selection_range(), Some(0..11));
            let menu = input.context_menu().unwrap();
            assert!(menu.is_visible());
            let enabled_of = |key: &str| {
                menu.items()
                    .iter()
                    .find(|i| i.key.as_deref() == Some(key))
                    .unwrap()
                    .enabled
            };
            assert!(enabled_of("cut"));
            assert!(enabled_of("copy"));
            assert!(enabled_of("paste"));
            assert!(enabled_of("select_all"));
            assert!(enabled_of("delete"));
            assert!(!enabled_of("undo"));
            assert!(!enabled_of("redo"));
        });

        // 只读模式：禁止剪切和粘贴，保留复制与全选
        runtime.scene_mut().with_widget_mut(id, |w| {
            let input = w.as_any_mut().downcast_mut::<TextInput>().unwrap();
            input.set_read_only(true);
            input.select_all();
        });
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));

        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<TextInput>().unwrap();
            let menu = input.context_menu().unwrap();
            let enabled_of = |key: &str| {
                menu.items()
                    .iter()
                    .find(|i| i.key.as_deref() == Some(key))
                    .unwrap()
                    .enabled
            };
            assert!(!enabled_of("cut"));
            assert!(enabled_of("copy"));
            assert!(!enabled_of("paste"));
            assert!(!enabled_of("delete"));
            assert!(!enabled_of("undo"));
            assert!(!enabled_of("redo"));
            assert!(enabled_of("select_all"));
        });

        // 密码模式：禁止剪切和复制，保留粘贴与全选
        runtime.scene_mut().with_widget_mut(id, |w| {
            let input = w.as_any_mut().downcast_mut::<TextInput>().unwrap();
            input.set_read_only(false);
            input.set_password(true);
            input.select_all();
        });
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));

        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<TextInput>().unwrap();
            let menu = input.context_menu().unwrap();
            let enabled_of = |key: &str| {
                menu.items()
                    .iter()
                    .find(|i| i.key.as_deref() == Some(key))
                    .unwrap()
                    .enabled
            };
            assert!(!enabled_of("cut"));
            assert!(!enabled_of("copy"));
            assert!(enabled_of("paste"));
            assert!(enabled_of("delete"));
            assert!(enabled_of("select_all"));
        });
    }

    #[test]
    fn context_menu_delete_undo_and_redo_roundtrip_in_runtime() {
        let mut input = TextInput::new();
        input.set_text("hello cell");
        input.select_all();
        let id = input.id();
        let mut runtime = UiRuntime::new(UiScene::new(input));
        runtime.update(scene_size());

        let click_menu = |runtime: &mut UiRuntime, key: &str| {
            let mut collector = UiInputCollector::default();
            right_click(&mut collector, Vec2::new(40.0, 16.0));
            runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));
            let pos = menu_item_center(runtime, id, key);
            let mut collector = UiInputCollector::default();
            left_click(&mut collector, pos);
            runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));
        };

        click_menu(&mut runtime, "delete");
        runtime.scene().with_widget(id, |w| {
            assert_eq!(w.as_any().downcast_ref::<TextInput>().unwrap().text(), "");
        });

        click_menu(&mut runtime, "undo");
        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<TextInput>().unwrap();
            assert_eq!(input.text(), "hello cell");
        });

        click_menu(&mut runtime, "redo");
        runtime.scene().with_widget(id, |w| {
            assert_eq!(w.as_any().downcast_ref::<TextInput>().unwrap().text(), "");
        });
    }

    #[test]
    fn changing_read_only_retires_menu_with_stale_edit_permissions() {
        let mut input = TextInput::new();
        input.set_text("hello");
        input.select_all();
        let id = input.id();
        let mut runtime = UiRuntime::new(UiScene::new(input));
        runtime.update(scene_size());
        let mut collector = UiInputCollector::default();
        for read_only in [true, false] {
            right_click(&mut collector, Vec2::new(40.0, 16.0));
            runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));
            runtime
                .scene_mut()
                .with_widget_mut(id, |w| {
                    let input = w.as_any_mut().downcast_mut::<TextInput>().unwrap();
                    assert!(input.context_menu().unwrap().is_visible());
                    input.set_read_only(read_only);
                    assert!(!input.context_menu().unwrap().is_visible());
                    assert_eq!(input.selection_range(), Some(0..5));
                })
                .unwrap();
            runtime.update(scene_size());
        }
    }

    #[test]
    fn context_menu_select_all_copy_cut_and_paste_roundtrip_in_runtime() {
        let mut input = TextInput::new();
        input.set_text("hello cell");
        let id = input.id();
        let mut runtime = UiRuntime::new(UiScene::new(input));
        runtime.update(scene_size());

        // 1. 右键 -> 全选
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));

        let select_all_pos = menu_item_center(&runtime, id, "select_all");
        let mut collector = UiInputCollector::default();
        left_click(&mut collector, select_all_pos);
        runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));

        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<TextInput>().unwrap();
            assert_eq!(input.selection_range(), Some(0..10));
            assert!(!input.context_menu().unwrap().is_visible());
            assert!(input.is_focused());
        });

        // 2. 右键 -> 复制
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));

        let copy_pos = menu_item_center(&runtime, id, "copy");
        let mut collector = UiInputCollector::default();
        left_click(&mut collector, copy_pos);
        let frame =
            runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests.len(), 1);
        assert_eq!(
            frame.clipboard_requests[0].operation,
            ClipboardOperation::Copy
        );
        assert_eq!(
            frame.clipboard_requests[0].text.as_deref(),
            Some("hello cell")
        );

        // 3. 右键 -> 剪切 -> 平台确认写入后删除选区
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));

        let cut_pos = menu_item_center(&runtime, id, "cut");
        let mut collector = UiInputCollector::default();
        left_click(&mut collector, cut_pos);
        let frame =
            runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests.len(), 1);
        assert_eq!(
            frame.clipboard_requests[0].operation,
            ClipboardOperation::Cut
        );
        assert_eq!(
            frame.clipboard_requests[0].text.as_deref(),
            Some("hello cell")
        );
        runtime
            .scene_mut()
            .complete_clipboard(frame.clipboard_requests[0].completion(Ok(None)));
        runtime.update(scene_size());
        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<TextInput>().unwrap();
            assert_eq!(input.text(), "");
            assert!(input.is_focused());
        });

        // 4. 右键 -> 粘贴 -> 平台返回剪贴板文本后写入输入框
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));

        let paste_pos = menu_item_center(&runtime, id, "paste");
        let mut collector = UiInputCollector::default();
        left_click(&mut collector, paste_pos);
        let frame =
            runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests.len(), 1);
        assert_eq!(
            frame.clipboard_requests[0].operation,
            ClipboardOperation::Paste
        );
        runtime.scene_mut().complete_clipboard(
            frame.clipboard_requests[0].completion(Ok(Some("pasted text".into()))),
        );
        runtime.update(scene_size());
        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<TextInput>().unwrap();
            assert_eq!(input.text(), "pasted text");
        });
    }

    #[test]
    fn keyboard_shortcuts_select_all_copy_cut_and_paste_roundtrip_in_runtime() {
        let mut input = TextInput::new();
        input.set_text("keyboard edit");
        let id = input.id();
        let mut runtime = UiRuntime::new(UiScene::new(input));
        runtime.update(scene_size());

        // 点击聚焦输入框
        let mut collector = UiInputCollector::default();
        left_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));

        // Cmd/Ctrl+A -> Cmd/Ctrl+C
        let mut collector = UiInputCollector::default();
        collector.command(UiInputCommand::SelectAll);
        collector.command(UiInputCommand::Copy);
        let frame =
            runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests.len(), 1);
        assert_eq!(
            frame.clipboard_requests[0].operation,
            ClipboardOperation::Copy
        );
        assert_eq!(
            frame.clipboard_requests[0].text.as_deref(),
            Some("keyboard edit")
        );

        // Cmd/Ctrl+X -> 确认剪切
        let mut collector = UiInputCollector::default();
        collector.command(UiInputCommand::Cut);
        let frame =
            runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests.len(), 1);
        assert_eq!(
            frame.clipboard_requests[0].operation,
            ClipboardOperation::Cut
        );
        runtime
            .scene_mut()
            .complete_clipboard(frame.clipboard_requests[0].completion(Ok(None)));
        runtime.update(scene_size());
        runtime.scene().with_widget(id, |w| {
            assert_eq!(w.as_any().downcast_ref::<TextInput>().unwrap().text(), "");
        });

        // Cmd/Ctrl+V -> 确认粘贴
        let mut collector = UiInputCollector::default();
        collector.command(UiInputCommand::Paste);
        let frame =
            runtime.update_with_input(scene_size(), &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests.len(), 1);
        assert_eq!(
            frame.clipboard_requests[0].operation,
            ClipboardOperation::Paste
        );
        runtime.scene_mut().complete_clipboard(
            frame.clipboard_requests[0].completion(Ok(Some("keyboard edit".into()))),
        );
        runtime.update(scene_size());
        runtime.scene().with_widget(id, |w| {
            assert_eq!(
                w.as_any().downcast_ref::<TextInput>().unwrap().text(),
                "keyboard edit"
            );
        });
    }

    #[test]
    fn local_undo_redo_coalesces_typing_respects_boundaries_and_resets_on_host_projection() {
        let mut input = TextInput::new();
        assert!(!input.can_undo());
        assert!(!input.can_redo());

        // Focus & type "ab" as two single-char inserts -> coalesced into one undo step
        input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    insert: Some("a".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    insert: Some("b".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        assert_eq!(input.text(), "ab");
        assert!(input.can_undo());

        // Navigate left breaks coalescing; inserting "X" creates a second step
        input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    move_left: 1,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    insert: Some("X".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        assert_eq!(input.text(), "aXb");

        // Undo via UiCommand::Undo -> restores "ab" and emits ValueChanged
        let out = input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    undo: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        assert_eq!(input.text(), "ab");
        assert!(out.actions.iter().any(|a| {
            a.kind == UiActionKind::ValueChanged && a.value == UiActionValue::Text("ab".into())
        }));
        assert!(input.can_redo());

        // Same-value controlled echo must preserve undo/redo stacks
        input.set_text("ab");
        assert!(input.can_undo());
        assert!(input.can_redo());

        // Second undo restores ""
        assert!(input.undo());
        assert_eq!(input.text(), "");
        assert!(!input.can_undo());

        // Redo restores "ab", then "aXb"
        assert!(input.redo());
        assert_eq!(input.text(), "ab");
        assert!(input.redo());
        assert_eq!(input.text(), "aXb");
        assert!(!input.can_redo());

        // New edit after undo clears redo branch
        assert!(input.undo());
        assert_eq!(input.text(), "ab");
        input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    insert: Some("!".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        assert!(!input.can_redo());

        // Read-only and disabled block undo/redo
        input.set_read_only(true);
        assert!(!input.can_undo());
        assert!(!input.undo());
        input.set_read_only(false);
        input.set_enabled(false);
        assert!(!input.can_undo());
        assert!(!input.undo());
        input.set_enabled(true);
        assert!(input.can_undo());

        // Password switch and host projection clear history
        input.set_password(true);
        assert!(!input.can_undo());
        input.set_password(false);
        input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    insert: Some("hi".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        assert!(input.can_undo());
        input.set_text("external");
        assert!(!input.can_undo());

        // Bounded stack respects MAX_UNDO_HISTORY
        for idx in 0..(state::MAX_UNDO_HISTORY + 10) {
            input.apply_event_state(
                EventState {
                    focus: true,
                    text_edit: Some(TextEditState {
                        insert: Some(format!("_{idx}")),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                0.0,
                MotionTheme::default(),
            );
        }
        assert!(input.edit.undo_stack.len() <= state::MAX_UNDO_HISTORY);
    }

    #[test]
    fn local_undo_restores_cleared_text_and_handles_backspace_and_ui_command() {
        let mut input = TextInput::new();
        input.set_text("hello");
        input.set_allow_clear(true);
        let mut event = TextInputEvent::default();
        input.activate_decoration(DecorationAction::Clear, &mut event);
        assert!(event.cleared);
        assert_eq!(input.text(), "");
        assert!(input.undo());
        assert_eq!(input.text(), "hello");

        // Multi-backspace coalesces into one undo step
        input.edit.cursor = input.text().len();
        input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    backspace: 2,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        assert_eq!(input.text(), "hel");
        assert!(input.undo());
        assert_eq!(input.text(), "hello");

        // Redo via UiCommand::Redo dispatched directly through EventContext
        let id = input.id();
        let path = [id];
        let redo_ev = UiEvent {
            kind: UiEventKind::Command(crate::widgets::widget::UiCommandEvent {
                command: crate::UiCommand::Redo,
                text: None,
            }),
            target: id,
        };
        let mut ctx = EventContext::new_for_scene(
            UiEventPhase::Target,
            id,
            id,
            &path,
            Some(id),
            false,
            MotionTheme::default(),
        );
        input.handle_event_impl(&mut ctx, &redo_ev);
        assert_eq!(input.text(), "hel");
        let (propagation_stopped, output) = ctx.finish();
        assert!(propagation_stopped);
        assert!(output.actions.iter().any(|a| {
            a.kind == UiActionKind::ValueChanged && a.value == UiActionValue::Text("hel".into())
        }));
    }
}

#[test]
fn word_and_line_boundary_helpers_handle_ascii_cjk_and_punctuation() {
    let sample = "hello world, 你好世界！ foo_bar\nsecond line";
    assert_eq!(&sample[word_bounds_at(sample, 1)], "hello");
    assert_eq!(&sample[word_bounds_at(sample, 7)], "world");
    assert_eq!(&sample[word_bounds_at(sample, 11)], ",");
    let cjk_pos = sample.find('好').unwrap();
    assert_eq!(&sample[word_bounds_at(sample, cjk_pos)], "你好世界");
    let under_pos = sample.find("bar").unwrap();
    assert_eq!(&sample[word_bounds_at(sample, under_pos)], "foo_bar");

    assert_eq!(&sample[line_bounds_at(sample, 3)], "hello world, 你好世界！ foo_bar");
    let line2_pos = sample.find("second").unwrap();
    assert_eq!(&sample[line_bounds_at(sample, line2_pos)], "second line");

    assert_eq!(previous_word_boundary("alpha beta gamma", 16), 11);
    assert_eq!(previous_word_boundary("alpha beta gamma", 11), 6);
    assert_eq!(next_word_boundary("alpha beta gamma", 0), 5);
    assert_eq!(next_word_boundary("alpha beta gamma", 5), 10);
}

#[test]
fn text_input_word_motion_jump_extend_and_delete() {
    let mut input = TextInput::new();
    input.set_text("alpha beta gamma");
    input.layout(Vec2::ZERO, Vec2::new(320.0, 40.0));
    input.set_cursor(input.text().len());

    // Word left with extend_selection selects "gamma"
    input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            word_motion: true,
            extend_selection: true,
            move_left: 1,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(input.selection_range().map(|r| &input.text()[r]), Some("gamma"));

    // Word left without extend_selection collapses then jumps
    input.set_cursor(input.text().len());
    input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            word_motion: true,
            move_left: 1,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(input.cursor(), 11);

    // Delete previous word removes "beta "
    input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            word_motion: true,
            backspace: 1,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(input.text(), "alpha gamma");

    // Jump to start and delete next word removes "alpha"
    input.set_cursor(0);
    input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            word_motion: true,
            delete: 1,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(input.text(), " gamma");
}

#[test]
fn text_input_word_motion_handles_cjk_punctuation_and_empty_text() {
    // Empty text boundaries and word edits must be no-op and panic-free
    assert_eq!(previous_word_boundary("", 0), 0);
    assert_eq!(next_word_boundary("", 0), 0);
    let mut empty = TextInput::new();
    empty.layout(Vec2::ZERO, Vec2::new(240.0, 36.0));
    empty.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            word_motion: true,
            move_left: 1,
            move_right: 1,
            backspace: 1,
            delete: 1,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(empty.text(), "");
    assert_eq!(empty.cursor(), 0);

    // Mixed CJK + punctuation + ASCII word jump and delete
    let sample = "你好，world! 中文_测试";
    let mut pos = 0;
    let mut forward_stops = Vec::new();
    while pos < sample.len() {
        let next = next_word_boundary(sample, pos);
        assert!(sample.is_char_boundary(next));
        assert!(next > pos, "next_word_boundary must advance from {pos}");
        forward_stops.push(next);
        pos = next;
    }
    assert_eq!(forward_stops.last().copied(), Some(sample.len()));

    let mut back_pos = sample.len();
    while back_pos > 0 {
        let prev = previous_word_boundary(sample, back_pos);
        assert!(sample.is_char_boundary(prev));
        assert!(
            prev < back_pos,
            "previous_word_boundary must retreat from {back_pos}"
        );
        back_pos = prev;
    }

    let mut input = TextInput::new();
    input.set_text(sample);
    input.layout(Vec2::ZERO, Vec2::new(320.0, 40.0));
    input.set_cursor(sample.len());

    // Delete trailing CJK word ("测试"), stopping at the ASCII '_' class boundary
    input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            word_motion: true,
            backspace: 1,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(input.text(), "你好，world! 中文_");

    // Delete leading CJK word ("你好") from start
    input.set_cursor(0);
    input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            word_motion: true,
            delete: 1,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(input.text(), "，world! 中文_");
}

#[test]
fn text_input_double_click_selects_word_and_triple_click_selects_line() {
    let mut input = TextInput::new();
    input.set_text("hello world");
    input.layout(Vec2::ZERO, Vec2::new(320.0, 40.0));
    let pos = Vec2::new(22.0, 16.0);

    // First click
    input.update_interaction(EventState {
        focus: true,
        pointer: Some(PointerState {
            position: pos,
            pressed: true,
            released: false,
        }),
        ..Default::default()
    });
    input.update_interaction(EventState {
        focus: true,
        pointer: Some(PointerState {
            position: pos,
            pressed: false,
            released: true,
        }),
        ..Default::default()
    });
    assert_eq!(input.selection_range().map(|r| &input.text()[r]), None);

    // Second click (within window & tolerance) -> word selection
    input.update_interaction(EventState {
        focus: true,
        pointer: Some(PointerState {
            position: pos,
            pressed: true,
            released: false,
        }),
        ..Default::default()
    });
    assert_eq!(input.selection_range().map(|r| &input.text()[r]), Some("hello"));

    // Third click -> full line selection
    input.update_interaction(EventState {
        focus: true,
        pointer: Some(PointerState {
            position: pos,
            pressed: true,
            released: false,
        }),
        ..Default::default()
    });
    assert_eq!(input.selection_range().map(|r| &input.text()[r]), Some("hello world"));
}
