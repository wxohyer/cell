//! 导航控件的实际输入、辅助技术与声明式禁用合同。
use eui::*;
use input::{UiInputCollector, UiInputKey};
use math::Vec2;
use std::collections::BTreeMap;

const SIZE: Vec2 = Vec2::new(500., 300.);
fn key(runtime: &mut UiRuntime, input: &mut UiInputCollector, key: UiInputKey) -> UiFrame {
    input.key_input(key.clone(), true, false);
    input.key_input(key, false, false);
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.))
}
fn read<T: 'static, R>(runtime: &UiRuntime, id: WidgetId, f: impl FnOnce(&T) -> R) -> R {
    runtime
        .scene()
        .with_widget(id, |w| f(w.as_any().downcast_ref::<T>().unwrap()))
        .unwrap()
}
fn list_fixture() -> (UiRuntime, WidgetId, ListItemId, ListItemId, ListItemId) {
    let first = ListItem::new("one").with_key("one");
    let disabled = ListItem::new("disabled").with_enabled(false);
    let last = ListItem::new("three").with_key("three");
    let ids = (first.id, disabled.id, last.id);
    let list = ListView::from_items([first, disabled, last]);
    let id = list.id();
    let mut runtime = UiRuntime::new(UiScene::new(list));
    runtime.update(SIZE);
    (runtime, id, ids.0, ids.1, ids.2)
}
#[test]
fn list_keyboard_focus_selection_and_activation_are_distinct_and_skip_disabled() {
    let (mut runtime, id, first, _, last) = list_fixture();
    let mut input = UiInputCollector::default();
    key(&mut runtime, &mut input, UiInputKey::Tab);
    assert_eq!(runtime.scene().focused_widget(), Some(id));
    assert_eq!(
        read::<ListView, _>(&runtime, id, ListView::focused_item),
        Some(first)
    );
    let frame = key(&mut runtime, &mut input, UiInputKey::ArrowDown);
    assert_eq!(
        read::<ListView, _>(&runtime, id, ListView::focused_item),
        Some(last)
    );
    assert_eq!(read::<ListView, _>(&runtime, id, ListView::selected), None);
    assert!(
        !frame
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::SelectionChanged)
    );
    let frame = key(&mut runtime, &mut input, UiInputKey::Enter);
    assert_eq!(
        read::<ListView, _>(&runtime, id, ListView::selected),
        Some(last)
    );
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::SelectionChanged)
            .count(),
        1
    );
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::Activated)
            .count(),
        1
    );
    let frame = key(&mut runtime, &mut input, UiInputKey::Space);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::SelectionChanged)
            .count(),
        0
    );
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::Activated)
            .count(),
        1
    );
    key(&mut runtime, &mut input, UiInputKey::Home);
    assert_eq!(
        read::<ListView, _>(&runtime, id, ListView::focused_item),
        Some(first)
    );
    assert_eq!(
        read::<ListView, _>(&runtime, id, ListView::selected),
        Some(last)
    );
}
#[test]
fn list_accessible_focus_is_silent_activate_is_once_and_disable_cancels_press() {
    let (mut runtime, id, first, disabled, last) = list_fixture();
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: last,
        action: SemanticsAction::Focus,
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    assert_eq!(read::<ListView, _>(&runtime, id, ListView::selected), None);
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: disabled,
        action: SemanticsAction::Activate,
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: first,
        action: SemanticsAction::Activate,
    });
    let frame = runtime.update(SIZE);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::Activated)
            .count(),
        1
    );
    let tree = runtime.scene().semantics_tree().unwrap();
    assert_eq!(tree.find(first).unwrap().semantics.selected, Some(true));
    assert_eq!(tree.find(last).unwrap().semantics.selected, Some(false));
    assert!(!tree.find(disabled).unwrap().enabled);
    let point = tree.find(last).unwrap().bounds.min + Vec2::new(5., 5.);
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    runtime.update(SIZE);
    runtime.scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<ListView>()
            .unwrap()
            .set_enabled(false)
    });
    runtime.update(SIZE);
    assert_ne!(runtime.scene().focused_widget(), Some(id));
    runtime.pointer_released();
    assert!(!runtime.update(SIZE).actions.iter().any(|a| matches!(
        a.kind,
        UiActionKind::Activated | UiActionKind::SelectionChanged
    )));
    assert_eq!(
        read::<ListView, _>(&runtime, id, ListView::selected),
        Some(first)
    );
}
#[test]
fn tab_keyboard_focus_is_manual_and_disabled_page_is_skipped() {
    let mut tabs = TabView::new();
    let first = tabs.push_page(TabPage::new("one", Label::new("A")));
    let disabled = tabs.push_page(TabPage::new("disabled", Label::new("B")).with_enabled(false));
    let last = tabs.push_page(TabPage::new("three", Label::new("C")));
    let id = tabs.id();
    let mut runtime = UiRuntime::new(UiScene::new(tabs));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    key(&mut runtime, &mut input, UiInputKey::Tab);
    assert_eq!(runtime.scene().focused_widget(), Some(id));
    key(&mut runtime, &mut input, UiInputKey::ArrowRight);
    assert_eq!(
        read::<TabView, _>(&runtime, id, TabView::focused_tab),
        Some(last)
    );
    assert_eq!(
        read::<TabView, _>(&runtime, id, TabView::active),
        Some(first)
    );
    let frame = key(&mut runtime, &mut input, UiInputKey::Enter);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::SelectionChanged)
            .count(),
        1
    );
    assert_eq!(
        read::<TabView, _>(&runtime, id, TabView::active),
        Some(last)
    );
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: first.as_uuid(),
        action: SemanticsAction::Focus,
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    assert_eq!(
        read::<TabView, _>(&runtime, id, TabView::active),
        Some(last)
    );
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: disabled.as_uuid(),
        action: SemanticsAction::Activate,
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    assert_eq!(
        read::<TabView, _>(&runtime, id, TabView::active),
        Some(last)
    );
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: first.as_uuid(),
        action: SemanticsAction::Activate,
    });
    let frame = runtime.update(SIZE);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::SelectionChanged)
            .count(),
        1
    );
    assert_eq!(
        read::<TabView, _>(&runtime, id, TabView::active),
        Some(first)
    );
}
#[test]
fn collapse_headers_have_stable_individual_keyboard_and_accessible_targets() {
    let mut collapse = Collapse::new();
    collapse
        .add_item(CollapseItem::new("a", "Alpha", Label::new("A")))
        .unwrap();
    let mut disabled = CollapseItem::new("disabled", "Disabled", Label::new("B"));
    disabled.set_trigger(CollapseTrigger::Disabled);
    collapse.add_item(disabled).unwrap();
    collapse
        .add_item(CollapseItem::new("c", "Gamma", Label::new("C")))
        .unwrap();
    let id = collapse.id();
    let mut runtime = UiRuntime::new(UiScene::new(collapse));
    runtime.update(SIZE);
    let gamma = virtual_semantics_id(id, "collapse-header:c");
    let blocked = virtual_semantics_id(id, "collapse-header:disabled");
    assert_eq!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(gamma)
            .unwrap()
            .semantics
            .expanded,
        Some(false)
    );
    let mut input = UiInputCollector::default();
    key(&mut runtime, &mut input, UiInputKey::Tab);
    key(&mut runtime, &mut input, UiInputKey::ArrowDown);
    assert_eq!(
        read::<Collapse, _>(&runtime, id, |c| c.focused_header().map(str::to_owned)),
        Some("c".into())
    );
    let frame = key(&mut runtime, &mut input, UiInputKey::Space);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::Expanded)
            .count(),
        1
    );
    assert_eq!(
        read::<Collapse, _>(&runtime, id, |c| c
            .active_keys()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()),
        vec!["c"]
    );
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: gamma,
        action: SemanticsAction::Expand,
    });
    assert!(
        runtime.update(SIZE).actions.is_empty(),
        "idempotent Expand must not toggle closed"
    );
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: blocked,
        action: SemanticsAction::Activate,
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: gamma,
        action: SemanticsAction::Collapse,
    });
    assert_eq!(
        runtime
            .update(SIZE)
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::Collapsed)
            .count(),
        1
    );
    assert_eq!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(gamma)
            .unwrap()
            .semantics
            .expanded,
        Some(false)
    );
}
#[test]
fn tree_child_enabled_is_identical_for_keyboard_and_accessibility() {
    let child = TreeNode::new("child");
    let child_id = child.id;
    let mut parent = TreeNode::new("disabled parent");
    parent.enabled = false;
    parent.children.push(child);
    let mut tree = TreeView::new();
    tree.add_root(parent);
    let id = tree.id();
    let mut runtime = UiRuntime::new(UiScene::new(tree));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    key(&mut runtime, &mut input, UiInputKey::Tab);
    key(&mut runtime, &mut input, UiInputKey::ArrowDown);
    assert_eq!(
        read::<TreeView, _>(&runtime, id, TreeView::selected),
        Some(child_id)
    );
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(child_id)
            .unwrap()
            .enabled
    );
    runtime.scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<TreeView>()
            .unwrap()
            .set_selected(None)
    });
    runtime.update(SIZE);
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: child_id,
        action: SemanticsAction::Activate,
    });
    let frame = runtime.update(SIZE);
    assert!(
        frame
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::Activated)
    );
    assert_eq!(
        read::<TreeView, _>(&runtime, id, TreeView::selected),
        Some(child_id)
    );
}
#[test]
fn declared_disabled_list_and_tab_roots_match_widget_state_and_focus_gate() {
    for xml in [
        r#"<ListView id="target" disabled="true"><ListItem key="a" label="A"/></ListView>"#,
        r#"<TabView id="target" disabled="true"><Tab key="a" title="A"><Label text="A"/></Tab></TabView>"#,
    ] {
        let mut ui = DeclarativeUi::new_with_theme(
            xml,
            "",
            &WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            Theme::dark(),
            FontAtlas::default(),
        )
        .unwrap();
        ui.runtime_mut().update(SIZE);
        let id = ui.output().id("target").unwrap();
        assert!(
            !ui.runtime()
                .scene()
                .with_widget(id, |w| w.widget_state().enabled)
                .unwrap()
        );
        ui.runtime_mut().focus_widget(id);
        assert!(ui.runtime_mut().update(SIZE).actions.is_empty());
        assert_ne!(ui.runtime().scene().focused_widget(), Some(id));
    }
}

