use super::*;
use crate::blueprint_actions::BlueprintEditContext;
use cell_id::{IdGeneratorExt, SystemIdGenerator};

fn test_context() -> BlueprintEditContext {
    let mut ids = SystemIdGenerator;
    BlueprintEditContext {
        project: ids.generate(),
        asset: ids.generate(),
        graph: blueprint_editor::GraphTarget::Definition {
            definition: ids.generate(),
            graph: ids.generate(),
        },
        project_revision: Default::default(),
        document_revision: 1,
    }
}

#[test]
fn track_crud_reorder_rename_and_commit_roundtrip() {
    let handle = BlueprintTimelineHandle::new();
    let ctx = test_context();
    let mut ids = SystemIdGenerator;
    let node: NodeId = ids.generate();
    handle.open(ctx, node, "门动画".into(), DEFAULT_TIMELINE, false);

    {
        let mut s = handle.state.borrow_mut();
        assert_eq!(s.definition.tracks.len(), 1);
        assert!(s.add_track('V'));
        assert!(s.add_track('C'));
        assert!(s.add_track('E'));
        assert_eq!(s.definition.tracks.len(), 4);
        assert!(s.move_track(3, -1));
        assert!(matches!(
            s.definition.tracks[2].kind,
            TimelineTrackKind::Event { .. }
        ));
        assert!(s.rename_track(2, "触发音效"));
        assert_eq!(s.definition.tracks[2].name, "触发音效");
        assert!(s.delete_track(1));
        assert_eq!(s.definition.tracks.len(), 3);
    }

    let edit = handle.take_pending_edit().expect("应生成属性编辑动作");
    let BlueprintEditKind::SetProperty {
        node: edit_node,
        name,
        value: SemanticValue::Text(encoded),
    } = edit.kind
    else {
        panic!("预期 SetProperty(Text)");
    };
    assert_eq!(edit_node, node);
    assert_eq!(name, PROPERTY_TIMELINE);
    let reparsed = TimelineDefinition::parse(&encoded).expect("序列化结果必须合法");
    assert_eq!(reparsed.tracks.len(), 3);
    assert_eq!(reparsed.tracks[1].name, "触发音效");
}

#[test]
fn keyframe_insert_handle_drag_interp_easing_and_copy_paste_work() {
    let handle = BlueprintTimelineHandle::new();
    let mut ids = SystemIdGenerator;
    let node: NodeId = ids.generate();
    handle.open(test_context(), node, "曲线".into(), DEFAULT_TIMELINE, false);

    {
        let mut s = handle.state.borrow_mut();
        assert!(s.insert_key(2.5, 0.75));
        let sel = s.selected_key.expect("插入后应自动选中新关键帧");
        assert_eq!(sel.key_index, 1);

        // 设置句柄类型并拖动控制柄
        assert!(s.set_selected_key_handle_type(TimelineHandleType::Free));
        assert!(s.update_handle_position(0, 0, 1, true, 3.2, 1.4));
        assert!(s.set_selected_key_interp(TimelineInterpMode::Bounce));
        assert!(s.set_selected_key_easing(TimelineEasingType::EaseInOut));

        // 复制并粘贴关键帧
        assert!(s.copy_selected_key());
        assert!(s.paste_key_at(4.0, false));
        let TimelineTrackKind::Float { keys } = &s.definition.tracks[0].kind else {
            panic!("预期浮点轨");
        };
        assert_eq!(keys.len(), 4);
        assert_eq!(keys[1].interp, TimelineInterpMode::Bounce);
        assert_eq!(keys[1].easing, TimelineEasingType::EaseInOut);
        assert_eq!(keys[1].handle_right_type, TimelineHandleType::Free);
        assert!((keys[1].handle_right[1] - 1.4).abs() < 1e-6);
        assert_eq!(keys[2].time, 4.0);
        assert_eq!(keys[2].interp, TimelineInterpMode::Bounce);

        assert!(s.delete_selected_key());
        let TimelineTrackKind::Float { keys } = &s.definition.tracks[0].kind else {
            panic!("预期浮点轨");
        };
        assert_eq!(keys.len(), 3);
    }
    assert!(handle.take_pending_edit().is_some());
}

