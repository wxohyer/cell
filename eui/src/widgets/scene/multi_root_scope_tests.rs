//! 真实场景事务覆盖外部根，不授予作者兄弟节点访问。
use super::*;
use crate::widgets::widget::WidgetSurface;
use crate::{
    ActivationFocusPolicy, Button, Modal, OverlayDescriptor, OverlayDismissPolicy,
    OverlayPointerPolicy, SemanticsAction, SemanticsActionRequest, TextInput, UiRuntime, Window,
};
use input::{UiInputCollector, UiInputCommand, UiInputKey};

const SIZE: Vec2 = Vec2::new(600., 400.);

struct TestTree {
    id: WidgetId,
    bounds: Rect,
    children: Vec<(WidgetRef, Rect)>,
}
impl Widget for TestTree {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        SIZE
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
        for (child, bounds) in &mut self.children {
            child.arrange(*bounds);
        }
    }
    fn render(&self, renderer: &mut Renderer) {
        for (child, _) in &self.children {
            renderer.render_widget(child.as_ref());
        }
    }
    fn mark_clean(&mut self) {}
    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        for (child, _) in &self.children {
            visit(child.as_ref());
        }
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        for (child, _) in &mut self.children {
            visit(child.as_mut());
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if true {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
}
struct ScopedWindow {
    id: WidgetId,
    bounds: Rect,
    open: bool,
    roots: Vec<WidgetId>,
    window: Window,
}
impl Widget for ScopedWindow {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        SIZE
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
        self.window.arrange(self.bounds);
    }
    fn render(&self, renderer: &mut Renderer) {
        if self.open {
            renderer.render_widget(&self.window);
        }
    }
    fn mark_clean(&mut self) {}
    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        if self.open {
            visit(&self.window);
        }
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        if self.open {
            visit(&mut self.window);
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if true {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            visibility: {
                if self.open {
                    crate::WidgetVisibility::Visible
                } else {
                    crate::WidgetVisibility::Collapsed
                }
            },
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for ScopedWindow {
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.open.then_some(OverlayDescriptor {
            kind: OverlayKind::CustomWindow,
            bounds: self.bounds,
            pointer_policy: OverlayPointerPolicy::BlockWithin,
            dismiss_policy: OverlayDismissPolicy::MANUAL,
            focus_scope: true,
            portal: true,
            creates_stacking_context: true,
        })
    }
    fn overlay_focus_roots(&self) -> &[WidgetId] {
        &self.roots
    }
}

impl crate::widgets::widget::WidgetSurface for ScopedWindow {
    fn visit_all_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        visit(&self.window);
    }
    fn visit_all_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        visit(&mut self.window);
    }
}
struct Fixture {
    runtime: UiRuntime,
    scope: WidgetId,
    author: WidgetId,
    console: WidgetId,
    stop: WidgetId,
    field: WidgetId,
    dialog: WidgetId,
    dialog_button: WidgetId,
}
fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + height))
}
fn fixture(open: bool) -> Fixture {
    let mut stop = Button::new("Stop");
    stop.set_activation_focus_policy(ActivationFocusPolicy::Preserve);
    let stop_id = stop.id();
    let mut author = TextInput::new();
    author.set_text("author");
    let author_id = author.id();
    let mut console = TextInput::new();
    console.set_text("readonly log");
    console.set_read_only(true);
    let console_id = console.id();
    let mut window = Window::new("Runtime");
    window.set_position(Vec2::new(240., 20.));
    window.set_size(Vec2::new(320., 180.));
    let field = window.content_mut().push(TextInput::new());
    let scope_id = WidgetId::new_v4();
    let scope = ScopedWindow {
        id: scope_id,
        bounds: rect(0., 40., 600., 260.),
        open,
        roots: vec![stop_id, console_id],
        window,
    };
    let dialog_button = Button::new("Other modal");
    let dialog_button_id = dialog_button.id();
    let mut dialog = Modal::new(Box::new(dialog_button));
    dialog.set_visible(false);
    let dialog_id = dialog.id();
    let root = TestTree {
        id: WidgetId::new_v4(),
        bounds: rect(0., 0., 600., 400.),
        children: vec![
            (Box::new(stop), rect(10., 4., 90., 30.)),
            (Box::new(author), rect(10., 80., 190., 40.)),
            (Box::new(console), rect(10., 330., 560., 50.)),
            (Box::new(scope), rect(0., 40., 600., 260.)),
            (Box::new(dialog), rect(0., 0., 600., 400.)),
        ],
    };
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    Fixture {
        runtime,
        scope: scope_id,
        author: author_id,
        console: console_id,
        stop: stop_id,
        field,
        dialog: dialog_id,
        dialog_button: dialog_button_id,
    }
}
fn text(runtime: &UiRuntime, id: WidgetId) -> String {
    runtime
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<TextInput>()
                .unwrap()
                .text()
                .to_owned()
        })
        .unwrap()
}
fn set_open(fixture: &mut Fixture, open: bool) {
    fixture
        .runtime
        .scene_mut()
        .with_widget_mut(fixture.scope, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ScopedWindow>()
                .unwrap()
                .open = open;
        });
}
fn set_dialog(fixture: &mut Fixture, visible: bool) {
    fixture
        .runtime
        .scene_mut()
        .with_widget_mut(fixture.dialog, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Modal>()
                .unwrap()
                .set_visible(visible);
        });
}
fn feed(runtime: &mut UiRuntime, collector: &mut UiInputCollector) -> UiFrame {
    runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.))
}

