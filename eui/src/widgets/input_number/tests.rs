use crate::widgets::widget::{ClipboardWidget, WidgetExt, WidgetSurface};
use super::*;
use crate::{font::FontAtlas, widgets::TextEditState};

#[test]
fn input_number_theme_motion_and_error_layout_are_distinct() {
    let mut input = InputNumber::new();
    assert_eq!(input.style().background_color, Theme::dark().palette.field);
    assert_eq!(input.style().size, Vec2::new(246.0, 34.0));
    assert_eq!(input.style().spinner_width, 22.0);
    input.layout(Vec2::ZERO, Vec2::new(220.0, 64.0));
    input.mark_clean();

    input.update_interaction(EventState {
        focus: true,
        focus_visible: true,
        ..EventState::default()
    });
    input.advance_motion(0.06, MotionTheme::default());
    assert!(input.motion.field.hover() >= 0.0);
    assert!(input.needs_frame());
    assert_eq!(input.invalidation(), WidgetInvalidation::Paint);

    input.set_error("无效的数值");
    assert_eq!(input.invalidation(), WidgetInvalidation::Layout);
    assert!(input.preferred_size().y > input.style().size.y);
    input.layout(Vec2::ZERO, Vec2::new(220.0, 80.0));

    input.update_interaction(EventState {
        pointer: Some(crate::PointerState {
            position: input.geometry.increment_bounds.min + Vec2::splat(3.0),
            pressed: false,
            released: false,
        }),
        ..Default::default()
    });
    input.advance_motion(1.0, MotionTheme::default());
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    input.render(&mut renderer);
    let mesh = renderer.into_mesh();
    assert!(mesh.vertices.iter().any(|vertex| vertex.color.a() == 0));
}

#[test]
fn managed_input_number_follows_runtime_theme() {
    let mut managed = InputNumber::new();
    managed.apply_theme(&Theme::light());
    assert_eq!(
        managed.style().background_color,
        Theme::light().palette.field
    );
    assert_eq!(managed.style().text_color, Theme::light().palette.text);

    let explicit_style = InputNumberStyle {
        background_color: Color32::from_rgb(10, 11, 12),
        ..InputNumberStyle::default()
    };
    let mut explicit = InputNumber::with_style(explicit_style);
    explicit.apply_theme(&Theme::light());
    assert_eq!(
        explicit.style().background_color,
        explicit_style.background_color
    );
}

#[test]
fn empty_error_clears_layout_and_rendering_height() {
    let mut input = InputNumber::new();
    input.set_error("无效");
    input.layout(Vec2::ZERO, Vec2::new(220.0, 80.0));
    let error_height = input.preferred_size().y - input.style().size.y;
    assert!(error_height > 0.0);

    input.set_error("   ");
    input.layout(Vec2::ZERO, Vec2::new(220.0, 80.0));
    assert_eq!(input.preferred_size().y, input.style().size.y);

    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    input.render(&mut renderer);
}

#[test]
fn disabled_and_read_only_inputs_reject_changes() {
    let mut input = InputNumber::new();
    input.layout(Vec2::ZERO, Vec2::new(220.0, 64.0));
    input.mark_clean();
    assert!(input.is_focusable());
    input.set_value(12.0);
    input.set_read_only(true);
    let event = input.update_interaction(EventState {
        focus: true,
        focus_visible: true,
        text_edit: Some(TextEditState {
            insert: Some("34".into()),
            ..TextEditState::default()
        }),
        ..EventState::default()
    });
    assert_eq!(event, InputNumberEvent::None);
    assert!((input.value() - 12.0).abs() < f64::EPSILON);

    input.set_enabled(false);
    assert!(!input.is_focusable());
    assert_eq!(input.invalidation(), WidgetInvalidation::Paint);
}

#[test]
fn integer_format_patterns_do_not_add_fractional_zeroes() {
    for format in ["#", "0"] {
        let mut input = InputNumber::new();
        input.set_format(format);
        input.set_value(42.0);
        assert_eq!(input.edit.edit_buffer, "42");
        input.update_interaction(EventState {
            focus: true,
            ..Default::default()
        });
        assert_eq!(input.edit.edit_buffer, "42");
        input.set_value(42.125);
        assert_eq!(input.edit.edit_buffer, "42");
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(input.value(), 42.125);
    }
}

#[test]
fn default_and_explicit_number_formats_are_stable() {
    let mut input = InputNumber::new();
    input.set_value(12.345);
    assert_eq!(input.edit.edit_buffer, "12.345");
    input.set_format("0.00");
    assert_eq!(input.format(), Some("0.00"));
    assert_eq!(input.edit.edit_buffer, "12.35");
    input.set_format("%.0f");
    assert_eq!(input.edit.edit_buffer, "12");
    input.set_format("");
    assert_eq!(input.format(), None);
    assert_eq!(input.edit.edit_buffer, "12.345");
}