#[test]
fn vector_tree_channel_selection_edits_y_and_z_independently() {
    let handle = BlueprintTimelineHandle::new();
    let mut ids = SystemIdGenerator;
    let node: NodeId = ids.generate();
    handle.open(
        test_context(),
        node,
        "向量轨".into(),
        DEFAULT_TIMELINE,
        false,
    );

    {
        let mut s = handle.state.borrow_mut();
        assert!(s.add_track('V'));
        let vec_idx = s.selected_track;
        // 默认展开向量轨道
        assert!(s.is_track_expanded(&s.definition.tracks[vec_idx]));

        // 选中 Y 分量并插入关键帧
        s.select_track_channel(vec_idx, 1);
        assert_eq!(s.selected_channel, 1);
        assert!(s.insert_key(2.0, 3.5));

        // 选中 Z 分量并插入关键帧
        s.select_track_channel(vec_idx, 2);
        assert_eq!(s.selected_channel, 2);
        assert!(s.insert_key(3.0, -2.0));

        let TimelineTrackKind::Vector { x, y, z } = &s.definition.tracks[vec_idx].kind else {
            panic!("预期向量轨");
        };
        assert_eq!(x.len(), 2);
        assert_eq!(y.len(), 2);
        assert_eq!(y[1].value, 3.5);
        assert_eq!(z.len(), 2);
        assert_eq!(z[1].value, -2.0);
    }
}

