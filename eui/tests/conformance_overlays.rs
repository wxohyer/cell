//! 浮层公共合同：触发器、字段覆盖、模态关闭隔离及嵌套焦点恢复。
use eui::*;
use input::{UiInputCollector, UiInputKey};
use math::{Color32, Rect, Vec2};

const SIZE: Vec2 = Vec2::new(600., 420.);

fn frame(runtime: &mut UiRuntime, input: &mut UiInputCollector) -> UiFrame {
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.))
}
fn click(runtime: &mut UiRuntime, input: &mut UiInputCollector, point: Vec2) -> UiFrame {
    input.pointer_moved(point);
    input.primary_pressed();
    input.primary_released();
    frame(runtime, input)
}
fn escape(runtime: &mut UiRuntime, input: &mut UiInputCollector) -> UiFrame {
    key(runtime, input, UiInputKey::Escape)
}
fn key(runtime: &mut UiRuntime, input: &mut UiInputCollector, key: UiInputKey) -> UiFrame {
    input.key_input(key.clone(), true, false);
    input.key_input(key, false, false);
    frame(runtime, input)
}
fn action_kinds(frame: &UiFrame, owner: WidgetId) -> Vec<UiActionKind> {
    frame
        .actions
        .iter()
        .filter(|a| a.source == owner)
        .map(|a| a.kind)
        .collect()
}
fn center(scene: &UiScene, id: WidgetId) -> Vec2 {
    scene
        .with_widget(id, |w| (w.bounds().min + w.bounds().max) * 0.5)
        .unwrap()
}
fn select_open(scene: &UiScene, id: WidgetId) -> bool {
    scene
        .with_widget(id, |w| {
            w.as_any().downcast_ref::<Select>().unwrap().is_open()
        })
        .unwrap()
}
fn modal_visible(scene: &UiScene, id: WidgetId) -> bool {
    scene
        .with_widget(id, |w| {
            w.as_any().downcast_ref::<Modal>().unwrap().is_visible()
        })
        .unwrap()
}
fn popover_visible(scene: &UiScene, id: WidgetId) -> bool {
    scene
        .with_widget(id, |w| {
            w.as_any().downcast_ref::<Popover>().unwrap().is_visible()
        })
        .unwrap()
}

#[test]
fn select_trigger_toggles_once_and_its_outside_click_does_not_activate_the_background() {
    let mut select = Select::new(vec![]);
    select.set_options(vec!["one".into(), "two".into()]);
    select.set_selected(Some(1));
    let id = select.id();
    let background = Button::new("background");
    let background_id = background.id();
    let mut root = OverlayPanel::new();
    root.push(
        background,
        OverlaySlot {
            horizontal: Align::Stretch,
            vertical: Align::Stretch,
            ..Default::default()
        },
    )
    .unwrap();
    root.push(select, OverlaySlot::default()).unwrap();
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    let trigger = center(runtime.scene(), id);
    let mut input = UiInputCollector::default();
    for expected in [
        UiActionKind::Opened,
        UiActionKind::Closed,
        UiActionKind::Opened,
    ] {
        let output = click(&mut runtime, &mut input, trigger);
        assert_eq!(action_kinds(&output, id), vec![expected]);
        assert!(action_kinds(&output, background_id).is_empty());
        assert_eq!(
            select_open(runtime.scene(), id),
            expected == UiActionKind::Opened
        );
    }
    let outside = Vec2::new(SIZE.x - 5., SIZE.y - 5.);
    let output = click(&mut runtime, &mut input, outside);
    assert_eq!(action_kinds(&output, id), vec![UiActionKind::Closed]);
    assert!(action_kinds(&output, background_id).is_empty());
    assert!(!select_open(runtime.scene(), id));
    runtime
        .scene()
        .with_widget(id, |w| {
            assert_eq!(
                w.as_any().downcast_ref::<Select>().unwrap().selected(),
                Some(1)
            )
        })
        .unwrap();
}

