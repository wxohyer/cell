use eui::*;
use math::Color32;

#[test]
fn color_formats_preserve_gray_black_and_alpha_through_css_round_trip() {
    for rgba in [
        [0, 0, 0, 255],
        [128, 128, 128, 255],
        [255, 255, 255, 255],
        [31, 117, 219, 128],
        [255, 0, 0, 1],
        [0, 0, 0, 0],
    ] {
        let original = Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]);
        let value = ColorPickerValue::Single(original);
        assert_eq!(
            ColorPickerValue::parse_css(&value.to_css()).unwrap(),
            Some(value)
        );
    }
    for (text, expected) in [
        ("rgb(255,0,0)", [255, 0, 0, 255]),
        ("rgba(0,255,0,50%)", [0, 255, 0, 128]),
        ("hsb(240,100%,100%)", [0, 0, 255, 255]),
        ("hsba(0,0%,50%,0)", [128, 128, 128, 0]),
    ] {
        let Some(ColorPickerValue::Single(color)) = ColorPickerValue::parse_css(text).unwrap()
        else {
            panic!("expected single")
        };
        let actual = color.to_rgba();
        for (a, b) in actual.into_iter().zip(expected) {
            assert!((a as i16 - b as i16).abs() <= 1, "{text}: {actual:?}");
        }
    }
}

#[test]
fn gradient_parser_and_mutators_enforce_stop_and_numeric_budgets_without_mutation() {
    let mut picker = ColorPicker::new();
    picker.set_mode(ColorPickerMode::Both);
    picker
        .set_css_value("linear-gradient(90deg, #ff0000 0%, #0000ff 100%)")
        .unwrap();
    assert!(!picker.remove_active_stop());
    for i in 1..15 {
        assert!(picker.add_stop(i as f32 / 16.));
    }
    let full = picker.css_value();
    assert!(!picker.add_stop(0.5));
    assert_eq!(picker.css_value(), full);
    for position in [f32::NAN, f32::INFINITY, -0.01, 1.01] {
        assert!(!picker.add_stop(position));
        assert_eq!(picker.css_value(), full);
    }
    for text in [
        "linear-gradient(90deg, #fff 0%)",
        "linear-gradient(NaNdeg, #fff 0%, #000 100%)",
        "linear-gradient(90deg, #fff 80%, #000 20%)",
        "linear-gradient(90deg, #fff -1%, #000 100%)",
        "rgb(NaN,0,0)",
        "hsb(0,101%,0%)",
        "rgba(0,0,0,2)",
    ] {
        assert!(picker.set_css_value(text).is_err(), "{text}");
        assert_eq!(picker.css_value(), full);
    }
    assert!(ColorPickerValue::parse_css(&"x".repeat(4097)).is_err());
    while picker.remove_active_stop() {}
    assert!(
        matches!(picker.picker_value(), Some(ColorPickerValue::Gradient { stops,.. }) if stops.len()==2)
    );
}

const VIEW: math::Vec2 = math::Vec2::new(600.0, 600.0);
fn inspect<T>(runtime: &UiRuntime, id: WidgetId, read: impl FnOnce(&ColorPicker) -> T) -> T {
    runtime
        .scene()
        .with_widget(id, |w| {
            read(w.as_any().downcast_ref::<ColorPicker>().unwrap())
        })
        .unwrap()
}
fn fixture(inline: bool) -> (UiRuntime, WidgetId, input::UiInputCollector) {
    let mut picker = ColorPicker::new();
    picker.set_color(Color32::from_rgb(255, 0, 0));
    picker.set_inline_palette(inline);
    let id = picker.id();
    let mut runtime = UiRuntime::new(UiScene::new(picker));
    runtime.update(VIEW);
    let mut input = input::UiInputCollector::default();
    if !inline {
        let point = inspect(&runtime, id, |p| (p.bounds().min + p.bounds().max) * 0.5);
        input.pointer_moved(point);
        input.primary_pressed();
        input.primary_released();
        run_frame(&mut runtime, &mut input);
        assert!(inspect(&runtime, id, ColorPicker::is_popup_visible));
    }
    (runtime, id, input)
}
fn run_frame(runtime: &mut UiRuntime, input: &mut input::UiInputCollector) -> UiFrame {
    runtime.update_with_input(VIEW, &input.next_frame_with_delta(None, 0.0))
}
fn palette_point(runtime: &UiRuntime, id: WidgetId, x: f32, y: f32) -> math::Vec2 {
    inspect(runtime, id, |p| {
        let bounds = if p.inline_palette() {
            p.bounds()
        } else {
            p.popup_bounds().unwrap()
        };
        let style = p.style();
        bounds.min
            + style.popup_padding
            + math::Vec2::new(
                (bounds.width() - style.popup_padding.x * 2.) * x,
                style.palette_height * y,
            )
    })
}
fn count(actions: &[UiAction], id: WidgetId, kind: UiActionKind) -> usize {
    actions
        .iter()
        .filter(|a| a.source == id && a.kind == kind)
        .count()
}

