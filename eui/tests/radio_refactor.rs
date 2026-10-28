//! Radio 重构公共 API 回归：尺寸、主题继承、失效与禁用选中状态。
use eui::*;
use math::{Color32, Vec2};

const VIEWPORT: Vec2 = Vec2::new(400.0, 200.0);

#[test]
fn radio_default_geometry_and_selected_theme_are_consistent() {
    for theme in [Theme::dark(), Theme::light()] {
        let mut radio = RadioButton::new("选项");
        radio.apply_theme(&theme);
        let style = radio.style();
        assert_eq!(style.circle_radius * 2.0, 16.0);
        assert_eq!((style.circle_radius - style.dot_inset) * 2.0, 8.0);
        assert_eq!(style.selected.background, theme.palette.accent);
        assert_eq!(style.selected.border_color, theme.palette.accent);
        assert_eq!(style.selected.dot_color, theme.palette.on_accent);
        assert_eq!(style.selected.label_color, theme.palette.text);
        assert_eq!(style.selected_hover.dot_color, theme.palette.on_accent);
        assert!(style.focus_ring_width > 0.0);
        assert!(style.focus_ring_offset >= 0.0);
        assert!(style.focus_ring_color.a() > 0);
    }
}

#[test]
fn radio_host_selection_and_theme_colors_keep_layout_and_identity() {
    let mut radio = RadioButton::new("Radio label");
    radio.apply_theme(&Theme::dark());
    radio.layout(Vec2::new(20.0, 30.0), VIEWPORT);
    let id = radio.id();
    let bounds = radio.bounds();
    let preferred = radio.preferred_size();
    radio.mark_clean();
    radio.set_selected(true);
    assert_eq!(radio.invalidation(), WidgetInvalidation::Paint);
    assert_eq!(radio.bounds(), bounds);
    assert_eq!(radio.preferred_size(), preferred);
    radio.mark_clean();
    radio.set_selected(true);
    assert!(!radio.is_dirty(), "同值宿主 echo 不应触发重绘");
    radio.apply_theme(&Theme::light());
    assert_eq!(radio.invalidation(), WidgetInvalidation::Paint);
    assert_eq!(radio.bounds(), bounds);
    assert_eq!(radio.preferred_size(), preferred);
    assert_eq!(radio.id(), id);
    assert!(radio.is_selected());
    assert_eq!(
        radio.style().selected.background,
        Theme::light().palette.accent
    );
}

#[test]
fn radio_explicit_style_keeps_selected_and_focus_colors_across_theme_changes() {
    let mut style = RadioButtonStyle::from_theme(&Theme::dark());
    style.selected.background = Color32::from_rgba_unmultiplied(11, 22, 33, 255);
    style.focus_ring_color = Color32::from_rgba_unmultiplied(44, 55, 66, 200);
    style.focus_ring_width = 3.0;
    style.focus_ring_offset = 4.0;
    let mut radio = RadioButton::with_style("Custom", style);
    radio.layout(Vec2::ZERO, VIEWPORT);
    radio.mark_clean();
    radio.apply_theme(&Theme::light());
    assert_eq!(*radio.style(), style);
    assert!(!radio.is_dirty());
}

#[test]
fn radio_disabled_selected_state_survives_theme_and_semantic_activation() {
    let mut radio = RadioButton::new("禁用已选");
    radio.set_selected(true);
    radio.set_enabled(false);
    let id = radio.id();
    let mut runtime = UiRuntime::new(UiScene::new(radio));
    assert!(runtime.update(VIEWPORT).actions.is_empty());
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: id,
        action: SemanticsAction::Activate,
    });
    assert!(runtime.update(VIEWPORT).actions.is_empty());
    runtime.scene_mut().with_widget_mut(id, |widget| {
        let radio = widget.as_any_mut().downcast_mut::<RadioButton>().unwrap();
        radio.apply_theme(&Theme::light());
        assert!(radio.is_selected());
        assert!(!radio.is_enabled());
        assert!(!radio.is_focusable());
        assert_eq!(radio.semantics().checked, Some(CheckedState::True));
        assert_eq!(radio.semantics().selected, Some(true));
        assert!(radio.semantics().actions.is_empty());
        radio.set_enabled(true);
        assert!(radio.is_selected());
    });
    assert!(runtime.update(VIEWPORT).actions.is_empty());
}