#[test]
fn limited_select_popup_fits_the_viewport_and_scrolls_to_a_clickable_option() {
    let mut select = Select::new((1..=30).map(|row| row.to_string()).collect());
    select.set_popup_row_limit(Some(16));
    let id = select.id();
    let mut runtime = UiRuntime::new(UiScene::new(select));
    runtime.update(SIZE);
    let trigger = center(runtime.scene(), id);
    let mut input = UiInputCollector::default();
    let opened = click(&mut runtime, &mut input, trigger);
    assert_eq!(action_kinds(&opened, id), vec![UiActionKind::Opened]);
    let popup = runtime
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<Select>()
                .unwrap()
                .popup_bounds()
                .unwrap()
        })
        .unwrap();
    assert!(popup.max.y <= SIZE.y);

    let tree = runtime.scene().semantics_tree().unwrap();
    let initial = &tree.find(id).unwrap().children;
    assert!(initial.len() < 16);
    assert_eq!(initial[0].semantics.label.as_deref(), Some("1"));
    input.pointer_moved((popup.min + popup.max) * 0.5);
    input.scroll(Vec2::new(0., -2_000.));
    let scrolled = frame(&mut runtime, &mut input);
    assert!(scrolled.wheel_consumed);
    assert!(action_kinds(&scrolled, id).is_empty());

    let tree = runtime.scene().semantics_tree().unwrap();
    let last_option = tree.find(id).unwrap().children.last().unwrap();
    assert_eq!(last_option.semantics.label.as_deref(), Some("30"));
    let position = (last_option.bounds.min + last_option.bounds.max) * 0.5;
    let selected = click(&mut runtime, &mut input, position);
    assert_eq!(
        action_kinds(&selected, id),
        vec![UiActionKind::SelectionChanged]
    );
    assert_eq!(
        selected
            .actions
            .iter()
            .find(|action| action.source == id)
            .unwrap()
            .value,
        UiActionValue::Selection {
            index: 29,
            key: Some(UiSelectionKey::Text("30".into()))
        }
    );
}

fn grouped_select() -> Select {
    let mut select = Select::from_options(vec![
        SelectOption::new("mouse-left", "Left button").with_group("mouse"),
        SelectOption::new("key-a", "A").with_group("keyboard"),
        SelectOption::new("key-disabled", "Disabled key")
            .with_group("keyboard")
            .with_disabled(true),
        SelectOption::new("key-c", "C").with_group("keyboard"),
        SelectOption::new("mouse-right", "Right button").with_group("mouse"),
    ]);
    select.set_option_groups(vec![
        SelectGroup::new("keyboard", "Keyboard"),
        SelectGroup::new("mouse", "Mouse"),
    ]);
    select.set_value(Some("mouse-right"));
    select.set_show_search(true);
    select
}

fn select_rows(runtime: &UiRuntime, id: WidgetId) -> Vec<SemanticsNode> {
    runtime
        .scene()
        .semantics_tree()
        .unwrap()
        .find(id)
        .unwrap()
        .children
        .clone()
}

fn select_row(runtime: &UiRuntime, id: WidgetId, label: &str) -> SemanticsNode {
    select_rows(runtime, id)
        .into_iter()
        .find(|row| row.semantics.label.as_deref() == Some(label))
        .unwrap()
}