#[test]
fn formatted_focus_enter_and_blur_preserve_unedited_precision() {
    for format in ["", "0.00", "%.0f"] {
        let mut input = InputNumber::new();
        input.set_format(format);
        let original = 1.23456789012345_f64;
        input.set_value(original);
        let display = input.format_value();
        assert_ne!(display, original.to_string());
        assert_eq!(
            input.update_interaction(EventState {
                focus: true,
                ..Default::default()
            }),
            InputNumberEvent::None
        );
        assert_eq!(input.edit.edit_buffer, display);
        assert_eq!(
            input.update_interaction(EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            InputNumberEvent::None
        );
        assert_eq!(
            input.update_interaction(EventState::default()),
            InputNumberEvent::None
        );
        assert_eq!(input.value().to_bits(), original.to_bits());
        assert_eq!(input.edit.edit_buffer, display);
        input.set_read_only(true);
        input.update_interaction(EventState {
            focus: true,
            ..Default::default()
        });
        assert_eq!(
            input.edit.edit_buffer, display,
            "read-only focus retains display formatting"
        );
        input.update_interaction(EventState::default());
        assert_eq!(input.value().to_bits(), original.to_bits());
    }
}

#[test]
fn actual_text_edit_commits_full_precision_and_blur_restores_display_format() {
    let mut input = InputNumber::new();
    input.set_format("0.00");
    input.set_value(1.23456789);
    let edited = 9.87654321012345_f64;
    let event = input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            select_all: true,
            insert: Some(edited.to_string()),
            submit: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(event, InputNumberEvent::Changed(edited));
    assert_eq!(input.edit.edit_buffer, "9.88");
    assert_eq!(
        input.update_interaction(EventState::default()),
        InputNumberEvent::None
    );
    assert_eq!(input.value().to_bits(), edited.to_bits());
    assert_eq!(input.edit.edit_buffer, "9.88");
}

#[test]
fn optional_decimal_places_do_not_pad_transform_values() {
    let mut input = InputNumber::new();
    input.set_format("#.##");
    for (value, expected) in [(0., "0"), (0.97, "0.97"), (25., "25"), (1.5, "1.5")] {
        input.set_value(value);
        assert_eq!(input.format_value(), expected);
    }
    input.set_format("0.0#");
    input.set_value(25.);
    assert_eq!(input.format_value(), "25.0");
}

#[test]
fn exact_slot_arranges_numeric_field_and_spinner_without_changing_preferred_size() {
    let mut input = InputNumber::new();
    let preferred = input.preferred_size();
    let rect = Rect::from_min_max(Vec2::new(10., 20.), Vec2::new(220., 50.));
    input.arrange_in_slot(rect);
    assert_eq!(input.bounds(), rect);
    assert_eq!(input.preferred_size(), preferred);
    assert_eq!(input.geometry.increment_bounds.max.x, rect.max.x);
    assert_eq!(input.geometry.decrement_bounds.max.y, rect.max.y);
    input.style_mut().spinner_width = 0.;
    input.set_error("Invalid number");
    input.arrange_in_slot(rect);
    assert_eq!(
        input.geometry.field_bounds, rect,
        "compact errors keep the input editable"
    );
}

#[test]
fn decorations_stay_out_of_numeric_edits_and_clipboard() {
    let mut input = InputNumber::new();
    input.set_value(12.5);
    input.set_format("0.00");
    input.set_prefix("X");
    input.set_prefix_color(Color32::from_rgb(220, 70, 70));
    input.set_suffix("°");
    assert_eq!(input.format_value(), "12.50");
    input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            select_all: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(input.selection_range(), Some(0..5));
    assert_eq!(
        input.clipboard_snapshot().unwrap().selected_text.as_deref(),
        Some("12.50")
    );
    // 装饰更新不得替换草稿，也不得使其剪贴板租约失效。
    let revision = input.edit.edit_revision;
    input.set_prefix("Y");
    input.set_suffix(" rad");
    assert_eq!(input.edit.edit_revision, revision);
    let event = input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            insert: Some("-90.5".into()),
            submit: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(event, InputNumberEvent::Changed(-90.5));
    assert_eq!(input.edit.edit_buffer, "-90.50");
    assert_eq!(input.prefix(), "Y");
    assert_eq!(input.suffix(), " rad");
}

#[test]
fn prefix_shifts_caret_and_ime_together_without_changing_field_hit_or_selection() {
    let mut input = InputNumber::with_style(InputNumberStyle {
        spinner_width: 0.0,
        ..Default::default()
    });
    input.set_value(123.5);
    input.layout(Vec2::new(20.0, 30.0), Vec2::new(220.0, 40.0));
    input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            select_all: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    let render_caret = |input: &InputNumber| {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        input.render(&mut renderer);
        input.ime_cursor_rect().unwrap()
    };
    let plain = render_caret(&input);
    input.set_prefix("X");
    input.set_suffix("°");
    let decorated = render_caret(&input);
    assert!(decorated.min.x >= plain.min.x + input.style.font_size + 6.0);
    assert_eq!(decorated.min.y, plain.min.y);
    assert_eq!(decorated.height(), plain.height());
    assert_eq!(input.selection_range(), Some(0..5));
    assert_eq!(
        input.hit_test(Vec2::new(31.0, 40.0)),
        Some(InputRegion::Field)
    );
    input.set_suffix("very long display-only unit");
    assert_eq!(
        render_caret(&input),
        decorated,
        "editing hides suffix without reserving its width"
    );
    input.set_prefix("");
    assert_eq!(
        render_caret(&input),
        plain,
        "removing prefix restores original text geometry"
    );
    input.set_enabled(false);
    assert_eq!(input.ime_cursor_rect(), None);
}

#[test]
fn shortening_scrolled_numeric_text_is_visible_on_the_first_render() {
    let mut input = InputNumber::new();
    input.set_format("roundtrip");
    input.set_value(1234567890123456.0);
    input.layout(Vec2::ZERO, Vec2::new(90.0, 34.0));
    input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            move_to_end: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    let mut font = FontAtlas::default();
    {
        let mut renderer = Renderer::new(&mut font, None);
        input.render(&mut renderer);
    }
    assert!(
        input.geometry.text_scroll.get() > 0.0,
        "fixture must scroll the actual long layout"
    );
    input.update_interaction(EventState {
        focus: true,
        text_edit: Some(TextEditState {
            select_all: true,
            insert: Some("1".into()),
            submit: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    let mut renderer = Renderer::new(&mut font, None);
    input.render(&mut renderer);
    let mesh = renderer.into_mesh();
    assert_eq!(input.geometry.text_scroll.get(), 0.0);
    let geometry = input.geometry.text_geometry.borrow();
    let geometry = geometry
        .as_ref()
        .expect("actual render publishes text geometry");
    assert_eq!(geometry.text, "1");
    assert!(geometry.origin.x >= input.geometry.field_bounds.min.x + input.style.padding.x);
    assert!(geometry.origin.x + geometry.geometry.caret(1).min.x < input.geometry.field_bounds.max.x);
    assert!(!mesh.vertices.is_empty());
}

#[test]
fn hovered_spinner_dividers_are_painted_over_button_fills() {
    let mut input = InputNumber::new();
    input.layout(Vec2::ZERO, Vec2::new(220.0, 34.0));
    input.update_interaction(EventState {
        pointer: Some(crate::PointerState {
            position: input.geometry.increment_bounds.min + Vec2::splat(3.0),
            pressed: false,
            released: false,
        }),
        ..Default::default()
    });
    input.advance_motion(1.0, MotionTheme::default());
    let (_, lower) = input.spinner_rects();
    let width = input.style.separator_width;
    let points = [
        Vec2::new(
            input.geometry.field_bounds.max.x + width * 0.5,
            input.geometry.control_bounds.min.y + 5.0,
        ),
        Vec2::new(input.geometry.field_bounds.max.x + 3.0, lower.min.y + width * 0.5),
    ];
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    input.render(&mut renderer);
    let mesh = renderer.into_mesh();
    let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
    for point in points {
        let mut covering = Vec::new();
        for triangle in mesh.indices.chunks_exact(3) {
            let vertices = [
                mesh.vertices[triangle[0] as usize],
                mesh.vertices[triangle[1] as usize],
                mesh.vertices[triangle[2] as usize],
            ];
            let [a, b, c] = vertices.map(|vertex| vertex.pos);
            let sides = [
                cross(b - a, point - a),
                cross(c - b, point - b),
                cross(a - c, point - c),
            ];
            if (sides.iter().all(|v| *v >= -0.0001) || sides.iter().all(|v| *v <= 0.0001))
                && cross(b - a, c - a).abs() > 0.0001
            {
                covering.push(vertices[0].color);
            }
        }
        assert!(
            covering.len() >= 2,
            "fixture must contain an underlying fill and the separator at {point:?}"
        );
        assert_eq!(
            covering.last().copied(),
            Some(input.style.spinner_separator_color),
            "later button fills must not cover either separator at {point:?}"
        );
    }
}

#[test]
fn spinner_surfaces_keep_the_outer_stroke_on_top() {
    let mut input = InputNumber::new();
    input.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));
    assert_eq!(input.geometry.increment_bounds.max.x, input.geometry.control_bounds.max.x);
    assert_eq!(input.geometry.decrement_bounds.max.y, input.geometry.control_bounds.max.y);

    input.update_interaction(EventState {
        pointer: Some(crate::PointerState {
            position: input.geometry.increment_bounds.min + Vec2::splat(3.0),
            pressed: false,
            released: false,
        }),
        ..Default::default()
    });
    input.advance_motion(1.0, MotionTheme::default());
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    input.render(&mut renderer);
    let mesh = renderer.into_mesh();
    assert_eq!(
        mesh.primitive_ranges().last().map(|range| range.kind),
        Some(cell_graphics::UiPrimitiveKind::Stroke),
        "the unified outer border must be the final mesh primitive"
    );
    assert!(
        mesh.vertices.iter().any(|vertex| vertex.color.a() == 0),
        "spinner triangles and rounded surfaces should carry AA feather vertices"
    );
}

#[cfg(test)]
mod owner_reset_tests {
    use super::*;

    #[test]
    fn cancel_edit_preserves_focus_and_availability_without_committing() {
        let mut input = InputNumber::new();
        input.set_value(1.0);
        input.edit.focused = true;
        input.edit.edit_buffer = "25".into();
        input.gesture = GestureState::ScrubbingField {
            origin_x: 0.0,
            start_value: 1.0,
            scrub_value: 25.0,
        };
        input.cancel_edit();
        assert!(input.is_focused());
        assert!(input.is_enabled());
        assert_eq!(input.value(), 1.0);
        assert_eq!(input.edit.edit_buffer, "1");
        assert_eq!(input.gesture, GestureState::Idle);
    }
}

#[cfg(test)]
mod normalization_tests {
    use super::*;
    #[test]
    fn normalization_matches_setter_without_mutation_or_step_rounding() {
        let mut input = InputNumber::new();
        input.set_bounds(Some(-2.), Some(10.));
        input.set_step(3.);
        for requested in [-10., -1., 0.5, 4.4, 20.] {
            let before = input.value();
            let normalized = input.normalize_value(requested);
            assert_eq!(input.value(), before);
            input.set_value(requested);
            assert_eq!(input.value(), normalized);
        }
    }
    #[test]
    fn unconfirmed_edit_reports_actual_buffer_and_ime_not_idle_focus() {
        let mut input = InputNumber::new();
        input.set_value(1.23456789);
        input.set_format("0.00");
        assert!(!input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            ..Default::default()
        });
        assert!(!input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                select_all: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(!input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                insert: Some("9.5".into()),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(input.has_unconfirmed_edit());
        input.cancel_edit();
        assert!(!input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                preedit: Some("12".into()),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                preedit: Some(String::new()),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(!input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                insert: Some("6".into()),
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(!input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                preedit: Some("2".into()),
                ..Default::default()
            }),
            ..Default::default()
        });
        input.set_read_only(true);
        assert!(!input.has_unconfirmed_edit());
        input.set_read_only(false);
        input.set_enabled(false);
        assert!(!input.has_unconfirmed_edit());
    }
}

#[cfg(test)]
mod drag_snap_tests {
    use super::*;
    use crate::{UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputCommand, UiInputKey};
    const SIZE: Vec2 = Vec2::new(260., 50.);
    fn fixture(snap: bool, base: f64, step: f64) -> (UiRuntime, WidgetId, UiInputCollector, Vec2) {
        let mut number = InputNumber::new();
        number.set_value(base);
        number.set_step(step);
        number.set_drag_snap_to_step(snap);
        let id = number.id();
        let mut runtime = UiRuntime::new(UiScene::new(number));
        runtime.update(SIZE);
        let origin = runtime
            .scene()
            .with_widget(id, |w| {
                Vec2::new(w.bounds().max.x - 10., w.bounds().min.y + 8.)
            })
            .unwrap();
        (runtime, id, UiInputCollector::default(), origin)
    }
    fn frame(runtime: &mut UiRuntime, collector: &mut UiInputCollector) -> crate::UiFrame {
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.))
    }
    /// 返回当前数字运行值，不解析未确认文本缓冲区。
    fn value(runtime: &UiRuntime, id: WidgetId) -> f64 {
        runtime
            .scene()
            .with_widget(id, |w| {
                w.as_any().downcast_ref::<InputNumber>().unwrap().value()
            })
            .unwrap()
    }
    fn down(runtime: &mut UiRuntime, collector: &mut UiInputCollector, origin: Vec2) {
        collector.pointer_moved(origin);
        collector.primary_pressed();
        assert_eq!(
            frame(runtime, collector)
                .actions
                .iter()
                .map(|a| a.kind)
                .collect::<Vec<_>>(),
            vec![UiActionKind::EditStarted]
        );
    }
    #[test]
    fn field_drag_is_opt_in_and_confirms_once_on_release() {
        for enabled in [false, true] {
            let (mut runtime, id, mut collector, spinner) = fixture(true, 4.7, 0.01);
            let origin = Vec2::new(42., spinner.y);
            let has_draft = |runtime: &UiRuntime| {
                runtime
                    .scene()
                    .with_widget(id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<InputNumber>()
                            .unwrap()
                            .has_unconfirmed_edit()
                    })
                    .unwrap()
            };
            runtime
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let input = widget.as_any_mut().downcast_mut::<InputNumber>().unwrap();
                    assert!(!input.drag_to_adjust());
                    input.set_drag_to_adjust(enabled);
                    input.set_bounds(None, Some(9.));
                });
            collector.pointer_moved(origin);
            let hover = frame(&mut runtime, &mut collector);
            assert_eq!(
                hover.cursor_icon == Some(crate::CursorIcon::HorizontalScrub),
                enabled
            );
            collector.primary_pressed();
            collector.pointer_moved(origin + Vec2::new(2., 0.));
            assert!(frame(&mut runtime, &mut collector).actions.is_empty());
            assert!(!has_draft(&runtime));
            collector.pointer_moved(origin + Vec2::new(40., 0.));
            let draft = frame(&mut runtime, &mut collector);
            if enabled {
                assert_eq!(
                    draft.actions.iter().map(|a| a.kind).collect::<Vec<_>>(),
                    [UiActionKind::EditStarted, UiActionKind::ValueChanged]
                );
                assert_eq!(value(&runtime, id), 8.7);
            } else {
                assert!(draft.actions.is_empty());
            }
            assert_eq!(has_draft(&runtime), enabled);
            collector.pointer_moved(origin + Vec2::new(60., SIZE.y));
            collector.primary_released();
            let released = frame(&mut runtime, &mut collector);
            if enabled {
                assert_eq!(
                    released.actions.iter().map(|a| a.kind).collect::<Vec<_>>(),
                    [UiActionKind::ValueChanged, UiActionKind::EditConfirmed]
                );
                assert_eq!(value(&runtime, id), 9.);
            } else {
                assert!(released.actions.is_empty());
                assert_eq!(value(&runtime, id), 4.7);
            }
            assert!(!has_draft(&runtime));
        }
    }

    #[test]
    fn field_click_switches_to_text_cursor_and_keeps_normal_selection() {
        let (mut runtime, id, mut collector, spinner) = fixture(true, 12., 1.);
        let origin = Vec2::new(7., spinner.y);
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<InputNumber>()
                    .unwrap()
                    .set_drag_to_adjust(true);
            });
        collector.pointer_moved(origin);
        collector.primary_pressed();
        let pressed = frame(&mut runtime, &mut collector);
        assert_eq!(
            pressed.cursor_icon,
            Some(crate::CursorIcon::HorizontalScrub)
        );
        assert!(pressed.actions.is_empty());
        assert_eq!(runtime.scene().focused_widget(), None);
        collector.primary_released();
        let released = frame(&mut runtime, &mut collector);
        assert_eq!(released.cursor_icon, Some(crate::CursorIcon::Text));
        assert!(released.actions.is_empty());
        assert_eq!(runtime.scene().focused_widget(), Some(id));

        collector.primary_pressed();
        collector.pointer_moved(origin + Vec2::new(35., 0.));
        collector.primary_released();
        assert!(frame(&mut runtime, &mut collector).actions.is_empty());
        assert_eq!(value(&runtime, id), 12.);
        assert!(
            runtime
                .scene()
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<InputNumber>()
                        .unwrap()
                        .selection_range()
                        .is_some()
                })
                .unwrap()
        );
    }

    #[test]
    fn field_drag_escape_restores_value_and_retires_capture() {
        let (mut runtime, id, mut collector, spinner) = fixture(true, 12., 1.);
        let origin = Vec2::new(42., spinner.y);
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<InputNumber>()
                    .unwrap()
                    .set_drag_to_adjust(true);
            });
        collector.pointer_moved(origin);
        collector.primary_pressed();
        collector.pointer_moved(origin + Vec2::new(16., 0.));
        frame(&mut runtime, &mut collector);
        assert_eq!(value(&runtime, id), 28.);
        collector.key_input(UiInputKey::Escape, true, false);
        let cancelled = frame(&mut runtime, &mut collector);
        assert_eq!(cancelled.actions.len(), 1);
        assert_eq!(cancelled.actions[0].kind, UiActionKind::EditCancelled);
        assert_eq!(cancelled.actions[0].value, UiActionValue::Number(12.));
        collector.pointer_moved(origin + Vec2::new(32., 0.));
        collector.primary_released();
        assert!(frame(&mut runtime, &mut collector).actions.is_empty());
        assert_eq!(value(&runtime, id), 12.);
    }

    #[test]
    fn real_collector_spinner_drag_is_whole_steps_even_with_legacy_false() {
        assert!(InputNumber::new().drag_snap_to_step());
        for snap in [false, true] {
            let (mut runtime, id, mut collector, origin) = fixture(snap, 12., 1.);
            down(&mut runtime, &mut collector, origin);
            collector.pointer_moved(origin + Vec2::new(0., -3.));
            assert!(frame(&mut runtime, &mut collector).actions.is_empty());
            assert_eq!(value(&runtime, id), 12.);
            collector.pointer_moved(origin + Vec2::new(0., -9.));
            let moved = frame(&mut runtime, &mut collector);
            assert_eq!(value(&runtime, id), 13.);
            assert!(moved.actions.iter().any(|a| a.source == id
                && a.kind == UiActionKind::ValueChanged
                && a.value == UiActionValue::Number(13.)));
            collector.primary_released();
            frame(&mut runtime, &mut collector);
            assert_eq!(value(&runtime, id), 13.);
        }
    }
    #[test]
    fn snapped_drag_uses_declared_step_and_never_repairs_a_fractional_baseline() {
        for (base, step, expected) in [(12., 3., 15.), (12.25, 1., 13.25)] {
            let (mut runtime, id, mut collector, origin) = fixture(true, base, step);
            down(&mut runtime, &mut collector, origin);
            collector.pointer_moved(origin + Vec2::new(0., -8.));
            frame(&mut runtime, &mut collector);
            assert_eq!(value(&runtime, id), expected);
        }
    }
    #[test]
    fn snap_option_does_not_round_real_text_confirmation_setters_or_normalization() {
        let (mut runtime, id, mut collector, _) = fixture(true, 12., 1.);
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                w.as_any_mut()
                    .downcast_mut::<InputNumber>()
                    .unwrap()
                    .set_format("#")
            });
        runtime.focus_widget(id);
        runtime.update(SIZE);
        collector.command(UiInputCommand::SelectAll);
        collector.insert_text("12.5");
        frame(&mut runtime, &mut collector);
        collector.key_input(UiInputKey::Enter, true, false);
        let confirmed = frame(&mut runtime, &mut collector);
        assert_eq!(value(&runtime, id), 12.5);
        assert!(
            confirmed
                .actions
                .iter()
                .any(|a| a.source == id && a.value == UiActionValue::Number(12.5))
        );
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                let input = w.as_any_mut().downcast_mut::<InputNumber>().unwrap();
                assert_eq!(input.normalize_value(2.75), 2.75);
                input.set_value(3.25);
                assert_eq!(input.value(), 3.25);
            });
    }
    #[test]
    fn lifecycle_keeps_ordered_same_batch_begin_updates_and_last_up_confirmation() {
        let (mut runtime, id, mut collector, origin) = fixture(false, 12., 1.);
        collector.pointer_moved(origin);
        collector.primary_pressed();
        for i in 1..=100 {
            collector.pointer_moved(origin + Vec2::new(0., -(i as f32)));
        }
        collector.primary_released();
        let actions = frame(&mut runtime, &mut collector).actions;
        assert_eq!(actions.first().unwrap().kind, UiActionKind::EditStarted);
        assert_eq!(actions.last().unwrap().kind, UiActionKind::EditConfirmed);
        assert_eq!(actions.last().unwrap().value, UiActionValue::Number(24.));
        assert_eq!(
            actions
                .iter()
                .filter(|a| a.kind == UiActionKind::EditStarted)
                .count(),
            1
        );
        assert_eq!(
            actions
                .iter()
                .filter(|a| a.kind == UiActionKind::EditConfirmed)
                .count(),
            1
        );
        assert!(
            actions
                .iter()
                .filter(|a| a.kind == UiActionKind::ValueChanged)
                .count()
                == 12
        );
        assert!(actions.iter().all(|a| a.source == id));
    }
    #[test]
    fn lifecycle_escape_or_window_blur_cancels_and_held_move_cannot_restart() {
        for blur in [false, true] {
            let (mut runtime, id, mut collector, origin) = fixture(false, 12., 1.);
            down(&mut runtime, &mut collector, origin);
            collector.pointer_moved(origin + Vec2::new(0., -20.));
            frame(&mut runtime, &mut collector);
            if blur {
                collector.focus_lost();
            } else {
                collector.key_input(UiInputKey::Escape, true, false);
            }
            let cancelled = frame(&mut runtime, &mut collector);
            assert!(
                cancelled
                    .actions
                    .iter()
                    .any(|a| a.kind == UiActionKind::EditCancelled)
            );
            assert!(
                !cancelled
                    .actions
                    .iter()
                    .any(|a| a.kind == UiActionKind::EditConfirmed)
            );
            assert_eq!(value(&runtime, id), 12.);
            if blur {
                collector.focus_gained();
                frame(&mut runtime, &mut collector);
            }
            collector.pointer_moved(origin + Vec2::new(0., -50.));
            let held = frame(&mut runtime, &mut collector);
            assert!(!held.actions.iter().any(|a| matches!(
                a.kind,
                UiActionKind::EditStarted | UiActionKind::ValueChanged
            )));
            assert_eq!(value(&runtime, id), 12.);
        }
    }
    #[test]
    fn lifecycle_text_enter_confirms_and_later_same_batch_escape_does_not_erase_receipt() {
        let (mut runtime, id, mut collector, _) = fixture(false, 12., 1.);
        runtime.focus_widget(id);
        runtime.update(SIZE);
        collector.command(UiInputCommand::SelectAll);
        collector.insert_text("17.5");
        collector.key_input(UiInputKey::Enter, true, false);
        collector.key_input(UiInputKey::Escape, true, false);
        let actions = frame(&mut runtime, &mut collector).actions;
        assert_eq!(
            actions
                .iter()
                .filter(|a| a.kind == UiActionKind::EditConfirmed)
                .count(),
            1
        );
        let confirmed = actions
            .iter()
            .position(|a| a.kind == UiActionKind::EditConfirmed)
            .unwrap();
        if let Some(cancelled) = actions
            .iter()
            .position(|a| a.kind == UiActionKind::EditCancelled)
        {
            assert!(confirmed < cancelled);
        }
        assert_eq!(value(&runtime, id), 17.5);
    }
}