#[test]
fn multi_root_scope_tab_text_ime_clipboard_and_preserved_stop_use_real_input_frames() {
    let mut f = fixture(true);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.field));
    assert_eq!(
        f.runtime.scene().interaction_keyboard_owner(),
        Some(f.scope)
    );
    let order = f.runtime.scene().navigation_focus_order();
    assert!(order.contains(&f.stop) && order.contains(&f.console) && order.contains(&f.field));
    assert!(!order.contains(&f.author));
    let mut collector = UiInputCollector::default();
    collector.insert_text("run");
    collector.preedit_text("字", Some((0, 3)));
    feed(&mut f.runtime, &mut collector);
    assert_eq!(text(&f.runtime, f.field), "run");
    assert_eq!(
        f.runtime
            .scene()
            .with_widget(f.field, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TextInput>()
                    .unwrap()
                    .preedit()
                    .to_owned()
            })
            .unwrap(),
        "字"
    );
    collector.commit_text("字");
    feed(&mut f.runtime, &mut collector);
    assert_eq!(text(&f.runtime, f.field), "run字");
    f.runtime.pointer_moved(Vec2::new(40., 20.));
    f.runtime.pointer_pressed();
    f.runtime.pointer_released();
    let frame = f.runtime.update(SIZE);
    assert!(frame.actions.iter().any(|action| action.source == f.stop
        && action.kind == super::super::action::UiActionKind::Activated));
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.field));
    assert!(!frame.ui_events.iter().any(|record| record.widget == f.field
        && matches!(&record.event.kind, UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out)));
    // 每次 Tab 都经过保序输入收集器，完整焦点环跳过作者区域。
    let mut seen = HashSet::new();
    for _ in 0..order.len() {
        collector.key_input(UiInputKey::Tab, true, false);
        feed(&mut f.runtime, &mut collector);
        seen.insert(f.runtime.scene().focused_widget().unwrap());
    }
    assert_eq!(seen, order.into_iter().collect());
    f.runtime.focus_widget(f.console);
    f.runtime.update(SIZE);
    collector.command(UiInputCommand::SelectAll);
    collector.command(UiInputCommand::Copy);
    let copied = feed(&mut f.runtime, &mut collector);
    assert_eq!(copied.clipboard_requests.len(), 1);
    assert_eq!(
        copied.clipboard_requests[0].text.as_deref(),
        Some("readonly log")
    );
    assert_eq!(
        f.runtime.scene().clipboard_offer().unwrap().0.widget,
        f.console
    );
    collector.insert_text("forbidden");
    collector.clipboard_command(UiInputCommand::Paste, Some("forbidden".into()));
    collector.key_input(UiInputKey::Delete, true, false);
    feed(&mut f.runtime, &mut collector);
    assert_eq!(text(&f.runtime, f.console), "readonly log");
    assert_eq!(text(&f.runtime, f.author), "author");
}

