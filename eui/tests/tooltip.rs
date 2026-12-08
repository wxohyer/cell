//! Tooltip 独立回归：通过真实 Scene 路由检查子节点、浮层与作者合同。
use eui::*;
use input::{UiInputCollector, UiInputKey};
use math::Vec2;

const SIZE: Vec2 = Vec2::new(420.0, 240.0);

fn step(runtime: &mut UiRuntime, input: &mut UiInputCollector, delta: f32) -> UiFrame {
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, delta))
}

fn fixture() -> (UiRuntime, WidgetId, WidgetId, WidgetId, UiInputCollector) {
    let button = Button::new("触发按钮");
    let child = button.id();
    let tooltip = Tooltip::new(Box::new(button), "帮助内容");
    let owner = tooltip.id();
    let mut root = VBox::new();
    root.push(tooltip);
    let next = root.push(Button::new("下一个"));
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    (runtime, owner, child, next, UiInputCollector::default())
}

fn shown(runtime: &UiRuntime, owner: WidgetId) -> bool {
    runtime
        .scene()
        .overlay_manager()
        .entries()
        .iter()
        .any(|entry| entry.owner == owner)
}

fn center(runtime: &UiRuntime, widget: WidgetId) -> Vec2 {
    runtime
        .scene()
        .with_widget(widget, |widget| {
            let bounds = widget.bounds();
            bounds.min + bounds.size() * 0.5
        })
        .unwrap()
}

#[test]
fn hover_delay_settles_without_new_pointer_input_and_child_keeps_activation() {
    let (mut runtime, owner, child, next, mut input) = fixture();
    input.pointer_moved(center(&runtime, child));
    step(&mut runtime, &mut input, 0.0);
    assert!(!shown(&runtime, owner), "进入触发器不能跳过默认打开延时");
    assert!(runtime.needs_frame(), "静止指针仍需宿主调度延时");
    step(&mut runtime, &mut input, 0.5);
    assert!(shown(&runtime, owner));
    let entry = runtime
        .scene()
        .overlay_manager()
        .entries()
        .iter()
        .find(|entry| entry.owner == owner)
        .unwrap();
    assert_eq!(entry.pointer_policy, OverlayPointerPolicy::PassThrough);
    assert!(!entry.focus_scope);
    assert!(
        !entry.portal,
        "行内 trigger 子树保留正常绘制，只有提示内容进入浮层绘制"
    );
    assert_eq!(
        runtime.scene().hit_test_widget(center(&runtime, child)),
        Some(child)
    );
    input.primary_pressed();
    input.primary_released();
    let frame = step(&mut runtime, &mut input, 0.0);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|action| action.source == child && action.kind == UiActionKind::Activated)
            .count(),
        1
    );
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.source == owner && action.kind == UiActionKind::Activated)
    );
    input.pointer_left();
    step(&mut runtime, &mut input, 0.5);
    // 点击可使真实按钮获取焦点；移到另一真实按钮后再验关闭。
    runtime.focus_widget(next);
    step(&mut runtime, &mut input, 0.5);
    assert!(!shown(&runtime, owner));
}

#[test]
fn focus_opens_and_escape_suppresses_reopening_until_focus_leaves() {
    let (mut runtime, owner, child, next, mut input) = fixture();
    runtime.focus_widget(child);
    step(&mut runtime, &mut input, 0.0);
    step(&mut runtime, &mut input, 0.5);
    assert!(shown(&runtime, owner), "后代真实按钮获取焦点应显示提示");
    input.key_input(UiInputKey::Escape, true, false);
    step(&mut runtime, &mut input, 0.0);
    assert!(!shown(&runtime, owner));
    input.key_input(UiInputKey::Escape, false, false);
    step(&mut runtime, &mut input, 2.0);
    assert!(!shown(&runtime, owner), "Esc 后驻留焦点不得自动重开");
    runtime.focus_widget(next);
    step(&mut runtime, &mut input, 0.5);
    runtime.focus_widget(child);
    step(&mut runtime, &mut input, 0.0);
    step(&mut runtime, &mut input, 0.5);
    assert!(shown(&runtime, owner));
    runtime.focus_widget(next);
    step(&mut runtime, &mut input, 0.5);
    assert!(!shown(&runtime, owner), "失焦必须关闭提示");
}