#[test]
fn select_groups_toggle_independently_and_scroll_to_options_with_original_indices() {
    let mut select = grouped_select();
    select.set_popup_row_limit(Some(5));
    let id = select.id();
    let mut runtime = UiRuntime::new(UiScene::new(select));
    runtime.update(SIZE);
    let trigger = center(runtime.scene(), id);
    let mut input = UiInputCollector::default();
    assert_eq!(
        action_kinds(&click(&mut runtime, &mut input, trigger), id),
        vec![UiActionKind::Opened]
    );
    let initial = select_rows(&runtime, id);
    assert_eq!(initial.len(), 2);
    assert!(
        initial
            .iter()
            .all(|row| row.semantics.expanded == Some(false))
    );
    let center = |bounds: Rect| (bounds.min + bounds.max) * 0.5;
    let mouse_position = center(select_row(&runtime, id, "Mouse").bounds);
    for expanded in [true, false] {
        let output = click(&mut runtime, &mut input, mouse_position);
        assert!(output.actions.is_empty());
        assert_eq!(
            select_row(&runtime, id, "Mouse").semantics.expanded,
            Some(expanded)
        );
    }
    assert_eq!(runtime.scene().focused_widget(), Some(id));
    input.key_input(UiInputKey::Escape, true, false);
    assert_eq!(
        action_kinds(&frame(&mut runtime, &mut input), id),
        vec![UiActionKind::Closed]
    );
    assert!(!select_open(runtime.scene(), id));
    input.key_input(UiInputKey::Escape, false, false);
    assert!(frame(&mut runtime, &mut input).actions.is_empty());
    assert_eq!(
        action_kinds(&click(&mut runtime, &mut input, trigger), id),
        vec![UiActionKind::Opened]
    );

    let keyboard = select_row(&runtime, id, "Keyboard");
    assert!(
        click(&mut runtime, &mut input, center(keyboard.bounds))
            .actions
            .is_empty()
    );
    assert_eq!(
        select_row(&runtime, id, "Keyboard").semantics.expanded,
        Some(true)
    );
    assert!(!select_row(&runtime, id, "Disabled key").enabled);
    let mouse = select_row(&runtime, id, "Mouse");
    assert_eq!(mouse.semantics.expanded, Some(false));
    assert!(
        click(&mut runtime, &mut input, center(mouse.bounds))
            .actions
            .is_empty()
    );
    assert_eq!(
        select_row(&runtime, id, "Keyboard").semantics.expanded,
        Some(true)
    );
    assert_eq!(
        select_row(&runtime, id, "Mouse").semantics.expanded,
        Some(true)
    );
    assert_eq!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(id)
            .unwrap()
            .semantics
            .value
            .as_deref(),
        Some("Right button")
    );

    input.scroll(Vec2::new(0., -1000.));
    let scrolled = frame(&mut runtime, &mut input);
    assert!(scrolled.wheel_consumed);
    assert!(scrolled.actions.is_empty());
    let left = select_row(&runtime, id, "Left button");
    let chosen = click(&mut runtime, &mut input, center(left.bounds));
    assert_eq!(
        action_kinds(&chosen, id),
        vec![UiActionKind::SelectionChanged]
    );
    assert_eq!(
        chosen
            .actions
            .iter()
            .find(|action| action.source == id)
            .unwrap()
            .value,
        UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text("mouse-left".into()))
        }
    );
    assert!(!select_open(runtime.scene(), id));
}

#[test]
fn select_group_search_preserves_disclosure_and_enter_selects_first_enabled_match() {
    let select = grouped_select();
    let id = select.id();
    let mut runtime = UiRuntime::new(UiScene::new(select));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    key(&mut runtime, &mut input, UiInputKey::Tab);
    assert_eq!(
        action_kinds(&key(&mut runtime, &mut input, UiInputKey::Space), id),
        vec![UiActionKind::Opened]
    );
    assert!(
        key(&mut runtime, &mut input, UiInputKey::Enter)
            .actions
            .is_empty()
    );
    assert_eq!(
        select_row(&runtime, id, "Keyboard").semantics.expanded,
        Some(true)
    );
    key(&mut runtime, &mut input, UiInputKey::ArrowDown);
    assert!(select_row(&runtime, id, "A").focused);
    key(&mut runtime, &mut input, UiInputKey::ArrowDown);
    assert!(select_row(&runtime, id, "C").focused);

    input.insert_text("left");
    frame(&mut runtime, &mut input);
    assert_eq!(select_rows(&runtime, id).len(), 2);
    let label = select_row(&runtime, id, "Mouse").semantics;
    assert_eq!(label.role, SemanticsRole::Group);
    assert_eq!(label.actions, vec![SemanticsActionKind::ScrollIntoView]);
    assert!(select_row(&runtime, id, "Left button").focused);
    for _ in "left".chars() {
        key(&mut runtime, &mut input, UiInputKey::Backspace);
    }
    assert_eq!(
        select_row(&runtime, id, "Keyboard").semantics.expanded,
        Some(true)
    );
    assert_eq!(
        select_row(&runtime, id, "Mouse").semantics.expanded,
        Some(false)
    );
    assert_eq!(
        action_kinds(&escape(&mut runtime, &mut input), id),
        vec![UiActionKind::Closed]
    );
    key(&mut runtime, &mut input, UiInputKey::Space);
    input.insert_text("left");
    frame(&mut runtime, &mut input);
    let chosen = key(&mut runtime, &mut input, UiInputKey::Enter);
    assert_eq!(
        action_kinds(&chosen, id),
        vec![UiActionKind::SelectionChanged]
    );
    assert!(!select_open(runtime.scene(), id));
}