#[test]
fn routed_palette_drag_confirms_once_across_batched_and_partitioned_frames() {
    for inline in [true, false] {
        for split in [true, false] {
            let (mut runtime, id, mut input) = fixture(inline);
            let mut actions = Vec::new();
            input.pointer_moved(palette_point(&runtime, id, 0.2, 0.2));
            input.primary_pressed();
            if split {
                actions.extend(run_frame(&mut runtime, &mut input).actions);
            }
            for x in [0.3, 0.5, 0.7] {
                input.pointer_moved(palette_point(&runtime, id, x, 0.3));
                if split {
                    actions.extend(run_frame(&mut runtime, &mut input).actions);
                }
            }
            input.primary_released();
            actions.extend(run_frame(&mut runtime, &mut input).actions);
            assert_eq!(
                count(&actions, id, UiActionKind::EditStarted),
                1,
                "inline={inline},split={split}: {actions:?}"
            );
            assert_eq!(
                count(&actions, id, UiActionKind::EditConfirmed),
                1,
                "{actions:?}"
            );
            assert_eq!(
                count(&actions, id, UiActionKind::Completed),
                1,
                "{actions:?}"
            );
            assert!(count(&actions, id, UiActionKind::ValueChanged) > 0);
            assert_eq!(count(&actions, id, UiActionKind::EditCancelled), 0);
        }
    }
}

#[test]
fn routed_cancel_restores_color_and_late_release_does_not_confirm() {
    for inline in [true, false] {
        for cancellation in 0..3 {
            let (mut runtime, id, mut input) = fixture(inline);
            let baseline = inspect(&runtime, id, ColorPicker::css_value);
            input.pointer_moved(palette_point(&runtime, id, 0.2, 0.2));
            input.primary_pressed();
            input.pointer_moved(palette_point(&runtime, id, 0.7, 0.6));
            run_frame(&mut runtime, &mut input);
            assert_ne!(inspect(&runtime, id, ColorPicker::css_value), baseline);
            match cancellation {
                0 => input.key_input(input::UiInputKey::Escape, true, false),
                1 => input.focus_lost(),
                _ => input.pointer_left(),
            }
            let cancelled = run_frame(&mut runtime, &mut input);
            assert_eq!(
                inspect(&runtime, id, ColorPicker::css_value),
                baseline,
                "inline={inline},cancel={cancellation}"
            );
            assert_eq!(
                count(&cancelled.actions, id, UiActionKind::EditCancelled),
                1,
                "{:?}",
                cancelled.actions
            );
            assert_eq!(
                count(&cancelled.actions, id, UiActionKind::EditConfirmed),
                0
            );
            if cancellation == 1 {
                input.focus_gained();
                run_frame(&mut runtime, &mut input);
            }
            input.primary_released();
            let late = run_frame(&mut runtime, &mut input);
            assert_eq!(count(&late.actions, id, UiActionKind::EditConfirmed), 0);
        }
    }
}