#[test]
fn escape_suppression_is_cleared_only_after_pointer_reentry() {
    let (mut runtime, owner, child, _, mut input) = fixture();
    let point = center(&runtime, child);
    input.pointer_moved(point);
    step(&mut runtime, &mut input, 0.0);
    step(&mut runtime, &mut input, 0.5);
    assert!(shown(&runtime, owner));
    input.key_input(UiInputKey::Escape, true, false);
    step(&mut runtime, &mut input, 0.0);
    input.key_input(UiInputKey::Escape, false, false);
    step(&mut runtime, &mut input, 2.0);
    assert!(!shown(&runtime, owner));
    input.pointer_left();
    step(&mut runtime, &mut input, 0.5);
    input.pointer_moved(point);
    step(&mut runtime, &mut input, 0.0);
    step(&mut runtime, &mut input, 0.5);
    assert!(shown(&runtime, owner));
}

#[test]
fn all_placements_have_finite_bounded_geometry_in_tiny_viewports() {
    let placements = [
        TooltipPlacement::Top,
        TooltipPlacement::TopLeft,
        TooltipPlacement::TopRight,
        TooltipPlacement::Bottom,
        TooltipPlacement::BottomLeft,
        TooltipPlacement::BottomRight,
        TooltipPlacement::Left,
        TooltipPlacement::LeftTop,
        TooltipPlacement::LeftBottom,
        TooltipPlacement::Right,
        TooltipPlacement::RightTop,
        TooltipPlacement::RightBottom,
    ];
    for size in [Vec2::new(1.0, 1.0), Vec2::new(13.0, 9.0), SIZE] {
        for placement in placements {
            let mut tooltip = Tooltip::new(
                Box::new(Button::new("trigger")),
                "很长的多语言提示 long content to wrap\n第二行",
            );
            tooltip.set_trigger(TooltipTrigger::MANUAL);
            tooltip.set_placement(placement);
            tooltip.set_open(true);
            let owner = tooltip.id();
            let mut runtime = UiRuntime::new(UiScene::new(tooltip));
            runtime.update(size);
            runtime
                .scene()
                .with_widget(owner, |widget| {
                    let tooltip = widget.as_any().downcast_ref::<Tooltip>().unwrap();
                    assert!(tooltip.is_open());
                    let bounds = tooltip.popup_bounds();
                    for number in [bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y] {
                        assert!(number.is_finite(), "{placement:?}, {size:?}: {bounds:?}");
                    }
                    assert!(bounds.width() >= 0.0 && bounds.height() >= 0.0);
                    assert!(bounds.min.x >= 0.0 && bounds.min.y >= 0.0);
                    assert!(
                        bounds.max.x <= size.x + 0.001 && bounds.max.y <= size.y + 0.001,
                        "{placement:?}, {size:?}: {bounds:?}"
                    );
                })
                .unwrap();
        }
    }
}

#[test]
fn manual_open_and_child_identity_survive_theme_and_invalid_updates_are_atomic() {
    let button = Button::new("trigger");
    let child = button.id();
    let mut tooltip = Tooltip::new(Box::new(button), "original");
    let owner = tooltip.id();
    tooltip.set_trigger(TooltipTrigger::MANUAL);
    tooltip.set_open(true);
    assert!(tooltip.set_delays(0.2, 0.3));
    for invalid in [f32::NAN, f32::INFINITY, -1.0, 61.0] {
        assert!(!tooltip.set_delays(invalid, 0.1));
        assert_eq!(tooltip.enter_delay(), 0.2);
        assert_eq!(tooltip.leave_delay(), 0.3);
    }
    assert!(!tooltip.set_title("x".repeat(Tooltip::MAX_TITLE_BYTES + 1)));
    assert_eq!(tooltip.title(), "original");
    tooltip.apply_theme(&Theme::light());
    assert!(tooltip.is_open());
    assert_eq!(tooltip.id(), owner);
    assert_eq!(tooltip.child().id(), child);
    assert_eq!(tooltip.trigger(), TooltipTrigger::MANUAL);
    tooltip.set_title("");
    assert!(!tooltip.is_open());
    tooltip.set_open(true);
    assert!(!tooltip.is_open(), "空文字不得发布提示");
    assert_eq!(tooltip.child().id(), child);
    tooltip.set_title("restored");
    tooltip.set_open(true);
    tooltip.set_enabled(false);
    assert!(!tooltip.is_open());
    tooltip.set_open(true);
    assert!(!tooltip.is_open(), "disabled提示不得被宿主强制打开");
}

