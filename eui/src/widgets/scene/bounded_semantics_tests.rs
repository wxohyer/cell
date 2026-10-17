use super::*;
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
    fn semantics(&self) -> WidgetSemantics {
        self.1.set(self.1.get() + 1);
        WidgetSemantics::default()
    }
    fn semantics_children(&self) -> Vec<SemanticsNode> {
        self.1.set(self.1.get() + 1);
        Vec::new()
    }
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
    fn is_dirty(&self) -> bool {
        true
    }
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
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
    fn is_dirty(&self) -> bool {
        true
    }
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct Ancestor {
    child: crate::VBox,
    id: WidgetId,
    enabled: Rc<Cell<bool>>,
    visibility: Rc<Cell<crate::WidgetVisibility>>,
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
    fn is_enabled(&self) -> bool {
        self.enabled.get()
    }
    fn visibility(&self) -> crate::WidgetVisibility {
        self.visibility.get()
    }
    fn children_translation(&self) -> Vec2 {
        Vec2::new(13., 17.)
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(Rect::from_min_max(Vec2::ZERO, Vec2::new(100., 100.)))
    }
    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        visit(&self.child);
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        visit(&mut self.child);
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
    fn is_dirty(&self) -> bool {
        true
    }
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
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
    fn layout_participation(&self) -> crate::LayoutParticipation {
        crate::LayoutParticipation::Overlay
    }
    fn visibility(&self) -> crate::WidgetVisibility {
        if self.open.get() {
            crate::WidgetVisibility::Visible
        } else {
            crate::WidgetVisibility::Hidden
        }
    }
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
    fn is_dirty(&self) -> bool {
        true
    }
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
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
fn bounded_dispatch_shares_one_child_budget_with_snapshot_before_any_effect() {
    let (mut runtime, root, button) = button_runtime();
    // Observation fits, but its child slot plus the complete dispatch work
    // cannot fit. A fresh budget per stage would incorrectly admit this action.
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
    fn is_focusable(&self) -> bool {
        true
    }
    fn bounded_semantics(&self, budget: &mut SemanticsBudget) -> Result<WidgetSemantics, Error> {
        self.0.bounded_semantics(budget)
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }
    fn is_dirty(&self) -> bool {
        true
    }
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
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