#[cfg(test)]
mod precision_acceptance_tests {
    use super::*;
    #[test]
    fn malformed_replacement_never_silently_changes_the_authored_number() {
        let mut input = InputNumber::new();
        input.set_format("roundtrip");
        input.set_value(1.25);
        for text in ["2oops18", "2e--18", "2e18e2", "1.2.3", "１２", "2e", "2e-"] {
            assert_eq!(confirm(&mut input, text), InputNumberEvent::None, "{text}");
            assert_eq!(input.value(), 1.25, "{text}");
            input.update_interaction(EventState::default());
            assert_eq!(input.edit.edit_buffer, "1.25", "{text}");
        }
        assert_eq!(
            confirm(&mut input, "+2E-18"),
            InputNumberEvent::Changed(2e-18)
        );
    }
    #[test]
    fn scientific_drafts_allow_incremental_exponents_and_bound_paste_size() {
        assert_eq!(sanitize_insert("2", 1, "e"), "e");
        assert_eq!(sanitize_insert("2e", 2, "-"), "-");
        assert_eq!(sanitize_insert("2e-", 3, "18"), "18");
        assert_eq!(sanitize_insert("2e-18", 2, "e"), "");
        assert_eq!(sanitize_insert("", 0, &"1".repeat(1024)).len(), 1024);
        assert_eq!(sanitize_insert("", 0, &"1".repeat(1025)), "");
    }
    fn confirm(input: &mut InputNumber, text: &str) -> InputNumberEvent {
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                select_all: true,
                insert: Some(text.into()),
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        })
    }
    #[test]
    fn tiny_finite_confirmations_and_setters_are_not_lost_to_an_absolute_epsilon() {
        let mut input = InputNumber::new();
        input.set_format("roundtrip");
        for value in [1e-18, -1e-18, 1e-30, 0.] {
            assert_eq!(
                confirm(&mut input, &value.to_string()),
                InputNumberEvent::Changed(value)
            );
            assert_eq!(input.value().to_bits(), value.to_bits());
            input.update_interaction(EventState::default());
            assert_eq!(
                input.edit.edit_buffer.parse::<f64>().unwrap().to_bits(),
                value.to_bits()
            );
        }
        input.set_value(1e-18);
        assert_eq!(input.value(), 1e-18);
        assert_ne!(input.edit.edit_buffer, "0");
        input.set_value(2e-18);
        assert_eq!(input.value(), 2e-18);
        assert_eq!(confirm(&mut input, "2e-18"), InputNumberEvent::None);
    }
    #[test]
    fn nonfinite_actual_text_confirmation_is_rejected_before_a_changed_event_or_model_write() {
        let mut input = InputNumber::new();
        input.set_format("roundtrip");
        input.set_value(1.25);
        for text in ["NaN", "inf", "-inf", "1e999", "-1e999"] {
            assert_eq!(confirm(&mut input, text), InputNumberEvent::None);
            assert_eq!(input.value(), 1.25);
            input.update_interaction(EventState::default());
            assert_eq!(input.edit.edit_buffer, "1.25");
        }
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            input.set_value(value);
            assert_eq!(input.value(), 1.25);
        }
        assert_eq!(
            confirm(&mut input, "1e-18"),
            InputNumberEvent::Changed(1e-18)
        );
    }
    #[test]
    fn optional_roundtrip_display_preserves_finite_bits_after_real_focus_enter_and_blur() {
        let mut input = InputNumber::new();
        input.set_format("roundtrip");
        for value in [1e-18, 1.2345678901234567, -1e100] {
            input.set_value(value);
            assert_eq!(
                input.edit.edit_buffer.parse::<f64>().unwrap().to_bits(),
                value.to_bits()
            );
            input.update_interaction(EventState {
                focus: true,
                ..Default::default()
            });
            assert_eq!(
                input.update_interaction(EventState {
                    focus: true,
                    text_edit: Some(TextEditState {
                        submit: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                InputNumberEvent::None
            );
            input.update_interaction(EventState::default());
            assert_eq!(input.value().to_bits(), value.to_bits());
            assert_eq!(
                input.edit.edit_buffer.parse::<f64>().unwrap().to_bits(),
                value.to_bits()
            );
        }
    }
}

#[cfg(test)]
mod measurement_context_tests {
    use crate::widgets::widget::ClipboardWidget;
    use super::*;
    use crate::font::{FontAtlas, FontManager, TextBoundary};
    use crate::widgets::widget::with_font_measurement_context;

    #[test]
    fn stale_numeric_hit_cache_and_ime_caret_are_rejected_before_repaint() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = InputNumber::new();
        input.set_value(12345.);
        input.set_prefix("kg");
        input.layout(Vec2::ZERO, Vec2::new(220., 36.));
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
            {
                let mut cache = input.geometry.text_geometry.borrow_mut();
                let cache = cache.as_mut().unwrap();
                let mut poisoned = (*cache.geometry).clone();
                poisoned.lines[0].boundaries = vec![TextBoundary {
                    byte: input.edit.edit_buffer.len(),
                    x: 0.,
                }];
                cache.geometry = Arc::new(poisoned);
            }
            atlas.borrow_mut().set_scale_factor(2.);
            let rasterizations = atlas.borrow().glyph_rasterizations();
            let version = atlas.borrow().texture_version();
            assert_eq!(input.ime_cursor_rect(), None);
            assert_eq!(input.cursor_from_pointer(Vec2::new(-10000., 0.)), 0);
            assert_eq!(atlas.borrow().glyph_rasterizations(), rasterizations);
            assert_eq!(atlas.borrow().texture_version(), version);
        });
    }

    #[test]
    fn transient_numeric_or_prefix_geometry_is_retried_with_the_same_stamp() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = InputNumber::new();
        input.set_value(12345.);
        input.set_prefix("kg");
        input.layout(Vec2::ZERO, Vec2::new(220., 36.));
        with_font_measurement_context(&atlas, || {
            let primary = crate::widgets::widget::editing_text_layout_with_request(
                &input.edit.edit_buffer,
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            let stamp = primary.stamp;
            let origin = input.text_origin();
            let rasterizations = atlas.borrow().glyph_rasterizations();
            let version = atlas.borrow().texture_version();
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
                byte: input.edit.edit_buffer.len(),
                x: 0.,
            }];
            degraded.geometry = Arc::new(poisoned);

            for (candidate, prefix_reusable) in [(&degraded, true), (&*primary, false)] {
                input.cache_geometry(&input.edit.edit_buffer, &primary, origin, true);
                assert!(input.geometry.text_geometry.borrow().is_some());
                input.cache_geometry(&input.edit.edit_buffer, candidate, origin, prefix_reusable);
                assert!(input.geometry.text_geometry.borrow().is_none());
                assert_eq!(input.cursor_from_pointer(Vec2::new(-10000., 0.)), 0);
                assert_eq!(crate::widgets::widget::font_measurement_stamp(), stamp);
            }
            // 测量恢复正常后，可在相同标记下重新保留结果。
            input.cache_geometry(&input.edit.edit_buffer, &primary, origin, true);
            let cache = input.geometry.text_geometry.borrow();
            let recovered = cache.as_ref().unwrap();
            assert_eq!(recovered.stamp, stamp);
            assert!(Arc::ptr_eq(&recovered.geometry, &primary.geometry));
            assert_eq!(atlas.borrow().glyph_rasterizations(), rasterizations);
            assert_eq!(atlas.borrow().texture_version(), version);
        });
    }

    #[test]
    fn painted_numeric_fallback_keeps_its_prefix_origin_until_repaint() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = InputNumber::new();
        input.set_value(12345.);
        input.set_prefix("kg");
        input.layout(Vec2::ZERO, Vec2::new(240., 36.));
        with_font_measurement_context(&atlas, || {
            let primary = crate::widgets::widget::editing_text_layout_with_request(
                &input.edit.edit_buffer,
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
            let local = (0..1000)
                .map(|x| Vec2::new(x as f32 * 0.25, 1.))
                .find(|p| primary.geometry.hit_test(*p) != fallback.geometry.hit_test(*p))
                .unwrap();
            let displayed_origin = Vec2::new(77., 4.);
            input.cache_geometry(&input.edit.edit_buffer, &fallback, displayed_origin, false);
            assert!(input.geometry.text_geometry.borrow().is_none());
            *input.geometry.painted_geometry.borrow_mut() =
                Some(input.make_geometry(&input.edit.edit_buffer, &fallback, displayed_origin));
            assert_eq!(
                input.cursor_from_pointer(local + displayed_origin),
                fallback.geometry.hit_test(local)
            );
            assert_eq!(
                crate::widgets::widget::font_measurement_stamp(),
                primary.stamp
            );
            let next_origin = Vec2::new(33., 4.);
            *input.geometry.painted_geometry.borrow_mut() =
                Some(input.make_geometry(&input.edit.edit_buffer, &primary, next_origin));
            assert_eq!(
                input.cursor_from_pointer(local + next_origin),
                primary.geometry.hit_test(local)
            );
        });
    }

    #[test]
    fn failed_numeric_prefix_paint_retires_the_previous_cpu_hit_candidate() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = InputNumber::new();
        input.set_value(12345.);
        input.set_prefix("kg");
        input.layout(Vec2::ZERO, Vec2::new(240., 36.));
        with_font_measurement_context(&atlas, || {
            let measured = crate::widgets::widget::editing_text_layout_with_request(
                &input.edit.edit_buffer,
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            *input.geometry.painted_geometry.borrow_mut() =
                Some(input.make_geometry(&input.edit.edit_buffer, &measured, Vec2::ZERO));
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
            assert!(input.ime_cursor_rect().is_none());
        });
    }

    #[test]
    fn widget_capture_restores_held_numeric_editing_projections() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = InputNumber::new();
        input.set_value(12345.);
        input.set_prefix("kg");
        input.layout(Vec2::ZERO, Vec2::new(240., 36.));
        with_font_measurement_context(&atlas, || {
            let measured = crate::widgets::widget::editing_text_layout_with_request(
                &input.edit.edit_buffer,
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            let held_origin = Vec2::new(77., 4.);
            let held_caret = Rect::from_min_max(Vec2::new(17., 4.), Vec2::new(18., 24.));
            *input.geometry.painted_geometry.borrow_mut() =
                Some(input.make_geometry(&input.edit.edit_buffer, &measured, held_origin));
            input.geometry.text_geometry.borrow_mut().take();
            input.geometry.text_scroll.set(9.);
            input.geometry.caret_rect.set(Some(held_caret));
            input.geometry.caret_stamp.set(Some(measured.stamp));
            {
                let mut font = atlas.borrow_mut();
                let mut capture = Renderer::new_with_widget_capture(&mut font, None);
                input.render(&mut capture);
            }
            let snapshot = input.geometry.painted_geometry.borrow();
            let snapshot = snapshot.as_ref().unwrap();
            assert!(Arc::ptr_eq(&snapshot.geometry, &measured.geometry));
            assert_eq!(snapshot.origin, held_origin);
            assert!(input.geometry.text_geometry.borrow().is_none());
            assert_eq!(input.geometry.text_scroll.get(), 9.);
            assert_eq!(input.geometry.caret_rect.get(), Some(held_caret));
            assert_eq!(input.geometry.caret_stamp.get(), Some(measured.stamp));
        });
    }
}