#[test]
fn empty_title_keeps_child_usable_but_disabled_wrapper_blocks_child() {
    for disabled in [false, true] {
        let button = Button::new("still usable without title");
        let child = button.id();
        let mut tooltip = Tooltip::new(Box::new(button), "");
        tooltip.set_enabled(!disabled);
        let owner = tooltip.id();
        let mut runtime = UiRuntime::new(UiScene::new(tooltip));
        runtime.update(SIZE);
        let mut input = UiInputCollector::default();
        input.pointer_moved(center(&runtime, child));
        input.primary_pressed();
        input.primary_released();
        let frame = step(&mut runtime, &mut input, 0.5);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.source == child && action.kind == UiActionKind::Activated)
                .count(),
            usize::from(!disabled)
        );
        assert!(!shown(&runtime, owner));
    }
}

#[test]
fn xml_strict_validation_and_build_agree_on_invalid_authored_values() {
    let registry = WidgetFactoryRegistry::new();
    let css = StyleSheet::parse("").unwrap();
    let invalid = [
        r#"<Tooltip title="x" placement="diagonal"><Button text="b"/></Tooltip>"#,
        r#"<Tooltip title="x" trigger="manual hover"><Button text="b"/></Tooltip>"#,
        r#"<Tooltip title="x" trigger=""><Button text="b"/></Tooltip>"#,
        r#"<Tooltip title="x" enter-delay="-1"><Button text="b"/></Tooltip>"#,
        r#"<Tooltip title="x" leave-delay="61"><Button text="b"/></Tooltip>"#,
        r#"<Tooltip title="x" arrow="perhaps"><Button text="b"/></Tooltip>"#,
        r#"<Tooltip title="x"/>"#,
        r#"<Tooltip title="x"><Button/><Button/></Tooltip>"#,
    ];
    for xml in invalid {
        let document = UiDocument::parse(xml).unwrap();
        assert!(
            document.validate_authoring(&css, &registry).is_err(),
            "author validation accepted {xml}"
        );
        assert!(
            document.build(&css, &registry).is_err(),
            "real build accepted {xml}"
        );
    }
    let too_long = format!(
        r#"<Tooltip title="{}"><Button/></Tooltip>"#,
        "x".repeat(Tooltip::MAX_TITLE_BYTES + 1)
    );
    let document = UiDocument::parse(&too_long).unwrap();
    assert!(document.validate_authoring(&css, &registry).is_err());
    assert!(document.build(&css, &registry).is_err());
}

#[test]
fn xml_build_preserves_real_child_and_manual_state_across_theme_switch() {
    let registry = WidgetFactoryRegistry::new();
    let document = UiDocument::parse(r#"<Tooltip id="tip" title="帮助" trigger="manual" placement="rightBottom" open="true" enter-delay="0.2" leave-delay="0.3" arrow="false"><Button id="child" text="click"/></Tooltip>"#).unwrap();
    let css = StyleSheet::parse("").unwrap();
    document.validate_authoring(&css, &registry).unwrap();
    let mut output = document.build(&css, &registry).unwrap();
    let tip = output.id("tip").unwrap();
    let child = output.id("child").unwrap();
    let mut scene = UiScene::from_boxed(output.take_root());
    scene
        .with_widget_mut(tip, |widget| {
            let tooltip = widget.as_any_mut().downcast_mut::<Tooltip>().unwrap();
            assert_eq!(tooltip.child().id(), child);
            assert_eq!(tooltip.trigger(), TooltipTrigger::MANUAL);
            assert_eq!(tooltip.placement(), TooltipPlacement::RightBottom);
            assert!(!tooltip.arrow());
            assert!(tooltip.is_open());
            tooltip.apply_theme(&Theme::light());
            assert!(tooltip.is_open());
            assert_eq!(tooltip.child().id(), child);
        })
        .unwrap();
}

#[test]
fn explicit_unicode_lines_receive_enough_popup_height() {
    let height = |title: &str| {
        let mut tooltip = Tooltip::new(Box::new(Button::new("trigger")), title);
        tooltip.set_trigger(TooltipTrigger::MANUAL);
        tooltip.set_open(true);
        let owner = tooltip.id();
        let mut runtime = UiRuntime::new(UiScene::new(tooltip));
        runtime.update(SIZE);
        runtime
            .scene()
            .with_widget(owner, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Tooltip>()
                    .unwrap()
                    .popup_bounds()
                    .height()
            })
            .unwrap()
    };
    let single = height("第一行");
    let triple = height("第一行\n第二行\n第三行");
    assert!(
        triple >= single + 28.0,
        "三行提示需为额外两行保留空间：{single} -> {triple}"
    );
}