#[test]
fn binding_echo_preserves_capture_and_subbyte_hue_between_two_pickers() {
    use std::collections::BTreeMap;
    let mut ui=DeclarativeUi::new_with_theme("<VBox><ColorPicker id=\"a\" inline-palette=\"true\" bind=\"color\"/><ColorPicker id=\"b\" bind=\"color\"/></VBox>","",&WidgetFactoryRegistry::new(),BTreeMap::from([("color".into(),UiValue::Text("#FF0000".into()))]),Theme::dark(),FontAtlas::default()).unwrap();
    let id = ui.output().id("a").unwrap();
    let other = ui.output().id("b").unwrap();
    ui.runtime_mut().update(VIEW);
    let mut input = input::UiInputCollector::default();
    // Palette target is computed from public layout/style, routing through the retained scene.
    input.pointer_moved(palette_point(ui.runtime(), id, 0.4, 0.3));
    input.primary_pressed();
    let start = ui
        .runtime_mut()
        .update_with_input(VIEW, &input.next_frame_with_delta(None, 0.));
    ui.capture_bindings(&start);
    ui.apply_bindings();
    let first = inspect(ui.runtime(), id, ColorPicker::css_value);
    assert_eq!(inspect(ui.runtime(), other, ColorPicker::css_value), first);
    input.pointer_moved(palette_point(ui.runtime(), id, 0.8, 0.5));
    let drag = ui
        .runtime_mut()
        .update_with_input(VIEW, &input.next_frame_with_delta(None, 0.));
    assert_eq!(count(&drag.actions, id, UiActionKind::EditStarted), 0);
    assert!(count(&drag.actions, id, UiActionKind::ValueChanged) > 0);
    ui.capture_bindings(&drag);
    ui.apply_bindings();
    assert_ne!(inspect(ui.runtime(), id, ColorPicker::css_value), first);
    assert_eq!(
        inspect(ui.runtime(), id, ColorPicker::css_value),
        inspect(ui.runtime(), other, ColorPicker::css_value)
    );
    input.primary_released();
    let end = ui
        .runtime_mut()
        .update_with_input(VIEW, &input.next_frame_with_delta(None, 0.));
    assert_eq!(count(&end.actions, id, UiActionKind::EditConfirmed), 1);
}

#[test]
fn no_op_property_and_color_echoes_remain_clean() {
    let mut p = ColorPicker::new();
    let color = Color32::from_rgba_unmultiplied(24, 90, 180, 128);
    p.set_color(color);
    p.mark_clean();
    p.set_color(color);
    p.set_format(p.format());
    p.set_show_alpha(p.show_alpha());
    p.set_show_text(p.show_text());
    p.set_enabled(p.is_enabled());
    p.set_allow_clear(p.allow_clear());
    p.set_inline_palette(p.inline_palette());
    p.set_size(p.size());
    p.set_placement(p.placement());
    p.set_arrow(p.arrow());
    p.set_disabled_format(p.disabled_format());
    assert_eq!(p.invalidation(), WidgetInvalidation::Clean);
}

fn first_field(runtime: &UiRuntime, id: WidgetId) -> (WidgetId, math::Vec2) {
    inspect(runtime, id, |picker| {
        let mut field = None;
        picker.visit_children(&mut |child| {
            if field.is_none() && child.as_any().is::<TextInput>() {
                field = Some((child.id(), (child.bounds().min + child.bounds().max) * 0.5));
            }
        });
        field.expect("visible ColorPicker field")
    })
}

#[test]
fn routed_text_fields_focus_edit_confirm_and_cancel_in_popup_and_inline() {
    for inline in [true, false] {
        for cancel in [false, true] {
            let (mut runtime, id, mut input) = fixture(inline);
            let baseline = inspect(&runtime, id, ColorPicker::css_value);
            let (field, point) = first_field(&runtime, id);
            input.pointer_moved(point);
            input.primary_pressed();
            input.primary_released();
            run_frame(&mut runtime, &mut input);
            assert_eq!(
                runtime.scene().focused_widget(),
                Some(field),
                "inline={inline}"
            );
            input.command(input::UiInputCommand::SelectAll);
            input.insert_text("00FF00");
            let edited = run_frame(&mut runtime, &mut input);
            assert_eq!(inspect(&runtime, id, ColorPicker::css_value), "#00FF00");
            assert_eq!(count(&edited.actions, id, UiActionKind::EditStarted), 1);
            assert_eq!(count(&edited.actions, id, UiActionKind::ValueChanged), 1);
            input.key_input(
                if cancel {
                    input::UiInputKey::Escape
                } else {
                    input::UiInputKey::Enter
                },
                true,
                false,
            );
            let ended = run_frame(&mut runtime, &mut input);
            assert_eq!(
                count(
                    &ended.actions,
                    id,
                    if cancel {
                        UiActionKind::EditCancelled
                    } else {
                        UiActionKind::EditConfirmed
                    }
                ),
                1,
                "inline={inline}, cancel={cancel}: {:?}",
                ended.actions
            );
            assert_eq!(
                inspect(&runtime, id, ColorPicker::css_value),
                if cancel { baseline } else { "#00FF00".into() }
            );
        }
    }
}