#[cfg(test)]
mod clipboard_and_context_menu_tests {
    use super::*;
    use crate::{ClipboardOperation, UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputCommand, UiInputKey};

    const SIZE: Vec2 = Vec2::new(480.0, 320.0);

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

    fn menu_item_center(runtime: &UiRuntime, id: WidgetId, key: &str) -> Vec2 {
        runtime
            .scene()
            .with_widget(id, |w| {
                let input = w.as_any().downcast_ref::<InputNumber>().unwrap();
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
    fn right_click_context_menu_select_all_copy_cut_paste_and_read_only_in_runtime() {
        let mut input = InputNumber::new();
        input.set_value(42.5);
        let id = input.id();
        let mut runtime = UiRuntime::new(UiScene::new(input));
        runtime.update(SIZE);

        // 1. 右键 -> 全选
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        let select_all_pos = menu_item_center(&runtime, id, "select_all");
        let mut collector = UiInputCollector::default();
        left_click(&mut collector, select_all_pos);
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<InputNumber>().unwrap();
            assert_eq!(input.selection_range(), Some(0..4));
            assert!(input.is_focused());
        });

        // 2. 右键 -> 复制
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        let copy_pos = menu_item_center(&runtime, id, "copy");
        let mut collector = UiInputCollector::default();
        left_click(&mut collector, copy_pos);
        let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests.len(), 1);
        assert_eq!(frame.clipboard_requests[0].operation, ClipboardOperation::Copy);
        assert_eq!(frame.clipboard_requests[0].text.as_deref(), Some("42.5"));

        // 3. 右键 -> 剪切 -> 确认后编辑缓冲清空
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        let cut_pos = menu_item_center(&runtime, id, "cut");
        let mut collector = UiInputCollector::default();
        left_click(&mut collector, cut_pos);
        let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests.len(), 1);
        assert_eq!(frame.clipboard_requests[0].operation, ClipboardOperation::Cut);
        assert_eq!(frame.clipboard_requests[0].text.as_deref(), Some("42.5"));
        runtime
            .scene_mut()
            .complete_clipboard(frame.clipboard_requests[0].completion(Ok(None)));
        runtime.update(SIZE);
        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<InputNumber>().unwrap();
            assert_eq!(input.edit.edit_buffer, "");
        });

        // 4. 右键 -> 粘贴非法文本被拒绝，粘贴合法数字后回车提交
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        let paste_pos = menu_item_center(&runtime, id, "paste");
        let mut collector = UiInputCollector::default();
        left_click(&mut collector, paste_pos);
        let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests.len(), 1);
        runtime
            .scene_mut()
            .complete_clipboard(frame.clipboard_requests[0].completion(Ok(Some("not-a-number".into()))));
        runtime.update(SIZE);
        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<InputNumber>().unwrap();
            assert_eq!(input.edit.edit_buffer, "");
        });

        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        let paste_pos = menu_item_center(&runtime, id, "paste");
        let mut collector = UiInputCollector::default();
        left_click(&mut collector, paste_pos);
        let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        runtime
            .scene_mut()
            .complete_clipboard(frame.clipboard_requests[0].completion(Ok(Some("98.75".into()))));
        runtime.update(SIZE);
        let mut collector = UiInputCollector::default();
        collector.key_input(UiInputKey::Enter, true, false);
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<InputNumber>().unwrap();
            assert_eq!(input.value(), 98.75);
        });

        // 5. 只读模式：禁用剪切与粘贴，保留复制与全选
        runtime.scene_mut().with_widget_mut(id, |w| {
            let input = w.as_any_mut().downcast_mut::<InputNumber>().unwrap();
            input.set_read_only(true);
        });
        let mut collector = UiInputCollector::default();
        collector.command(UiInputCommand::SelectAll);
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<InputNumber>().unwrap();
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
            assert!(enabled_of("select_all"));
        });
    }

    #[test]
    fn drag_to_adjust_right_click_enters_text_mode_and_selects_all() {
        let mut input = InputNumber::new();
        input.set_value(12.5);
        input.set_drag_to_adjust(true);
        let id = input.id();
        let mut runtime = UiRuntime::new(UiScene::new(input));
        runtime.update(SIZE);

        let mut collector = UiInputCollector::default();
        right_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));

        runtime.scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<InputNumber>().unwrap();
            assert!(input.edit.field_text_mode);
            assert_eq!(input.selection_range(), Some(0..4));
            let menu = input.context_menu().unwrap();
            assert!(menu.is_visible());
            let copy = menu
                .items()
                .iter()
                .find(|i| i.key.as_deref() == Some("copy"))
                .unwrap();
            assert!(copy.enabled);
        });
    }

    #[test]
    fn keyboard_shortcuts_select_all_copy_cut_and_paste_in_runtime() {
        let mut input = InputNumber::new();
        input.set_value(7.25);
        let id = input.id();
        let mut runtime = UiRuntime::new(UiScene::new(input));
        runtime.update(SIZE);

        let mut collector = UiInputCollector::default();
        left_click(&mut collector, Vec2::new(40.0, 16.0));
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));

        let mut collector = UiInputCollector::default();
        collector.command(UiInputCommand::SelectAll);
        collector.command(UiInputCommand::Copy);
        let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests.len(), 1);
        assert_eq!(frame.clipboard_requests[0].operation, ClipboardOperation::Copy);
        assert_eq!(frame.clipboard_requests[0].text.as_deref(), Some("7.25"));

        let mut collector = UiInputCollector::default();
        collector.command(UiInputCommand::Cut);
        let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests[0].operation, ClipboardOperation::Cut);
        runtime
            .scene_mut()
            .complete_clipboard(frame.clipboard_requests[0].completion(Ok(None)));
        runtime.update(SIZE);

        let mut collector = UiInputCollector::default();
        collector.command(UiInputCommand::Paste);
        let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        runtime
            .scene_mut()
            .complete_clipboard(frame.clipboard_requests[0].completion(Ok(Some("15.5".into()))));
        runtime.update(SIZE);
        let mut collector = UiInputCollector::default();
        collector.key_input(UiInputKey::Enter, true, false);
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.016));
        runtime.scene().with_widget(id, |w| {
            assert_eq!(w.as_any().downcast_ref::<InputNumber>().unwrap().value(), 15.5);
        });
    }
}