#[test]
fn select_group_semantics_preserve_identity_and_user_state_after_configuration_refresh() {
    let mut select = grouped_select();
    select.set_option_groups(Vec::new());
    select.set_option_groups(vec![
        SelectGroup::new("keyboard", "Keyboard").with_initially_expanded(true),
        SelectGroup::new("mouse", "Mouse"),
    ]);
    select.set_open(true);
    let id = select.id();
    let mut runtime = UiRuntime::new(UiScene::new(select));
    runtime.update(SIZE);
    assert_eq!(
        select_row(&runtime, id, "Keyboard").semantics.expanded,
        Some(true)
    );
    let mouse = select_row(&runtime, id, "Mouse").id;
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: mouse,
        action: SemanticsAction::Expand,
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    let left = select_row(&runtime, id, "Left button").id;
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Select>()
                .unwrap()
                .set_option_groups(vec![
                    SelectGroup::new("mouse", "Pointer"),
                    SelectGroup::new("keyboard", "Keyboard"),
                ]);
        })
        .unwrap();
    assert!(runtime.update(SIZE).actions.is_empty());
    let pointer = select_row(&runtime, id, "Pointer");
    assert_eq!(pointer.id, mouse);
    assert_eq!(pointer.semantics.expanded, Some(true));
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: mouse,
        action: SemanticsAction::Collapse,
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    assert_eq!(
        select_row(&runtime, id, "Pointer").semantics.expanded,
        Some(false)
    );
    assert_eq!(
        select_row(&runtime, id, "Keyboard").semantics.expanded,
        Some(true)
    );
    assert!(!select_rows(&runtime, id).iter().any(|row| row.id == left));
}

#[test]
fn disabled_select_never_arms_the_new_trigger_route_and_programmatic_open_is_silent() {
    let mut select = Select::new(vec![]);
    select.set_options(vec!["one".into()]);
    let id = select.id();
    let mut runtime = UiRuntime::new(UiScene::new(select));
    runtime.update(SIZE);
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            let select = w.as_any_mut().downcast_mut::<Select>().unwrap();
            select.set_open(true);
            select.set_enabled(false);
        })
        .unwrap();
    let output = runtime.update(SIZE);
    assert!(action_kinds(&output, id).is_empty());
    assert!(!select_open(runtime.scene(), id));
    let trigger = center(runtime.scene(), id);
    let mut input = UiInputCollector::default();
    assert!(action_kinds(&click(&mut runtime, &mut input, trigger), id).is_empty());
    assert!(runtime.scene().overlay_manager().entries().is_empty());
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            let select = w.as_any_mut().downcast_mut::<Select>().unwrap();
            select.set_enabled(true);
            select.set_open(true);
        })
        .unwrap();
    assert!(action_kinds(&runtime.update(SIZE), id).is_empty());
    assert!(select_open(runtime.scene(), id));
    assert_eq!(
        action_kinds(&escape(&mut runtime, &mut input), id),
        vec![UiActionKind::Closed]
    );
}

#[test]
fn modal_policy_fields_survive_scene_construction_themes_and_independent_updates() {
    let mut modal = Modal::new(Box::new(Label::new("protected task")));
    modal.set_dismiss_on_escape(false);
    let id = modal.id();
    let mut scene = UiScene::new(modal);
    for theme in [Theme::light(), Theme::dark()] {
        scene.set_theme(theme).unwrap();
        scene.update(SIZE, UiInput::default());
        scene
            .with_widget(id, |w| {
                let policy = w.overlay_descriptor().unwrap().dismiss_policy;
                assert!(!policy.escape);
                assert!(policy.modal_background);
                assert!(
                    !w.semantics()
                        .actions
                        .contains(&SemanticsActionKind::Dismiss)
                );
            })
            .unwrap();
    }
    scene
        .with_widget_mut_preserving_structure(id, |w| {
            let modal = w.as_any_mut().downcast_mut::<Modal>().unwrap();
            modal.set_dismiss_on_background(false);
            modal.set_dismiss_on_escape(true);
        })
        .unwrap();
    scene.set_theme(Theme::light()).unwrap();
    let output = scene.update(SIZE, UiInput::default());
    assert!(action_kinds(&output, id).is_empty());
    scene
        .with_widget(id, |w| {
            let policy = w.overlay_descriptor().unwrap().dismiss_policy;
            assert!(policy.escape);
            assert!(!policy.modal_background);
            assert!(
                w.semantics()
                    .actions
                    .contains(&SemanticsActionKind::Dismiss)
            );
        })
        .unwrap();
}

