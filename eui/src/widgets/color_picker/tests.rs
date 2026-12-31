use crate::widgets::widget::OverlayWidget;
use super::*;

#[test]
fn hsva_round_trip_preserves_rgba() {
    let original = Color32::from_rgba_unmultiplied(120, 210, 64, 180);
    let (h, s, v, a) = color32_to_hsva(original);
    let reconstructed = hsva_to_color32(h, s, v, a);
    let lhs = original.to_rgba();
    let rhs = reconstructed.to_rgba();
    for (left, right) in lhs.into_iter().zip(rhs) {
        assert!((left as i16 - right as i16).abs() <= 1);
    }
}

#[test]
fn disabling_alpha_makes_value_opaque() {
    let mut picker = ColorPicker::new();
    picker.set_color(Color32::from_rgba_unmultiplied(20, 100, 220, 80));
    picker.set_show_alpha(false);
    assert_eq!(picker.color().to_rgba()[3], 255);
}

#[test]
fn clear_preserves_hsva_for_next_interaction() {
    let mut picker = ColorPicker::new();
    let color = Color32::from_rgb(20, 100, 220);
    picker.set_color(color);
    picker.set_value(None);
    assert_eq!(picker.value(), None);
    assert_eq!(picker.sync_value_from_hsva(), color);
}

#[test]
fn format_cycle_is_small_and_closed() {
    assert_eq!(ColorFormat::Hex.next(), ColorFormat::Rgb);
    assert_eq!(ColorFormat::Rgb.next(), ColorFormat::Hsb);
    assert_eq!(ColorFormat::Hsb.next(), ColorFormat::Hex);
}

fn pointer(position: Vec2, pressed: bool, released: bool) -> EventState {
    EventState {
        pointer: Some(super::super::widget::PointerState {
            position,
            pressed,
            released,
        }),
        ..Default::default()
    }
}

#[test]
fn inline_palette_occupies_layout_and_never_registers_overlay() {
    let mut picker = ColorPicker::new();
    picker.set_presets(vec![Color32::from_rgb(10, 20, 30); 8]);
    picker.set_inline_palette(true);
    let origin = Vec2::new(40.0, 50.0);
    picker.layout(origin, Vec2::new(240.0, 260.0));
    assert_eq!(picker.bounds().min, origin);
    assert_eq!(picker.bounds().size(), Vec2::new(240.0, 260.0));
    assert!(picker.inline_palette());
    assert!(!picker.is_popup_visible());
    assert!(picker.popup_bounds().is_none());
    assert!(picker.overlay_descriptor().is_none());
    for bounds in std::iter::once(picker.geometry.palette_bounds)
        .chain(std::iter::once(picker.geometry.hue_bounds))
        .chain(picker.geometry.alpha_bounds)
        .chain(std::iter::once(picker.geometry.format_bounds))
        .chain(picker.geometry.preset_bounds.iter().copied())
    {
        assert!(bounds.min.x >= picker.bounds().min.x);
        assert!(bounds.min.y >= picker.bounds().min.y);
        assert!(bounds.max.x <= picker.bounds().max.x);
        assert!(bounds.max.y <= picker.bounds().max.y);
    }
    picker.set_open(true);
    assert!(!picker.is_popup_visible());
    assert!(
        picker
            .dismiss_overlay(super::super::overlay::OverlayDismissReason::Escape)
            .is_none()
    );
}

#[test]
fn inline_alpha_reports_draft_changes_and_drag_completion_without_closing() {
    let mut picker = ColorPicker::new();
    picker.set_inline_palette(true);
    picker.layout(Vec2::ZERO, Vec2::new(300.0, 300.0));
    let bounds = picker.geometry.alpha_bounds.unwrap();
    let point = (bounds.min + bounds.max) * 0.5;
    assert!(matches!(
        picker.update_interaction(pointer(point, true, false)),
        ColorPickerEvent::Changed { part: ColorPickerPart::Alpha, color }
            if color.to_rgba()[3] == 128
    ));
    assert!(matches!(
        picker.update_interaction(pointer(point, false, true)),
        ColorPickerEvent::Completed(color) if color.to_rgba()[3] == 128
    ));
    assert_eq!(
        picker.update_interaction(pointer(Vec2::new(400.0, 400.0), true, false)),
        ColorPickerEvent::None
    );
    assert!(picker.palette_visible());
    assert!(picker.overlay_descriptor().is_none());
}

