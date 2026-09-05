use eui::*;
use math::Vec2;
const SIZE: Vec2 = Vec2::new(600.0, 360.0);
fn act(runtime: &mut UiRuntime, target: WidgetId, action: SemanticsAction) -> UiFrame {
    runtime.perform_semantics_action(SemanticsActionRequest { target, action });
    runtime.update(SIZE)
}

#[test]
fn button_accessibility_uses_the_normal_single_activation_and_rejects_disabled_targets() {
    let button = Button::new("Execute");
    let id = button.id();
    let mut runtime = UiRuntime::new(UiScene::new(button));
    runtime.update(SIZE);
    let frame = act(&mut runtime, id, SemanticsAction::Activate);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|action| action.source == id && action.kind == UiActionKind::Activated)
            .count(),
        1
    );
    runtime.scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<Button>()
            .unwrap()
            .set_enabled(false)
    });
    assert!(
        act(&mut runtime, id, SemanticsAction::Activate)
            .actions
            .is_empty()
    );
    assert!(
        act(&mut runtime, WidgetId::new_v4(), SemanticsAction::Activate)
            .actions
            .is_empty()
    );
}

#[test]
fn text_value_and_selection_commands_preserve_utf8_and_readonly_contracts() {
    let editor = TextInput::new();
    let id = editor.id();
    let mut runtime = UiRuntime::new(UiScene::new(editor));
    runtime.update(SIZE);
    let frame = act(&mut runtime, id, SemanticsAction::SetValue("a中文b".into()));
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::ValueChanged)
            .count(),
        1
    );
    act(
        &mut runtime,
        id,
        SemanticsAction::SetTextSelection {
            anchor: 1,
            focus: 7,
        },
    );
    let snapshot = runtime.scene().semantics_tree().unwrap();
    assert_eq!(
        snapshot.find(id).unwrap().semantics.text_selection,
        Some((1, 7))
    );
    runtime.scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<TextInput>()
            .unwrap()
            .set_read_only(true)
    });
    assert!(
        act(
            &mut runtime,
            id,
            SemanticsAction::SetValue("blocked".into())
        )
        .actions
        .is_empty()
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
        Some("a中文b")
    );
}

#[test]
fn tree_virtual_children_keep_identity_and_execute_expand_select_activate() {
    let child = TreeNode::new("Child");
    let child_id = child.id;
    let mut parent = TreeNode::new("Parent");
    let parent_id = parent.id;
    parent.children.push(child);
    parent.expanded = false;
    let mut tree = TreeView::new();
    tree.set_roots(vec![parent]);
    let id = tree.id();
    let mut runtime = UiRuntime::new(UiScene::new(tree));
    runtime.update(SIZE);
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(child_id)
            .is_none()
    );
    let expanded = act(&mut runtime, parent_id, SemanticsAction::Expand);
    assert_eq!(
        expanded
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::Expanded)
            .count(),
        1
    );
    assert_eq!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(parent_id)
            .unwrap()
            .children[0]
            .id,
        child_id
    );
    let selected = act(&mut runtime, child_id, SemanticsAction::Focus);
    assert_eq!(
        selected
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::SelectionChanged)
            .count(),
        1
    );
    let activated = act(&mut runtime, child_id, SemanticsAction::Activate);
    assert_eq!(
        activated
            .actions
            .iter()
            .filter(|action| action.source == id && action.kind == UiActionKind::Activated)
            .count(),
        1
    );
    act(&mut runtime, parent_id, SemanticsAction::Collapse);
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(child_id)
            .is_none()
    );
    act(&mut runtime, parent_id, SemanticsAction::Expand);
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(child_id)
            .is_some()
    );
}

#[test]
fn platform_actions_are_interleaved_between_earlier_and_later_text_input() {
    let input = TextInput::new();
    let id = input.id();
    let mut runtime = UiRuntime::new(UiScene::new(input));
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut collector = input::UiInputCollector::default();
    collector.insert_text("earlier");
    runtime.perform_semantics_action_after_input(
        SemanticsActionRequest {
            target: id,
            action: SemanticsAction::SetValue("AX".into()),
        },
        collector.pending_event_count(),
    );
    collector.insert_text("later");
    runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.0));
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
        Some("AXlater")
    );
}