#[test]
fn modal_complete_style_ownership_can_replace_previous_field_overrides() {
    let mut modal = Modal::new(Box::new(Label::new("custom")));
    modal.set_dismiss_on_escape(false);
    modal.set_dismiss_on_background(false);
    let custom = Color32::from_rgba_unmultiplied(7, 17, 27, 120);
    *modal.style_mut() = ModalStyle {
        overlay_color: custom,
        dismiss_on_escape: true,
        dismiss_on_background: true,
        ..Default::default()
    };
    let id = modal.id();
    let mut scene = UiScene::new(modal);
    scene.set_theme(Theme::light()).unwrap();
    scene
        .with_widget(id, |w| {
            let modal = w.as_any().downcast_ref::<Modal>().unwrap();
            assert_eq!(modal.style().overlay_color, custom);
            assert!(modal.style().dismiss_on_escape);
            assert!(modal.style().dismiss_on_background);
        })
        .unwrap();
}

fn background_and_modal(
    escape_close: bool,
    background_close: bool,
) -> (UiRuntime, WidgetId, WidgetId, WidgetId) {
    let button = Button::new("background");
    let button_id = button.id();
    let mut behind = Popover::new("background popup");
    behind.set_visible(true);
    let behind_id = behind.id();
    let mut modal = Modal::new(Box::new(Label::new("foreground")));
    modal.set_dismiss_on_escape(escape_close);
    modal.set_dismiss_on_background(background_close);
    let modal_id = modal.id();
    let mut root = OverlayPanel::new();
    root.push(
        button,
        OverlaySlot {
            horizontal: Align::Stretch,
            vertical: Align::Stretch,
            ..Default::default()
        },
    )
    .unwrap();
    root.push(behind, OverlaySlot::default()).unwrap();
    root.push(modal, OverlaySlot::default()).unwrap();
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    (runtime, button_id, behind_id, modal_id)
}

#[test]
fn nondismissible_modal_isolates_escape_and_outside_pointer_from_background_overlays() {
    let (mut runtime, button, behind, modal) = background_and_modal(false, false);
    let mut input = UiInputCollector::default();
    let output = escape(&mut runtime, &mut input);
    assert!(output.actions.is_empty());
    assert!(modal_visible(runtime.scene(), modal));
    assert!(popover_visible(runtime.scene(), behind));
    let output = click(&mut runtime, &mut input, Vec2::new(5., 5.));
    for owner in [button, behind, modal] {
        assert!(action_kinds(&output, owner).is_empty());
    }
    assert!(modal_visible(runtime.scene(), modal));
    assert!(popover_visible(runtime.scene(), behind));
}

#[test]
fn modal_background_close_is_one_layer_and_keeps_the_background_popup_unchanged() {
    let (mut runtime, button, behind, modal) = background_and_modal(false, true);
    let mut input = UiInputCollector::default();
    let output = click(&mut runtime, &mut input, Vec2::new(5., 5.));
    assert_eq!(action_kinds(&output, modal), vec![UiActionKind::Dismissed]);
    assert!(action_kinds(&output, behind).is_empty());
    assert!(action_kinds(&output, button).is_empty());
    assert!(!modal_visible(runtime.scene(), modal));
    assert!(popover_visible(runtime.scene(), behind));
}

