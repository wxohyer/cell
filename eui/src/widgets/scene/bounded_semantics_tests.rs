use super::*;
use crate::widgets::widget::BoundedSemanticsWidget;
use crate::{
    Button, GuardedSemanticsAction, Label, Select, SelectOption, SemanticsAction,
    SemanticsActionRequest, SemanticsDispatchStatus as Status, SemanticsDispatchTicket,
    SemanticsRejection as Reject, TextInput, UiActionKind, UiRuntime, WidgetSemantics,
};
use std::cell::Cell;
const SIZE: Vec2 = Vec2::new(600., 400.);
fn empty(runtime: &mut UiRuntime) -> UiFrame {
    runtime.update_with_input(
        SIZE,
        &input::UiInputCollector::default().next_frame_with_delta(None, 0.),
    )
}
fn queue(
    runtime: &mut UiRuntime,
    root: WidgetId,
    target: WidgetId,
    action: SemanticsAction,
    validate: Box<dyn Fn(&UiScene) -> Result<(), Reject>>,
) -> SemanticsDispatchTicket {
    let limits = SemanticsLimits::default();
    let expected_snapshot = runtime
        .scene()
        .semantics_subtree_bounded(root, limits)
        .unwrap();
    runtime
        .perform_guarded_semantics_action_after_input(
            SemanticsActionRequest { target, action },
            0,
            GuardedSemanticsAction {
                root,
                expected_snapshot,
                limits,
                validate,
            },
        )
        .unwrap()
}
fn button_runtime() -> (UiRuntime, WidgetId, WidgetId) {
    let mut root = crate::VBox::new();
    let root_id = root.id();
    let button = root.push(Button::new("Confirm"));
    let mut runtime = UiRuntime::new(UiScene::new(root));
    empty(&mut runtime);
    (runtime, root_id, button)
}

#[cfg(feature = "retainer")]
#[test]
fn retainer_bounded_inspection_and_dispatch_follow_the_live_child() {
    for clip in [true, false] {
        let button = Button::new("Confirm");
        let target = button.id();
        let mut panel = crate::RetainerPanel::new(Box::new(button));
        panel.set_clip_content(clip);
        let root = panel.id();
        let mut runtime = UiRuntime::new(UiScene::new(panel));
        empty(&mut runtime);
        empty(&mut runtime);
        let scene = runtime.scene();
        let tree = scene
            .semantics_subtree_bounded(root, SemanticsLimits::default())
            .unwrap();
        let leaf = scene
            .semantics_subtree_bounded(target, SemanticsLimits::default())
            .unwrap();
        assert_eq!(tree.nodes.len(), 2);
        assert_eq!(tree.nodes[1].id, target);
        assert_eq!(tree.nodes[1].clip, clip.then_some(tree.nodes[0].bounds));
        assert_eq!(leaf.nodes[0].clip, tree.nodes[1].clip);
        assert_eq!(
            scene.semantics_subtree_bounded(
                target,
                SemanticsLimits {
                    scanned_children: 0,
                    ..Default::default()
                }
            ),
            Err(Error::BudgetExceeded)
        );
        let ticket = queue(
            &mut runtime,
            target,
            target,
            SemanticsAction::Activate,
            Box::new(|_| Ok(())),
        );
        let frame = empty(&mut runtime);
        assert!(frame.contains_semantics_dispatch(&ticket));
        assert!(matches!(ticket.status(), Status::Dispatched { .. }));
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.source == target && action.kind == UiActionKind::Activated)
                .count(),
            1
        );
    }
}