#[test]
fn idle_color_picker_reuses_mesh_and_skips_layout() {
    for inline in [true, false] {
        let (mut runtime, _, mut input) = fixture(inline);
        run_frame(&mut runtime, &mut input);
        let previous = run_frame(&mut runtime, &mut input);
        let idle = run_frame(&mut runtime, &mut input);
        assert_eq!(idle.timings.layout_passes, 0, "inline={inline}");
        assert!(!idle.mesh_changed, "inline={inline}");
        assert!(std::sync::Arc::ptr_eq(&previous.mesh, &idle.mesh));
    }
}

#[test]
fn disabled_alpha_normalizes_external_single_and_gradient_values() {
    let mut picker = ColorPicker::new();
    picker.set_mode(ColorPickerMode::Both);
    picker.set_show_alpha(false);
    for css in [
        "#12345680",
        "linear-gradient(90deg, #FF000080 0%, #0000FF40 100%)",
    ] {
        picker.set_css_value(css).unwrap();
        match picker.picker_value().unwrap() {
            ColorPickerValue::Single(color) => assert_eq!(color.to_rgba()[3], 255),
            ColorPickerValue::Gradient { stops, .. } => {
                assert!(stops.iter().all(|stop| stop.color.to_rgba()[3] == 255))
            }
        }
        picker.set_css_value("").unwrap();
        assert_eq!(picker.picker_value(), None);
        assert_eq!(picker.css_value(), "");
    }
}

#[test]
fn switching_modes_restores_independent_single_and_gradient_candidates() {
    let mut picker = ColorPicker::new();
    picker.set_css_value("#1278DE80").unwrap();
    let single = picker.css_value();
    picker.set_mode(ColorPickerMode::Gradient);
    picker
        .set_css_value("linear-gradient(37deg, #FF000080 0%, #00FF00 25%, #0000FF 100%)")
        .unwrap();
    let gradient = picker.css_value();
    picker.set_mode(ColorPickerMode::Single);
    assert_eq!(picker.css_value(), single);
    picker.set_mode(ColorPickerMode::Gradient);
    assert_eq!(picker.css_value(), gradient);
}

#[test]
fn gradient_css_roundtrip_retains_tiny_and_subpercent_stop_positions() {
    let value = ColorPickerValue::Gradient {
        angle: 123.45678,
        stops: vec![
            ColorStop::new(0.00000001, Color32::from_rgb(255, 255, 0)),
            ColorStop::new(0.00000012345, Color32::from_rgb(255, 0, 0)),
            ColorStop::new(0.26, Color32::from_rgb(255, 0, 255)),
            ColorStop::new(0.45678912, Color32::from_rgb(0, 255, 0)),
            ColorStop::new(1., Color32::from_rgb(0, 0, 255)),
        ],
    };
    let css = value.to_css();
    assert!(css.contains("#FF00FF 26%"), "{css}");
    let parsed = ColorPickerValue::parse_css(&css).unwrap().unwrap();
    assert_eq!(parsed, value);
    assert_eq!(parsed.to_css(), css);
}

#[test]
fn cancelled_binding_drag_restores_both_widgets_and_model_value() {
    use std::collections::BTreeMap;
    let mut ui = DeclarativeUi::new_with_theme(
        "<VBox><ColorPicker id=\"a\" inline-palette=\"true\" bind=\"color\"/><ColorPicker id=\"b\" bind=\"color\"/></VBox>",
        "", &WidgetFactoryRegistry::new(), BTreeMap::from([("color".into(), UiValue::Text("#FF0000".into()))]), Theme::dark(), FontAtlas::default(),
    ).unwrap();
    let id = ui.output().id("a").unwrap();
    let other = ui.output().id("b").unwrap();
    ui.runtime_mut().update(VIEW);
    let mut input = input::UiInputCollector::default();
    input.pointer_moved(palette_point(ui.runtime(), id, 0.4, 0.3));
    input.primary_pressed();
    let start = run_frame(ui.runtime_mut(), &mut input);
    ui.capture_bindings(&start);
    ui.apply_bindings();
    assert_ne!(
        inspect(ui.runtime(), other, ColorPicker::css_value),
        "#FF0000"
    );
    input.key_input(input::UiInputKey::Escape, true, false);
    let cancelled = run_frame(ui.runtime_mut(), &mut input);
    ui.capture_bindings(&cancelled);
    ui.apply_bindings();
    assert_eq!(inspect(ui.runtime(), id, ColorPicker::css_value), "#FF0000");
    assert_eq!(
        inspect(ui.runtime(), other, ColorPicker::css_value),
        "#FF0000"
    );
    assert_eq!(
        count(&cancelled.actions, id, UiActionKind::EditCancelled),
        1
    );
}