#[test]
fn release_only_motion_previews_the_final_alpha_before_confirming_once() {
    let mut picker = ColorPicker::new();
    picker.set_inline_palette(true);
    picker.layout(Vec2::ZERO, picker.preferred_size());
    let bounds = picker.geometry.alpha_bounds.unwrap();
    let start = (bounds.min + bounds.max) * 0.5;
    let end = Vec2::new(bounds.max.x + 8., start.y);
    let down =
        picker.apply_event_state_impl(pointer(start, true, false), 0., MotionTheme::default());
    assert_eq!(down.actions[0].kind, UiActionKind::EditStarted);
    assert_eq!(picker.color().to_rgba()[3], 128);
    let up = picker.apply_event_state_impl(pointer(end, false, true), 0., MotionTheme::default());
    assert_eq!(picker.color().to_rgba()[3], 255);
    assert_eq!(
        up.actions.iter().map(|a| a.kind).collect::<Vec<_>>(),
        [
            UiActionKind::ValueChanged,
            UiActionKind::Completed,
            UiActionKind::EditConfirmed
        ]
    );
    assert_eq!(up.actions[2].value, picker.action_value(None));
    assert!(!picker.has_unconfirmed_edit());
    let late =
        picker.apply_event_state_impl(pointer(start, false, true), 0., MotionTheme::default());
    assert!(late.actions.is_empty());
    assert_eq!(picker.color().to_rgba()[3], 255);
}

#[test]
fn clicking_the_edge_of_a_gradient_stop_does_not_move_it_on_release() {
    let mut picker = ColorPicker::new();
    picker.set_inline_palette(true);
    picker.set_mode(ColorPickerMode::Gradient);
    picker.layout(Vec2::ZERO, picker.preferred_size());
    let point = picker.geometry.gradient_bounds.min + Vec2::new(5., 2.);
    let before = picker.css_value();
    assert_eq!(picker.hit_part(point), Some(ColorPickerPart::Stop(0)));
    picker.update_interaction(pointer(point, true, false));
    let up = picker.apply_event_state_impl(pointer(point, false, true), 0., MotionTheme::default());
    assert_eq!(picker.css_value(), before);
    assert_eq!(
        up.actions.iter().map(|a| a.kind).collect::<Vec<_>>(),
        [UiActionKind::Completed, UiActionKind::EditConfirmed]
    );
}

#[test]
fn inline_presets_use_the_same_candidate_event_and_disabled_palette_is_inert() {
    let mut picker = ColorPicker::new();
    let preset = Color32::from_rgba_unmultiplied(20, 100, 220, 128);
    picker.set_presets(vec![preset]);
    picker.set_inline_palette(true);
    picker.layout(Vec2::ZERO, picker.preferred_size());
    let point = (picker.geometry.preset_bounds[0].min + picker.geometry.preset_bounds[0].max) * 0.5;
    assert_eq!(
        picker.update_interaction(pointer(point, true, false)),
        ColorPickerEvent::Changed {
            color: preset,
            part: ColorPickerPart::Preset(0)
        }
    );
    picker.update_interaction(pointer(point, false, true));
    picker.set_enabled(false);
    let alpha = picker.geometry.alpha_bounds.unwrap().min;
    assert_eq!(
        picker.update_interaction(pointer(alpha, true, false)),
        ColorPickerEvent::None
    );
    assert_eq!(picker.color(), preset);
}