#[test]
fn multi_root_scope_ax_and_nested_modal_override_restore_external_roots() {
    let mut f = fixture(true);
    let tree = f.runtime.scene().semantics_tree().unwrap();
    assert!(tree.find(f.stop).is_some() && tree.find(f.console).is_some());
    assert!(tree.find(f.field).is_some() && tree.find(f.author).is_none());
    f.runtime.perform_semantics_action(SemanticsActionRequest {
        target: f.console,
        action: SemanticsAction::Focus,
    });
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.console));
    assert!(!f.runtime.scene_mut().request_keyboard_focus(f.author));
    set_dialog(&mut f, true);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.dialog_button));
    assert_eq!(
        f.runtime.scene().interaction_keyboard_owner(),
        Some(f.dialog)
    );
    assert!(
        !f.runtime
            .scene()
            .navigation_focus_order()
            .contains(&f.console)
    );
    assert!(
        f.runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(f.console)
            .is_none()
    );
    f.runtime.focus_widget(f.console);
    f.runtime.perform_semantics_action(SemanticsActionRequest {
        target: f.stop,
        action: SemanticsAction::Activate,
    });
    let frame = f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.dialog_button));
    assert!(!frame.actions.iter().any(|action| action.source == f.stop));
    set_dialog(&mut f, false);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.console));
    // 编辑附加根不能覆盖原作用域恢复租约。
    f.runtime.scene_mut().with_widget_mut(f.scope, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ScopedWindow>()
            .unwrap()
            .roots
            .clear();
    });
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.field));
}

#[test]
fn opening_scope_cancels_existing_author_capture_and_restores_prior_focus_on_close() {
    let mut f = fixture(false);
    assert_eq!(f.runtime.scene().navigation_modal_scope(), None);
    assert_eq!(
        f.runtime.scene().hit_test_widget(Vec2::new(70., 100.)),
        Some(f.author),
        "a closed modal surface must not intercept the initial author gesture"
    );
    f.runtime.pointer_moved(Vec2::new(70., 100.));
    f.runtime.pointer_pressed();
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.author));
    assert!(f.runtime.scene().pointer_router.capture.is_some());
    set_open(&mut f, true);
    f.runtime.pointer_moved(Vec2::new(150., 100.));
    let frame = f.runtime.update(SIZE);
    assert!(frame.ui_events.iter().any(|record| record.widget == f.author
        && record.phase == UiEventPhase::Target
        && matches!(&record.event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Cancel)));
    assert!(!frame.ui_events.iter().any(|record| record.widget == f.author
        && record.phase == UiEventPhase::Target
        && matches!(&record.event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Move)));
    assert!(f.runtime.scene().pointer_router.capture.is_none());
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.field));
    f.runtime.pointer_released();
    f.runtime.update(SIZE);
    set_open(&mut f, false);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.author));
}

#[test]
fn higher_modal_retires_pending_runtime_clipboard_completion() {
    let mut f = fixture(true);
    let mut collector = UiInputCollector::default();
    collector.command(UiInputCommand::Paste);
    let pending = feed(&mut f.runtime, &mut collector);
    assert_eq!(pending.clipboard_requests.len(), 1);
    set_dialog(&mut f, true);
    f.runtime.update(SIZE);
    f.runtime
        .scene_mut()
        .complete_clipboard(pending.clipboard_requests[0].completion(Ok(Some("stale".into()))));
    let completed = f.runtime.update(SIZE);
    assert!(!completed.clipboard_reports.is_empty());
    assert_eq!(text(&f.runtime, f.field), "");
}