#[test]
fn disabled_tab_allows_silent_host_projection_but_not_user_activation() {
    let mut tabs = TabView::new();
    let first = tabs.push_page(TabPage::new("one", Label::new("A")).with_key("one"));
    let blocked = tabs.push_page(
        TabPage::new("disabled", Label::new("B"))
            .with_key("disabled")
            .with_enabled(false),
    );
    let id = tabs.id();
    let mut runtime = UiRuntime::new(UiScene::new(tabs));
    runtime.update(SIZE);
    runtime.scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<TabView>()
            .unwrap()
            .set_active(blocked);
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    assert_eq!(
        read::<TabView, _>(&runtime, id, TabView::active),
        Some(blocked)
    );
    runtime.scene_mut().with_widget_mut(id, |w| {
        let tabs = w.as_any_mut().downcast_mut::<TabView>().unwrap();
        tabs.set_active(first);
        assert!(tabs.set_active_key("disabled"));
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    assert_eq!(
        read::<TabView, _>(&runtime, id, TabView::active),
        Some(blocked)
    );
    runtime.scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<TabView>()
            .unwrap()
            .set_active(first);
    });
    runtime.update(SIZE);
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: blocked.as_uuid(),
        action: SemanticsAction::Activate,
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    assert_eq!(
        read::<TabView, _>(&runtime, id, TabView::active),
        Some(first)
    );
    let blocked_node = runtime
        .scene()
        .semantics_tree()
        .unwrap()
        .find(blocked.as_uuid())
        .unwrap()
        .clone();
    assert!(!blocked_node.enabled);
    let point = (blocked_node.bounds.min + blocked_node.bounds.max) * 0.5;
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    runtime.pointer_released();
    assert!(
        !runtime
            .update(SIZE)
            .actions
            .iter()
            .any(|action| action.kind == UiActionKind::SelectionChanged)
    );
    assert_eq!(
        read::<TabView, _>(&runtime, id, TabView::active),
        Some(first)
    );
}