fn numeric_fixture(inline: bool) -> (UiRuntime, WidgetId, input::UiInputCollector) {
    let (mut runtime, id, input) = fixture(inline);
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut()
                .downcast_mut::<ColorPicker>()
                .unwrap()
                .set_format(ColorFormat::Rgb);
        });
    runtime.update(VIEW);
    (runtime, id, input)
}

fn numeric_field(runtime: &UiRuntime, id: WidgetId, index: usize) -> (WidgetId, math::Rect, f64) {
    inspect(runtime, id, |picker| {
        let mut fields = Vec::new();
        picker.visit_children(&mut |child| {
            if let Some(number) = child.as_any().downcast_ref::<InputNumber>() {
                fields.push((child.id(), child.bounds(), number.value()));
            }
        });
        fields[index]
    })
}

fn focus_numeric(
    runtime: &mut UiRuntime,
    input: &mut input::UiInputCollector,
    id: WidgetId,
    index: usize,
) {
    let (field, bounds, _) = numeric_field(runtime, id, index);
    input.pointer_moved(math::Vec2::new(
        bounds.min.x + 8.,
        (bounds.min.y + bounds.max.y) * 0.5,
    ));
    input.primary_pressed();
    input.primary_released();
    run_frame(runtime, input);
    assert_eq!(runtime.scene().focused_widget(), Some(field));
}

#[test]
fn routed_numeric_arrows_and_spinner_confirm_once_through_parent() {
    for inline in [true, false] {
        let (mut runtime, id, mut input) = numeric_fixture(inline);
        focus_numeric(&mut runtime, &mut input, id, 1);
        for (key, expected) in [
            (input::UiInputKey::ArrowUp, 1.),
            (input::UiInputKey::ArrowDown, 0.),
        ] {
            input.key_input(key.clone(), true, false);
            let frame = run_frame(&mut runtime, &mut input);
            assert_eq!(numeric_field(&runtime, id, 1).2, expected);
            for kind in [
                UiActionKind::EditStarted,
                UiActionKind::ValueChanged,
                UiActionKind::EditConfirmed,
            ] {
                assert_eq!(
                    count(&frame.actions, id, kind),
                    1,
                    "inline={inline}: {:?}",
                    frame.actions
                );
            }
            input.key_input(key, false, false);
            run_frame(&mut runtime, &mut input);
        }
        for drag in [false, true] {
            let (_, bounds, before) = numeric_field(&runtime, id, 1);
            let origin = math::Vec2::new(bounds.max.x - 4., bounds.min.y + bounds.height() * 0.25);
            input.pointer_moved(origin);
            input.primary_pressed();
            let mut actions = run_frame(&mut runtime, &mut input).actions;
            if drag {
                input.pointer_moved(origin + math::Vec2::new(0., -16.));
                actions.extend(run_frame(&mut runtime, &mut input).actions);
            }
            input.primary_released();
            actions.extend(run_frame(&mut runtime, &mut input).actions);
            assert!(
                numeric_field(&runtime, id, 1).2 > before,
                "inline={inline}, drag={drag}"
            );
            assert_eq!(
                count(&actions, id, UiActionKind::EditStarted),
                1,
                "{actions:?}"
            );
            assert_eq!(
                count(&actions, id, UiActionKind::EditConfirmed),
                1,
                "{actions:?}"
            );
            assert!(
                count(&actions, id, UiActionKind::ValueChanged) > 0,
                "{actions:?}"
            );
        }
    }
}

#[test]
fn routed_numeric_text_confirm_and_cancel_preserve_parent_value() {
    for inline in [true, false] {
        for cancel in [false, true] {
            let (mut runtime, id, mut input) = numeric_fixture(inline);
            let baseline = inspect(&runtime, id, ColorPicker::css_value);
            focus_numeric(&mut runtime, &mut input, id, 1);
            input.command(input::UiInputCommand::SelectAll);
            input.insert_text("127");
            let mut actions = run_frame(&mut runtime, &mut input).actions;
            input.key_input(
                if cancel {
                    input::UiInputKey::Escape
                } else {
                    input::UiInputKey::Enter
                },
                true,
                false,
            );
            actions.extend(run_frame(&mut runtime, &mut input).actions);
            assert_eq!(
                count(&actions, id, UiActionKind::EditStarted),
                1,
                "{actions:?}"
            );
            assert_eq!(
                count(
                    &actions,
                    id,
                    if cancel {
                        UiActionKind::EditCancelled
                    } else {
                        UiActionKind::EditConfirmed
                    }
                ),
                1,
                "{actions:?}"
            );
            assert_eq!(
                inspect(&runtime, id, ColorPicker::css_value),
                if cancel { baseline } else { "#FF7F00".into() }
            );
        }
    }
}