#[test]
fn paging_keys_reach_focused_widget_in_order_through_input_collector() {
    let mut f = fixture(true);
    let mut collector = UiInputCollector::default();
    collector.key_input(UiInputKey::PageUp, true, false);
    collector.key_input(UiInputKey::PageDown, true, true);
    let frame = feed(&mut f.runtime, &mut collector);
    let keys = frame
        .ui_events
        .iter()
        .filter_map(|record| {
            if record.widget == f.field
                && record.phase == UiEventPhase::Target
                && let UiEventKind::Key(key) = &record.event.kind
            {
                Some(key.key)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(keys, vec![UiKey::PageUp, UiKey::PageDown]);
    assert_eq!(text(&f.runtime, f.field), "");
}

#[test]
fn permitted_preserving_menu_owns_keyboard_and_escape_only_closes_menu() {
    let mut f = fixture(true);
    let mut menu = crate::Menu::new();
    menu.set_mode(crate::MenuMode::Horizontal);
    menu.set_activation_focus_policy(ActivationFocusPolicy::Preserve);
    menu.push(crate::MenuEntry::SubMenu(
        crate::NavigationSubMenu::new("file", "Menu").with_children([crate::MenuEntry::Item(
            crate::NavigationMenuItem::new("item", "Item"),
        )]),
    ))
    .unwrap();
    let menu_id = menu.id();
    let root_id = f.runtime.scene().root().id();
    f.runtime.scene_mut().with_widget_mut(root_id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<TestTree>()
            .unwrap()
            .children
            .push((Box::new(menu), rect(110., 4., 120., 30.)));
    });
    f.runtime.scene_mut().with_widget_mut(f.scope, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ScopedWindow>()
            .unwrap()
            .roots
            .push(menu_id);
    });
    f.runtime.update(SIZE);
    let open_menu = |runtime: &mut UiRuntime| {
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: crate::virtual_semantics_id(menu_id, "file"),
            action: SemanticsAction::Activate,
        });
        runtime.update(SIZE);
    };
    open_menu(&mut f.runtime);
    assert_eq!(
        f.runtime.scene().interaction_keyboard_owner(),
        Some(menu_id)
    );
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.field));
    let mut collector = UiInputCollector::default();
    collector.commit_text("blocked by menu");
    collector.preedit_text("blocked composition", None);
    collector.command(UiInputCommand::Copy);
    collector.command(UiInputCommand::Paste);
    let captured = feed(&mut f.runtime, &mut collector);
    assert_eq!(text(&f.runtime, f.field), "");
    assert!(captured.clipboard_requests.is_empty());
    collector.key_input(UiInputKey::Escape, true, false);
    feed(&mut f.runtime, &mut collector);
    assert_eq!(
        f.runtime.scene().interaction_keyboard_owner(),
        Some(f.scope)
    );
    assert_eq!(f.runtime.scene().navigation_modal_scope(), Some(f.scope));
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.field));
    open_menu(&mut f.runtime);
    set_dialog(&mut f, true);
    f.runtime.update(SIZE);
    assert_eq!(
        f.runtime.scene().interaction_keyboard_owner(),
        Some(f.dialog)
    );
    // 即使显式指定旧任务内的叶节点，也不能穿透本模态。
    f.runtime.scene_mut().with_widget_mut(f.scope, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ScopedWindow>()
            .unwrap()
            .roots
            .push(f.dialog_button);
    });
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.dialog_button));
}

#[test]
fn external_root_cannot_pierce_another_visible_scope() {
    let mut f = fixture(true);
    let mut window = Window::new("Second task");
    let second_field = window.content_mut().push(TextInput::new());
    let second_id = WidgetId::new_v4();
    let second = ScopedWindow {
        id: second_id,
        bounds: rect(0., 40., 600., 260.),
        open: true,
        roots: vec![f.field, f.console],
        window,
    };
    let root_id = f.runtime.scene().root().id();
    f.runtime.scene_mut().with_widget_mut(root_id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<TestTree>()
            .unwrap()
            .children
            .push((Box::new(second), rect(0., 40., 600., 260.)));
    });
    f.runtime.update(SIZE);
    let order = f.runtime.scene().navigation_focus_order();
    assert!(order.contains(&second_field) && order.contains(&f.console));
    assert!(!order.contains(&f.field));
    f.runtime.focus_widget(f.field);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(second_field));

    // 共同祖先同样不能重新开放旧模态，但独立注册的合法外部根仍然可用。
    f.runtime.scene_mut().with_widget_mut(second_id, |widget| {
        let scope = widget.as_any_mut().downcast_mut::<ScopedWindow>().unwrap();
        scope.roots = vec![root_id, f.console];
    });
    f.runtime.update(SIZE);
    let order = f.runtime.scene().navigation_focus_order();
    assert!(order.contains(&second_field) && order.contains(&f.console));
    assert!(!order.contains(&f.field));
    assert!(!order.contains(&f.author));
    f.runtime.focus_widget(f.field);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(second_field));
    f.runtime.focus_widget(f.console);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.console));
}

