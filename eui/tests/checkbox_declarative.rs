use eui::*;
use math::Vec2;
use std::collections::BTreeMap;
fn build(xml: &str, css: &str) -> DeclarativeUi {
    DeclarativeUi::new_with_theme(
        xml,
        css,
        &WidgetFactoryRegistry::new(),
        BTreeMap::from([("checked".into(), UiValue::Bool(false))]),
        Theme::light(),
        FontAtlas::default(),
    )
    .unwrap()
}
fn inspect<T>(ui: &DeclarativeUi, f: impl FnOnce(&Checkbox) -> T) -> T {
    ui.runtime()
        .scene()
        .with_widget(ui.output().id("c").unwrap(), |w| {
            f(w.as_any().downcast_ref::<Checkbox>().unwrap())
        })
        .unwrap()
}
#[test]
fn checked_binding_remains_boolean_in_both_directions() {
    let mut ui = build(
        "<Checkbox id=\"c\" text=\"Label 标签\" bind=\"checked\"/>",
        "",
    );
    assert_eq!(inspect(&ui, |c| c.label().to_owned()), "Label 标签");
    let size = Vec2::new(300., 60.);
    ui.runtime_mut().update(size);
    for value in [true, false, true] {
        ui.view_model_mut()
            .insert("checked".into(), UiValue::Bool(value));
        ui.apply_bindings();
        assert_eq!(inspect(&ui, Checkbox::is_checked), value);
        let id = ui.output().id("c").unwrap();
        ui.runtime_mut()
            .perform_semantics_action(SemanticsActionRequest {
                target: id,
                action: SemanticsAction::Activate,
            });
        let frame = ui.runtime_mut().update(size);
        assert!(ui.capture_bindings(&frame));
        assert_eq!(ui.view_model().get("checked"), Some(&UiValue::Bool(!value)));
    }
}

#[test]
fn mixed_declaration_does_not_replace_bool_binding_and_styles_survive_theme() {
    let mut ui = build(
        "<Checkbox id=\"c\" text=\"Mixed\" checked=\"true\" indeterminate=\"true\" bind=\"checked\"/>",
        "",
    );
    assert!(!inspect(&ui, Checkbox::is_checked));
    assert!(inspect(&ui, Checkbox::is_indeterminate));
    let id = ui.output().id("c").unwrap();
    let size = Vec2::new(300., 60.);
    ui.runtime_mut().update(size);
    ui.runtime_mut()
        .perform_semantics_action(SemanticsActionRequest {
            target: id,
            action: SemanticsAction::Activate,
        });
    let frame = ui.runtime_mut().update(size);
    assert!(ui.capture_bindings(&frame));
    assert_eq!(ui.view_model().get("checked"), Some(&UiValue::Bool(true)));
    assert!(!inspect(&ui, Checkbox::is_indeterminate));
    ui.set_theme(Theme::dark()).unwrap();
    assert!(inspect(&ui, Checkbox::is_checked));
}

#[test]
fn explicit_visual_styles_cover_selected_hover_mixed_disabled_and_theme_switch() {
    let mut ui = build(
        "<Checkbox id=\"c\" text=\"Styled\"/>",
        "Checkbox { box-size: 20; spacing: 11; font-size: 16; color: #123456; checked-background: #112233; checked-hover-background: #223344; check-color: #fafafa; indeterminate-color: #445566; disabled-background: #333333; disabled-border-color: #444444; disabled-color: #777777; focus-ring-color: #abcdef; focus-ring-width: 3; focus-ring-offset: 4; }",
    );
    for theme in [Theme::light(), Theme::dark()] {
        ui.set_theme(theme).unwrap();
        inspect(&ui, |c| {
            let s = c.style();
            let color = math::Color32::from_rgb(0x12, 0x34, 0x56);
            assert_eq!(s.box_size, Vec2::splat(20.));
            assert_eq!(s.spacing, 11.);
            assert_eq!(s.font_size, 16.);
            for v in [
                s.normal,
                s.hover,
                s.focus,
                s.pressed,
                s.selected,
                s.selected_hover,
            ] {
                assert_eq!(v.label_color, color);
            }
            assert_eq!(
                s.selected.background,
                math::Color32::from_rgb(0x11, 0x22, 0x33)
            );
            assert_eq!(
                s.selected_hover.background,
                math::Color32::from_rgb(0x22, 0x33, 0x44)
            );
            assert_eq!(
                s.selected.check_color,
                math::Color32::from_rgb(250, 250, 250)
            );
            assert_eq!(
                s.normal.check_color,
                math::Color32::from_rgb(0x44, 0x55, 0x66)
            );
            assert_eq!(
                s.disabled.label_color,
                math::Color32::from_rgb(0x77, 0x77, 0x77)
            );
            assert_eq!(s.focus_ring_width, 3.);
            assert_eq!(s.focus_ring_offset, 4.);
        });
    }
}
#[test]
fn invalid_checkbox_box_sizes_are_rejected_before_mount() {
    for size in ["0", "-2"] {
        let result = DeclarativeUi::new_with_theme(
            "<Checkbox/>",
            &format!("Checkbox {{box-size: {size};}}"),
            &WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            Theme::light(),
            FontAtlas::default(),
        );
        assert!(result.is_err(), "accepted invalid box-size {size}");
    }
}