#[test]
fn tab_and_menu_actions_emit_once_and_hidden_virtual_nodes_disappear() {
    let mut tabs = TabView::new();
    tabs.push_page(TabPage::new("First", Label::new("First page")));
    let second = tabs.push_page(TabPage::new("Second", Label::new("Second page")));
    let owner = tabs.id();
    let mut runtime = UiRuntime::new(UiScene::new(tabs));
    runtime.update(SIZE);
    let frame = act(&mut runtime, second.as_uuid(), SemanticsAction::Activate);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::SelectionChanged)
            .count(),
        1
    );
    assert!(
        act(&mut runtime, second.as_uuid(), SemanticsAction::Activate)
            .actions
            .is_empty()
    );
    runtime.scene_mut().with_widget_mut(owner, |w| {
        w.as_any_mut()
            .downcast_mut::<TabView>()
            .unwrap()
            .set_tab_bar_visibility(TabBarVisibility::Hidden)
    });
    runtime.update(SIZE);
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(second.as_uuid())
            .is_none()
    );

    let mut menu = Menu::new();
    menu.push(MenuEntry::SubMenu(
        NavigationSubMenu::new("file", "File").with_children([MenuEntry::item("open", "Open")]),
    ))
    .unwrap();
    let owner = menu.id();
    let file = virtual_semantics_id(owner, "file");
    let open = virtual_semantics_id(owner, "open");
    let mut runtime = UiRuntime::new(UiScene::new(menu));
    runtime.update(SIZE);
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(open)
            .is_none()
    );
    act(&mut runtime, file, SemanticsAction::Expand);
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(open)
            .is_some()
    );
    let frame = act(&mut runtime, open, SemanticsAction::Activate);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::Activated)
            .count(),
        1
    );
    act(&mut runtime, file, SemanticsAction::Collapse);
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(open)
            .is_none()
    );
}

#[test]
fn modal_excludes_background_actions_and_restores_previous_focus_on_dismiss() {
    let mut root = VBox::new();
    let background = root.push(Button::new("Background"));
    let inside = Button::new("Dialog button");
    let inside_id = inside.id();
    let mut dialog = Modal::new(Box::new(inside));
    dialog.set_visible(false);
    let modal = root.push(dialog);
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.focus_widget(background);
    runtime.update(SIZE);
    runtime.scene_mut().with_widget_mut(modal, |w| {
        w.as_any_mut()
            .downcast_mut::<Modal>()
            .unwrap()
            .set_visible(true)
    });
    runtime.update(SIZE);
    let tree = runtime.scene().semantics_tree().unwrap();
    assert!(tree.find(background).is_none());
    assert!(tree.find(inside_id).is_some());
    assert!(
        act(&mut runtime, background, SemanticsAction::Activate)
            .actions
            .is_empty()
    );
    act(&mut runtime, modal, SemanticsAction::Dismiss);
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(modal)
            .is_none()
    );
    assert_eq!(runtime.scene().focused_widget(), Some(background));
}

#[test]
fn autocomplete_accessibility_value_synchronizes_wrapper_once() {
    let editor = AutoComplete::new();
    let outer = editor.id();
    let inner = editor.input_id();
    let mut runtime = UiRuntime::new(UiScene::new(editor));
    runtime.update(SIZE);
    let frame = act(
        &mut runtime,
        inner,
        SemanticsAction::SetValue("无障碍".into()),
    );
    for source in [inner, outer] {
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.source == source && a.kind == UiActionKind::ValueChanged)
                .count(),
            1
        );
    }
    assert_eq!(
        runtime.scene().with_widget(outer, |w| w
            .as_any()
            .downcast_ref::<AutoComplete>()
            .unwrap()
            .text()
            .to_owned()),
        Some("无障碍".into())
    );
}

#[test]
fn scroll_into_view_updates_virtual_child_screen_bounds() {
    let mut tree = TreeView::new();
    let nodes = (0..40)
        .map(|i| TreeNode::new(format!("Row {i}")))
        .collect::<Vec<_>>();
    let last = nodes.last().unwrap().id;
    tree.set_roots(nodes);
    let mut panel = Panel::new();
    panel.push(tree);
    let panel_id = panel.id();
    let mut runtime = UiRuntime::new(UiScene::new(panel));
    runtime.update(SIZE);
    let before = runtime
        .scene()
        .semantics_tree()
        .unwrap()
        .find(last)
        .unwrap()
        .bounds;
    assert!(before.max.y > SIZE.y);
    act(&mut runtime, last, SemanticsAction::ScrollIntoView);
    let after = runtime
        .scene()
        .semantics_tree()
        .unwrap()
        .find(last)
        .unwrap()
        .bounds;
    assert!(after.max.y <= SIZE.y, "{after:?}");
    assert!(after.min.y < before.min.y);
    assert!(
        runtime
            .scene()
            .with_widget(panel_id, |w| w
                .as_any()
                .downcast_ref::<Panel>()
                .unwrap()
                .vertical_scroll_offset())
            .unwrap()
            > 0.0
    );
}