#[test]
fn right_click_opens_blender_context_menu_and_applies_mode() {
    let handle = BlueprintTimelineHandle::new();
    let mut ids = SystemIdGenerator;
    let node: NodeId = ids.generate();
    handle.open(
        test_context(),
        node,
        "右键菜单".into(),
        DEFAULT_TIMELINE,
        false,
    );
    let mut scene = eui::UiScene::new(handle.widget());
    let size = Vec2::new(860.0, 360.0);
    scene.update(size, eui::UiInput::default());

    // 计算第一个关键帧在屏幕上的位置并右键点击
    let key_pos = {
        let panel = scene
            .root()
            .as_any()
            .downcast_ref::<BlueprintTimelinePanel>()
            .unwrap();
        let plot = panel.plot_rect(false);
        let s = handle.state.borrow();
        Vec2::new(
            BlueprintTimelinePanel::time_to_x(&s, plot, 0.0),
            BlueprintTimelinePanel::val_to_y(&s, plot, 0.0),
        )
    };

    scene.update_with_event(
        size,
        eui::UiInput::default(),
        UiEventKind::Pointer(eui::PointerEvent {
            kind: eui::PointerEventKind::Down,
            button: eui::PointerButton::Secondary,
            position: key_pos,
            pressed: true,
            modifiers: Default::default(),
        }),
    );

    assert_eq!(
        handle.state.borrow().selected_key,
        Some(KeySelection {
            track_index: 0,
            channel: 0,
            key_index: 0
        })
    );
    // 右键打开标准 eui::ContextMenu 浮层，并注册到 OverlayManager
    {
        let panel = scene
            .root()
            .as_any()
            .downcast_ref::<BlueprintTimelinePanel>()
            .unwrap();
        assert!(panel.context_menu.is_visible());
        let menu_entry = scene
            .overlay_manager()
            .entries()
            .iter()
            .find(|entry| entry.kind == eui::OverlayKind::ContextMenu)
            .expect("ContextMenu overlay entry should be registered");
        assert!(
            !menu_entry.portal,
            "embedded ContextMenu overlay must not use portal=true (otherwise render_overlay is skipped)"
        );
    }
    // Escape 由 OverlayManager 关闭右键菜单
    scene.update(
        size,
        eui::UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert!(
        !scene
            .root()
            .as_any()
            .downcast_ref::<BlueprintTimelinePanel>()
            .unwrap()
            .context_menu
            .is_visible()
    );

    let item_center = |scene: &eui::UiScene, action: MenuAction| {
        let panel = scene
            .root()
            .as_any()
            .downcast_ref::<BlueprintTimelinePanel>()
            .unwrap();
        let target_id = panel
            .menu_actions
            .iter()
            .find_map(|(id, candidate)| (*candidate == action).then_some(*id))
            .unwrap();
        let index = panel
            .context_menu
            .items()
            .iter()
            .position(|item| item.id == target_id)
            .unwrap();
        let rect = panel.context_menu.item_bounds(index).unwrap();
        (rect.min + rect.max) * 0.5
    };
    let send_pointer = |scene: &mut eui::UiScene, kind, button, position, pressed| {
        scene.update_with_event(
            size,
            eui::UiInput::default(),
            UiEventKind::Pointer(eui::PointerEvent {
                kind,
                button,
                position,
                pressed,
                modifiers: Default::default(),
            }),
        );
    };
    use eui::{PointerButton, PointerEventKind};
    for (submenu, choice) in [
        (
            ContextSubmenu::Interpolation,
            MenuAction::SetInterpMode(TimelineInterpMode::Constant),
        ),
        (
            ContextSubmenu::EasingType,
            MenuAction::SetEasingType(TimelineEasingType::EaseIn),
        ),
        (
            ContextSubmenu::HandleType,
            MenuAction::SetHandleType(TimelineHandleType::Vector),
        ),
    ] {
        let root_id = scene.root().id();
        scene
            .with_widget_mut_as::<BlueprintTimelinePanel, _>(root_id, |panel| {
                panel.open_context_menu_at(key_pos, submenu);
            })
            .unwrap();
        scene.update(size, eui::UiInput::default());
        let row = item_center(&scene, choice);
        send_pointer(&mut scene, PointerEventKind::Move, PointerButton::Primary, row, false);
        assert!(handle.take_pending_edit().is_none());
        // 右键点击菜单行不应触发编辑
        send_pointer(&mut scene, PointerEventKind::Down, PointerButton::Secondary, row, true);
        send_pointer(&mut scene, PointerEventKind::Up, PointerButton::Secondary, row, false);
        assert!(handle.take_pending_edit().is_none());
        // 左键点击并松开执行动作并关闭菜单
        send_pointer(&mut scene, PointerEventKind::Down, PointerButton::Primary, row, true);
        send_pointer(&mut scene, PointerEventKind::Up, PointerButton::Primary, row, false);
        assert!(handle.take_pending_edit().is_some());
        assert!(handle.take_pending_edit().is_none());
        assert!(
            !scene
                .root()
                .as_any()
                .downcast_ref::<BlueprintTimelinePanel>()
                .unwrap()
                .context_menu
                .is_visible()
        );
    }
    let state = handle.state.borrow();
    let key = state.selected_float_key().unwrap();
    assert_eq!(key.handle_right_type, TimelineHandleType::Vector);
    assert!(key.interp.is_bezier());
}

#[test]
fn canceled_timeline_drag_restores_definition_without_an_edit() {
    let handle = BlueprintTimelineHandle::new();
    let context = test_context();
    let node = SystemIdGenerator.generate();
    handle.open(context, node, "取消拖动".into(), DEFAULT_TIMELINE, false);
    let mut panel = handle.widget();
    let original = handle.state.borrow().definition.length;
    panel.drag = Some(DragMode::ScrubLength {
        start_x: 0.,
        start_length: original,
    });
    panel.drag_source = Some((context, node));
    panel.drag_dirty = true;
    handle.state.borrow_mut().definition.length = original + 2.;
    assert!(panel.finish_drag(false));
    assert_eq!(handle.state.borrow().definition.length, original);
    assert!(handle.take_pending_edit().is_none());
}

#[test]
fn dense_key_time_retains_the_original_when_there_is_no_valid_slot() {
    assert_eq!(bounded_key_time(0.008, 0.005, 0.003, 0.004), 0.004);
    assert_eq!(bounded_key_time(0.0094, 0.0042, 0.0094, 0.006), 0.009);
}

#[test]
fn read_only_mode_blocks_mutations() {
    let handle = BlueprintTimelineHandle::new();
    let mut ids = SystemIdGenerator;
    let node: NodeId = ids.generate();
    handle.open(test_context(), node, "只读".into(), DEFAULT_TIMELINE, true);
    {
        let mut s = handle.state.borrow_mut();
        assert!(!s.add_track('F'));
        assert!(!s.insert_key(1.0, 0.5));
        assert!(!s.set_length(10.0));
        assert!(!s.rename_track(0, "改名"));
        assert!(!s.delete_track(0));
    }
    assert!(handle.take_pending_edit().is_none());
}

#[test]
fn two_finger_wheel_pans_timeline_canvas_without_changing_span() {
    let handle = BlueprintTimelineHandle::new();
    let mut ids = SystemIdGenerator;
    let node: NodeId = ids.generate();
    handle.open(
        test_context(),
        node,
        "平移测试".into(),
        DEFAULT_TIMELINE,
        false,
    );
    let mut scene = eui::UiScene::new(handle.widget());
    let size = Vec2::new(800.0, 320.0);
    scene.update(size, eui::UiInput::default());

    let (t0_min, t0_max, v0_min, v0_max) = {
        let s = handle.state.borrow();
        (s.time_min, s.time_max, s.val_min, s.val_max)
    };
    let t_span = t0_max - t0_min;
    let v_span = v0_max - v0_min;

    let frame = scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(500.0, 180.0),
                ..Default::default()
            }),
            scroll_delta: Vec2::new(-40.0, 20.0),
            ..Default::default()
        },
    );
    assert!(frame.wheel_consumed);

    let s = handle.state.borrow();
    assert!(s.time_min < t0_min, "向右滑动应使时间窗口左移（内容右移）");
    assert!(s.val_min < v0_min, "向上滑动应使值窗口下移（内容上移）");
    assert!(((s.time_max - s.time_min) - t_span).abs() < 1e-9);
    assert!(((s.val_max - s.val_min) - v_span).abs() < 1e-9);
}

