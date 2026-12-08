//! 描述符、生命周期回执和虚拟语义的公共合同回归。
use eui::*;
use math::{Rect, Vec2};
use std::{any::Any, collections::BTreeMap};

const SIZE: Vec2 = Vec2::new(400., 240.);
fn build(xml: &str) -> DeclarativeUi {
    DeclarativeUi::new_with_theme(
        xml,
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap()
}

#[test]
fn list_and_tabs_consume_declared_disabled_selection_and_page_properties() {
    let mut list = build(
        r#"<ListView id="list" selected="b" disabled="true"><ListItem key="a" label="A"/><ListItem key="b" label="B"/></ListView>"#,
    );
    list.runtime_mut().update(SIZE);
    let id = list.output().id("list").unwrap();
    list.runtime()
        .scene()
        .with_widget(id, |widget| {
            assert!(!widget.widget_state().enabled);
            let list = widget.as_any().downcast_ref::<ListView>().unwrap();
            assert_eq!(list.selected(), Some(list.items()[1].id));
        })
        .unwrap();

    let mut tabs = build(
        r#"<TabView id="tabs" selected-key="b" tab-bar="hidden" disabled="true"><Tab key="a" title="A" disabled="true"><Label text="A"/></Tab><Tab key="b" title="B"><Label text="B"/></Tab></TabView>"#,
    );
    tabs.runtime_mut().update(SIZE);
    let id = tabs.output().id("tabs").unwrap();
    tabs.runtime()
        .scene()
        .with_widget(id, |widget| {
            assert!(!widget.widget_state().enabled);
            let tabs = widget.as_any().downcast_ref::<TabView>().unwrap();
            assert_eq!(tabs.active(), Some(tabs.pages()[1].id()));
            assert!(!tabs.pages()[0].is_enabled());
            assert!(tabs.pages()[1].is_enabled());
        })
        .unwrap();
}

#[test]
fn keyed_descriptors_publish_only_real_properties_and_actions() {
    let registry = WidgetFactoryRegistry::new();
    let list = registry.descriptor("ListView").unwrap();
    for action in [
        UiActionKind::Highlighted,
        UiActionKind::SelectionChanged,
        UiActionKind::Activated,
    ] {
        assert!(list.actions.contains(&action));
    }
    for action in [
        UiActionKind::Expanded,
        UiActionKind::Collapsed,
        UiActionKind::CloseRequested,
    ] {
        assert!(!list.actions.contains(&action));
    }
    let tabs = registry.descriptor("TabView").unwrap();
    for action in [UiActionKind::SelectionChanged, UiActionKind::CloseRequested] {
        assert!(tabs.actions.contains(&action));
    }
    for action in [
        UiActionKind::Expanded,
        UiActionKind::Collapsed,
        UiActionKind::Activated,
    ] {
        assert!(!tabs.actions.contains(&action));
    }
    for descriptor in [list, tabs] {
        assert!(descriptor.properties.iter().any(|key| key == "disabled"));
        for ignored in ["items", "mode", "bind"] {
            assert!(!descriptor.properties.iter().any(|key| key == ignored));
        }
    }
    // 菜单模式及树条目来自各自真实工厂，不再借用列表的伪通用字段。
    let menu = registry.descriptor("Menu").unwrap();
    for key in ["mode", "selectable", "selected-key"] {
        assert!(menu.properties.iter().any(|field| field == key));
    }
    let tree = registry.descriptor("TreeView").unwrap();
    for descriptor in [menu, tree] {
        for ignored in ["items", "disabled", "bind", "selected"] {
            assert!(!descriptor.properties.iter().any(|key| key == ignored));
        }
    }
}

#[test]
fn message_eviction_is_a_typed_lifecycle_notification_not_a_user_edit() {
    let mut messages = Message::new();
    messages.loading("one");
    messages.loading("two");
    messages.advance(0.);
    messages.set_max_count(1);
    let mut scene = UiScene::new(messages);
    let update = scene.update(SIZE, UiInput::default());
    assert_eq!(update.actions.len(), 1);
    assert_eq!(update.actions[0].kind, UiActionKind::Closed);
    assert!(matches!(
        update.actions[0].value,
        UiActionValue::Message {
            reason: Some(eui::widgets::UiCloseReason::Evicted),
            ..
        }
    ));
    assert!(!update.actions.iter().any(|a| matches!(
        a.kind,
        UiActionKind::Submitted | UiActionKind::ValueChanged | UiActionKind::Activated
    )));
    assert!(scene.update(SIZE, UiInput::default()).actions.is_empty());
}

struct VirtualOwner {
    id: WidgetId,
    parent: WidgetId,
    child: WidgetId,
    enabled: bool,
    bounds: Rect,
}
impl VirtualOwner {
    fn new(enabled: bool) -> Self {
        Self {
            id: WidgetId::new_v4(),
            parent: WidgetId::new_v4(),
            child: WidgetId::new_v4(),
            enabled,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        }
    }
}
impl Widget for VirtualOwner {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        SIZE
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, _: &mut Renderer) {}
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if false {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            enabled: self.enabled,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for VirtualOwner {
    fn semantics_children(&self) -> Vec<SemanticsNode> {
        vec![SemanticsNode {
            id: self.parent,
            owner: self.id,
            clips_children: false,
            bounds: self.bounds,
            enabled: false,
            focused: false,
            semantics: WidgetSemantics::with_role(SemanticsRole::Group),
            children: vec![SemanticsNode {
                id: self.child,
                owner: self.id,
                clips_children: false,
                bounds: self.bounds,
                enabled: true,
                focused: false,
                semantics: WidgetSemantics {
                    role: SemanticsRole::Button,
                    actions: vec![SemanticsActionKind::Activate],
                    ..Default::default()
                },
                children: vec![],
            }],
        }]
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &SemanticsAction,
    ) -> Option<WidgetUpdate> {
        (target == self.child && matches!(action, SemanticsAction::Activate)).then(|| {
            WidgetUpdate {
                actions: vec![UiAction::new(self.child, UiActionKind::Activated)],
                ..Default::default()
            }
        })
    }
}

#[test]
fn virtual_item_availability_is_owner_policy_but_owner_disable_remains_a_hard_gate() {
    for enabled in [true, false] {
        let owner = VirtualOwner::new(enabled);
        let parent = owner.parent;
        let child = owner.child;
        let mut runtime = UiRuntime::new(UiScene::new(owner));
        runtime.update(SIZE);
        let tree = runtime.scene().semantics_tree().unwrap();
        assert!(!tree.find(parent).unwrap().enabled);
        assert_eq!(tree.find(child).unwrap().enabled, enabled);
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: child,
            action: SemanticsAction::Activate,
        });
        let frame = runtime.update(SIZE);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.source == child && a.kind == UiActionKind::Activated)
                .count(),
            usize::from(enabled)
        );
    }
}