#[test]
fn radio_empty_and_long_labels_have_finite_nonoverlapping_bounds() {
    for label in ["", "很长的单选项 Radio label with a longer description"] {
        let mut radio = RadioButton::new(label);
        let preferred = radio.preferred_size();
        assert!(preferred.x.is_finite() && preferred.y.is_finite());
        assert!(preferred.x >= 16.0 && preferred.y >= 16.0);
        let origin = Vec2::new(15.0, 25.0);
        radio.layout(origin, VIEWPORT);
        assert_eq!(radio.bounds().min, origin);
        assert_eq!(radio.bounds().width(), preferred.x);
        assert_eq!(radio.bounds().height(), preferred.y);
        radio.mark_clean();
        radio.set_selected(true);
        assert_eq!(radio.preferred_size(), preferred);
        assert_eq!(radio.invalidation(), WidgetInvalidation::Paint);
    }
}

#[test]
fn radio_group_reorder_preserves_virtual_identity_and_rejected_update_is_atomic() {
    let mut group = RadioGroup::new([RadioOption::new("a", "A"), RadioOption::new("b", "B")]);
    group.layout(Vec2::ZERO, VIEWPORT);
    let before = group.semantics_children();
    group.set_value(Some(UiSelectionKey::Text("b".into())));
    assert!(group.set_options(vec![
        RadioOption::new("b", "译文"),
        RadioOption::new("a", "A")
    ]));
    group.layout(Vec2::ZERO, VIEWPORT);
    let after = group.semantics_children();
    assert_eq!(before[0].id, after[1].id);
    assert_eq!(before[1].id, after[0].id);
    let valid_options = group.options().to_vec();
    assert!(!group.set_options(vec![
        RadioOption::new("a", "A"),
        RadioOption::new("a", "Duplicate")
    ]));
    assert_eq!(group.options(), valid_options);
    assert_eq!(group.value(), Some(&UiSelectionKey::Text("b".into())));
}

#[test]
fn radio_group_declarative_controlled_binding_updates_two_mirrors_without_echo_actions() {
    use std::collections::BTreeMap;
    let mut ui = DeclarativeUi::new(
        r#"<VBox><RadioGroup id="first" bind="choice"><Item key="a" text="A"/><Item key="b" text="B"/></RadioGroup><RadioGroup id="mirror" bind="choice"><Item key="a" text="A"/><Item key="b" text="B"/></RadioGroup></VBox>"#,
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::from([("choice".into(), UiValue::Text("a".into()))]),
        Color32::from_rgb(0, 0, 0),
        FontAtlas::default(),
    ).unwrap();
    let first = ui.output().id("first").unwrap();
    let mirror = ui.output().id("mirror").unwrap();
    ui.runtime_mut().update(VIEWPORT);
    let target = ui
        .runtime()
        .scene()
        .with_widget(first, |w| w.semantics_children()[1].id)
        .unwrap();
    ui.runtime_mut()
        .perform_semantics_action(SemanticsActionRequest {
            target,
            action: SemanticsAction::Activate,
        });
    let frame = ui.runtime_mut().update(VIEWPORT);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::SelectionChanged)
            .count(),
        1
    );
    assert!(ui.capture_bindings(&frame));
    assert_eq!(
        ui.view_model().get("choice"),
        Some(&UiValue::Text("b".into()))
    );
    ui.apply_bindings();
    for id in [first, mirror] {
        ui.runtime()
            .scene()
            .with_widget(id, |w| {
                let group = w.as_any().downcast_ref::<RadioGroup>().unwrap();
                assert!(group.is_controlled());
                assert_eq!(group.value(), Some(&UiSelectionKey::Text("b".into())));
            })
            .unwrap();
    }
    assert!(ui.runtime_mut().update(VIEWPORT).actions.is_empty());
    assert!(!ui.apply_bindings());
}