#[test]
fn nested_popup_escape_closes_one_layer_then_restores_the_pre_modal_focus() {
    for modal_escape in [false, true] {
        let background = Button::new("restore focus");
        let background_id = background.id();
        let mut select = Select::new(vec![]);
        select.set_options(vec!["one".into(), "two".into()]);
        let select_id = select.id();
        let mut modal = Modal::new(Box::new(select));
        modal.set_visible(false);
        modal.set_dismiss_on_escape(modal_escape);
        let modal_id = modal.id();
        let mut root = OverlayPanel::new();
        root.push(background, OverlaySlot::default()).unwrap();
        root.push(modal, OverlaySlot::default()).unwrap();
        let mut runtime = UiRuntime::new(UiScene::new(root));
        runtime.update(SIZE);
        runtime.scene_mut().request_focus(background_id);
        runtime.update(SIZE);
        assert_eq!(runtime.scene().focused_widget(), Some(background_id));
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(modal_id, |w| {
                w.as_any_mut()
                    .downcast_mut::<Modal>()
                    .unwrap()
                    .set_visible(true)
            })
            .unwrap();
        runtime.update(SIZE);
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(select_id, |w| {
                w.as_any_mut()
                    .downcast_mut::<Select>()
                    .unwrap()
                    .set_open(true)
            })
            .unwrap();
        runtime.update(SIZE);
        let mut input = UiInputCollector::default();
        let output = escape(&mut runtime, &mut input);
        assert_eq!(action_kinds(&output, select_id), vec![UiActionKind::Closed]);
        assert!(action_kinds(&output, modal_id).is_empty());
        assert!(modal_visible(runtime.scene(), modal_id));
        assert!(!select_open(runtime.scene(), select_id));
        assert!(
            runtime
                .scene()
                .overlay_manager()
                .entries()
                .iter()
                .all(|entry| entry.owner != select_id),
            "closed popup must retire from the manager before the next input"
        );
        assert!(
            runtime
                .scene()
                .overlay_manager()
                .entries()
                .iter()
                .any(|entry| entry.owner == modal_id)
        );
        let output = escape(&mut runtime, &mut input);
        if modal_escape {
            assert_eq!(
                action_kinds(&output, modal_id),
                vec![UiActionKind::Dismissed]
            );
            assert!(!modal_visible(runtime.scene(), modal_id));
            assert_eq!(runtime.scene().focused_widget(), Some(background_id));
        } else {
            assert!(action_kinds(&output, modal_id).is_empty());
            assert!(modal_visible(runtime.scene(), modal_id));
            assert_ne!(runtime.scene().focused_widget(), Some(background_id));
        }
    }
}

#[test]
fn manager_queries_do_not_skip_modal_or_custom_focus_scope_barriers() {
    for (kind, scope) in [
        (OverlayKind::Modal, false),
        (OverlayKind::CustomModal, false),
        (OverlayKind::CustomPopup, true),
    ] {
        let background = Button::new("background").id();
        let barrier = Button::new("barrier").id();
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(100., 100.));
        let mut manager = OverlayManager::default();
        manager.register(
            background,
            OverlayKind::Select,
            bounds,
            &[],
            OverlayPointerPolicy::BlockAll,
            OverlayDismissPolicy::POPUP,
            false,
        );
        manager.register(
            barrier,
            kind,
            bounds,
            &[],
            OverlayPointerPolicy::BlockAll,
            OverlayDismissPolicy::MANUAL,
            scope,
        );
        manager.finish();
        assert!(manager.topmost_escape_dismissible().is_none(), "{kind:?}");
        assert!(
            manager
                .topmost_outside_pointer_dismissible(Vec2::new(200., 200.))
                .is_none(),
            "{kind:?}"
        );
    }
}