#[test]
fn typography_user_cancel_restores_the_bound_model_and_does_not_reappear_on_echo() {
    use input::{UiInputCollector, UiInputKey};
    let mut ui = DeclarativeUi::new_with_theme(
        r#"<Typography id="text" editable="true" bind="text"/>"#,
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::from([("text".into(), UiValue::Text("A".into()))]),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap();
    let id = ui.output().id("text").unwrap();
    ui.runtime_mut().update(SIZE);
    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Typography>()
            .unwrap()
            .set_editing(true);
    });
    ui.runtime_mut().focus_widget(id);
    ui.runtime_mut().update(SIZE);
    let mut input = UiInputCollector::default();
    input.commit_text("X");
    let preview = ui
        .runtime_mut()
        .update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    ui.capture_bindings(&preview);
    assert_eq!(ui.view_model()["text"], UiValue::Text("AX".into()));
    input.key_input(UiInputKey::Escape, true, false);
    let cancelled = ui
        .runtime_mut()
        .update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    assert_eq!(
        cancelled
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::Cancelled)
            .count(),
        1
    );
    assert!(!cancelled.actions.iter().any(|a| matches!(
        a.kind,
        UiActionKind::ValueChanged | UiActionKind::Submitted | UiActionKind::EditConfirmed
    )));
    ui.capture_bindings(&cancelled);
    assert_eq!(ui.view_model()["text"], UiValue::Text("A".into()));
    ui.apply_bindings();
    ui.runtime()
        .scene()
        .with_widget(id, |widget| {
            let typography = widget.as_any().downcast_ref::<Typography>().unwrap();
            assert_eq!(typography.text_content(), "A");
            assert!(!typography.is_editing());
        })
        .unwrap();
    // A fresh edit still confirms once after the cancelled lease has retired.
    input.key_input(UiInputKey::Escape, false, false);
    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Typography>()
            .unwrap()
            .set_editing(true);
    });
    input.commit_text("Y");
    let fresh = ui
        .runtime_mut()
        .update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    ui.capture_bindings(&fresh);
    input.key_input(UiInputKey::Enter, true, false);
    let confirmed = ui
        .runtime_mut()
        .update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    ui.capture_bindings(&confirmed);
    assert_eq!(
        confirmed
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::Submitted)
            .count(),
        1
    );
    assert_eq!(ui.view_model()["text"], UiValue::Text("AY".into()));
}
