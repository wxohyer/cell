//! 单选组的稳定值、真实路由和声明式绑定回归。
use eui::*;
use input::{UiInputCollector, UiInputKey};
use math::Vec2;
const SIZE: Vec2 = Vec2::new(500., 300.);
fn key(runtime: &mut UiRuntime, input: &mut UiInputCollector, key: UiInputKey) -> UiFrame {
    input.key_input(key.clone(), true, false);
    input.key_input(key, false, false);
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.))
}
fn value(runtime: &UiRuntime, id: WidgetId) -> Option<UiSelectionKey> {
    runtime
        .scene()
        .with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<RadioGroup>()
                .unwrap()
                .value()
                .cloned()
        })
        .unwrap()
}
fn text(key: &str) -> UiSelectionKey {
    UiSelectionKey::Text(key.into())
}
#[test]
fn options_replace_atomically_and_preserve_only_existing_keys() {
    let mut group = RadioGroup::new([RadioOption::new("a", "A"), RadioOption::new("b", "B")]);
    assert_eq!(group.value(), None);
    group.set_value(Some(text("b")));
    group.set_options(vec![
        RadioOption::new("b", "译文"),
        RadioOption::new("a", "A"),
    ]);
    assert_eq!(group.value(), Some(&text("b")));
    assert!(!group.set_options(vec![
        RadioOption::new("a", "A"),
        RadioOption::new("a", "Again")
    ]));
    assert!(!group.set_value(Some(text("unknown"))));
    assert_eq!(group.value(), Some(&text("b")));
    group.set_options(vec![RadioOption::new("a", "A")]);
    assert_eq!(group.value(), None);
}
#[test]
fn keyboard_cycles_skips_disabled_and_emits_business_key_once() {
    let group = RadioGroup::new([
        RadioOption::new("a", "A"),
        RadioOption::new("b", "B").with_enabled(false),
        RadioOption::new("c", "C"),
    ]);
    let id = group.id();
    let mut runtime = UiRuntime::new(UiScene::new(group));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    key(&mut runtime, &mut input, UiInputKey::Tab);
    assert_eq!(value(&runtime, id), None);
    let frame = key(&mut runtime, &mut input, UiInputKey::Space);
    assert_eq!(value(&runtime, id), Some(text("a")));
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::SelectionChanged)
            .count(),
        1
    );
    let frame = key(&mut runtime, &mut input, UiInputKey::ArrowRight);
    assert_eq!(value(&runtime, id), Some(text("c")));
    assert_eq!(
        frame
            .actions
            .iter()
            .find(|a| a.kind == UiActionKind::SelectionChanged)
            .unwrap()
            .value,
        UiActionValue::Selection {
            index: 2,
            key: Some(text("c"))
        }
    );
    key(&mut runtime, &mut input, UiInputKey::ArrowRight);
    assert_eq!(value(&runtime, id), Some(text("a")));
    key(&mut runtime, &mut input, UiInputKey::End);
    assert_eq!(value(&runtime, id), Some(text("c")));
    key(&mut runtime, &mut input, UiInputKey::Home);
    assert_eq!(value(&runtime, id), Some(text("a")));
    assert!(
        key(&mut runtime, &mut input, UiInputKey::Space)
            .actions
            .is_empty()
    );
}
#[test]
fn semantics_share_checked_and_disabled_contract() {
    let mut group = RadioGroup::new([
        RadioOption::new("a", "A"),
        RadioOption::new("b", "B").with_enabled(false),
    ]);
    group.layout(Vec2::ZERO, SIZE);
    group.set_value(Some(text("a")));
    let nodes = group.semantics_children();
    assert_eq!(nodes[0].semantics.checked, Some(CheckedState::True));
    assert!(!nodes[1].enabled);
    let target = nodes[1].id;
    assert!(
        group
            .perform_semantics_action(target, &SemanticsAction::Activate)
            .unwrap()
            .actions
            .is_empty()
    );
    group.set_enabled(false);
    assert!(!group.is_focusable());
    assert!(
        group
            .semantics_children()
            .iter()
            .all(|n| !n.enabled && n.semantics.actions.is_empty())
    );
}

#[test]
fn declarative_binding_uses_keys_and_theme_retains_the_same_group() {
    use std::collections::BTreeMap;
    let xml = r#"<RadioGroup id="group" value="a" bind="choice" option-type="button" button-style="solid" block="true"><Item key="a" text="A"/><Item key="b" text="B"/></RadioGroup>"#;
    let mut ui = DeclarativeUi::new_with_theme(
        xml,
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::from([("choice".into(), UiValue::Text("b".into()))]),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap();
    let id = ui.output().id("group").unwrap();
    ui.runtime_mut().update(SIZE);
    assert_eq!(value(ui.runtime(), id), Some(text("b")));
    ui.runtime_mut().focus_widget(id);
    let mut input = UiInputCollector::default();
    let frame = key(ui.runtime_mut(), &mut input, UiInputKey::ArrowRight);
    ui.capture_bindings(&frame);
    ui.apply_bindings();
    assert_eq!(ui.view_model()["choice"], UiValue::Text("a".into()));
    ui.set_theme(Theme::light()).unwrap();
    ui.runtime_mut().update(SIZE);
    assert_eq!(ui.output().id("group"), Some(id));
    assert_eq!(value(ui.runtime(), id), Some(text("a")));
}
#[test]
fn declarative_rejects_ambiguous_options_and_unknown_values() {
    use std::collections::BTreeMap;
    for xml in [
        r#"<RadioGroup><Item text="A"/></RadioGroup>"#,
        r#"<RadioGroup><Item key="a"/><Item key="a"/></RadioGroup>"#,
        r#"<RadioGroup value="missing"><Item key="a"/></RadioGroup>"#,
        r#"<RadioGroup orientation="diagonal"/>"#,
        r#"<RadioGroup><Label text="not an option"/></RadioGroup>"#,
    ] {
        assert!(
            DeclarativeUi::new_with_theme(
                xml,
                "",
                &WidgetFactoryRegistry::new(),
                BTreeMap::new(),
                Theme::dark(),
                FontAtlas::default()
            )
            .is_err(),
            "{xml}"
        );
    }
}

#[test]
fn empty_host_binding_clears_selection_silently_and_echo_is_a_noop() {
    use std::collections::BTreeMap;
    let mut ui = DeclarativeUi::new_with_theme(
        r#"<RadioGroup id="group" bind="choice"><Item key="a" text="A"/></RadioGroup>"#,
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::from([("choice".into(), UiValue::Text("a".into()))]),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap();
    let id = ui.output().id("group").unwrap();
    ui.runtime_mut().update(SIZE);
    assert_eq!(value(ui.runtime(), id), Some(text("a")));
    ui.view_model_mut()
        .insert("choice".into(), UiValue::Text(String::new()));
    assert!(ui.apply_bindings());
    assert_eq!(value(ui.runtime(), id), None);
    assert!(ui.runtime_mut().update(SIZE).actions.is_empty());
    assert!(!ui.apply_bindings());
    assert_eq!(value(ui.runtime(), id), None);
}