#[test]
fn click_tooltip_follows_child_semantic_activation_once_and_repeats_close() {
    let button = Button::new("activate");
    let child = button.id();
    let mut tooltip = Tooltip::new(Box::new(button), "semantic help");
    tooltip.set_trigger(TooltipTrigger {
        hover: false,
        focus: false,
        click: true,
    });
    let owner = tooltip.id();
    let mut runtime = UiRuntime::new(UiScene::new(tooltip));
    runtime.update(SIZE);
    for (expected_kind, expected_open) in
        [(UiActionKind::Opened, true), (UiActionKind::Closed, false)]
    {
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: child,
            action: SemanticsAction::Activate,
        });
        let frame = runtime.update(SIZE);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.source == child && action.kind == UiActionKind::Activated)
                .count(),
            1
        );
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.source == owner && action.kind == expected_kind)
                .count(),
            1
        );
        assert_eq!(shown(&runtime, owner), expected_open);
    }
}

#[test]
fn semantic_activation_respects_empty_title_and_disabled_child_subtree() {
    for (title, enabled) in [("", true), ("help", false)] {
        let button = Button::new("activate");
        let child = button.id();
        let mut tooltip = Tooltip::new(Box::new(button), title);
        tooltip.set_enabled(enabled);
        tooltip.set_trigger(TooltipTrigger {
            hover: false,
            focus: false,
            click: true,
        });
        let owner = tooltip.id();
        let mut runtime = UiRuntime::new(UiScene::new(tooltip));
        runtime.update(SIZE);
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: child,
            action: SemanticsAction::Activate,
        });
        let frame = runtime.update(SIZE);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.source == child && action.kind == UiActionKind::Activated)
                .count(),
            usize::from(enabled)
        );
        assert!(!shown(&runtime, owner));
        assert!(
            !frame
                .actions
                .iter()
                .any(|action| action.source == owner && action.kind == UiActionKind::Opened)
        );
    }
}

#[test]
fn click_tooltip_tracks_keyboard_button_activation_without_double_toggle() {
    let button = Button::new("activate");
    let child = button.id();
    let mut tooltip = Tooltip::new(Box::new(button), "keyboard help");
    tooltip.set_trigger(TooltipTrigger {
        hover: false,
        focus: false,
        click: true,
    });
    let owner = tooltip.id();
    let mut runtime = UiRuntime::new(UiScene::new(tooltip));
    runtime.update(SIZE);
    runtime.focus_widget(child);
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    input.key_input(UiInputKey::Space, true, false);
    let pressed = step(&mut runtime, &mut input, 0.0);
    assert!(!shown(&runtime, owner));
    assert!(
        !pressed
            .actions
            .iter()
            .any(|action| action.source == child && action.kind == UiActionKind::Activated)
    );
    input.key_input(UiInputKey::Space, false, false);
    let released = step(&mut runtime, &mut input, 0.0);
    assert_eq!(
        released
            .actions
            .iter()
            .filter(|action| action.source == child && action.kind == UiActionKind::Activated)
            .count(),
        1
    );
    assert_eq!(
        released
            .actions
            .iter()
            .filter(|action| action.source == owner && action.kind == UiActionKind::Opened)
            .count(),
        1
    );
    assert!(shown(&runtime, owner));
}

#[test]
fn click_tooltip_pointer_activation_toggles_once_per_child_click() {
    let button = Button::new("activate");
    let child = button.id();
    let mut tooltip = Tooltip::new(Box::new(button), "pointer help");
    tooltip.set_trigger(TooltipTrigger {
        hover: false,
        focus: false,
        click: true,
    });
    let owner = tooltip.id();
    let mut runtime = UiRuntime::new(UiScene::new(tooltip));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    input.pointer_moved(center(&runtime, child));
    for (kind, open) in [(UiActionKind::Opened, true), (UiActionKind::Closed, false)] {
        input.primary_pressed();
        input.primary_released();
        let frame = step(&mut runtime, &mut input, 0.0);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.source == child && action.kind == UiActionKind::Activated)
                .count(),
            1
        );
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.source == owner && action.kind == kind)
                .count(),
            1
        );
        assert_eq!(shown(&runtime, owner), open);
    }
}

#[test]
fn click_tooltip_does_not_treat_text_field_space_as_activation() {
    let field = TextInput::new();
    let child = field.id();
    let mut tooltip = Tooltip::new(Box::new(field), "text help");
    tooltip.set_trigger(TooltipTrigger {
        hover: false,
        focus: false,
        click: true,
    });
    let owner = tooltip.id();
    let mut runtime = UiRuntime::new(UiScene::new(tooltip));
    runtime.update(SIZE);
    runtime.focus_widget(child);
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    input.key_input(UiInputKey::Space, true, false);
    step(&mut runtime, &mut input, 0.0);
    input.key_input(UiInputKey::Space, false, false);
    let frame = step(&mut runtime, &mut input, 0.0);
    assert!(!shown(&runtime, owner));
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.source == owner && action.kind == UiActionKind::Opened)
    );
}