#[test]
fn routed_numeric_display_rounding_does_not_round_authoritative_hsva() {
    for inline in [true, false] {
        let (mut runtime, id, mut input) = numeric_fixture(inline);
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                let picker = w.as_any_mut().downcast_mut::<ColorPicker>().unwrap();
                picker.set_color(Color32::from_rgb(31, 117, 219));
                picker.set_format(ColorFormat::Hsb);
            });
        runtime.update(VIEW);
        for index in 0..3 {
            let before = numeric_field(&runtime, id, index).2;
            assert_ne!(before.fract(), 0.);
            let color = inspect(&runtime, id, ColorPicker::css_value);
            focus_numeric(&mut runtime, &mut input, id, index);
            input.command(input::UiInputCommand::SelectAll);
            run_frame(&mut runtime, &mut input);
            input.command(input::UiInputCommand::Copy);
            let copied = run_frame(&mut runtime, &mut input);
            let text = copied
                .clipboard_requests
                .first()
                .and_then(|r| r.text.as_deref())
                .expect("numeric selection clipboard text");
            assert_eq!(text, format!("{before:.0}"));
            assert_eq!(numeric_field(&runtime, id, index).2, before);
            assert_eq!(inspect(&runtime, id, ColorPicker::css_value), color);
            assert_eq!(count(&copied.actions, id, UiActionKind::ValueChanged), 0);
        }
    }
}

fn bound_frame(ui: &mut DeclarativeUi, input: &mut input::UiInputCollector) -> UiFrame {
    let frame = run_frame(ui.runtime_mut(), input);
    ui.capture_bindings(&frame);
    ui.apply_bindings();
    frame
}

#[test]
fn bound_clear_after_focused_hex_edit_clears_model_label_and_both_pickers() {
    use std::collections::BTreeMap;
    for enter in [false, true] {
        let mut ui = DeclarativeUi::new_with_theme(
            "<VBox><ColorPicker id=\"a\" allow-clear=\"true\" bind=\"color\"/><Label id=\"label\" bind=\"color\"/><ColorPicker id=\"b\" bind=\"color\"/></VBox>",
            "", &WidgetFactoryRegistry::new(), BTreeMap::from([("color".into(), UiValue::Text("#1677FF".into()))]), Theme::dark(), FontAtlas::default(),
        ).unwrap();
        let id = ui.output().id("a").unwrap();
        let other = ui.output().id("b").unwrap();
        let label = ui.output().id("label").unwrap();
        ui.runtime_mut().update(VIEW);
        let mut input = input::UiInputCollector::default();
        input.pointer_moved(inspect(ui.runtime(), id, |p| {
            (p.bounds().min + p.bounds().max) * 0.5
        }));
        input.primary_pressed();
        input.primary_released();
        bound_frame(&mut ui, &mut input);
        let (field, point) = first_field(ui.runtime(), id);
        input.pointer_moved(point);
        input.primary_pressed();
        input.primary_released();
        bound_frame(&mut ui, &mut input);
        assert_eq!(ui.runtime().scene().focused_widget(), Some(field));
        // Match the browser repro: reject an invalid buffer, then correct it.
        input.command(input::UiInputCommand::SelectAll);
        input.insert_text("invalid");
        bound_frame(&mut ui, &mut input);
        input.command(input::UiInputCommand::SelectAll);
        input.insert_text("FF0000");
        bound_frame(&mut ui, &mut input);
        assert_eq!(
            ui.view_model().get("color"),
            Some(&UiValue::Text("#FF0000".into()))
        );
        if enter {
            input.key_input(input::UiInputKey::Enter, true, false);
            bound_frame(&mut ui, &mut input);
        }
        let clear = inspect(ui.runtime(), id, |p| {
            let popup = p.popup_bounds().unwrap();
            math::Vec2::new(
                popup.max.x - p.style().popup_padding.x - 14.,
                popup.min.y + p.style().popup_padding.y + 14.,
            )
        });
        input.pointer_moved(clear);
        input.primary_pressed();
        let mut actions = bound_frame(&mut ui, &mut input).actions;
        input.primary_released();
        actions.extend(bound_frame(&mut ui, &mut input).actions);
        // Include the following idle frame, where a delayed field receipt could arrive.
        actions.extend(bound_frame(&mut ui, &mut input).actions);
        assert_eq!(
            ui.view_model().get("color"),
            Some(&UiValue::Text(String::new())),
            "enter={enter}: {actions:?}"
        );
        for picker in [id, other] {
            assert_eq!(
                inspect(ui.runtime(), picker, |p| p.picker_value().cloned()),
                None,
                "enter={enter}: {actions:?}"
            );
        }
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(label, |w| w
                    .as_any()
                    .downcast_ref::<Label>()
                    .unwrap()
                    .text()
                    .to_owned())
                .unwrap(),
            "",
            "enter={enter}"
        );
        assert_eq!(
            count(&actions, id, UiActionKind::Cleared),
            1,
            "enter={enter}: {actions:?}"
        );
    }
}