#[test]
fn inline_theme_change_preserves_color_and_switching_back_restores_trigger() {
    let mut picker = ColorPicker::new();
    let value = Color32::from_rgba_unmultiplied(17, 24, 39, 128);
    picker.set_color(value);
    picker.set_inline_palette(true);
    let theme = Theme::default();
    picker.apply_theme(&theme);
    assert_eq!(picker.style(), &ColorPickerStyle::from_theme(&theme));
    assert_eq!(picker.color(), value);
    assert_eq!(picker.preferred_size().x, picker.style().popup_width);
    picker.set_inline_palette(false);
    assert_eq!(picker.preferred_size(), picker.style.trigger_size);
    picker.layout(Vec2::ZERO, picker.preferred_size());
    picker.set_open(true);
    assert!(picker.is_popup_visible());
    assert!(picker.overlay_descriptor().is_some());
    assert_eq!(picker.color(), value);
}

#[test]
fn retained_color_drag_emits_one_ordered_edit_lifecycle() {
    let mut picker = ColorPicker::new();
    picker.set_inline_palette(true);
    let id = picker.id();
    let mut runtime = crate::UiRuntime::new(crate::UiScene::new(picker));
    let size = Vec2::new(300., 300.);
    runtime.update(size);
    let bounds = runtime
        .scene()
        .with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<ColorPicker>()
                .unwrap()
                .geometry
                .palette_bounds
        })
        .unwrap();
    let mut input = input::UiInputCollector::default();
    input.pointer_moved(bounds.min + Vec2::new(10., 10.));
    input.primary_pressed();
    for i in 20..40 {
        input.pointer_moved(bounds.min + Vec2::new(i as f32, 20.));
    }
    input.primary_released();
    let actions = runtime
        .update_with_input(size, &input.next_frame_with_delta(None, 0.))
        .actions;
    assert_eq!(actions.first().unwrap().kind, UiActionKind::EditStarted);
    assert_eq!(actions.last().unwrap().kind, UiActionKind::EditConfirmed);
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
    assert!(actions.iter().any(|a| a.kind == UiActionKind::ValueChanged));
    assert!(actions.iter().any(|a| a.kind == UiActionKind::Completed));
    assert!(actions.iter().all(|a| a.source == id));
}

#[test]
fn color_field_bubbles_context_menu_commands_to_inner_hex_input() {
    let mut picker = ColorPicker::new();
    picker.set_inline_palette(true);
    picker.set_color(Color32::from_rgb(0x12, 0x34, 0x56));
    let id = picker.id();
    let mut runtime = crate::UiRuntime::new(crate::UiScene::new(picker));
    let size = Vec2::new(400., 400.);
    runtime.update(size);

    let hex_center = runtime
        .scene()
        .with_widget(id, |w| {
            let p = w.as_any().downcast_ref::<ColorPicker>().unwrap();
            let b = p.children.hex_field.bounds();
            (b.min + b.max) * 0.5
        })
        .unwrap();

    // 右键 Hex 输入框 -> 打开右键菜单
    let mut input = input::UiInputCollector::default();
    input.pointer_moved(hex_center);
    input.secondary_pressed();
    input.secondary_released();
    runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.016));

    // 点击“全选”菜单项 -> Bubble 事件必须穿透 ColorField 到达内部 TextInput
    let select_all_pos = runtime
        .scene()
        .with_widget(id, |w| {
            let p = w.as_any().downcast_ref::<ColorPicker>().unwrap();
            let menu = p
                .children
                .hex_field
                .as_any()
                .downcast_ref::<TextInput>()
                .and_then(TextInput::context_menu)
                .expect("hex input context menu created");
            assert!(menu.is_visible());
            let idx = menu
                .items()
                .iter()
                .position(|i| i.key.as_deref() == Some("select_all"))
                .unwrap();
            let rect = menu.item_bounds(idx).unwrap();
            (rect.min + rect.max) * 0.5
        })
        .unwrap();

    input.pointer_moved(select_all_pos);
    input.primary_pressed();
    input.primary_released();
    runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.016));

    runtime.scene().with_widget(id, |w| {
        let p = w.as_any().downcast_ref::<ColorPicker>().unwrap();
        let hex = p
            .children
            .hex_field
            .as_any()
            .downcast_ref::<TextInput>()
            .unwrap();
        assert!(hex.selection_range().is_some());
        assert!(!hex.context_menu().unwrap().is_visible());
    });
}