#[test]
fn semantic_source_metadata_reaches_all_phases_without_faking_target_activation() {
    use std::{any::Any, cell::RefCell, rc::Rc};
    type Records = Rc<RefCell<Vec<(UiEventPhase, Option<WidgetId>, bool)>>>;
    struct Probe {
        id: WidgetId,
        bounds: math::Rect,
        child: Option<WidgetRef>,
        records: Records,
    }
    impl Widget for Probe {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn bounds(&self) -> math::Rect {
            self.bounds
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(100.0, 30.0)
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.bounds = math::Rect::from_min_max(origin, origin + self.preferred_size());
            if let Some(child) = &mut self.child {
                child.layout(origin, size);
            }
        }
        fn render(&self, _renderer: &mut Renderer) {}
        fn mark_clean(&mut self) {}
        fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
            if matches!(event.kind, UiEventKind::Key(_)) {
                self.records.borrow_mut().push((
                    ctx.phase(),
                    ctx.semantic_activation_target(),
                    ctx.is_semantic_activation(),
                ));
            }
        }
        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            if let Some(child) = &self.child {
                visitor(child.as_ref());
            }
        }
        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            if let Some(child) = &mut self.child {
                visitor(child.as_mut());
            }
        }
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
        fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
            Some(self)
        }
        fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
            Some(self)
        }
    }

impl eui::BoundedSemanticsWidget for Probe {
        fn semantics(&self) -> WidgetSemantics {
            let mut semantics = WidgetSemantics::with_role(SemanticsRole::Button);
            semantics.actions = vec![SemanticsActionKind::Activate];
            semantics
        }
}
    let records = Rc::new(RefCell::new(Vec::new()));
    let target = Probe {
        id: Button::new("identity").id(),
        bounds: math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        child: None,
        records: records.clone(),
    };
    let target_id = target.id();
    let root = Probe {
        id: Button::new("root identity").id(),
        bounds: target.bounds,
        child: Some(Box::new(target)),
        records: records.clone(),
    };
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: target_id,
        action: SemanticsAction::Activate,
    });
    runtime.update(SIZE);
    assert_eq!(
        *records.borrow(),
        vec![
            (UiEventPhase::Capture, Some(target_id), false),
            (UiEventPhase::Target, Some(target_id), true),
            (UiEventPhase::Bubble, Some(target_id), false),
        ]
    );
}

#[test]
fn background_activation_keeps_tooltip_closed_and_foreground_activation_opens() {
    let button = Button::new("background activation");
    let child = button.id();
    let mut tooltip = Tooltip::new(Box::new(button), "foreground help");
    tooltip.set_trigger(TooltipTrigger {
        hover: false,
        focus: false,
        click: true,
    });
    let owner = tooltip.id();
    let mut runtime = UiRuntime::new(UiScene::new(tooltip));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    input.focus_lost();
    step(&mut runtime, &mut input, 0.0);
    assert!(!runtime.scene().is_window_focused());
    runtime.focus_widget(child);
    runtime.update(SIZE);
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: child,
        action: SemanticsAction::Activate,
    });
    let background = runtime.update(SIZE);
    assert_eq!(
        background
            .actions
            .iter()
            .filter(|action| action.source == child && action.kind == UiActionKind::Activated)
            .count(),
        1
    );
    assert!(!shown(&runtime, owner), "后台窗口不应发布临时提示");
    assert!(
        !background
            .actions
            .iter()
            .any(|action| action.source == owner && action.kind == UiActionKind::Opened)
    );
    input.focus_gained();
    let foreground = step(&mut runtime, &mut input, 0.0);
    assert!(runtime.scene().is_window_focused());
    assert!(!shown(&runtime, owner), "单独回到前台不应重放后台点击");
    assert!(
        !foreground
            .actions
            .iter()
            .any(|action| action.source == child && action.kind == UiActionKind::Activated)
    );
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: child,
        action: SemanticsAction::Activate,
    });
    let activated = runtime.update(SIZE);
    assert_eq!(
        activated
            .actions
            .iter()
            .filter(|action| action.source == child && action.kind == UiActionKind::Activated)
            .count(),
        1
    );
    assert_eq!(
        activated
            .actions
            .iter()
            .filter(|action| action.source == owner && action.kind == UiActionKind::Opened)
            .count(),
        1
    );
    assert!(shown(&runtime, owner));
}