#[test]
fn pinch_zoom_scales_time_axis_and_keeps_pointer_anchored() {
    let handle = BlueprintTimelineHandle::new();
    let mut ids = SystemIdGenerator;
    let node: NodeId = ids.generate();
    handle.open(
        test_context(),
        node,
        "缩放测试".into(),
        DEFAULT_TIMELINE,
        false,
    );
    let mut scene = eui::UiScene::new(handle.widget());
    let size = Vec2::new(800.0, 320.0);
    scene.update(size, eui::UiInput::default());

    let pointer = Vec2::new(520.0, 180.0);
    let plot = scene
        .root()
        .as_any()
        .downcast_ref::<BlueprintTimelinePanel>()
        .unwrap()
        .plot_rect(false);
    let (span_before, anchor_before) = {
        let s = handle.state.borrow();
        (
            s.time_max - s.time_min,
            BlueprintTimelinePanel::x_to_time(&s, plot, pointer.x),
        )
    };

    let frame = scene.update_with_event(
        size,
        eui::UiInput::default(),
        UiEventKind::Zoom {
            position: pointer,
            factor: 2.0,
        },
    );
    assert!(frame.wheel_consumed);
    {
        let s = handle.state.borrow();
        let span_after = s.time_max - s.time_min;
        let anchor_after = BlueprintTimelinePanel::x_to_time(&s, plot, pointer.x);
        assert!((span_after - span_before * 0.5).abs() < 1e-6);
        assert!((anchor_after - anchor_before).abs() < 1e-6);
    }

    scene.update_with_event(
        size,
        eui::UiInput::default(),
        UiEventKind::Zoom {
            position: pointer,
            factor: 0.5,
        },
    );
    let s = handle.state.borrow();
    assert!(((s.time_max - s.time_min) - span_before).abs() < 1e-6);
    assert!(
        (BlueprintTimelinePanel::x_to_time(&s, plot, pointer.x) - anchor_before).abs() < 1e-6
    );
}

#[test]
fn transient_read_only_preserves_viewport_selection_and_sync_reports_changes() {
    let handle = BlueprintTimelineHandle::new();
    let ctx = test_context();
    let node: NodeId = SystemIdGenerator.generate();
    handle.open(ctx, node, "门曲线".into(), DEFAULT_TIMELINE, false);

    let (encoded, time_min, time_max, sel_key) = {
        let mut s = handle.state.borrow_mut();
        assert!(s.add_track('V'));
        s.select_track_channel(1, 1);
        assert!(s.insert_key(2.0, 0.75));
        s.time_min = 0.5;
        s.time_max = 3.5;
        (
            s.last_synced_text.clone(),
            s.time_min,
            s.time_max,
            s.selected_key,
        )
    };
    assert!(handle.take_pending_edit().is_some());

    // 瞬态切换只读：返回 true，重复调用幂等返回 false，并保留目标/视口/选中态
    assert!(handle.set_read_only(true));
    assert!(!handle.set_read_only(true));
    assert_eq!(handle.target(), Some((ctx.view_key(), node)));
    {
        let mut s = handle.state.borrow_mut();
        assert!(s.read_only);
        assert!(!s.add_track('F'));
        assert!(!s.insert_key(3.0, 1.0));
        assert_eq!(s.selected_track, 1);
        assert_eq!(s.selected_channel, 1);
        assert_eq!(s.selected_key, sel_key);
        assert_eq!(s.time_min, time_min);
        assert_eq!(s.time_max, time_max);
    }
    assert!(handle.take_pending_edit().is_none());

    // 权威快照恢复后 sync 解锁只读且仅在状态变化时返回 true
    assert!(handle.sync(ctx, node, "门曲线".into(), &encoded, false));
    assert!(!handle.sync(ctx, node, "门曲线".into(), &encoded, false));
    {
        let mut s = handle.state.borrow_mut();
        assert!(!s.read_only);
        assert_eq!(s.selected_track, 1);
        assert_eq!(s.selected_channel, 1);
        assert_eq!(s.selected_key, sel_key);
        assert_eq!(s.time_min, time_min);
        assert_eq!(s.time_max, time_max);
        assert!(s.insert_key(3.0, 1.0));
    }
    assert!(handle.take_pending_edit().is_some());
}