struct KeyAncestor {
    id: WidgetId,
    child: Box<dyn Widget>,
    bounds: math::Rect,
    bubbled: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}
impl Widget for KeyAncestor {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.child.preferred_size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = math::Rect::from_min_max(origin, origin + size);
        self.child.layout(origin, size);
    }
    fn bounds(&self) -> math::Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.render_widget(self.child.as_ref());
    }
    fn mark_clean(&mut self) {
        self.child.mark_clean();
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.child.as_ref());
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.child.as_mut());
    }
    fn handle_event(&mut self, context: &mut EventContext<'_>, event: &UiEvent) {
        if context.phase() == UiEventPhase::Bubble && matches!(event.kind, UiEventKind::Key(_)) {
            self.bubbled
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.child.is_dirty() {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
}
#[test]
fn handled_navigation_stops_at_focused_control_but_unknown_and_modified_keys_bubble() {
    let mut tabs = TabView::new();
    tabs.push_page(TabPage::new("one", Label::new("A")));
    tabs.push_page(TabPage::new("two", Label::new("B")));
    let mut collapse = Collapse::new();
    collapse
        .add_item(CollapseItem::new("one", "One", Label::new("A")))
        .unwrap();
    collapse
        .add_item(CollapseItem::new("two", "Two", Label::new("B")))
        .unwrap();
    for (child, navigation) in [
        (
            Box::new(ListView::from_items([
                ListItem::new("one"),
                ListItem::new("two"),
            ])) as Box<dyn Widget>,
            UiInputKey::ArrowDown,
        ),
        (Box::new(tabs) as Box<dyn Widget>, UiInputKey::ArrowRight),
        (Box::new(collapse) as Box<dyn Widget>, UiInputKey::ArrowDown),
    ] {
        let id = child.id();
        let bubbled = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let parent = KeyAncestor {
            id: WidgetId::new_v4(),
            child,
            bounds: math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            bubbled: bubbled.clone(),
        };
        let mut runtime = UiRuntime::new(UiScene::new(parent));
        runtime.update(SIZE);
        let mut input = UiInputCollector::default();
        key(&mut runtime, &mut input, UiInputKey::Tab);
        assert_eq!(runtime.scene().focused_widget(), Some(id));
        key(&mut runtime, &mut input, navigation.clone());
        assert_eq!(
            bubbled.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "handled direction must not activate ancestor shortcuts"
        );
        key(&mut runtime, &mut input, UiInputKey::Enter);
        assert_eq!(
            bubbled.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "handled activation must not activate ancestor shortcuts"
        );
        key(&mut runtime, &mut input, UiInputKey::Backspace);
        assert_eq!(
            bubbled.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "unhandled key remains available to ancestor"
        );
        let focused_before = runtime
            .scene()
            .semantics_tree()
            .and_then(|tree| tree.find(id).cloned());
        let frame = runtime.scene_mut().update_with_event(
            SIZE,
            UiInput::default(),
            UiEventKind::Key(UiKeyEvent {
                key: if navigation == UiInputKey::ArrowRight {
                    UiKey::ArrowRight
                } else {
                    UiKey::ArrowDown
                },
                repeat_count: 1,
                modifiers: input::UiModifiers {
                    control: true,
                    ..Default::default()
                },
            }),
        );
        assert_eq!(
            bubbled.load(std::sync::atomic::Ordering::Relaxed),
            2,
            "modified shortcut must reach ancestor"
        );
        assert!(frame.actions.is_empty());
        assert_eq!(
            runtime
                .scene()
                .semantics_tree()
                .and_then(|tree| tree.find(id).cloned()),
            focused_before
        );
    }
}

#[test]
fn list_and_tree_page_keys_move_by_page_skip_disabled_and_stop_propagation() {
    // 25 items so PageDown jumps by a page (10) instead of directly to the end.
    let mut items = (0..25)
        .map(|i| ListItem::new(format!("row-{i}")).with_enabled(i != 10))
        .collect::<Vec<_>>();
    let item_ids = items.iter().map(|item| item.id).collect::<Vec<_>>();
    let list = ListView::from_items(items.drain(..));
    let list_id = list.id();
    let bubbled = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let parent = KeyAncestor {
        id: WidgetId::new_v4(),
        child: Box::new(list),
        bounds: math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        bubbled: bubbled.clone(),
    };
    let mut runtime = UiRuntime::new(UiScene::new(parent));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    key(&mut runtime, &mut input, UiInputKey::Tab);
    assert_eq!(
        read::<ListView, _>(&runtime, list_id, ListView::focused_item),
        Some(item_ids[0])
    );
    key(&mut runtime, &mut input, UiInputKey::PageDown);
    assert_eq!(
        read::<ListView, _>(&runtime, list_id, ListView::focused_item),
        Some(item_ids[11]),
        "disabled row 10 is skipped so enabled index 10 is item 11"
    );
    key(&mut runtime, &mut input, UiInputKey::PageDown);
    assert_eq!(
        read::<ListView, _>(&runtime, list_id, ListView::focused_item),
        Some(item_ids[21])
    );
    key(&mut runtime, &mut input, UiInputKey::PageDown);
    assert_eq!(
        read::<ListView, _>(&runtime, list_id, ListView::focused_item),
        Some(item_ids[24])
    );
    key(&mut runtime, &mut input, UiInputKey::PageUp);
    assert_eq!(
        read::<ListView, _>(&runtime, list_id, ListView::focused_item),
        Some(item_ids[14])
    );
    assert_eq!(bubbled.load(std::sync::atomic::Ordering::Relaxed), 0);

    let mut tree = TreeView::new();
    let mut node_ids = Vec::new();
    for i in 0..25 {
        let mut node = TreeNode::new(format!("node-{i}"));
        node.enabled = i != 10;
        node_ids.push(node.id);
        tree.add_root(node);
    }
    let tree_id = tree.id();
    let bubbled = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let parent = KeyAncestor {
        id: WidgetId::new_v4(),
        child: Box::new(tree),
        bounds: math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        bubbled: bubbled.clone(),
    };
    let mut runtime = UiRuntime::new(UiScene::new(parent));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    key(&mut runtime, &mut input, UiInputKey::Tab);
    key(&mut runtime, &mut input, UiInputKey::Home);
    assert_eq!(
        read::<TreeView, _>(&runtime, tree_id, TreeView::selected),
        Some(node_ids[0])
    );
    key(&mut runtime, &mut input, UiInputKey::PageDown);
    assert_eq!(
        read::<TreeView, _>(&runtime, tree_id, TreeView::selected),
        Some(node_ids[11])
    );
    key(&mut runtime, &mut input, UiInputKey::PageUp);
    assert_eq!(
        read::<TreeView, _>(&runtime, tree_id, TreeView::selected),
        Some(node_ids[0])
    );
    assert_eq!(bubbled.load(std::sync::atomic::Ordering::Relaxed), 0);
}

#[test]
fn tree_handled_navigation_stops_propagation_and_modified_keys_bubble() {
    let child = TreeNode::new("child");
    let mut root = TreeNode::new("root");
    root.children.push(child);
    let mut tree = TreeView::new();
    tree.add_root(root);
    let tree_id = tree.id();
    let bubbled = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let parent = KeyAncestor {
        id: WidgetId::new_v4(),
        child: Box::new(tree),
        bounds: math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        bubbled: bubbled.clone(),
    };
    let mut runtime = UiRuntime::new(UiScene::new(parent));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    key(&mut runtime, &mut input, UiInputKey::Tab);
    for nav in [
        UiInputKey::ArrowDown,
        UiInputKey::ArrowRight,
        UiInputKey::ArrowLeft,
        UiInputKey::Home,
        UiInputKey::End,
        UiInputKey::Enter,
        UiInputKey::Space,
    ] {
        key(&mut runtime, &mut input, nav);
    }
    assert_eq!(
        bubbled.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "handled tree navigation and activation must not bubble to ancestor shortcuts"
    );
    let before = read::<TreeView, _>(&runtime, tree_id, TreeView::selected);
    runtime.scene_mut().update_with_event(
        SIZE,
        UiInput::default(),
        UiEventKind::Key(UiKeyEvent {
            key: UiKey::ArrowDown,
            repeat_count: 1,
            modifiers: input::UiModifiers {
                control: true,
                ..Default::default()
            },
        }),
    );
    assert_eq!(
        bubbled.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "modified shortcut must reach ancestor"
    );
    assert_eq!(
        read::<TreeView, _>(&runtime, tree_id, TreeView::selected),
        before
    );
}
