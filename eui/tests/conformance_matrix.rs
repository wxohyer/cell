//! EUI-001..EUI-024 核心控件公共验收矩阵回归测试。
//!
//! 将通用交互契约以规则编号固化，涵盖新交付的 `Pagination` 与 `FileDropZone`
//! 以及基础控件代表（`Button`、`Checkbox`、`TextInput`、`Slider`、`InputNumber`、`Select`）。
use eui::*;
use input::{UiInputCollector, UiInputKey};
use math::Vec2;

const SIZE: Vec2 = Vec2::new(480.0, 240.0);

fn press_key(runtime: &mut UiRuntime, key: UiInputKey) -> UiFrame {
    let mut input = UiInputCollector::default();
    input.key_input(key.clone(), true, false);
    input.key_input(key, false, false);
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0))
}

#[test]
fn eui_001_disabled_controls_never_emit_mutations_or_accept_focus() {
    let mut pagination = Pagination::new(50, 10);
    pagination.set_enabled(false);
    let p_id = pagination.id();
    let mut drop_zone = FileDropZone::new("drop");
    drop_zone.set_enabled(false);
    let d_id = drop_zone.id();
    let mut slider = Slider::new(0.0, 100.0);
    slider.set_enabled(false);
    let s_id = slider.id();
    let mut button = Button::new("btn");
    button.set_enabled(false);
    let b_id = button.id();

    let mut root = VBox::new();
    root.push(pagination);
    root.push(drop_zone);
    root.push(slider);
    root.push(button);
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);

    for id in [p_id, d_id, s_id, b_id] {
        runtime.focus_widget(id);
        let frame = runtime.update(SIZE);
        assert_ne!(runtime.scene().focused_widget(), Some(id), "disabled {id}");
        assert!(frame.actions.is_empty());
        let center = runtime
            .scene()
            .with_widget(id, |w| (w.bounds().min + w.bounds().max) * 0.5)
            .unwrap();
        runtime.pointer_moved(center);
        runtime.pointer_pressed();
        runtime.pointer_released();
        let click = runtime.update(SIZE);
        assert!(click.actions.is_empty(), "disabled {id} emitted {:?}", click.actions);
    }
}

#[test]
fn eui_007_008_programmatic_same_or_different_sets_are_silent() {
    let p = Pagination::new(100, 10);
    let id = p.id();
    let mut runtime = UiRuntime::new(UiScene::new(p));
    runtime.update(SIZE);
    runtime.scene_mut().with_widget_mut(id, |w| {
        let p = w.as_any_mut().downcast_mut::<Pagination>().unwrap();
        p.set_page(3);
        p.set_page(3);
        p.set_total(20);
    });
    let frame = runtime.update(SIZE);
    assert!(frame.actions.is_empty());
    assert_eq!(
        runtime
            .scene()
            .with_widget(id, |w| w.as_any().downcast_ref::<Pagination>().unwrap().page())
            .unwrap(),
        2
    );
}

#[test]
fn eui_011_filtered_empty_paste_keeps_selection_and_value() {
    let mut input = TextInput::new();
    input.set_text("abc");
    input.select_all();
    let id = input.id();
    let mut runtime = UiRuntime::new(UiScene::new(input));
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut collector = UiInputCollector::default();
    collector.command(input::UiInputCommand::Paste);
    let mut frame_input = collector.next_frame_with_delta(None, 0.0);
    frame_input.supply_paste_text("\r\n");
    let frame = runtime.update_with_input(SIZE, &frame_input);
    assert!(frame.actions.is_empty());
    runtime.scene().with_widget(id, |w| {
        let t = w.as_any().downcast_ref::<TextInput>().unwrap();
        assert_eq!(t.text(), "abc");
        assert_eq!(t.selection_range(), Some(0..3));
    });
}

#[test]
fn eui_012_keyboard_paths_operate_pagination_and_drop_zone() {
    let pagination = Pagination::new(30, 10);
    let p_id = pagination.id();
    let drop_zone = FileDropZone::new("drop");
    let d_id = drop_zone.id();
    let mut root = VBox::new();
    root.push(pagination);
    root.push(drop_zone);
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    runtime.focus_widget(p_id);
    runtime.update(SIZE);
    let frame = press_key(&mut runtime, UiInputKey::ArrowRight);
    assert!(frame.actions.iter().any(|a| a.source == p_id
        && a.kind == UiActionKind::ValueChanged
        && a.value == UiActionValue::Index(2)));
    runtime.focus_widget(d_id);
    runtime.update(SIZE);
    let frame = press_key(&mut runtime, UiInputKey::Space);
    assert!(frame
        .actions
        .iter()
        .any(|a| a.source == d_id && a.kind == UiActionKind::Activated));
}

#[test]
fn eui_016_zero_size_layout_produces_no_panic_or_non_finite_bounds() {
    let widgets: Vec<Box<dyn Widget>> = vec![
        Box::new(Pagination::new(100, 10)),
        Box::new(FileDropZone::new("drop")),
        Box::new(Slider::new(0.0, 100.0)),
        Box::new(InputNumber::new()),
        Box::new(Select::new(vec!["a".into()])),
        Box::new(TextInput::new()),
        Box::new(Checkbox::new("check")),
    ];
    for mut w in widgets {
        w.layout(Vec2::ZERO, Vec2::ZERO);
        let b = w.bounds();
        assert!(
            b.min.x.is_finite()
                && b.min.y.is_finite()
                && b.max.x.is_finite()
                && b.max.y.is_finite()
        );
    }
}

#[test]
fn eui_021_password_field_never_leaks_value_or_selection_through_semantics() {
    let mut input = TextInput::new();
    input.set_password(true);
    input.set_text("super-secret");
    input.select_all();
    let id = input.id();
    let mut runtime = UiRuntime::new(UiScene::new(input));
    runtime.update(SIZE);
    let node = runtime
        .scene()
        .semantics_tree()
        .unwrap()
        .find(id)
        .unwrap()
        .clone();
    assert!(node.semantics.sensitive);
    assert_eq!(node.semantics.value, None);
    assert_eq!(node.semantics.text_selection, None);
    assert!(node.semantics.text_runs.is_empty());
}