#[test]
fn delete_and_backspace_without_selected_key_still_stop_propagation() {
    struct BubbleSpy {
        id: WidgetId,
        bounds: Rect,
        child: BlueprintTimelinePanel,
        bubbled_keys: Rc<RefCell<Vec<UiKey>>>,
    }

    impl Widget for BubbleSpy {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn preferred_size(&self) -> Vec2 {
            self.child.preferred_size()
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + size);
            self.child.layout(origin, size);
        }
        fn render(&self, r: &mut Renderer) {
            self.child.render(r);
        }
        fn invalidation(&self) -> eui::WidgetInvalidation {
            self.child.invalidation()
        }
        fn mark_clean(&mut self) {
            self.child.mark_clean();
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            visitor(&self.child);
        }
        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            visitor(&mut self.child);
        }
        fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
            if ctx.phase() == UiEventPhase::Bubble
                && let UiEventKind::Key(k) = &event.kind
            {
                self.bubbled_keys.borrow_mut().push(k.key);
            }
        }
    }

    let handle = BlueprintTimelineHandle::new();
    let node: NodeId = SystemIdGenerator.generate();
    handle.open(test_context(), node, "删除拦截".into(), DEFAULT_TIMELINE, false);
    assert!(handle.state.borrow().selected_key.is_none());

    let bubbled = Rc::new(RefCell::new(Vec::new()));
    let child = handle.widget();
    let child_id = child.id();
    let mut scene = eui::UiScene::new(BubbleSpy {
        id: WidgetId::new_v4(),
        bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        child,
        bubbled_keys: bubbled.clone(),
    });
    let size = Vec2::new(800.0, 320.0);
    scene.update(size, eui::UiInput::default());
    scene.request_focus(child_id);
    scene.update(size, eui::UiInput::default());

    for key in [UiKey::Delete, UiKey::Backspace] {
        scene.update_with_event(
            size,
            eui::UiInput::default(),
            UiEventKind::Key(eui::UiKeyEvent {
                key,
                modifiers: Default::default(),
                repeat_count: 0,
            }),
        );
    }
    assert!(
        bubbled.borrow().is_empty(),
        "未选中关键帧时 Delete/Backspace 也不应冒泡到蓝图画布误删 Timeline 节点"
    );
}

#[test]
fn context_menu_submenu_items_carry_system_icon_refs() {
    let handle = BlueprintTimelineHandle::new();
    let node: NodeId = SystemIdGenerator.generate();
    handle.open(test_context(), node, "图标测试".into(), DEFAULT_TIMELINE, false);
    handle.state.borrow_mut().selected_key = Some(KeySelection {
        track_index: 0,
        channel: 0,
        key_index: 0,
    });
    let s = handle.state.borrow();
    let (items, _) = context_menu::build_context_menu_items(&s, ContextSubmenu::None);

    let sub_labels = [
        "手柄类型 Handle Type",
        "插值模式 Interpolation",
        "缓动类型 Easing Type",
    ];
    for label in sub_labels {
        let sub = items
            .iter()
            .find(|item| item.label == label)
            .unwrap_or_else(|| panic!("missing submenu {label}"));
        assert!(!sub.children.is_empty());
        let mut checked = 0usize;
        let mut stack = sub.children.clone();
        while let Some(child) = stack.pop() {
            if !child.children.is_empty() {
                stack.extend(child.children);
            } else if matches!(child.kind, eui::MenuItemKind::Radio { .. }) {
                let icon = child.icon.as_ref().unwrap_or_else(|| {
                    panic!(
                        "submenu item {:?} in {label} must have a system IconRef",
                        child.label
                    )
                });
                assert!(
                    icon.as_str().starts_with("cell/editor/timeline-"),
                    "unexpected icon ref {:?} for {:?}",
                    icon.as_str(),
                    child.label
                );
                checked += 1;
            }
        }
        assert!(checked > 0, "submenu {label} should contain radio items");
    }

    let interp_sub = items
        .iter()
        .find(|item| item.label == "插值模式 Interpolation")
        .unwrap();
    let column_breaks = interp_sub
        .children
        .iter()
        .filter(|item| matches!(item.kind, eui::MenuItemKind::ColumnBreak))
        .count();
    assert_eq!(column_breaks, 2, "Interpolation Mode should lay out 3 flat columns");
    assert!(
        interp_sub.children.iter().all(|item| item.children.is_empty()),
        "Interpolation Mode should not nest submenus"
    );
}