#[test]
fn bounded_select_uses_real_keys_and_shared_action_route_once() {
    let mut root = crate::VBox::new();
    let root_id = root.id();
    let select = root.push(Select::from_options(vec![
        SelectOption::new("stop", "中止"),
        SelectOption::new("capture", "捕获"),
    ]));
    let button = root.push(Button::new("Confirm"));
    let mut runtime = UiRuntime::new(UiScene::new(root));
    empty(&mut runtime);
    let snapshot = runtime
        .scene()
        .semantics_subtree_bounded(root_id, Default::default())
        .unwrap();
    assert_eq!(
        snapshot
            .options
            .iter()
            .map(|option| option.key.as_str())
            .collect::<Vec<_>>(),
        ["stop", "capture"]
    );
    assert!(
        snapshot
            .options
            .iter()
            .all(|option| option.target.is_none())
    );
    let ticket = queue(
        &mut runtime,
        root_id,
        select,
        SemanticsAction::SetValue("capture".into()),
        Box::new(|_| Ok(())),
    );
    assert_eq!(ticket.status(), Status::Pending);
    let frame = empty(&mut runtime);
    assert!(frame.contains_semantics_dispatch(&ticket));
    assert!(matches!(ticket.status(), Status::Dispatched { .. }));
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::SelectionChanged)
            .count(),
        1
    );
    assert_eq!(
        runtime.scene().with_widget(select, |widget| widget
            .as_any()
            .downcast_ref::<Select>()
            .unwrap()
            .value()
            .map(str::to_owned)),
        Some(Some("capture".into()))
    );
    let ticket = queue(
        &mut runtime,
        root_id,
        button,
        SemanticsAction::Activate,
        Box::new(|_| Ok(())),
    );
    let frame = empty(&mut runtime);
    assert!(frame.contains_semantics_dispatch(&ticket));
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::Activated)
            .count(),
        1
    );
    assert!(!empty(&mut runtime).contains_semantics_dispatch(&ticket));
    ticket.cancel();
    assert!(matches!(ticket.status(), Status::Dispatched { .. }));
}
#[test]
fn bounded_guards_recheck_live_authority_and_current_snapshot() {
    let (mut runtime, root, button) = button_runtime();
    let permitted = Rc::new(Cell::new(true));
    let checked = permitted.clone();
    let ticket = queue(
        &mut runtime,
        root,
        button,
        SemanticsAction::Activate,
        Box::new(move |_| checked.get().then_some(()).ok_or(Reject::PermissionDenied)),
    );
    permitted.set(false);
    let frame = empty(&mut runtime);
    assert!(frame.contains_semantics_dispatch(&ticket));
    assert_eq!(ticket.status(), Status::Rejected(Reject::PermissionDenied));
    assert!(frame.actions.is_empty());
    let ticket = queue(
        &mut runtime,
        root,
        button,
        SemanticsAction::Activate,
        Box::new(|_| Ok(())),
    );
    runtime.scene_mut().with_widget_mut(button, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Button>()
            .unwrap()
            .set_enabled(false)
    });
    let frame = empty(&mut runtime);
    assert!(frame.actions.is_empty());
    assert_eq!(ticket.status(), Status::Rejected(Reject::SnapshotChanged));
}
#[test]
fn bounded_cancellation_retains_queue_slot_and_drop_revokes_pending() {
    let (mut runtime, root, button) = button_runtime();
    let snapshot = runtime
        .scene()
        .semantics_subtree_bounded(root, Default::default())
        .unwrap();
    let ticket = queue(
        &mut runtime,
        root,
        button,
        SemanticsAction::Activate,
        Box::new(|_| Ok(())),
    );
    ticket.cancel();
    assert!(runtime.has_pending_input_transactions());
    assert!(matches!(
        runtime.perform_guarded_semantics_action_after_input(
            SemanticsActionRequest {
                target: button,
                action: SemanticsAction::Activate
            },
            0,
            GuardedSemanticsAction {
                root,
                expected_snapshot: snapshot,
                limits: Default::default(),
                validate: Box::new(|_| Ok(()))
            }
        ),
        Err(crate::SemanticsQueueError::Busy)
    ));
    let frame = empty(&mut runtime);
    assert!(frame.contains_semantics_dispatch(&ticket));
    assert!(frame.actions.is_empty());
    assert!(!runtime.has_pending_input_transactions());
    let ticket = queue(
        &mut runtime,
        root,
        button,
        SemanticsAction::Activate,
        Box::new(|_| Ok(())),
    );
    drop(runtime);
    assert_eq!(ticket.status(), Status::Rejected(Reject::GuardExpired));
}
#[test]
fn bounded_mixed_device_imperative_and_ax_inputs_reject_only_guarded_action() {
    for mode in 0..3 {
        let (mut runtime, root, button) = button_runtime();
        let ticket = queue(
            &mut runtime,
            root,
            button,
            SemanticsAction::Activate,
            Box::new(|_| panic!("mixed input must not invoke guard")),
        );
        let mut collector = input::UiInputCollector::default();
        match mode {
            0 => collector.key_input(input::UiInputKey::Tab, true, false),
            1 => runtime.focus_widget(button),
            _ => runtime.perform_semantics_action_after_input(
                SemanticsActionRequest {
                    target: button,
                    action: SemanticsAction::Activate,
                },
                0,
            ),
        }
        let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.));
        assert!(frame.contains_semantics_dispatch(&ticket));
        assert_eq!(ticket.status(), Status::Rejected(Reject::InputConflict));
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.kind == UiActionKind::Activated)
                .count(),
            usize::from(mode == 2)
        );
        if mode == 1 {
            assert_eq!(runtime.scene().focused_widget(), Some(button));
        }
    }
}
#[test]
fn bounded_allocations_check_text_option_count_and_unknown_widgets_before_legacy_calls() {
    let label = Label::new("x".repeat(4097));
    let mut budget = SemanticsBudget::new(Default::default());
    assert_eq!(
        label.bounded_semantics(&mut budget),
        Err(Error::BudgetExceeded)
    );
    assert_eq!(budget.strings, 0);
    let select = Select::new((0..65).map(|index| index.to_string()).collect());
    assert!(matches!(
        select.bounded_select_options(&mut budget),
        Err(Error::BudgetExceeded)
    ));
    assert_eq!(budget.strings, 0);
    let legacy_calls = Rc::new(Cell::new(0));
    let mut runtime = UiRuntime::new(UiScene::new(Unknown(
        Button::new("unknown"),
        legacy_calls.clone(),
    )));
    empty(&mut runtime);
    legacy_calls.set(0);
    let root = runtime.scene().root().id();
    assert_eq!(
        runtime
            .scene()
            .with_widget_bounded(root, Default::default(), |widget| widget.id())
            .unwrap(),
        root
    );
    assert!(matches!(
        runtime
            .scene()
            .semantics_subtree_bounded(root, Default::default()),
        Err(Error::UnsupportedWidget)
    ));
    assert_eq!(
        legacy_calls.get(),
        0,
        "unknown legacy allocators were not called"
    );
}
struct Unknown(Button, Rc<Cell<usize>>);
impl Widget for Unknown {
    fn id(&self) -> WidgetId {
        self.0.id()
    }
    fn bounds(&self) -> Rect {
        self.0.bounds()
    }
    fn preferred_size(&self) -> Vec2 {
        self.0.preferred_size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.0.layout(origin, size);
    }
    fn render(&self, renderer: &mut Renderer) {
        self.0.render(renderer);
    }
    fn mark_clean(&mut self) {}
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
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Unknown {
    fn semantics(&self) -> WidgetSemantics {
        self.1.set(self.1.get() + 1);
        WidgetSemantics::default()
    }
    fn semantics_children(&self) -> Vec<SemanticsNode> {
        self.1.set(self.1.get() + 1);
        Vec::new()
    }
}
#[test]
fn bounded_sensitive_text_never_copies_secret_and_options_fail_closed() {
    let mut input = TextInput::new();
    input.set_password(true);
    input.set_text("secret".repeat(1000));
    let mut budget = SemanticsBudget::new(SemanticsLimits {
        string_bytes: 1,
        total_string_bytes: 1,
        ..Default::default()
    });
    let semantics = input.bounded_semantics(&mut budget).unwrap();
    assert!(semantics.sensitive);
    assert!(semantics.value.is_none());
    assert!(semantics.text_selection.is_none());
    assert_eq!(budget.strings, 0);
    let mut runtime = UiRuntime::new(UiScene::new(Sensitive(Button::new("private"))));
    empty(&mut runtime);
    let root = runtime.scene().root().id();
    let snapshot = runtime
        .scene()
        .semantics_subtree_bounded(root, Default::default())
        .unwrap();
    assert!(snapshot.options.is_empty());
}
struct Sensitive(Button);
impl Widget for Sensitive {
    fn id(&self) -> WidgetId {
        self.0.id()
    }
    fn bounds(&self) -> Rect {
        self.0.bounds()
    }
    fn preferred_size(&self) -> Vec2 {
        self.0.preferred_size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.0.layout(origin, size);
    }
    fn render(&self, renderer: &mut Renderer) {
        self.0.render(renderer);
    }
    fn mark_clean(&mut self) {}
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
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Sensitive {
    fn bounded_semantics(&self, _: &mut SemanticsBudget) -> Result<WidgetSemantics, Error> {
        Ok(WidgetSemantics {
            sensitive: true,
            ..Default::default()
        })
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }
    fn bounded_select_options(
        &self,
        _: &mut SemanticsBudget,
    ) -> Result<Vec<crate::SemanticsSelectOption>, Error> {
        panic!("sensitive options must never be read or copied")
    }
}

struct Ancestor {
    child: crate::VBox,
    id: WidgetId,
    enabled: Rc<Cell<bool>>,
    visibility: Rc<Cell<crate::WidgetVisibility>>,
    slot_clip: Option<Rect>,
}
impl Widget for Ancestor {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.child.bounds()
    }
    fn preferred_size(&self) -> Vec2 {
        self.child.preferred_size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.child.layout(origin, size);
    }
    fn render(&self, renderer: &mut Renderer) {
        self.child.render(renderer);
    }
    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        visit(&self.child);
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        visit(&mut self.child);
    }
    fn mark_clean(&mut self) {}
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
            enabled: self.enabled.get(),
            visibility: self.visibility.get(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Ancestor {
    fn bounded_semantics_child_clip(&self, index: usize) -> Option<Rect> {
        (index == 0).then_some(self.slot_clip).flatten()
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(1)
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        (index == 0).then_some(&self.child)
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0 {
            Some(&mut self.child)
        } else {
            None
        }
    }
}

impl crate::widgets::widget::WidgetSurface for Ancestor {
    fn children_translation(&self) -> Vec2 {
        Vec2::new(13., 17.)
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(Rect::from_min_max(Vec2::ZERO, Vec2::new(100., 100.)))
    }
}
#[test]
fn bounded_root_inherits_external_visibility_disabled_translation_and_clip() {
    let enabled = Rc::new(Cell::new(true));
    let visibility = Rc::new(Cell::new(crate::WidgetVisibility::Visible));
    let mut child = crate::VBox::new();
    let root = child.id();
    let button = child.push(Button::new("Confirm"));
    let mut runtime = UiRuntime::new(UiScene::new(Ancestor {
        child,
        id: WidgetId::new_v4(),
        enabled: enabled.clone(),
        visibility: visibility.clone(),
        slot_clip: None,
    }));
    empty(&mut runtime);
    let snapshot = runtime
        .scene()
        .semantics_subtree_bounded(root, Default::default())
        .unwrap();
    assert_eq!(snapshot.nodes[0].bounds.min, Vec2::new(13., 17.));
    assert_eq!(
        snapshot.nodes[0].clip,
        Some(Rect::from_min_max(Vec2::ZERO, Vec2::new(100., 100.)))
    );
    let ticket = queue(
        &mut runtime,
        root,
        button,
        SemanticsAction::Activate,
        Box::new(|_| Ok(())),
    );
    enabled.set(false);
    let snapshot = runtime
        .scene()
        .semantics_subtree_bounded(root, Default::default())
        .unwrap();
    assert!(snapshot.nodes.iter().all(|node| !node.enabled));
    let frame = empty(&mut runtime);
    assert!(frame.actions.is_empty());
    assert_eq!(ticket.status(), Status::Rejected(Reject::SnapshotChanged));
    visibility.set(crate::WidgetVisibility::Hidden);
    assert!(matches!(
        runtime
            .scene()
            .semantics_subtree_bounded(root, Default::default()),
        Err(Error::RootUnavailable)
    ));
}
struct PassThroughFocusMask {
    id: WidgetId,
    open: Rc<Cell<bool>>,
    bounds: Rect,
}
impl Widget for PassThroughFocusMask {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        SIZE
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
    }
    fn render(&self, _: &mut Renderer) {}
    fn mark_clean(&mut self) {}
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
            layout_participation: crate::LayoutParticipation::Overlay,
            visibility: {
                if self.open.get() {
                    crate::WidgetVisibility::Visible
                } else {
                    crate::WidgetVisibility::Hidden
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
}

impl crate::widgets::widget::OverlayWidget for PassThroughFocusMask {
    fn overlay_descriptor(&self) -> Option<crate::OverlayDescriptor> {
        self.open.get().then_some(crate::OverlayDescriptor {
            kind: OverlayKind::CustomWindow,
            bounds: self.bounds,
            pointer_policy: crate::OverlayPointerPolicy::PassThrough,
            dismiss_policy: crate::OverlayDismissPolicy::MANUAL,
            focus_scope: true,
            portal: true,
            creates_stacking_context: true,
        })
    }
}
#[test]
fn bounded_passthrough_pointer_mask_still_blocks_author_focus_scope_at_consumption() {
    let mut content = crate::VBox::new();
    let root = content.id();
    let button = content.push(Button::new("author"));
    let open = Rc::new(Cell::new(false));
    let mut layers = crate::ApplicationLayerHost::new(Box::new(content));
    layers
        .add_global_overlay(Box::new(PassThroughFocusMask {
            id: WidgetId::new_v4(),
            open: open.clone(),
            bounds: Rect::from_min_max(Vec2::ZERO, SIZE),
        }))
        .unwrap();
    let mut runtime = UiRuntime::new(UiScene::new(layers));
    empty(&mut runtime);
    let ticket = queue(
        &mut runtime,
        root,
        button,
        SemanticsAction::Activate,
        Box::new(|_| Ok(())),
    );
    open.set(true);
    let frame = empty(&mut runtime);
    assert!(frame.contains_semantics_dispatch(&ticket));
    assert!(frame.actions.is_empty());
    assert_eq!(ticket.status(), Status::Rejected(Reject::FocusScopeBlocked));
    assert!(matches!(
        runtime
            .scene()
            .semantics_subtree_bounded(root, Default::default()),
        Err(Error::FocusScopeBlocked)
    ));
}
#[test]
fn bounded_node_depth_and_child_slot_limits_fail_without_partial_snapshot() {
    let mut root = crate::VBox::new();
    let id = root.id();
    for _ in 0..4 {
        root.push(Label::new("field"));
    }
    let mut runtime = UiRuntime::new(UiScene::new(root));
    empty(&mut runtime);
    for limits in [
        SemanticsLimits {
            nodes: 2,
            ..Default::default()
        },
        SemanticsLimits {
            depth: 1,
            ..Default::default()
        },
        SemanticsLimits {
            scanned_children: 3,
            ..Default::default()
        },
    ] {
        assert!(matches!(
            runtime.scene().semantics_subtree_bounded(id, limits),
            Err(Error::BudgetExceeded)
        ));
    }
}

#[test]
fn bounded_select_invalid_duplicate_and_disabled_keys_never_dispatch() {
    let mut root = crate::VBox::new();
    let root_id = root.id();
    let select = root.push(Select::from_options(vec![
        SelectOption::new("dup", "one"),
        SelectOption::new("dup", "two"),
        SelectOption::new("disabled", "disabled").with_disabled(true),
    ]));
    let mut runtime = UiRuntime::new(UiScene::new(root));
    empty(&mut runtime);
    for key in ["dup", "disabled", "unknown"] {
        let ticket = queue(
            &mut runtime,
            root_id,
            select,
            SemanticsAction::SetValue(key.into()),
            Box::new(|_| Ok(())),
        );
        let frame = empty(&mut runtime);
        assert_eq!(ticket.status(), Status::Rejected(Reject::Unhandled));
        assert!(frame.actions.is_empty());
    }
}

#[test]
fn bounded_deep_focus_charges_only_real_viewports_before_any_effect() {
    let mut column = crate::VBox::new();
    let mut spacer = crate::SizeBox::new();
    spacer.set_height(Some(500.));
    column.push(spacer);
    let target = column.push(Button::new("Confirm"));
    let scroll = crate::widgets::ScrollView::with_content(Box::new(column));
    let viewport = scroll.id();
    let mut root: crate::WidgetRef = Box::new(scroll);
    for _ in 0..18 {
        let mut wrapper = crate::SizeBox::new();
        wrapper.set_padding(Vec2::ZERO);
        wrapper.set_child(root);
        root = Box::new(wrapper);
    }
    let mut runtime = UiRuntime::new(UiScene::from_boxed(root));
    empty(&mut runtime);
    let offset = |runtime: &UiRuntime| {
        runtime
            .scene()
            .with_widget(viewport, |w| {
                w.as_any()
                    .downcast_ref::<crate::widgets::ScrollView>()
                    .unwrap()
                    .scroll_offset()
            })
            .unwrap()
    };
    // 深度 20：快照扫描 21，路由和通知预留 410，视口查找 20。
    // 仅剩 1，不足以为深度 18 的唯一视口预留定位及可变访问。
    let limits = SemanticsLimits {
        scanned_children: 452,
        ..Default::default()
    };
    let expected_snapshot = runtime
        .scene()
        .semantics_subtree_bounded(target, limits)
        .unwrap();
    assert_eq!(expected_snapshot.paths[0].len(), 20);
    let before_focus = runtime.scene().focused_widget();
    let ticket = runtime
        .perform_guarded_semantics_action_after_input(
            SemanticsActionRequest {
                target,
                action: SemanticsAction::Focus,
            },
            0,
            GuardedSemanticsAction {
                root: target,
                expected_snapshot,
                limits,
                validate: Box::new(|_| Ok(())),
            },
        )
        .unwrap();
    let frame = empty(&mut runtime);
    assert_eq!(ticket.status(), Status::Rejected(Reject::BudgetExceeded));
    assert!(frame.actions.is_empty());
    assert_eq!(offset(&runtime), Vec2::ZERO);
    assert_eq!(runtime.scene().focused_widget(), before_focus);

    let ticket = queue(
        &mut runtime,
        target,
        target,
        SemanticsAction::Focus,
        Box::new(|_| Ok(())),
    );
    assert!(empty(&mut runtime).actions.is_empty());
    assert!(matches!(ticket.status(), Status::Dispatched { .. }));
    assert_eq!(runtime.scene().focused_widget(), Some(target));
    assert!(offset(&runtime).y > 0.);
}

#[test]
fn bounded_dispatch_shares_one_child_budget_with_snapshot_before_any_effect() {
    let (mut runtime, root, button) = button_runtime();
    // 观察本身可容纳，但加上子槽和完整分发工作就会超预算；
    // 若各阶段重建预算会错误准入该动作。
    let limits = SemanticsLimits {
        scanned_children: 12,
        ..Default::default()
    };
    let expected_snapshot = runtime
        .scene()
        .semantics_subtree_bounded(root, limits)
        .unwrap();
    let before_focus = runtime.scene().focused_widget();
    let ticket = runtime
        .perform_guarded_semantics_action_after_input(
            SemanticsActionRequest {
                target: button,
                action: SemanticsAction::Activate,
            },
            0,
            GuardedSemanticsAction {
                root,
                expected_snapshot,
                limits,
                validate: Box::new(|_| Ok(())),
            },
        )
        .unwrap();
    let frame = empty(&mut runtime);
    assert_eq!(ticket.status(), Status::Rejected(Reject::BudgetExceeded));
    assert!(frame.actions.is_empty());
    assert_eq!(runtime.scene().focused_widget(), before_focus);
}

#[test]
fn bounded_live_guard_reads_widget_after_original_input_index_rebuild() {
    let (mut runtime, root, button) = button_runtime();
    let ticket = queue(
        &mut runtime,
        root,
        button,
        SemanticsAction::Activate,
        Box::new(move |scene| {
            let enabled = scene
                .with_widget_bounded(button, Default::default(), |widget| widget.is_enabled())
                .map_err(|_| Reject::TargetUnavailable)?;
            enabled.then_some(()).ok_or(Reject::GuardChanged)
        }),
    );
    runtime.scene_mut().with_widget_mut(button, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Button>()
            .unwrap()
            .set_enabled(false)
    });
    assert!(
        runtime
            .scene()
            .with_widget_bounded(button, Default::default(), |widget| widget.id())
            .is_err()
    );
    let frame = empty(&mut runtime);
    assert_eq!(ticket.status(), Status::Rejected(Reject::GuardChanged));
    assert!(frame.actions.is_empty());
}

struct InertButton(Button);
impl Widget for InertButton {
    fn id(&self) -> WidgetId {
        self.0.id()
    }
    fn bounds(&self) -> Rect {
        self.0.bounds()
    }
    fn preferred_size(&self) -> Vec2 {
        self.0.preferred_size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.0.layout(origin, size);
    }
    fn render(&self, renderer: &mut Renderer) {
        self.0.render(renderer);
    }
    fn mark_clean(&mut self) {}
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
            focus_policy: if true {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for InertButton {
    fn bounded_semantics(&self, budget: &mut SemanticsBudget) -> Result<WidgetSemantics, Error> {
        self.0.bounded_semantics(budget)
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }
}
#[test]
fn bounded_inert_button_does_not_claim_dispatch_when_original_enter_is_unhandled() {
    let mut root = crate::VBox::new();
    let root_id = root.id();
    let target = root.push(InertButton(Button::new("inert")));
    let mut runtime = UiRuntime::new(UiScene::new(root));
    empty(&mut runtime);
    let ticket = queue(
        &mut runtime,
        root_id,
        target,
        SemanticsAction::Activate,
        Box::new(|_| Ok(())),
    );
    let frame = empty(&mut runtime);
    assert!(frame.contains_semantics_dispatch(&ticket));
    assert_eq!(ticket.status(), Status::Rejected(Reject::Unhandled));
    assert!(frame.actions.is_empty());
}

/// 保留生产 Inspector 的两层 Visibility 和展开区，
/// 即使只观察数字叶节点，不支持的兄弟仍保留。
fn disclosed_number_runtime() -> (UiRuntime, WidgetId, WidgetId, WidgetId, WidgetId) {
    let xml = r#"<ScrollView id="scroll" padding="0" horizontal-scroll="false"><Collapse id="collapse">
      <CollapseItem key="closed" label="Closed"><Label text="unsupported sibling"/></CollapseItem>
      <CollapseItem key="number" label="Cube" expanded="true"><HeaderExtra start="160"><Button text="extra"/></HeaderExtra><Content><VBox padding="0">
      <Visibility id="outer" state="visible"><VBox padding="0"><Visibility id="inner" state="visible"><VBox id="row" padding="0"><InputNumber id="length" value="2" width="220" height="30"/></VBox></Visibility></VBox></Visibility>
      </VBox></Content></CollapseItem>
    </Collapse></ScrollView>"#;
    let mut output = crate::UiDocument::parse(xml)
        .unwrap()
        .build(
            &crate::StyleSheet::default(),
            &crate::WidgetFactoryRegistry::new(),
        )
        .unwrap();
    let ids = ["length", "row", "collapse", "inner"].map(|name| output.id(name).unwrap());
    let mut runtime = UiRuntime::new(UiScene::from_boxed(output.take_root()));
    empty(&mut runtime);
    (runtime, ids[0], ids[1], ids[2], ids[3])
}

#[test]
fn bounded_inspector_observes_visible_wrappers_and_expanded_groups() {
    let (runtime, number, _, collapse, inner) = disclosed_number_runtime();
    let scene = runtime.scene();
    let visible = scene
        .semantics_subtree_bounded(inner, Default::default())
        .unwrap();
    assert!(visible.nodes.iter().any(|node| node.id == number));
    let group = scene
        .semantics_subtree_bounded(collapse, Default::default())
        .unwrap();
    assert_eq!(group.nodes[0].semantics.role, crate::SemanticsRole::Group);
    assert_eq!(group.nodes[0].semantics.expanded, Some(true));
    assert!(group.nodes.iter().any(|node| node.id == number));
    assert!(
        !group
            .nodes
            .iter()
            .any(|node| node.semantics.label.as_deref() == Some("unsupported sibling"))
    );
    assert_eq!(
        scene.semantics_subtree_bounded(
            collapse,
            SemanticsLimits {
                scanned_children: 1,
                ..Default::default()
            }
        ),
        Err(Error::BudgetExceeded)
    );
}

#[test]
fn bounded_disclosed_number_leaf_and_subtree_share_geometry_and_read_only_guards() {
    let (mut runtime, number, row, collapse, inner) = disclosed_number_runtime();
    let leaf = runtime
        .scene()
        .semantics_subtree_bounded(number, Default::default())
        .unwrap();
    let subtree = runtime
        .scene()
        .semantics_subtree_bounded(row, Default::default())
        .unwrap();
    assert_eq!(leaf.nodes.len(), 1);
    assert_eq!(leaf.nodes[0].bounds, subtree.nodes[1].bounds);
    assert_eq!(leaf.nodes[0].clip, subtree.nodes[1].clip);
    assert_eq!(leaf.nodes[0].semantics.value.as_deref(), Some("2"));
    assert_eq!(
        runtime
            .scene()
            .with_widget_bounded(number, Default::default(), |w| w.id()),
        Ok(number)
    );
    assert!(leaf.nodes[0].clip.unwrap().height() > 0.);
    let before_focus = runtime.scene().focused_widget();
    // SpinButton SetValue 仍不属于受保护分发允许列表。
    let ticket = queue(
        &mut runtime,
        number,
        number,
        SemanticsAction::SetValue("9".into()),
        Box::new(|_| Ok(())),
    );
    let frame = empty(&mut runtime);
    assert!(frame.actions.is_empty());
    assert!(matches!(ticket.status(), Status::Rejected(_)));
    assert_eq!(runtime.scene().focused_widget(), before_focus);
    assert_eq!(
        runtime.scene().with_widget(number, |w| w
            .as_any()
            .downcast_ref::<crate::InputNumber>()
            .unwrap()
            .value()),
        Some(2.)
    );
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(number, |w| {
            let number = w.as_any_mut().downcast_mut::<crate::InputNumber>().unwrap();
            number.set_read_only(true);
            number.set_enabled(false);
            number.set_error("invalid number");
        });
    // enabled 改变交互签名：即使保留结构的访问也须使索引失效，
    // 直到普通输入帧更新。
    assert_eq!(
        runtime
            .scene()
            .semantics_subtree_bounded(number, Default::default()),
        Err(Error::RootUnavailable)
    );
    empty(&mut runtime);
    let readonly = runtime
        .scene()
        .semantics_subtree_bounded(number, Default::default())
        .unwrap();
    assert!(!readonly.nodes[0].enabled);
    assert!(readonly.nodes[0].semantics.read_only);
    assert!(
        !readonly.nodes[0]
            .semantics
            .actions
            .contains(&crate::SemanticsActionKind::SetValue)
    );
    for limits in [
        SemanticsLimits {
            nodes: 0,
            ..Default::default()
        },
        SemanticsLimits {
            depth: 2,
            ..Default::default()
        },
        SemanticsLimits {
            scanned_children: 3,
            ..Default::default()
        },
        SemanticsLimits {
            string_bytes: 2,
            ..Default::default()
        },
        SemanticsLimits {
            total_string_bytes: 2,
            ..Default::default()
        },
    ] {
        assert_eq!(
            runtime.scene().semantics_subtree_bounded(number, limits),
            Err(Error::BudgetExceeded)
        );
    }
    for state in [
        crate::WidgetVisibility::Hidden,
        crate::WidgetVisibility::Collapsed,
    ] {
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(inner, |w| {
                w.as_any_mut()
                    .downcast_mut::<crate::Visibility>()
                    .unwrap()
                    .set_visibility(state)
            });
        empty(&mut runtime);
        assert_eq!(
            runtime
                .scene()
                .semantics_subtree_bounded(number, Default::default()),
            Err(Error::RootUnavailable)
        );
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(inner, |w| {
                w.as_any_mut()
                    .downcast_mut::<crate::Visibility>()
                    .unwrap()
                    .set_visibility(crate::WidgetVisibility::Visible)
            });
        empty(&mut runtime);
    }
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(collapse, |w| {
            w.as_any_mut()
                .downcast_mut::<crate::Collapse>()
                .unwrap()
                .set_expanded("number", false);
        });
    runtime.update_with_input(
        SIZE,
        &input::UiInputCollector::default().next_frame_with_delta(None, 1.),
    );
    assert_eq!(
        runtime
            .scene()
            .semantics_subtree_bounded(number, Default::default()),
        Err(Error::RootUnavailable)
    );
}

#[test]
fn bounded_closed_disclosure_slots_are_charged_before_visiting_target() {
    let mut number = crate::InputNumber::new();
    number.set_value(2.);
    let target = number.id();
    let mut disclosure = crate::Collapse::new();
    for i in 0..40 {
        disclosure
            .add_item(crate::CollapseItem::new(
                i.to_string(),
                "Closed",
                Label::new("hidden"),
            ))
            .unwrap();
    }
    disclosure
        .add_item(crate::CollapseItem::new("target", "Cube", number).with_expanded(true))
        .unwrap();
    let mut runtime = UiRuntime::new(UiScene::new(disclosure));
    empty(&mut runtime);
    let called = Cell::new(false);
    assert_eq!(
        runtime.scene().with_widget_bounded(
            target,
            SemanticsLimits {
                scanned_children: 81,
                ..Default::default()
            },
            |_| called.set(true)
        ),
        Err(Error::BudgetExceeded)
    );
    assert!(!called.get());
    assert_eq!(
        runtime
            .scene()
            .semantics_subtree_bounded(
                target,
                SemanticsLimits {
                    scanned_children: 82,
                    ..Default::default()
                }
            )
            .unwrap()
            .nodes[0]
            .id,
        target
    );
}

#[test]
fn bounded_slot_clip_uses_parent_translation_before_child_translation_on_both_paths() {
    let mut leaf_row = crate::VBox::new();
    let row = leaf_row.id();
    let number = leaf_row.push(crate::InputNumber::new());
    let inner_id = WidgetId::new_v4();
    let inner = Ancestor {
        child: leaf_row,
        id: inner_id,
        enabled: Rc::new(Cell::new(false)),
        visibility: Rc::new(Cell::new(crate::WidgetVisibility::Visible)),
        slot_clip: Some(Rect::from_min_max(Vec2::new(20., 22.), Vec2::new(90., 95.))),
    };
    let mut outer_row = crate::VBox::new();
    outer_row.push(inner);
    let mut runtime = UiRuntime::new(UiScene::new(Ancestor {
        child: outer_row,
        id: WidgetId::new_v4(),
        enabled: Rc::new(Cell::new(true)),
        visibility: Rc::new(Cell::new(crate::WidgetVisibility::Visible)),
        slot_clip: None,
    }));
    empty(&mut runtime);
    let leaf = runtime
        .scene()
        .semantics_subtree_bounded(number, Default::default())
        .unwrap();
    let tree = runtime
        .scene()
        .semantics_subtree_bounded(row, Default::default())
        .unwrap();
    let node = &leaf.nodes[0];
    let retained = runtime.scene().with_widget(number, |w| w.bounds()).unwrap();
    // 两个真实 VBox 保留默认布局留白；
    // 平移从原始几何测出，不假设原点为零。
    assert!(retained.min.x > 0. && retained.min.y > 0.);
    assert_eq!(node.bounds.min - retained.min, Vec2::new(26., 34.));
    assert_eq!(node.bounds.size(), retained.size());
    assert_eq!(
        node.clip,
        Some(Rect::from_min_max(
            Vec2::new(33., 39.),
            Vec2::new(100., 100.)
        ))
    );
    assert!(!node.enabled);
    assert_eq!(node.bounds, tree.nodes[1].bounds);
    assert_eq!(node.clip, tree.nodes[1].clip);
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(inner_id, |w| {
            w.as_any_mut().downcast_mut::<Ancestor>().unwrap().slot_clip =
                Some(Rect::from_min_max(Vec2::new(f32::NAN, 0.), Vec2::splat(1.)));
        });
    assert_eq!(
        runtime
            .scene()
            .semantics_subtree_bounded(number, Default::default()),
        Err(Error::InvalidGeometry)
    );
}

#[test]
fn bounded_disclosed_number_queued_focus_rejects_hidden_target_and_dirty_index() {
    let (mut runtime, number, _, _, inner) = disclosed_number_runtime();
    runtime.scene_mut().with_widget_mut(number, |_| {});
    assert_eq!(
        runtime
            .scene()
            .semantics_subtree_bounded(number, Default::default()),
        Err(Error::RootUnavailable)
    );
    empty(&mut runtime);
    let before = runtime.scene().focused_widget();
    let ticket = queue(
        &mut runtime,
        number,
        number,
        SemanticsAction::Focus,
        Box::new(|_| Ok(())),
    );
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(inner, |w| {
            w.as_any_mut()
                .downcast_mut::<crate::Visibility>()
                .unwrap()
                .set_visibility(crate::WidgetVisibility::Hidden)
        });
    let frame = empty(&mut runtime);
    assert!(matches!(
        ticket.status(),
        Status::Rejected(Reject::TargetUnavailable | Reject::SnapshotChanged)
    ));
    assert!(frame.actions.is_empty());
    assert_eq!(runtime.scene().focused_widget(), before);
}

fn guarded_scroll_number_runtime(
    nested: bool,
) -> (
    UiRuntime,
    WidgetId,
    WidgetId,
    Option<WidgetId>,
    WidgetId,
    [WidgetId; 3],
) {
    let content = r#"<VBox padding="0" spacing="0"><SizeBox height="500" padding="0"/><Collapse id="disclosure"><CollapseItem key="cube" label="Cube" expanded="true"><VBox id="body-row" padding="0" spacing="0"><Visibility id="number-visible" state="visible"><VBox id="overflow-row" padding="0" spacing="0"><InputNumber id="number" width="220" slot-height="30px" value="2"/></VBox></Visibility></VBox></CollapseItem></Collapse></VBox>"#;
    let xml = if nested {
        format!(
            r#"<ScrollView id="outer-scroll" padding="0"><VBox padding="0" spacing="0"><SizeBox height="500" padding="0"/><SizeBox height="120" padding="0"><ScrollView id="inner-scroll" padding="0">{content}</ScrollView></SizeBox></VBox></ScrollView>"#
        )
    } else {
        format!(r#"<ScrollView id="outer-scroll" padding="0">{content}</ScrollView>"#)
    };
    let mut output = crate::UiDocument::parse(&xml)
        .unwrap()
        .build(
            &crate::StyleSheet::default(),
            &crate::WidgetFactoryRegistry::new(),
        )
        .unwrap();
    let number = output.id("number").unwrap();
    let outer = output.id("outer-scroll").unwrap();
    let inner = output.id("inner-scroll");
    let disclosure = output.id("disclosure").unwrap();
    let overflow_row = output.id("overflow-row").unwrap();
    let pointer_ancestors = [
        output.id("body-row").unwrap(),
        output.id("number-visible").unwrap(),
        overflow_row,
    ];
    let mut runtime = UiRuntime::new(UiScene::from_boxed(output.take_root()));
    empty(&mut runtime);
    runtime
        .scene()
        .with_widget(overflow_row, |w| {
            assert!(
                w.as_any()
                    .downcast_ref::<crate::VBox>()
                    .unwrap()
                    .last_layout_error()
                    .is_none()
            );
        })
        .unwrap();
    (runtime, number, outer, inner, disclosure, pointer_ancestors)
}

fn assert_visible_number_focus(runtime: &UiRuntime, number: WidgetId, frame: &UiFrame) -> Rect {
    assert_eq!(runtime.scene().focused_widget(), Some(number));
    assert!(
        frame.actions.is_empty(),
        "Focus/scroll must not generate numeric author edits"
    );
    let snapshot = runtime
        .scene()
        .semantics_subtree_bounded(number, Default::default())
        .unwrap();
    let node = &snapshot.nodes[0];
    assert!(node.focused);
    assert_eq!(node.semantics.value.as_deref(), Some("2"));
    let visible = clipped(node.clip, node.bounds);
    assert!(visible.width() > 0. && visible.height() > 0.);
    assert!(visible.min.y >= 0. && visible.max.y <= SIZE.y);
    visible
}

#[test]
fn bounded_guarded_focus_scrolls_nested_viewports_through_disclosure_and_visibility() {
    let (mut runtime, number, outer, inner, _, _) = guarded_scroll_number_runtime(true);
    let before = runtime
        .scene()
        .semantics_subtree_bounded(number, Default::default())
        .unwrap();
    let before_visible = clipped(before.nodes[0].clip, before.nodes[0].bounds);
    assert_eq!(
        before_visible.height(),
        0.,
        "number starts outside both real viewports"
    );
    let ticket = queue(
        &mut runtime,
        number,
        number,
        SemanticsAction::Focus,
        Box::new(|_| Ok(())),
    );
    let frame = empty(&mut runtime);
    assert!(
        matches!(ticket.status(), Status::Dispatched { .. }),
        "{:?}",
        ticket.status()
    );
    for scroll in [outer, inner.unwrap()] {
        let offset = runtime
            .scene()
            .with_widget(scroll, |w| {
                w.as_any()
                    .downcast_ref::<crate::widgets::ScrollView>()
                    .unwrap()
                    .scroll_offset()
            })
            .unwrap();
        assert!(offset.y > 0., "both real scroll owners must move: {scroll}");
    }
    let visible = assert_visible_number_focus(&runtime, number, &frame);
    assert_eq!(
        runtime
            .scene()
            .hit_test_widget((visible.min + visible.max) * 0.5),
        Some(number)
    );
}

#[test]
fn bounded_guarded_focus_keeps_partial_body_clip_without_treating_it_as_viewport() {
    let (mut runtime, number, outer, _, disclosure, pointer_ancestors) =
        guarded_scroll_number_runtime(false);
    let full_body = runtime
        .scene()
        .with_widget_bounded(disclosure, Default::default(), |w| {
            w.bounded_semantics_child_clip(1).unwrap()
        })
        .unwrap();
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(disclosure, |w| {
            let collapse = w.as_any_mut().downcast_mut::<crate::Collapse>().unwrap();
            collapse.set_expanded("cube", false);
            collapse.advance_motion(0.03, crate::motion::MotionTheme::default());
        });
    empty(&mut runtime); // delta=0 固定真实的部分关闭布局。
    let before = runtime
        .scene()
        .with_widget_bounded(disclosure, Default::default(), |w| {
            w.bounded_semantics_child_clip(1).unwrap()
        })
        .unwrap();
    let number_height = runtime
        .scene()
        .with_widget(number, |w| w.bounds().height())
        .unwrap();
    runtime
        .scene()
        .with_widget_bounded(number, Default::default(), |w| {
            assert_eq!(w.layout_support(), crate::layout::LayoutSupport::Slot);
        })
        .unwrap();
    assert_eq!(
        number_height, 30.,
        "the explicit LinearSlot hard height keeps a real overflowing leaf instead of the legacy available-height shrink"
    );
    assert!(
        before.height() > 0. && before.height() < full_body.height(),
        "motion must leave a genuinely partially closed body"
    );
    let raw_number = runtime.scene().with_widget(number, |w| w.bounds()).unwrap();
    let body_visible = clipped(Some(before), raw_number);
    assert!(
        body_visible.height() > 0. && body_visible.height() < number_height,
        "real body clip must retain only part of the hard-slot number"
    );
    let ticket = queue(
        &mut runtime,
        number,
        number,
        SemanticsAction::Focus,
        Box::new(|_| Ok(())),
    );
    let frame = empty(&mut runtime);
    assert!(
        matches!(ticket.status(), Status::Dispatched { .. }),
        "{:?}",
        ticket.status()
    );
    let offset = runtime
        .scene()
        .with_widget(outer, |w| {
            w.as_any()
                .downcast_ref::<crate::widgets::ScrollView>()
                .unwrap()
                .scroll_offset()
        })
        .unwrap();
    assert!(offset.y > 0.);
    let visible = assert_visible_number_focus(&runtime, number, &frame);
    // 绘制裁剪不会扩大普通指针路由的祖先边界。
    // 真实硬 Slot 溢出具有可见但不可点击的中心；私有 QA 中心命中资格必须拒绝它。
    assert_ne!(
        runtime
            .scene()
            .hit_test_widget((visible.min + visible.max) * 0.5),
        Some(number)
    );
    let translation = runtime
        .scene()
        .with_widget(outer, |w| w.children_translation())
        .unwrap();
    let mut routable = visible;
    for ancestor in pointer_ancestors {
        let raw = runtime
            .scene()
            .with_widget_bounded(ancestor, Default::default(), |w| w.bounds())
            .unwrap();
        let window_bounds = Rect::from_min_max(raw.min + translation, raw.max + translation);
        routable = clipped(Some(routable), window_bounds);
    }
    assert!(
        routable.width() > 0. && routable.height() > 0.,
        "fixture must retain a real nonempty ancestor-bound routing intersection"
    );
    assert!(routable.height() < visible.height());
    assert_eq!(
        runtime
            .scene()
            .hit_test_widget((routable.min + routable.max) * 0.5),
        Some(number),
        "a point inside the actual ancestors and body clip must route normally"
    );
    let after = runtime
        .scene()
        .semantics_subtree_bounded(number, Default::default())
        .unwrap();
    let visible = clipped(after.nodes[0].clip, after.nodes[0].bounds);
    assert!(
        visible.height() < after.nodes[0].bounds.height(),
        "scrolling must not erase the animated body clip"
    );
    // 聚焦不能展开折叠区，也不能把其正文变成滚动拥有者。
    runtime
        .scene()
        .with_widget_bounded(disclosure, Default::default(), |w| {
            let collapse = w.as_any().downcast_ref::<crate::Collapse>().unwrap();
            assert!(!collapse.item("cube").unwrap().is_expanded());
            assert_eq!(w.bounded_semantics_child_clip(1), Some(before));
        })
        .unwrap();
}