#[test]
fn routed_format_select_changes_fields_without_authoring_color() {
    for inline in [true, false] {
        let (mut runtime, id, mut input) = fixture(inline);
        let baseline = inspect(&runtime, id, ColorPicker::css_value);
        let point = inspect(&runtime, id, |picker| {
            let mut point = None;
            picker.visit_children(&mut |child| {
                if child.as_any().is::<Select>() {
                    point = Some((child.bounds().min + child.bounds().max) * 0.5);
                }
            });
            point.expect("ColorPicker format uses the real Select")
        });
        input.pointer_moved(point);
        input.primary_pressed();
        input.primary_released();
        let mut actions = run_frame(&mut runtime, &mut input).actions;
        input.key_input(input::UiInputKey::ArrowDown, true, false);
        actions.extend(run_frame(&mut runtime, &mut input).actions);
        input.key_input(input::UiInputKey::Enter, true, false);
        actions.extend(run_frame(&mut runtime, &mut input).actions);
        assert_eq!(
            inspect(&runtime, id, ColorPicker::format),
            ColorFormat::Rgb,
            "inline={inline}: {actions:?}"
        );
        assert_eq!(inspect(&runtime, id, ColorPicker::css_value), baseline);
        assert_eq!(numeric_field(&runtime, id, 1).2, 0.);
        for kind in [
            UiActionKind::EditStarted,
            UiActionKind::ValueChanged,
            UiActionKind::EditConfirmed,
        ] {
            assert_eq!(count(&actions, id, kind), 0, "{actions:?}");
        }
        if !inline {
            assert!(inspect(&runtime, id, ColorPicker::is_popup_visible));
        }
    }
}

#[test]
fn disabled_format_hides_selector_and_reclaims_numeric_field_width() {
    for inline in [true, false] {
        let (mut runtime, id, _) = numeric_fixture(inline);
        let before = numeric_field(&runtime, id, 0).1.width();
        let field_span = |runtime: &UiRuntime| {
            inspect(runtime, id, |picker| {
                let (mut top, mut bottom) = (f32::INFINITY, f32::NEG_INFINITY);
                picker.visit_children(&mut |child| {
                    if child.as_any().is::<InputNumber>() || child.as_any().is::<TextInput>() {
                        top = top.min(child.bounds().min.y);
                        bottom = bottom.max(child.bounds().max.y);
                    }
                });
                bottom - top
            })
        };
        let before_span = field_span(&runtime);
        let before_height = inspect(&runtime, id, |p| p.preferred_size().y);
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                w.as_any_mut()
                    .downcast_mut::<ColorPicker>()
                    .unwrap()
                    .set_disabled_format(true);
            });
        runtime.update(VIEW);
        let mut selectors = 0;
        inspect(&runtime, id, |p| {
            p.visit_children(&mut |child| {
                selectors += usize::from(child.as_any().is::<Select>());
            })
        });
        assert_eq!(selectors, 0);
        assert!(
            numeric_field(&runtime, id, 0).1.width() > before
                || field_span(&runtime) < before_span
                || inspect(&runtime, id, |p| p.preferred_size().y) < before_height,
            "inline={inline}: disabling the selector must reclaim width or a wrapped row"
        );
        let font = runtime.font_atlas();
        inspect(&runtime, id, |picker| {
            picker.visit_children(&mut |child| {
                if !child.as_any().is::<InputNumber>() && !child.as_any().is::<TextInput>() {
                    return;
                }
                let mut atlas = font.borrow_mut();
                let mut renderer = Renderer::new(&mut atlas, None);
                child.render(&mut renderer);
                let mesh = renderer.into_mesh();
                assert!(!mesh.glyphs.is_empty());
                assert!(
                    mesh.glyphs.iter().all(|g| g.min.x + 0.01 >= g.clip_min.x
                        && g.min.y + 0.01 >= g.clip_min.y
                        && g.max.x <= g.clip_max.x + 0.01
                        && g.max.y <= g.clip_max.y + 0.01),
                    "inline={inline}: {:?}",
                    mesh.glyphs
                );
            })
        });
    }
}