#[test]
fn modal_select_ime_search_escape_and_space_respect_priority_chain() {
    let background = Button::new("before modal");
    let background_id = background.id();
    let select = grouped_select();
    let select_id = select.id();
    let mut modal = Modal::new(Box::new(select));
    modal.set_visible(false);
    modal.set_dismiss_on_escape(true);
    let modal_id = modal.id();
    let mut root = OverlayPanel::new();
    root.push(background, OverlaySlot::default()).unwrap();
    root.push(modal, OverlaySlot::default()).unwrap();
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    runtime.scene_mut().request_focus(background_id);
    runtime.update(SIZE);
    assert_eq!(runtime.scene().focused_widget(), Some(background_id));
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(modal_id, |w| {
            w.as_any_mut()
                .downcast_mut::<Modal>()
                .unwrap()
                .set_visible(true)
        })
        .unwrap();
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    assert_eq!(
        action_kinds(&key(&mut runtime, &mut input, UiInputKey::Space), select_id),
        vec![UiActionKind::Opened]
    );
    // Active IME composition takes priority over Space/Enter/Escape.
    input.preedit_text("zuo", Some((0, 3)));
    frame(&mut runtime, &mut input);
    assert!(key(&mut runtime, &mut input, UiInputKey::Space).actions.is_empty());
    assert!(key(&mut runtime, &mut input, UiInputKey::Enter).actions.is_empty());
    assert!(select_open(runtime.scene(), select_id));
    assert!(modal_visible(runtime.scene(), modal_id));
    // First Escape cancels IME preedit only.
    assert!(escape(&mut runtime, &mut input).actions.is_empty());
    assert!(select_open(runtime.scene(), select_id));
    assert!(modal_visible(runtime.scene(), modal_id));
    // Multi-word search with Space does not prematurely commit/close.
    input.insert_text("left");
    frame(&mut runtime, &mut input);
    assert!(key(&mut runtime, &mut input, UiInputKey::Space).actions.is_empty());
    input.insert_text(" button");
    frame(&mut runtime, &mut input);
    assert!(select_open(runtime.scene(), select_id));
    // Second Escape closes Select, third closes Modal and restores focus.
    assert_eq!(
        action_kinds(&escape(&mut runtime, &mut input), select_id),
        vec![UiActionKind::Closed]
    );
    assert!(modal_visible(runtime.scene(), modal_id));
    assert_eq!(
        action_kinds(&escape(&mut runtime, &mut input), modal_id),
        vec![UiActionKind::Dismissed]
    );
    assert!(!modal_visible(runtime.scene(), modal_id));
    assert_eq!(runtime.scene().focused_widget(), Some(background_id));
}

#[test]
fn modal_close_after_previous_focus_removed_clears_focus_safely() {
    let mut host = VBox::new();
    let background = host.push(Button::new("ephemeral"));
    let host_id = host.id();
    let mut modal = Modal::new(Box::new(Button::new("inside")));
    modal.set_visible(false);
    modal.set_dismiss_on_escape(true);
    let modal_id = modal.id();
    let mut root = OverlayPanel::new();
    root.push(host, OverlaySlot::default()).unwrap();
    root.push(modal, OverlaySlot::default()).unwrap();
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    runtime.scene_mut().request_focus(background);
    runtime.update(SIZE);
    assert_eq!(runtime.scene().focused_widget(), Some(background));
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(modal_id, |w| {
            w.as_any_mut()
                .downcast_mut::<Modal>()
                .unwrap()
                .set_visible(true)
        })
        .unwrap();
    runtime.update(SIZE);
    // Remove the previously focused control while the modal is open.
    runtime
        .scene_mut()
        .with_widget_mut(host_id, |w| {
            w.as_any_mut().downcast_mut::<VBox>().unwrap().clear();
        })
        .unwrap();
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    let output = escape(&mut runtime, &mut input);
    assert_eq!(action_kinds(&output, modal_id), vec![UiActionKind::Dismissed]);
    assert!(!modal_visible(runtime.scene(), modal_id));
    assert_eq!(runtime.scene().focused_widget(), None);
}

#[test]
fn blocking_overlay_prevents_wheel_from_scrolling_background_scroll_view() {
    let mut content = VBox::new();
    for i in 0..30 {
        content.push(Label::new(format!("line-{i}")));
    }
    let scroll = eui::widgets::ScrollView::with_content(Box::new(content));
    let scroll_id = scroll.id();
    let mut modal = Modal::new(Box::new(Label::new("foreground")));
    modal.set_visible(true);
    let mut root = OverlayPanel::new();
    root.push(
        scroll,
        OverlaySlot {
            horizontal: Align::Stretch,
            vertical: Align::Stretch,
            ..Default::default()
        },
    )
    .unwrap();
    root.push(modal, OverlaySlot::default()).unwrap();
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    let before = runtime
        .scene()
        .with_widget(scroll_id, |w| {
            w.as_any()
                .downcast_ref::<eui::widgets::ScrollView>()
                .unwrap()
                .scroll_offset()
        })
        .unwrap();
    let mut input = UiInputCollector::default();
    input.pointer_moved(Vec2::new(10., 10.));
    input.scroll(Vec2::new(0., -180.));
    frame(&mut runtime, &mut input);
    let after = runtime
        .scene()
        .with_widget(scroll_id, |w| {
            w.as_any()
                .downcast_ref::<eui::widgets::ScrollView>()
                .unwrap()
                .scroll_offset()
        })
        .unwrap();
    assert_eq!(after, before);
}
