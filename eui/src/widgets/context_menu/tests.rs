use super::*;
use crate::widgets::widget::BoundedSemanticsWidget;

#[test]
fn virtual_context_items_match_keyboard_and_pointer_actions_and_expire_when_reopened() {
    let mut menu = ContextMenu::themed();
    let item = menu.add_item(MenuItem::new("Open"));
    let mut disabled = MenuItem::new("Disabled");
    disabled.enabled = false;
    menu.add_item(disabled);
    menu.layout(Vec2::new(10., 20.), menu.preferred_size());
    menu.set_visible(true);
    let nodes = menu.semantics_children();
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0].bounds, menu.item_bounds(0).unwrap());
    assert_eq!(nodes[0].owner, menu.id());
    assert!(!nodes[1].enabled);
    assert!(
        menu.perform_semantics_action(nodes[1].id, &crate::SemanticsAction::Activate)
            .is_none()
    );
    let semantic = menu
        .perform_semantics_action(nodes[0].id, &crate::SemanticsAction::Activate)
        .unwrap();
    let keyboard = menu.apply_event_state(
        EventState {
            focus: true,
            text_edit: Some(super::super::widget::TextEditState {
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        0.,
        MotionTheme::default(),
    );
    let bounds = menu.item_bounds(0).unwrap();
    let pointer = menu.apply_event_state(
        EventState {
            pointer: Some(super::super::widget::PointerState {
                position: (bounds.min + bounds.max) * 0.5,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        },
        0.,
        MotionTheme::default(),
    );
    assert_eq!(semantic.actions, keyboard.actions);
    assert_eq!(semantic.actions, pointer.actions);
    assert!(semantic.actions.iter().any(|action| action.kind
        == UiActionKind::SelectionChanged
        && action.value
            == UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::StableId(item))
            }));
    menu.set_visible(false);
    assert!(
        menu.perform_semantics_action(nodes[0].id, &crate::SemanticsAction::Activate)
            .is_none()
    );
    menu.set_visible(true);
    assert_ne!(menu.semantics_children()[0].id, nodes[0].id);
    assert!(
        menu.perform_semantics_action(nodes[0].id, &crate::SemanticsAction::Activate)
            .is_none()
    );
}

#[test]
fn actual_scene_dispatches_virtual_menu_activate_and_rejects_hidden_or_expired_items() {
    let mut menu = ContextMenu::themed();
    menu.add_item(MenuItem::new("Run"));
    menu.set_visible(true);
    let id = menu.id();
    let mut runtime = crate::UiRuntime::new(crate::UiScene::new(menu));
    let size = Vec2::new(240., 140.);
    runtime.update(size);
    let target = runtime.scene().semantics_tree().unwrap().children[0].id;
    runtime.perform_semantics_action(crate::SemanticsActionRequest {
        target,
        action: crate::SemanticsAction::Activate,
    });
    let frame = runtime.update(size);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::SelectionChanged)
            .count(),
        1
    );
    runtime.scene_mut().with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ContextMenu>()
            .unwrap()
            .set_visible(false)
    });
    runtime.update(size);
    runtime.perform_semantics_action(crate::SemanticsActionRequest {
        target,
        action: crate::SemanticsAction::Activate,
    });
    assert!(runtime.update(size).actions.is_empty());
}

#[test]
fn grouped_context_menu_switches_between_horizontal_and_vertical_by_width() {
    let mut menu = ContextMenu::themed();
    menu.set_items(vec![
        MenuItem::group_heading("Interpolation"),
        MenuItem::new("Constant"),
        MenuItem::new("Linear"),
        MenuItem::column_break(),
        MenuItem::group_heading("Easing"),
        MenuItem::new("Sinusoidal"),
        MenuItem::new("Quadratic"),
        MenuItem::column_break(),
        MenuItem::group_heading("Dynamic"),
        MenuItem::new("Back"),
        MenuItem::new("Bounce"),
    ])
    .unwrap();
    menu.set_visible(true);

    // 宽视口：三列横向平铺
    menu.layout(Vec2::ZERO, Vec2::new(1000.0, 600.0));
    let col0 = menu.item_bounds(1).unwrap();
    let col1 = menu.item_bounds(5).unwrap();
    let col2 = menu.item_bounds(9).unwrap();
    assert!(col1.min.x > col0.max.x);
    assert!(col2.min.x > col1.max.x);
    assert_eq!(col0.min.y, col1.min.y);
    assert_eq!(col1.min.y, col2.min.y);

    // 窄视口：自动降级为纵向分组堆叠
    menu.layout(Vec2::ZERO, Vec2::new(260.0, 600.0));
    let v0 = menu.item_bounds(1).unwrap();
    let v1 = menu.item_bounds(5).unwrap();
    let v2 = menu.item_bounds(9).unwrap();
    assert_eq!(v0.min.x, v1.min.x);
    assert_eq!(v1.min.x, v2.min.x);
    assert!(v1.min.y > v0.max.y);
    assert!(v2.min.y > v1.max.y);
}

#[test]
fn managed_context_menu_follows_runtime_theme() {
    let mut menu = ContextMenu::themed();
    menu.apply_theme(&Theme::light());
    assert_eq!(menu.style().background, Theme::light().palette.elevated);
    assert_eq!(menu.style().text_color, Theme::light().palette.text);
}