fn start_from_author() -> Fixture {
    let mut f = fixture(false);
    f.runtime.focus_widget(f.author);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.author));
    set_open(&mut f, true);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.field));
    f
}
fn focus_console_by_pointer(f: &mut Fixture) {
    let bounds = f
        .runtime
        .scene()
        .with_widget(f.console, |widget| widget.bounds())
        .unwrap();
    f.runtime.pointer_moved((bounds.min + bounds.max) * 0.5);
    f.runtime.pointer_pressed();
    f.runtime.pointer_released();
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.console));
}

#[test]
fn closing_multi_root_scope_keeps_valid_external_descendant_focus_and_clipboard_lease() {
    let mut f = start_from_author();
    // 允许复合输出根，再聚焦真实文本叶节点。
    // 生产 RunOutputPanel 使用相同保留根/叶关系。
    let root_id = f.runtime.scene().root().id();
    let console_root = f
        .runtime
        .scene_mut()
        .with_widget_mut(root_id, |widget| {
            let root = widget.as_any_mut().downcast_mut::<TestTree>().unwrap();
            let index = root
                .children
                .iter()
                .position(|(child, _)| child.id() == f.console)
                .unwrap();
            let (console, bounds) = root.children.remove(index);
            let mut panel = crate::Panel::new();
            panel.set_padding(0.);
            panel.add_child(console);
            let id = panel.id();
            root.children.insert(index, (Box::new(panel), bounds));
            id
        })
        .unwrap();
    f.runtime.scene_mut().with_widget_mut(f.scope, |widget| {
        let scope = widget.as_any_mut().downcast_mut::<ScopedWindow>().unwrap();
        scope
            .roots
            .iter_mut()
            .filter(|root| **root == f.console)
            .for_each(|root| *root = console_root);
    });
    f.runtime.update(SIZE);
    focus_console_by_pointer(&mut f);
    let mut collector = UiInputCollector::default();
    collector.command(UiInputCommand::SelectAll);
    feed(&mut f.runtime, &mut collector);
    let lease = f.runtime.scene().clipboard_offer().unwrap().0;
    // 指针 Stop 是外部动作，保留 Console 焦点。
    f.runtime.pointer_moved(Vec2::new(40., 20.));
    f.runtime.pointer_pressed();
    f.runtime.pointer_released();
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.console));
    set_open(&mut f, false);
    let closed = f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().navigation_modal_scope(), None);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.console));
    assert_eq!(f.runtime.scene().clipboard_offer().unwrap().0, lease);
    assert!(!closed.ui_events.iter().any(|record| record.widget == f.console
        && matches!(&record.event.kind, UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out)));
    collector.command(UiInputCommand::Copy);
    let copied = feed(&mut f.runtime, &mut collector);
    assert_eq!(
        copied.clipboard_requests[0].text.as_deref(),
        Some("readonly log")
    );
}

#[test]
fn closing_multi_root_scope_restores_author_when_external_focus_is_no_longer_enabled() {
    let mut f = start_from_author();
    focus_console_by_pointer(&mut f);
    f.runtime.scene_mut().with_widget_mut(f.console, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<TextInput>()
            .unwrap()
            .set_enabled(false);
    });
    set_open(&mut f, false);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.author));
}

#[test]
fn closing_multi_root_scope_beneath_a_higher_modal_keeps_the_higher_scope_authoritative() {
    let mut f = start_from_author();
    focus_console_by_pointer(&mut f);
    set_dialog(&mut f, true);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.dialog_button));
    set_open(&mut f, false);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().navigation_modal_scope(), Some(f.dialog));
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.dialog_button));
    f.runtime.focus_widget(f.console);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.dialog_button));
    set_dialog(&mut f, false);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.console));
}

#[test]
fn ordinary_single_root_modal_close_still_restores_the_previous_focus() {
    let mut f = fixture(false);
    f.runtime.focus_widget(f.author);
    f.runtime.update(SIZE);
    set_dialog(&mut f, true);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.dialog_button));
    set_dialog(&mut f, false);
    f.runtime.update(SIZE);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.author));
}