#[test]
fn format_select_escape_closes_only_nested_menu() {
    let (mut runtime, id, mut input) = fixture(false);
    let point = inspect(&runtime, id, |picker| {
        let mut point = None;
        picker.visit_children(&mut |child| {
            if child.as_any().is::<Select>() {
                point = Some((child.bounds().min + child.bounds().max) * 0.5);
            }
        });
        point.unwrap()
    });
    input.pointer_moved(point);
    input.primary_pressed();
    input.primary_released();
    run_frame(&mut runtime, &mut input);
    assert_eq!(runtime.scene().overlay_manager().entries().len(), 2);
    input.key_input(input::UiInputKey::Escape, true, false);
    run_frame(&mut runtime, &mut input);
    assert!(inspect(&runtime, id, ColorPicker::is_popup_visible));
    assert_eq!(runtime.scene().overlay_manager().entries().len(), 1);
    assert_eq!(inspect(&runtime, id, ColorPicker::format), ColorFormat::Hex);
}

#[test]
fn semantic_select_virtual_option_updates_parent_and_active_fields_in_same_frame() {
    for inline in [true, false] {
        let (mut runtime, id, _) = numeric_fixture(inline);
        let baseline = inspect(&runtime, id, ColorPicker::css_value);
        let select = inspect(&runtime, id, |picker| {
            let mut select = None;
            picker.visit_children(&mut |child| {
                if child.as_any().is::<Select>() {
                    select = Some(child.id());
                }
            });
            select.unwrap()
        });
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: select,
            action: SemanticsAction::Expand,
        });
        runtime.update(VIEW);
        let tree = runtime.scene().semantics_tree().unwrap();
        let hex = tree
            .find(select)
            .unwrap()
            .children
            .iter()
            .find(|n| n.semantics.label.as_deref() == Some("HEX"))
            .unwrap()
            .id;
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: hex,
            action: SemanticsAction::Activate,
        });
        let changed = runtime.update(VIEW);
        // There is deliberately no subsequent pointer, keyboard or idle frame.
        assert_eq!(inspect(&runtime, id, ColorPicker::format), ColorFormat::Hex);
        assert_eq!(inspect(&runtime, id, ColorPicker::css_value), baseline);
        let (mut numbers, mut texts) = (0, 0);
        inspect(&runtime, id, |p| {
            p.visit_children(&mut |child| {
                numbers += usize::from(child.as_any().is::<InputNumber>());
                texts += usize::from(child.as_any().is::<TextInput>());
            })
        });
        assert_eq!((numbers, texts), (1, 1), "inline={inline}");
        assert_eq!(
            count(&changed.actions, id, UiActionKind::SelectionChanged),
            1,
            "{:?}",
            changed.actions
        );
        for kind in [
            UiActionKind::EditStarted,
            UiActionKind::ValueChanged,
            UiActionKind::EditConfirmed,
        ] {
            assert_eq!(
                count(&changed.actions, id, kind),
                0,
                "{:?}",
                changed.actions
            );
        }
    }
}

#[test]
fn semantic_numeric_set_value_updates_parent_once_in_same_frame() {
    for inline in [true, false] {
        let (mut runtime, id, _) = numeric_fixture(inline);
        let field = numeric_field(&runtime, id, 1).0;
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: field,
            action: SemanticsAction::SetValue("127".into()),
        });
        let changed = runtime.update(VIEW);
        assert_eq!(inspect(&runtime, id, ColorPicker::css_value), "#FF7F00");
        assert_eq!(numeric_field(&runtime, id, 1).2, 127.);
        for kind in [
            UiActionKind::EditStarted,
            UiActionKind::ValueChanged,
            UiActionKind::EditConfirmed,
        ] {
            assert_eq!(
                count(&changed.actions, id, kind),
                1,
                "inline={inline}: {:?}",
                changed.actions
            );
        }
    }
}
