use super::*;

#[cfg(test)]
mod debug_projection_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    fn fixture() -> (BlueprintViews, View, NodeId, BlueprintDebugContext) {
        let mut document = BlueprintEditor::new();
        let node = document.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(80., 100.));
        let views = BlueprintViews::new();
        views.sync(Some(Arc::new(document)), Some(node), String::new());
        views.set_edit_context(None, true, false);
        let context = BlueprintDebugContext {
            project: SystemIdGenerator.generate(),
            asset: SystemIdGenerator.generate(),
            definition: SystemIdGenerator.generate(),
            graph: SystemIdGenerator.generate(),
            source: None,
            session_generation: 4,
            config_generation: 7,
        };
        views.set_debug_context(Some(context));
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.layout(Vec2::ZERO, Vec2::new(800., 600.));
        (views, view, node, context)
    }

    fn choose(views: &BlueprintViews, lease: DebugMenuLease, item: eui::MenuItemId) {
        let mut action = UiAction::new(lease.menu, UiActionKind::SelectionChanged);
        action.value = UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::StableId(item)),
        };
        views.handle_action(&action);
    }

    #[test]
    fn readonly_canvas_enqueues_without_author_context_or_geometry() {
        let (views, mut view, node, context) = fixture();
        assert_eq!(views.debug_canvas_widget(), Some(view.id));
        assert!(views.canvas_geometry().is_none());
        assert!(views.request_toggle_selected_breakpoint());
        assert_eq!(
            views.take_debug_request(),
            Some(BlueprintDebugRequest {
                context,
                node,
                action: BlueprintDebugAction::Toggle,
            })
        );
        assert!(view.open_event_once_menu(node, Vec2::new(200., 200.)));
        let lease = views.state.borrow().debug_surface.debug_menu.unwrap();
        assert!(lease.valid(&views.state.borrow()));
        choose(&views, lease, lease.toggle_or_remove);
        assert_eq!(
            views.take_debug_request().unwrap().action,
            BlueprintDebugAction::Toggle
        );
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn frozen_canvas_uses_device_icons_without_author_inspector_metadata() {
        use blueprint_editor::{
            BlueprintDefinition, BlueprintGesture, BlueprintInput, BlueprintInputEvent,
            BlueprintInputPhase, BlueprintMouseButton, EventHandlerDeclaration, NodeTemplate,
        };
        let mut document = BlueprintEditor::new();
        let gesture = document.add_node(NodeTemplate::InputEvent, Vec2::ZERO);
        let mouse = document.add_node(NodeTemplate::InputEvent, Vec2::new(300., 0.));
        let graph = SystemIdGenerator.generate();
        let mut definition = BlueprintDefinition::new(SystemIdGenerator.generate());
        for (entry, input) in [
            (gesture, BlueprintInput::Gesture(BlueprintGesture::Pinch)),
            (mouse, BlueprintInput::Mouse(BlueprintMouseButton::Secondary)),
        ] {
            definition.handlers.push(EventHandlerDeclaration {
                id: SystemIdGenerator.generate(),
                event: SystemIdGenerator.generate(),
                graph,
                entry,
                target: None,
                host_event: BlueprintInputEvent {
                    input,
                    phase: BlueprintInputPhase::Pressed,
                    modifiers: Default::default(),
                }
                .host_event(),
            });
        }
        let views = BlueprintViews::new();
        views.sync(Some(Arc::new(document)), None, String::new());
        views.set_edit_context(None, true, false);
        views.sync_input_event_icons(&definition);
        let state = views.state.borrow();
        assert!(state.qualified_inspector_metadata().is_none());
        assert_eq!(state.input_event_icon(gesture), Some(&cell_icons::builtin::editor::INPUT_GESTURE));
        assert_eq!(state.input_event_icon(mouse), Some(&cell_icons::builtin::editor::INPUT_MOUSE));
    }

    #[test]
    fn stale_menu_and_missing_nodes_cannot_enqueue() {
        let (views, mut view, node, context) = fixture();
        assert!(view.open_event_once_menu(node, Vec2::new(200., 200.)));
        let lease = views.state.borrow().debug_surface.debug_menu.unwrap();
        views.set_debug_context(Some(BlueprintDebugContext {
            config_generation: context.config_generation + 1,
            ..context
        }));
        choose(&views, lease, lease.toggle_or_remove);
        assert!(views.take_debug_request().is_none());
        assert!(view.open_event_once_menu(node, Vec2::new(200., 200.)));
        let lease = views.state.borrow().debug_surface.debug_menu.unwrap();
        views.sync(
            Some(Arc::new(BlueprintEditor::new())),
            Some(node),
            String::new(),
        );
        choose(&views, lease, lease.toggle_or_remove);
        assert!(views.take_debug_request().is_none());
        assert!(!views.request_toggle_selected_breakpoint());
        assert!(!view.open_event_once_menu(SystemIdGenerator.generate(), Vec2::ZERO));
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn cursor_only_marker_is_not_a_disabled_breakpoint_and_preserves_author_epoch() {
        let (views, mut view, node, _) = fixture();
        let epoch = views.state.borrow().epoch;
        let marker = BlueprintBreakpointMarker {
            node,
            configured: false,
            enabled: false,
            bound: false,
            current: true,
        };
        views.set_debug_markers(vec![marker]);
        let debug_epoch = views.state.borrow().debug_surface.debug.epoch;
        views.set_debug_markers(vec![marker]);
        assert_eq!(views.state.borrow().debug_surface.debug.epoch, debug_epoch);
        assert_eq!(views.state.borrow().epoch, epoch);
        assert!(view.open_event_once_menu(node, Vec2::new(200., 200.)));
        let lease = views.state.borrow().debug_surface.debug_menu.unwrap();
        assert!(!lease.remove);
        assert!(lease.enabled.is_none());
        views.set_debug_markers(vec![BlueprintBreakpointMarker {
            configured: true,
            ..marker
        }]);
        assert!(!view.event_once_menu_valid());
        assert!(view.open_event_once_menu(node, Vec2::new(200., 200.)));
        let lease = views.state.borrow().debug_surface.debug_menu.unwrap();
        assert!(lease.remove);
        let (item, enabled) = lease.enabled.unwrap();
        assert!(enabled);
        choose(&views, lease, item);
        assert_eq!(
            views.take_debug_request().unwrap().action,
            BlueprintDebugAction::SetEnabled(true)
        );
    }

    #[test]
    fn focus_node_centers_in_the_full_canvas() {
        let (views, view, node, _) = fixture();
        let id = view.id;
        let mut scene = eui::UiScene::new(view);
        scene.update(Vec2::new(800., 600.), Default::default());
        assert!(views.focus_node(&mut scene, node));
        scene
            .with_widget(id, |widget| {
                let view = widget.as_any().downcast_ref::<View>().unwrap();
                let state = view.state.borrow();
                let document = state.author.document.as_ref().unwrap();
                let (origin, scale) = view.transform(document);
                let rect = view.node_rect(document.node(node).unwrap(), origin, scale);
                let top = view.bounds.min.y;
                let expected = (top + view.bounds.max.y) * 0.5;
                assert!(((rect.min.y + rect.max.y) * 0.5 - expected).abs() < 0.01);
                assert!(
                    rect.min.y >= top,
                    "focused node header must be inside the canvas"
                );
            })
            .unwrap();
    }

    #[test]
    fn enabled_breakpoint_renders_dark_rim_when_idle_and_compact_glow_with_yellow_node_border_when_paused() {
        let (views, view, node, _) = fixture();
        // 1. 未走到断点时：红色实心圆 + 黑色半透明描边框，不发光，且无黄色暂停边框。
        views.set_debug_markers(vec![BlueprintBreakpointMarker {
            node,
            configured: true,
            enabled: true,
            bound: false,
            current: false,
        }]);
        let mut font = eui::FontAtlas::default();
        let mut r_idle = Renderer::new(&mut font, None);
        view.render(&mut r_idle);
        let mesh_idle = r_idle.into_mesh();
        let red_fill = eui::Theme::dark().palette.danger;
        let circle_fill: Vec<_> = mesh_idle
            .vertices
            .iter()
            .filter(|v| v.mode == -1. && v.color == red_fill)
            .collect();
        assert_eq!(circle_fill.len(), 4, "应绘制 1 个解析圆形断点填充 Quad");
        for v in &circle_fill {
            assert!(
                (v.data[0] - v.data[1]).abs() < 0.001,
                "断点宽高必须相等以构成规整圆形"
            );
            assert!(
                (v.data[2] - v.data[0]).abs() < 0.001,
                "圆角半径必须等于半径以构成正圆"
            );
        }
        let dark_rim = mesh_idle.vertices.iter().any(|v| {
            v.mode == -2.
                && v.color.r() == 0
                && v.color.g() == 0
                && v.color.b() == 0
                && v.color.a() > 0
                && v.color.a() < 255
        });
        assert!(dark_rim, "未走到断点时应带黑色半透明边框");
        let idle_white_glow = mesh_idle.vertices.iter().any(|v| {
            v.mode == -3. && v.color.r() == 255 && v.color.g() == 255 && v.color.b() == 255
        });
        assert!(!idle_white_glow, "未走到断点时不应发光");

        // 2. 走到断点暂停时：节点自身圆角边框变黄，断点边缘带更紧凑的白色外发光。
        views.set_debug_markers(vec![BlueprintBreakpointMarker {
            node,
            configured: true,
            enabled: true,
            bound: false,
            current: true,
        }]);
        let mut r_paused = Renderer::new(&mut font, None);
        view.render(&mut r_paused);
        let mesh_paused = r_paused.into_mesh();
        let yellow_border = eui::Theme::dark().palette.warning;
        let rounded_yellow_border = mesh_paused
            .vertices
            .iter()
            .any(|v| v.mode == -2. && v.color == yellow_border && v.data[2] > 0.0);
        assert!(
            rounded_yellow_border,
            "暂停节点应直接将原节点圆角边框改为黄色而非外加直角框"
        );
        let compact_white_glow = mesh_paused.vertices.iter().any(|v| {
            v.mode == -3.
                && v.color.r() == 255
                && v.color.g() == 255
                && v.color.b() == 255
                && v.color.a() > 0
                && v.data[3] <= 4.3
        });
        assert!(compact_white_glow, "走到断点时应带收敛的白色边缘发光");
    }

    #[test]
    fn last_executed_node_renders_animated_flowing_border_and_requests_frames() {
        let (views, mut view, node, _) = fixture();
        assert!(
            !view.widget_policy().needs_frame,
            "未处于调试高亮节点时不应请求逐帧刷新"
        );

        views.set_last_executed_node(Some(node));
        assert!(
            view.widget_policy().needs_frame,
            "存在调试当前节点时应请求逐帧刷新以驱动流光走动"
        );

        let mut font = eui::FontAtlas::default();
        let mut r0 = Renderer::new(&mut font, None);
        view.render(&mut r0);
        let mesh0 = r0.into_mesh();

        // 应包含流光底框（圆角绿色描边 mode == -2）与流光峰值柔光阴影（mode == -3）。
        assert!(
            mesh0.vertices.iter().any(|v| {
                v.mode == -2. && v.color == Color32::from_rgb(109, 211, 177).with_alpha(v.color.a())
            }),
            "调试节点应绘制圆角底框"
        );
        view.update_frame(0.5, eui::MotionTheme::default());
        let mut r1 = Renderer::new(&mut font, None);
        view.render(&mut r1);
        let mesh1 = r1.into_mesh();

        let centers: Vec<Vec2> = [&mesh0, &mesh1]
            .into_iter()
            .map(|mesh| {
                let verts: Vec<_> = mesh
                    .vertices
                    .iter()
                    .filter(|v| {
                        v.mode == -3.
                            && v.color == Color32::from_rgb(138, 230, 201).with_alpha(v.color.a())
                    })
                    .collect();
                assert_eq!(verts.len(), 4, "流光前锋应绘制 1 个柔光阴影 Quad");
                verts.iter().fold(Vec2::ZERO, |acc, v| acc + v.pos) * 0.25
            })
            .collect();
        assert!(
            centers[0].distance(centers[1]) > 10.0,
            "update_frame 推进相位后，流光前锋应沿节点边框明显移动"
        );

        views.set_last_executed_node(None);
        assert!(
            !view.widget_policy().needs_frame,
            "清除调试当前节点后应停止逐帧刷新"
        );
    }

    #[test]
    fn changing_theme_repaints_cached_nodes_and_flow_wires_without_resetting_print() {
        use blueprint_editor::NodeTemplate;
        let mut graph = BlueprintEditor::new();
        let start = graph.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
        let print = graph.add_node(NodeTemplate::PrintString, Vec2::new(420., 0.));
        graph.connect(start, 0, print, 0).unwrap();
        let value = graph.add_node(NodeTemplate::Float, Vec2::new(0., 180.));
        graph.connect(value, 0, print, 1).unwrap();
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(start), String::new());
        let view = View::new(Kind::Canvas, views.state.clone());
        view.render_caches
            .pan_cache
            .borrow_mut()
            .toggle_print(print);
        let mut scene = eui::UiScene::new(view);
        let epoch = views.state.borrow().epoch;
        let mut previous = None;
        for theme in [
            eui::Theme::default(),
            eui::Theme::light(),
            eui::Theme::default(),
        ] {
            scene.set_theme(theme).unwrap();
            let frame = scene.update(Vec2::new(800., 600.), Default::default());
            let canvas = theme.palette.canvas;
            let palette = crate::blueprint_theme::BlueprintTypePalette::from_theme(&theme);
            let ink = theme.palette.text;
            assert!(frame.mesh.vertices.iter().any(|v| v.color == canvas));
            assert!(frame.mesh.glyphs.iter().any(|g| g.color == ink));
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let cache = view.render_caches.pan_cache.borrow();
            assert!(!cache.print_folded(print, &graph));
            let mesh = cache.mesh();
            for ty in [
                blueprint_editor::PinType::Flow,
                blueprint_editor::PinType::Number,
            ] {
                let ink = palette.color(ty);
                assert!(
                    mesh.vertices
                        .iter()
                        .any(|v| v.color == ink && v.pos.x > 250. && v.pos.x < 380.)
                );
            }
            if let Some(old) = previous {
                assert!(!Arc::ptr_eq(&old, mesh));
            }
            previous = Some(mesh.clone());
        }
        assert_eq!(views.state.borrow().epoch, epoch);
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn execution_transition_animates_wire_pulse_for_one_second() {
        let mut document = BlueprintEditor::new();
        let begin = document.add_node(
            blueprint_editor::NodeTemplate::BeginPlay,
            Vec2::new(60., 100.),
        );
        let print = document.add_node(
            blueprint_editor::NodeTemplate::PrintString,
            Vec2::new(420., 100.),
        );
        assert!(document.connect(begin, 0, print, 0).is_ok());

        let views = BlueprintViews::new();
        views.sync(Some(Arc::new(document)), None, String::new());
        views.set_edit_context(None, true, false);
        let context = BlueprintDebugContext {
            project: SystemIdGenerator.generate(),
            asset: SystemIdGenerator.generate(),
            definition: SystemIdGenerator.generate(),
            graph: SystemIdGenerator.generate(),
            source: None,
            session_generation: 1,
            config_generation: 1,
        };
        views.set_debug_context(Some(context));
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.layout(Vec2::ZERO, Vec2::new(900., 600.));

        views.set_last_executed_node(Some(begin));
        views.set_last_executed_node(Some(print));
        assert!(
            view.widget_policy().needs_frame,
            "执行从一个节点跳转到下一个节点时应请求逐帧刷新驱动连线流光"
        );

        let mut font = eui::FontAtlas::default();
        view.update_frame(0.25, eui::MotionTheme::default());
        let mut r0 = Renderer::new(&mut font, None);
        view.render(&mut r0);
        let m0 = r0.into_mesh();

        view.update_frame(0.35, eui::MotionTheme::default());
        let mut r1 = Renderer::new(&mut font, None);
        view.render(&mut r1);
        let m1 = r1.into_mesh();

        let xs: Vec<f32> = [&m0, &m1]
            .into_iter()
            .map(|mesh| {
                // 仅筛选连线流光峰值辉晕。
                let verts: Vec<_> = mesh
                    .vertices
                    .iter()
                    .filter(|v| {
                        v.mode == -3.
                            && v.color == Color32::from_rgb(168, 242, 213).with_alpha(v.color.a())
                    })
                    .collect();
                assert_eq!(verts.len(), 4, "连线流光进行中应绘制 1 个前锋辉晕 Quad");
                verts.iter().map(|v| v.pos.x).sum::<f32>() * 0.25
            })
            .collect();
        let (x0, x1) = (xs[0], xs[1]);
        assert!(
            x1 > x0 + 20.0,
            "连线流光应随时间沿连线路径从起点向终点推进 (x0={x0}, x1={x1})"
        );

        // 超过 1.0s 后连线流光自动结束。
        view.update_frame(0.45, eui::MotionTheme::default());
        let mut r_done = Renderer::new(&mut font, None);
        view.render(&mut r_done);
        let m_done = r_done.into_mesh();
        assert!(
            !m_done.vertices.iter().any(|v| {
                v.mode == -3. && v.color == Color32::from_rgb(168, 242, 213).with_alpha(v.color.a())
            }),
            "超过 1.0s 后连线流光应消失"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::PointerEventKind;
    use eui::WidgetExt;
    #[test]
    fn late_author_epoch_after_paint_survives_mark_clean_without_layout() {
        let (views, mut scene, _, _, _) = editable_fixture(Kind::Canvas);
        let mut font = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        scene.root().render(&mut renderer);
        // Web 交付可发生在 CPU 绘制后、其完成结果被消费前；清理旧帧不能确认新工作。
        views.state.borrow_mut().epoch += 1;
        scene.root_mut().mark_clean();
        assert_eq!(scene.root().invalidation(), eui::WidgetInvalidation::Paint);
        let mut renderer = Renderer::new(&mut font, None);
        scene.root().render(&mut renderer);
        scene.root_mut().mark_clean();
        assert_eq!(scene.root().invalidation(), eui::WidgetInvalidation::Clean);
    }

    #[test]
    fn run_gate_observes_inline_text_and_ime_without_treating_focus_or_pending_as_drafts() {
        let (views, mut scene, graph, node, _) = editable_fixture(Kind::Canvas);
        let context = views.state.borrow().author.context.unwrap();
        {
            let view = scene
                .root_mut()
                .as_any_mut()
                .downcast_mut::<View>()
                .unwrap();
            view.inline_editor.field = Some(FieldLease {
                context,
                node,
                field: Field::Title,
            });
            view.inline_editor.field_input
                .set_text(graph.node(node).unwrap().title.clone());
            view.inline_editor.field_input.set_enabled(true);
        }
        assert!(!views.has_unconfirmed_draft(&scene));
        {
            let view = scene
                .root_mut()
                .as_any_mut()
                .downcast_mut::<View>()
                .unwrap();
            view.inline_editor.field_input.update_interaction(eui::EventState {
                focus: true,
                text_edit: Some(eui::TextEditState {
                    preedit: Some("拼音".into()),
                    ..Default::default()
                }),
                ..Default::default()
            });
        }
        assert!(views.has_unconfirmed_draft(&scene));
        assert!(views.cancel_input_drafts(&mut scene));
        assert!(!views.has_unconfirmed_draft(&scene));
        assert!(views.take_edit_actions().is_empty());
        {
            let view = scene
                .root_mut()
                .as_any_mut()
                .downcast_mut::<View>()
                .unwrap();
            view.inline_editor.field = Some(FieldLease {
                context,
                node,
                field: Field::Title,
            });
            view.inline_editor.field_input.set_text("Changed");
        }
        assert!(views.has_unconfirmed_draft(&scene));
        {
            let view = scene
                .root_mut()
                .as_any_mut()
                .downcast_mut::<View>()
                .unwrap();
            assert!(view.commit_field());
        }
        assert!(!views.has_unconfirmed_draft(&scene));
        let edits = views.take_edit_actions();
        assert_eq!(edits.len(), 1);
        views.move_submission_result(&edits[0], true);
        views.cancel_input_drafts(&mut scene);
        assert_eq!(
            views.inspector_snapshot().unwrap().pending,
            Some((Field::Title, "Changed".into()))
        );
        assert!(views.take_edit_actions().is_empty());
    }
    fn graph_target(byte: u8) -> blueprint_editor::GraphTarget {
        blueprint_editor::GraphTarget::Definition {
            definition: blueprint_editor::DefinitionId::from_bytes([77; 16]).unwrap(),
            graph: blueprint_editor::GraphId::from_bytes([byte; 16]).unwrap(),
        }
    }
    #[test]
    fn graph_identity_switch_retires_submitted_overlays_zoom_and_old_receipts() {
        let (views, mut scene, graph, node, second) = editable_fixture(Kind::Canvas);
        let mut a = views.state.borrow().author.context.unwrap();
        a.graph = graph_target(11);
        views.set_edit_context(Some(a), false, false);
        views.sync_author_snapshot(graph.clone(), a, Some(node), "a".into());
        views.invalidate_changed_views(&mut scene);
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        let old_geometry = views.canvas_geometry().unwrap();
        assert!(views.set_zoom_factor(2.));
        let move_kind = BlueprintEditKind::Move {
            node,
            position: Vec2::new(50., 50.),
        };
        let field_kind = parse_field(graph.node(node).unwrap(), Field::Title, "draft").unwrap();
        {
            let mut state = views.state.borrow_mut();
            state.pending.pending_move = PendingMove::from_kind(a, &move_kind);
            state.pending.pending_move.as_mut().unwrap().accepted = true;
            state.pending.pending_field = Some(PendingField {
                lease: FieldLease {
                    context: a,
                    node,
                    field: Field::Title,
                },
                kind: field_kind,
                value: "draft".into(),
                accepted: true,
                terminal_accepted: false,
                view_generation: 0,
                draft_generation: 0,
                submission: None,
            });
            let output = graph.node(node).unwrap().pin_id(0).unwrap();
            let input = graph.node(second).unwrap().pin_id(0).unwrap();
            state.pending.pending_wire = Some(PendingWire {
                context: a,
                kind: BlueprintEditKind::Connect {
                    from_node: node,
                    from_pin: output,
                    to_node: second,
                    to_pin: input,
                },
                accepted: true,
            });
        }
        let b = BlueprintEditContext {
            graph: graph_target(12),
            ..a
        };
        // Busy 可临时隐藏命令上下文，且作者交付可能先于上下文恢复。
        views.set_edit_context(None, false, true);
        views.sync_author_snapshot(graph.clone(), b, Some(node), "b".into());
        views.set_edit_context(Some(b), false, false);
        views.move_submission_result(
            &BlueprintEditAction {
                context: a,
                kind: move_kind,
            },
            true,
        );
        views.set_applied_receipt(Some(crate::blueprint_actions::BlueprintAppliedReceipt {
            before: a,
            after: BlueprintEditContext {
                document_revision: a.document_revision + 1,
                ..a
            },
        }));
        assert!(views.state.borrow().author.applied_receipt.is_none());
        assert!(views.state.borrow().pending.pending_move.is_none());
        assert!(views.state.borrow().pending.pending_field.is_none());
        assert!(views.state.borrow().pending.pending_wire.is_none());
        assert!(views.state.borrow().author.pointer_submission_ack.is_none());
        assert!(views.state.borrow().viewport.requested_zoom.is_none());
        assert!(views.state.borrow().viewport.painted_canvas.is_none());
        assert_eq!(views.state.borrow().author.author_context, Some(b));
        views.invalidate_changed_views(&mut scene);
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        assert_ne!(
            views.canvas_geometry().unwrap().context,
            old_geometry.context
        );
        assert_eq!(graph.node(node).unwrap().position, Vec2::new(40., 40.));
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn graph_identity_switch_cancels_pointer_and_restores_independent_navigation() {
        let (views, mut scene, graph, node, _) = editable_fixture(Kind::Canvas);
        let mut a = views.state.borrow().author.context.unwrap();
        a.graph = graph_target(13);
        views.set_edit_context(Some(a), false, false);
        views.sync_author_snapshot(graph.clone(), a, Some(node), "a".into());
        views.invalidate_changed_views(&mut scene);
        scene.update(Vec2::new(800., 600.), Default::default());
        scene.with_widget_mut(scene.root().id(), |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.camera.pan = Vec2::new(25., 18.);
            view.camera.zoom = 1.7;
            view.publish_geometry();
        });
        let geometry = views.canvas_geometry().unwrap();
        let down = geometry.origin
            + (graph.node(node).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        pointer_event(&mut scene, down, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            down + Vec2::splat(20.),
            PointerEventKind::Move,
            false,
        );
        let b = BlueprintEditContext {
            graph: graph_target(14),
            ..a
        };
        views.set_edit_context(Some(b), false, false);
        views.sync_author_snapshot(graph.clone(), b, Some(node), "b".into());
        pointer_event(
            &mut scene,
            down + Vec2::splat(30.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert_eq!((view.camera.pan, view.camera.zoom), (Vec2::ZERO, 1.));
        assert!(view.interaction.gesture.is_none());
        views.set_edit_context(Some(a), false, false);
        views.sync_author_snapshot(graph, a, Some(node), "a".into());
        views.invalidate_changed_views(&mut scene);
        scene.update(Vec2::new(800., 600.), Default::default());
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert_eq!((view.camera.pan, view.camera.zoom), (Vec2::new(25., 18.), 1.7));
    }
    #[test]
    fn wire_culling_includes_the_visible_feather_at_viewport_edges() {
        let mut view = View::new(Kind::Canvas, Default::default());
        view.bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.));
        assert!(view.wire_visible(Vec2::new(20., -2.), Vec2::new(80., -2.)));
        assert!(!view.wire_visible(Vec2::new(20., -4.), Vec2::new(80., -4.)));
    }

    #[test]
    fn later_node_body_occludes_lower_pin_in_dynamic_overlay() {
        let mut graph = BlueprintEditor::new();
        let lower = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        let lower_node = graph.node(lower).unwrap().clone();
        let pin_bounds =
            BlueprintPaint::pin_screen_bounds(&lower_node, lower_node.position, 0, Vec2::ZERO, 1.0)
                .unwrap();
        let upper = graph.add_node(
            blueprint_editor::NodeTemplate::Float,
            pin_bounds.min - Vec2::splat(4.0),
        );
        let mut view = View::new(Kind::Canvas, Rc::new(RefCell::new(State::default())));
        view.bounds = Rect::from_min_max(Vec2::splat(-512.), Vec2::splat(512.));
        let point = view.pin_position(&lower_node, 0, Vec2::ZERO, 1.);
        assert_ne!(view.hit_pin(&graph, point, Vec2::ZERO, 1.), Some((lower, 0)));
        assert!(view.wire_candidate(&graph, upper, 0, point, Vec2::ZERO, 1.).is_none());
        assert!(view.pin_is_covered_by_later_node(
            &graph,
            0,
            &lower_node,
            lower_node.position,
            0,
            (Vec2::ZERO, 1.0)
        ));

        graph.node_mut(upper).unwrap().position = pin_bounds.max + Vec2::splat(40.0);
        assert_eq!(view.hit_pin(&graph, point, Vec2::ZERO, 1.), Some((lower, 0)));
        let candidate = view.wire_candidate(&graph, upper, 0, point, Vec2::ZERO, 1.).unwrap();
        assert_eq!((candidate.node, candidate.pin), (lower, 0));
        assert!(!view.pin_is_covered_by_later_node(
            &graph,
            0,
            &lower_node,
            lower_node.position,
            0,
            (Vec2::ZERO, 1.0)
        ));
    }
    fn edit_context() -> BlueprintEditContext {
        use cell_id::IdGeneratorExt;
        BlueprintEditContext {
            graph: crate::test_support::current_graph(&BlueprintEditor::new()),
            project: cell_id::SystemIdGenerator.generate(),
            asset: cell_id::SystemIdGenerator.generate(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        }
    }
    #[test]
    fn dissolve_follows_author_removal_undo_and_graph_identity() {
        let views = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(blueprint_editor::NodeTemplate::String, Vec2::ZERO);
        let original = Arc::new(graph.clone());
        let mut ctx = edit_context();
        views.set_edit_context(Some(ctx), false, false);
        views.sync_author_snapshot(original.clone(), ctx, Some(node), String::new());
        let active = || views.state.borrow().pin_effects.dissolve.active();
        assert!(!active());
        graph.remove_node(node);
        let empty = Arc::new(graph);
        ctx.document_revision += 1;
        views.set_presentation_state(
            crate::blueprint_actions::BlueprintPresentationState::Invalid,
            false,
            true,
        );
        views.set_edit_context(Some(ctx), false, false);
        views.sync_author_snapshot(empty.clone(), ctx, None, String::new());
        assert!(active());
        assert!(
            views
                .state
                .borrow()
                .author
                .document
                .as_ref()
                .unwrap()
                .nodes
                .is_empty()
        );
        ctx.document_revision += 1;
        views.sync_author_snapshot(original.clone(), ctx, None, String::new());
        assert!(!active());
        views.sync_author_snapshot(empty.clone(), ctx, None, String::new());
        assert!(active());
        let mut state = views.state.borrow_mut();
        let duration = state.pin_effects.tuning.dissolve.duration;
        for _ in 0..14 {
            state
                .pin_effects
                .dissolve
                .advance(0.1, eui::MotionTheme::default(), duration);
        }
        drop(state);
        assert!(!active());
        views.sync_author_snapshot(original, ctx, None, String::new());
        ctx.graph = graph_target(42);
        views.sync_author_snapshot(empty, ctx, None, String::new());
        assert!(!active());
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn dissolve_preview_animates_without_removing_the_sample() {
        let views = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(blueprint_editor::NodeTemplate::PrintString, Vec2::ZERO);
        views.sync(Some(Arc::new(graph)), None, String::new());
        views.set_edit_context(None, true, false);
        let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
        let size = Vec2::new(900., 600.);
        scene.update(size, Default::default());
        views.set_dissolve_preview(Some(id));
        views.invalidate_changed_views(&mut scene);
        let before = scene.render(size).vertices.len();
        let view = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<View>()
            .unwrap();
        for _ in 0..8 {
            view.update_frame(0.1, eui::MotionTheme::default());
        }
        assert!(scene.render(size).vertices.len() > before + 100);
        let view = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<View>()
            .unwrap();
        view.update_frame(0.1, eui::MotionTheme::disabled());
        assert!(!views.state.borrow().pin_effects.dissolve.active());
        assert!(
            views
                .state
                .borrow()
                .author
                .document
                .as_ref()
                .unwrap()
                .node(id)
                .is_some()
        );
        assert!(views.take_edit_actions().is_empty());
    }

    fn editable_fixture(
        kind: Kind,
    ) -> (
        BlueprintViews,
        eui::UiScene,
        Arc<BlueprintEditor>,
        NodeId,
        NodeId,
    ) {
        let mut graph = BlueprintEditor::new();
        let first = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
        let second = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(400., 80.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.set_input_actions(BlueprintInputActions {
            disconnect_modifiers: Some(input::UiModifiers {
                alt: true,
                control: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        views.sync(Some(graph.clone()), Some(first), "test".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(kind, views.state.clone()));
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        (views, scene, graph, first, second)
    }
    #[test]
    fn expanded_print_owns_overlap_until_folded_again() {
        use blueprint_editor::NodeTemplate;
        let mut graph = BlueprintEditor::new();
        let print = graph.add_node(NodeTemplate::PrintString, Vec2::new(80., 30.));
        let later = graph.add_node(NodeTemplate::Branch, Vec2::new(110., 170.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), None, String::new());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.layout(Vec2::ZERO, Vec2::new(800., 600.));
        let (origin, scale) = view.transform(&graph);
        let point = origin + Vec2::new(160., 183.) * scale;
        assert_eq!(view.hit_node_at(&graph, point, origin, scale), Some(later));
        view.render_caches.pan_cache.get_mut().toggle_print(print);
        assert_eq!(view.hit_node_at(&graph, point, origin, scale), Some(print));
        let behind = graph.node(later).unwrap();
        assert!(view.pin_is_covered_by_later_node(
            &graph,
            1,
            behind,
            behind.position,
            0,
            (origin, scale)
        ));
        view.render_caches.pan_cache.get_mut().toggle_print(print);
        assert_eq!(view.hit_node_at(&graph, point, origin, scale), Some(later));
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn first_graph_hint_dismisses_without_creating_a_node() {
        let mut graph = BlueprintEditor::new();
        graph.add_node(
            blueprint_editor::NodeTemplate::BeginPlay,
            Vec2::new(40., 40.),
        );
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), None, String::new());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(800., 600.), Default::default());
        let hint = |scene: &eui::UiScene| {
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .start_hint_rect(&graph)
        };
        let close = hint(&scene).unwrap().max - Vec2::new(22., 38.);
        pointer_event(&mut scene, close, PointerEventKind::Down, false);
        pointer_event(&mut scene, close, PointerEventKind::Up, false);
        assert!(hint(&scene).is_none());
        assert!(views.take_edit_actions().is_empty());
    }

    fn pointer_event(scene: &mut eui::UiScene, position: Vec2, kind: PointerEventKind, alt: bool) {
        scene.update_with_event(
            Vec2::new(800., 600.),
            eui::UiInput::default(),
            UiEventKind::Pointer(eui::PointerEvent {
                kind,
                button: eui::PointerButton::Primary,
                position,
                pressed: !matches!(kind, PointerEventKind::Up | PointerEventKind::Cancel),
                modifiers: input::UiModifiers {
                    alt,
                    ..Default::default()
                },
            }),
        );
    }
    fn key_event(scene: &mut eui::UiScene, key: eui::UiKey) {
        scene.update_with_event(
            Vec2::new(800., 600.),
            Default::default(),
            UiEventKind::Key(eui::UiKeyEvent {
                key,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
    }
    #[test]
    fn canvas_modifier_selection_is_transient_and_managed_delete_does_not_double_dispatch() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let click = |scene: &mut eui::UiScene, node: NodeId, modifiers: input::UiModifiers| {
            let point = geometry.origin
                + (graph.node(node).unwrap().position + Vec2::new(60., 14.)) * geometry.scale;
            for kind in [PointerEventKind::Down, PointerEventKind::Up] {
                scene.update_with_event(
                    Vec2::new(800., 600.),
                    Default::default(),
                    UiEventKind::Pointer(eui::PointerEvent {
                        kind,
                        button: eui::PointerButton::Primary,
                        position: point,
                        pressed: kind == PointerEventKind::Down,
                        modifiers,
                    }),
                );
            }
        };
        click(
            &mut scene,
            second,
            input::UiModifiers {
                shift: true,
                ..Default::default()
            },
        );
        let selected = views.take_selection_actions();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].0.len(), 2);
        assert!(selected[0].0.contains(&first) && selected[0].0.contains(&second));
        assert_eq!(selected[0].1, Some(second));
        assert!(views.take_actions().is_empty());
        assert!(views.take_edit_actions().is_empty());
        // Control 在 Pin/连线上仍表示断开，在节点主体上表示切换选择。
        click(
            &mut scene,
            second,
            input::UiModifiers {
                control: true,
                ..Default::default()
            },
        );
        assert_eq!(
            views.take_selection_actions(),
            vec![(vec![first], Some(first))]
        );
        click(
            &mut scene,
            second,
            input::UiModifiers {
                command: true,
                ..Default::default()
            },
        );
        assert_eq!(views.take_selection_actions()[0].0.len(), 2);
        views.set_input_actions(BlueprintInputActions {
            author_shortcuts_managed: true,
            delete: true,
            ..Default::default()
        });
        key_event(&mut scene, eui::UiKey::Delete);
        assert!(views.take_edit_actions().is_empty());
        views.set_input_actions(BlueprintInputActions {
            delete: true,
            ..Default::default()
        });
        key_event(&mut scene, eui::UiKey::Delete);
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(&actions[0].kind, BlueprintEditKind::DeleteMany { nodes } if nodes.len() == 2)
        );
        assert_eq!(graph.nodes.len(), 2);
    }

    #[test]
    fn canvas_rename_uses_inline_field_and_selection_change_cancels_draft() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        assert!(views.begin_rename(&mut scene));
        scene.update(Vec2::new(800., 600.), Default::default());
        assert!(views.has_active_interaction(&scene));
        scene.with_widget_mut(scene.root().id(), |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            assert_eq!(view.inline_editor.field.unwrap().field, Field::Title);
            view.inline_editor.field_input.set_text("Renamed node");
        });
        key_event(&mut scene, eui::UiKey::Enter);
        let edits = views.take_edit_actions();
        assert_eq!(edits.len(), 1);
        assert!(
            matches!(&edits[0].kind, BlueprintEditKind::SetProperty { node, name, value: cell_semantics::SemanticValue::Text(value) }
            if *node == first && name == "blueprint.title" && value == "Renamed node")
        );
        assert_eq!(graph.node(first).unwrap().title, "浮点常量");
        // 已分派字段不是新的作者基线；开始第二次改名前先确认第一次结果，与真实文档 Host 一致。
        assert!(!views.begin_rename(&mut scene));
        views.move_submission_result(&edits[0], true);
        let mut context = edits[0].context;
        context.project_revision =
            cell_project::ProjectRevision::new(context.project_revision.value() + 1);
        context.document_revision += 1;
        let mut confirmed = (*graph).clone();
        confirmed.node_mut(first).unwrap().title = "Renamed node".into();
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(
            Arc::new(confirmed),
            context,
            Some(first),
            "confirmed".into(),
        );
        views.invalidate_changed_views(&mut scene);
        assert!(views.begin_rename(&mut scene));
        scene.update(Vec2::new(800., 600.), Default::default());
        views.set_selections(&[first, second], Some(first));
        key_event(&mut scene, eui::UiKey::Enter);
        assert!(views.take_edit_actions().is_empty());
        assert!(!views.has_active_interaction(&scene));
    }

    #[test]
    fn secondary_selection_change_cancels_a_node_draft_without_a_command() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let start = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(60., 14.)) * geometry.scale;
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            start + Vec2::new(30., 20.),
            PointerEventKind::Move,
            false,
        );
        assert!(views.has_active_interaction(&scene));
        views.set_selections(&[first, second], Some(first));
        pointer_event(
            &mut scene,
            start + Vec2::new(30., 20.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(!views.has_active_interaction(&scene));
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
    }
    #[test]
    fn released_wire_and_ball_share_one_endpoint_before_and_after_author_snapshot() {
        for reverse in [false, true] {
            let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
            let g = views.canvas_geometry().unwrap();
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let from = view.pin_position(graph.node(first).unwrap(), 0, g.origin, g.scale);
            let to = view.pin_position(graph.node(second).unwrap(), 0, g.origin, g.scale);
            let (fixed, destination) = if reverse { (to, from) } else { (from, to) };
            let pointer = destination + Vec2::new(20., 0.);
            pointer_event(&mut scene, fixed, PointerEventKind::Down, false);
            pointer_event(&mut scene, pointer, PointerEventKind::Move, false);
            pointer_event(&mut scene, pointer, PointerEventKind::Up, false);
            assert_eq!(views.take_edit_actions().len(), 1);
            let mut font = eui::FontAtlas::default();
            for published in [false, true] {
                if published {
                    let mut connected = (*graph).clone();
                    connected.connect(first, 0, second, 0).unwrap();
                    let mut context = g.context;
                    context.document_revision += 1;
                    views.set_edit_context(Some(context), false, false);
                    views.sync_author_snapshot(
                        Arc::new(connected),
                        context,
                        Some(first),
                        "connected".into(),
                    );
                }
                for elapsed in [0., 0.11, ReleasedFusion::MERGE] {
                    scene.with_widget_mut(g.widget, |w| {
                        w.as_any_mut()
                            .downcast_mut::<View>()
                            .unwrap()
                            .interaction.released_fusion
                            .as_mut()
                            .unwrap()
                            .elapsed = elapsed;
                    });
                    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
                    let effect = view.interaction.released_fusion.unwrap();
                    assert!(view.released_fusion_valid(effect));
                    let (start, end) = effect.wire_ends();
                    assert_eq!(if reverse { start } else { end }, effect.position());
                    if elapsed == 0. {
                        assert_eq!(
                            effect.position(),
                            crate::blueprint_paint::WireFusion::magnetic_tip(
                                pointer,
                                destination,
                                g.scale,
                            )
                        );
                    }
                    if elapsed == ReleasedFusion::MERGE {
                        assert_eq!(effect.position(), destination);
                    }
                    let mut r = Renderer::new(&mut font, None);
                    view.render(&mut r);
                    let actual = r.into_mesh();
                    let expected = |font: &mut eui::FontAtlas, a, b| {
                        let mut r = Renderer::new(font, None);
                        r.push_clip(g.bounds);
                        BlueprintPaint::draw_wire(&mut r, a, b, effect.data_type, 1.);
                        r.into_mesh()
                    };
                    let animated = expected(&mut font, start, end);
                    let count = actual
                        .vertices
                        .windows(animated.vertices.len())
                        .filter(|v| *v == animated.vertices.as_slice())
                        .count();
                    assert_eq!(count, 1, "exactly one animated wire even after publishing");
                    if elapsed < ReleasedFusion::MERGE {
                        let final_wire = expected(&mut font, from, to);
                        assert!(
                            !actual
                                .vertices
                                .windows(final_wire.vertices.len())
                                .any(|v| v == final_wire.vertices.as_slice()),
                            "no prematurely landed wire may be painted"
                        );
                    }
                }
            }
            assert!(views.take_edit_actions().is_empty());
        }
    }

    #[test]
    fn disconnect_wire_preserves_sibling_and_modifier_cursor_resets() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let mut connected = (*graph).clone();
        connected.connect(first, 0, second, 0).unwrap();
        connected.connect(first, 0, second, 1).unwrap();
        let graph = Arc::new(connected);
        views.sync(Some(graph.clone()), Some(first), "branches".into());
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        let g = views.canvas_geometry().unwrap();
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let start = view.pin_position(graph.node(first).unwrap(), 0, g.origin, g.scale);
        let end = view.pin_position(graph.node(second).unwrap(), 0, g.origin, g.scale);
        let curve = BlueprintPaint::wire_points(start, end);
        let point = curve[curve.len() / 2];
        assert_eq!(
            view.hit_wire(&graph, point, g.origin, g.scale),
            Some((second, 0))
        );
        views.set_input_actions(BlueprintInputActions {
            disconnect: true,
            ..Default::default()
        });
        assert_eq!(
            views.update_disconnect_cursor(Some(point)),
            Some(eui::CursorIcon::Hidden)
        );
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        assert!(views.take_edit_actions().is_empty());
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(actions[0].kind, BlueprintEditKind::Disconnect {node,pin}
            if node==second && pin==graph.node(second).unwrap().pin_id(0).unwrap())
        );
        let mut result = (*graph).clone();
        result.disconnect_pin(second, 0).unwrap();
        assert_eq!(result.connections.len(), 1);
        assert_eq!(result.connections[0].to_pin, 1);
        // 先完成首条命令，再开始新的捕获编辑；已提交墓碑有意阻止第二个未确认命令。
        views.move_submission_result(&actions[0], true);
        let confirmed = BlueprintEditContext {
            project_revision: cell_project::ProjectRevision::new(
                actions[0].context.project_revision.value() + 1,
            ),
            document_revision: actions[0].context.document_revision + 1,
            ..actions[0].context
        };
        views.set_edit_context(Some(confirmed), false, false);
        views.sync_author_snapshot(
            Arc::new(result),
            confirmed,
            Some(first),
            "confirmed cut".into(),
        );
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        // 点击输出 Pin 仍表示断开该 Pin 的全部连接。
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        pointer_event(&mut scene, start, PointerEventKind::Up, false);
        assert!(
            matches!(views.take_edit_actions()[0].kind,BlueprintEditKind::Disconnect {node,..} if node==first)
        );
        views.set_input_actions(Default::default());
        assert_eq!(
            views.update_disconnect_cursor(Some(point)),
            Some(eui::CursorIcon::Default)
        );
        assert_eq!(views.update_disconnect_cursor(Some(point)), None);
    }

    #[test]
    fn released_move_survives_old_snapshots_busy_and_context_gap_until_new_graph() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let action = release_move(&views, &mut scene, &graph, first);
        let BlueprintEditKind::Move { position, .. } = action.kind else {
            panic!()
        };
        views.move_submission_result(&action, true);
        for context in [Some(action.context), None, Some(action.context)] {
            views.set_edit_context(context, false, true);
            for _ in 0..3 {
                views.sync_author_snapshot(
                    Arc::new(graph.as_ref().clone()),
                    action.context,
                    Some(first),
                    "busy".into(),
                );
                views.invalidate_changed_views(&mut scene);
                assert_presented_position(&scene, &graph, first, position);
                assert!(views.take_edit_actions().is_empty());
            }
        }
        // Busy 结束不能证明异步作者查询已经到达。
        views.set_edit_context(Some(action.context), false, false);
        assert_presented_position(&scene, &graph, first, position);
        let mut next = action.context;
        next.document_revision += 1;
        next.project_revision = cell_project::ProjectRevision::new(2);
        views.set_edit_context(Some(next), false, false);
        views.sync_author_snapshot(graph.clone(), action.context, Some(first), "old".into());
        assert_presented_position(&scene, &graph, first, position);
        let mut committed = graph.as_ref().clone();
        assert!(committed.move_node(first, position));
        let committed = Arc::new(committed);
        views.sync_author_snapshot(committed.clone(), next, Some(first), "applied".into());
        assert!(views.state.borrow().pending.pending_move.is_none());
        assert_presented_position(&scene, &committed, first, position);
        // Undo 发布包含原坐标的新修订。
        next.document_revision += 1;
        next.project_revision = cell_project::ProjectRevision::new(3);
        views.set_edit_context(Some(next), false, false);
        views.sync_author_snapshot(graph.clone(), next, Some(first), "undo".into());
        assert_presented_position(&scene, &graph, first, graph.node(first).unwrap().position);
        assert!(views.take_edit_actions().is_empty());
    }

    fn release_move(
        views: &BlueprintViews,
        scene: &mut eui::UiScene,
        graph: &BlueprintEditor,
        node: NodeId,
    ) -> BlueprintEditAction {
        let geometry = views.canvas_geometry().unwrap();
        let start = geometry.origin
            + (graph.node(node).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        let original = graph.node(node).unwrap().position;
        pointer_event(scene, start, PointerEventKind::Down, false);
        pointer_event(
            scene,
            start + Vec2::new(20., 10.),
            PointerEventKind::Move,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        let end = start + Vec2::new(60., 30.);
        pointer_event(scene, end, PointerEventKind::Up, false);
        let mut actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        let action = actions.remove(0);
        let final_position = original + (end - start) / geometry.scale;
        assert!(
            matches!(action.kind, BlueprintEditKind::Move { node: id, position }
            if id == node && position == final_position)
        );
        assert_presented_position(scene, graph, node, final_position);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert!(view.interaction.gesture.is_none());
        assert!(view.interaction.gesture_geometry.is_none());
        assert!(view.interaction.drag.is_none());
        assert_eq!(graph.node(node).unwrap().position, original);
        pointer_event(scene, end, PointerEventKind::Up, false);
        assert!(views.take_edit_actions().is_empty());
        action
    }

    fn assert_presented_position(
        scene: &eui::UiScene,
        graph: &BlueprintEditor,
        node: NodeId,
        expected: Vec2,
    ) {
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert_eq!(view.node_position(graph.node(node).unwrap()), expected);
    }

    #[test]
    fn terminal_failure_with_unchanged_revision_retires_without_resurrection() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let action = release_move(&views, &mut scene, &graph, first);
        views.move_submission_result(&action, true);
        views.set_edit_context(None, false, true);
        views.reject_submitted_move();
        views.set_edit_context(Some(action.context), false, false);
        for _ in 0..3 {
            views.sync_author_snapshot(graph.clone(), action.context, Some(first), "failed".into());
            assert_presented_position(&scene, &graph, first, graph.node(first).unwrap().position);
        }
        assert!(views.state.borrow().pending.pending_move.is_none());
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn immediate_rejection_is_matched_to_the_submitted_move() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let action = release_move(&views, &mut scene, &graph, first);
        let other = BlueprintEditAction {
            context: action.context,
            kind: BlueprintEditKind::Move {
                node: second,
                position: Vec2::ZERO,
            },
        };
        views.move_submission_result(&other, false);
        assert!(views.state.borrow().pending.pending_move.is_some());
        views.move_submission_result(&action, false);
        assert!(views.state.borrow().pending.pending_move.is_none());
        assert_presented_position(&scene, &graph, first, graph.node(first).unwrap().position);
    }

    #[test]
    fn pending_move_retires_on_selection_identity_and_readonly_changes() {
        for change in 0..4 {
            let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
            let action = release_move(&views, &mut scene, &graph, first);
            let mut context = action.context;
            match change {
                0 => views.sync(Some(graph.clone()), Some(second), "selection".into()),
                1 => {
                    context.asset = edit_context().asset;
                    views.set_edit_context(Some(context), false, true);
                }
                2 => {
                    context.project = edit_context().project;
                    views.set_edit_context(Some(context), false, true);
                }
                _ => views.set_edit_context(Some(context), true, true),
            }
            assert!(views.state.borrow().pending.pending_move.is_none());
            views.set_edit_context(Some(action.context), false, false);
            views.sync_author_snapshot(graph.clone(), action.context, Some(first), "return".into());
            assert_presented_position(&scene, &graph, first, graph.node(first).unwrap().position);
            assert!(views.take_edit_actions().is_empty());
        }
    }

    #[test]
    fn connected_wire_endpoint_and_node_rect_follow_frozen_release_position() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let context = views.state.borrow().author.context.unwrap();
        let mut connected = graph.as_ref().clone();
        connected.connect(first, 0, second, 0).unwrap();
        let graph = Arc::new(connected);
        views.sync_author_snapshot(graph.clone(), context, Some(first), "connected".into());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        let action = release_move(&views, &mut scene, &graph, first);
        let BlueprintEditKind::Move { position, .. } = action.kind else {
            panic!()
        };
        views.move_submission_result(&action, true);
        views.set_edit_context(None, false, true);
        views.invalidate_changed_views(&mut scene);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let connection = &graph.connections[0];
        let (origin, scale) = view.transform(&graph);
        let from = graph.node(connection.from_node).unwrap();
        let to = graph.node(connection.to_node).unwrap();
        assert_eq!(
            view.node_rect(from, origin, scale).min,
            origin + position * scale
        );
        assert_eq!(
            view.pin_position(from, connection.from_pin, origin, scale),
            BlueprintPaint::pin_screen_position(from, position, connection.from_pin, origin, scale)
                .unwrap(),
        );
        assert_eq!(
            view.pin_position(to, connection.to_pin, origin, scale),
            BlueprintPaint::pin_screen_position(to, to.position, connection.to_pin, origin, scale)
                .unwrap(),
        );
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
    }

    #[test]
    fn queued_move_invalidation_and_accepted_move_author_input_gate() {
        for change in [
            "missing context",
            "busy",
            "new revision",
            "read only",
            "suspended presentation",
            "busy then ready before dispatch",
        ] {
            let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
            let geometry = views.canvas_geometry().unwrap();
            let start = geometry.origin
                + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
            pointer_event(&mut scene, start, PointerEventKind::Down, false);
            pointer_event(
                &mut scene,
                start + Vec2::new(60., 30.),
                PointerEventKind::Up,
                false,
            );
            let action = {
                let s = views.state.borrow();
                assert_eq!(s.edits.len(), 1);
                assert!(!s.pending.pending_move.as_ref().unwrap().accepted);
                s.edits[0].clone()
            };
            let mut next = action.context;
            next.document_revision += 1;
            match change {
                "missing context" => views.set_edit_context(None, false, true),
                "busy" => views.set_edit_context(Some(action.context), false, true),
                "new revision" => views.set_edit_context(Some(next), false, false),
                "read only" => views.set_edit_context(Some(action.context), true, false),
                "suspended presentation" => views.set_presentation_state(
                    crate::blueprint_actions::BlueprintPresentationState::BusySuspended,
                    false,
                    true,
                ),
                "busy then ready before dispatch" => {
                    views.set_edit_context(Some(action.context), false, true);
                    views.set_edit_context(Some(action.context), false, false);
                }
                _ => unreachable!(),
            }
            assert!(views.take_edit_actions().is_empty(), "{change}");
            assert!(views.state.borrow().pending.pending_move.is_none(), "{change}");
            // 队列失效后到达的确认回执不能复活该队列项。
            views.move_submission_result(&action, true);
            views.set_edit_context(Some(action.context), false, false);
            assert_presented_position(&scene, &graph, first, graph.node(first).unwrap().position);
        }

        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let action = release_move(&views, &mut scene, &graph, first);
        views.set_edit_context(None, false, true);
        assert!(!views.state.borrow().pending.pending_move.as_ref().unwrap().accepted);
        views.move_submission_result(&action, true);
        views.set_edit_context(Some(action.context), false, false);
        assert!(views.state.borrow().pending.pending_move.as_ref().unwrap().accepted);
        let BlueprintEditKind::Move { position, .. } = action.kind else {
            panic!()
        };
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        view.publish_geometry();
        let geometry = views.canvas_geometry().unwrap();
        let point = geometry.origin + (position + Vec2::new(30., 14.)) * geometry.scale;
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .interaction.gesture
                .is_none()
        );
        pointer_event(
            &mut scene,
            point + Vec2::new(40., 20.),
            PointerEventKind::Up,
            false,
        );
        key_event(&mut scene, eui::UiKey::Delete);
        assert!(views.take_edit_actions().is_empty());
        // 允许下一次指针预览，但其作者写入仍等待回执。
        assert_presented_position(
            &scene,
            &graph,
            first,
            position + Vec2::new(40., 20.) / geometry.scale,
        );
        assert_eq!(
            views.state.borrow().pending.pending_move.as_ref().unwrap().position,
            position
        );
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));

        views.sync_author_snapshot(graph.clone(), action.context, Some(first), "ready".into());
        assert_eq!(views.inspector_identity(), Some((action.context, first)));
        assert_eq!(
            views.submit_inspector_field(action.context, first, Field::Title, "标题".into()),
            Ok(false)
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(views.state.borrow().pending.pending_move.as_ref().unwrap().accepted);
    }

    #[test]
    fn busy_canvas_does_not_cancel_a_queued_inspector_position_confirmation() {
        let (views, _, graph, node, _) = editable_fixture(Kind::Canvas);
        let context = views.state.borrow().author.context.unwrap();
        views.sync_author_snapshot(graph.clone(), context, Some(node), "ready".into());
        assert_eq!(
            views.submit_inspector_field(context, node, Field::X, "56".into()),
            Ok(true)
        );

        views.set_presentation_state(
            crate::blueprint_actions::BlueprintPresentationState::BusySuspended,
            false,
            true,
        );
        views.set_edit_context(Some(context), false, false);

        let edits = views.take_edit_actions();
        assert!(matches!(
            edits.as_slice(),
            [BlueprintEditAction { context: source, kind: BlueprintEditKind::Move { node: target, position } }]
                if *source == context && *target == node && *position == Vec2::new(56., 40.)
        ));
        assert_eq!(graph.node(node).unwrap().position, Vec2::new(40., 40.));
    }

    #[test]
    fn cancelled_drag_and_click_never_create_pending_presentation_or_command() {
        for cancel in [true, false] {
            let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
            let geometry = views.canvas_geometry().unwrap();
            let start = geometry.origin
                + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
            pointer_event(&mut scene, start, PointerEventKind::Down, false);
            if cancel {
                pointer_event(
                    &mut scene,
                    start + Vec2::new(50., 30.),
                    PointerEventKind::Move,
                    false,
                );
                pointer_event(&mut scene, start, PointerEventKind::Cancel, false);
            }
            pointer_event(&mut scene, start, PointerEventKind::Up, false);
            assert!(views.state.borrow().pending.pending_move.is_none());
            assert!(views.take_edit_actions().is_empty());
            assert_presented_position(&scene, &graph, first, graph.node(first).unwrap().position);
        }
    }

    #[test]
    fn alt_drag_duplicate_keeps_sources_still_and_commits_only_on_release() {
        for (multi, cancel) in [(false, false), (true, true), (true, false)] {
            let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
            let mut selected = vec![first];
            if multi {
                selected.push(second);
                views.set_selections(&selected, Some(first));
            }
            let geometry = views.canvas_geometry().unwrap();
            let start = geometry.origin
                + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
            pointer_event(&mut scene, start, PointerEventKind::Down, true);
            // 抬起修饰键后仍然拖动副本，且结束事件携带最终位移。
            for distance in [20., 40., 60.] {
                pointer_event(
                    &mut scene,
                    start + Vec2::new(distance, distance),
                    PointerEventKind::Move,
                    false,
                );
                assert!(views.take_edit_actions().is_empty());
                for &id in &selected {
                    assert_presented_position(&scene, &graph, id, graph.node(id).unwrap().position);
                }
            }
            if cancel {
                key_event(&mut scene, eui::UiKey::Escape);
            }
            let delta = Vec2::new(110., 120.);
            pointer_event(&mut scene, start + delta, PointerEventKind::Up, false);
            let actions = views.take_edit_actions();
            assert!(views.state.borrow().pending.pending_move.is_none());
            if cancel {
                assert!(actions.is_empty());
            } else {
                assert_eq!(actions.len(), 1);
                assert_eq!(actions[0].context, geometry.context);
                assert!(matches!(
                    &actions[0].kind,
                    BlueprintEditKind::DuplicateMany { nodes, offset }
                        if nodes == &selected && (*offset - delta / geometry.scale).length() < 0.01
                ));
            }
        }
    }

    #[test]
    fn node_drag_snapping_is_independent_of_guides_and_uses_release_point() {
        for guides in [false, true] {
            for snap in [false, true] {
                let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
                views.set_node_alignment(guides, snap);
                let g = views.canvas_geometry().unwrap();
                let p = graph.node(first).unwrap().position;
                // 用对方底边对齐移动节点顶边，避免异高节点的中线或底边也进入阈值。
                let view = scene.root().as_any().downcast_ref::<View>().unwrap();
                let peer = graph.node(second).unwrap();
                let target = peer.position.y + view.node_size(peer).y;
                let start = g.origin + (p + Vec2::new(30., 14.)) * g.scale;
                let at = |dy| start + Vec2::new(50., (target - p.y) * g.scale + dy);
                pointer_event(&mut scene, start, PointerEventKind::Down, false);
                for dy in [2., 6., -2.] {
                    pointer_event(&mut scene, at(dy), PointerEventKind::Move, false);
                    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
                    let y = view.node_position(graph.node(first).unwrap()).y;
                    let expected = if snap && dy.abs() <= 3. { 0. } else { dy };
                    assert!(
                        ((y - target) * g.scale - expected).abs() < 0.01,
                        "guides={guides} snap={snap} dy={dy} y={y} target={target} scale={}",
                        g.scale
                    );
                    assert!(views.take_edit_actions().is_empty());
                }
                pointer_event(&mut scene, at(1.), PointerEventKind::Up, false);
                let actions = views.take_edit_actions();
                assert_eq!(actions.len(), 1);
                let BlueprintEditKind::Move { position, .. } = actions[0].kind else {
                    panic!("expected node move");
                };
                let expected = if snap { 0. } else { 1. };
                assert!(((position.y - target) * g.scale - expected).abs() < 0.01);
            }
        }
    }

    #[test]
    fn node_drag_emits_only_at_release_and_cancel_restores_snapshot() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let start = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            start + Vec2::new(42., 16.),
            PointerEventKind::Move,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert_ne!(
            view.node_position(graph.node(first).unwrap()),
            graph.node(first).unwrap().position
        );
        assert_eq!(
            view.render_caches.canvas_cache.borrow().rebuilds,
            1,
            "the ordinary UI drag path must capture the static canvas once"
        );
        pointer_event(
            &mut scene,
            start + Vec2::new(42., 16.),
            PointerEventKind::Up,
            false,
        );
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(actions[0].kind, BlueprintEditKind::Move { node, position } if node == first && (position - (Vec2::new(40.,40.) + Vec2::new(42.,16.) / geometry.scale)).length() < 0.01)
        );
        views.move_submission_result(&actions[0], false);
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            start + Vec2::new(90., 0.),
            PointerEventKind::Move,
            false,
        );
        key_event(&mut scene, eui::UiKey::Escape);
        pointer_event(
            &mut scene,
            start + Vec2::new(90., 0.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .node_position(graph.node(first).unwrap()),
            Vec2::new(40., 40.)
        );
    }

    #[test]
    fn overlapping_foreach_outlines_follow_node_order_even_after_cache_warmup() {
        let mut graph = BlueprintEditor::new();
        let back = graph.add_node(blueprint_editor::NodeTemplate::ForEach, Vec2::new(40., 130.));
        let front = graph.add_node(blueprint_editor::NodeTemplate::ForEach, Vec2::new(140., 60.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), None, String::new());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.layout(Vec2::ZERO, Vec2::new(800., 600.));
        let mut font = eui::FontAtlas::default();
        let mut paint = |view: &View| {
            let mut renderer = Renderer::new(&mut font, None);
            view.render(&mut renderer);
            view.render_caches.cache_presented.get()
        };
        assert!(paint(&view));
        let builds = view.render_caches.pan_cache.borrow().rebuilds;
        views.set_selections(&[back], Some(back));
        assert!(!paint(&view), "后方选框必须先于前景节点绘制");
        views.set_selections(&[back, front], Some(front));
        assert!(!paint(&view));
        views.set_selections(&[front], Some(front));
        assert!(paint(&view), "仅前景被选中时仍可使用底图");
        view.hover.hovered_node = Some(back);
        assert!(!paint(&view), "后方悬停框同样需要遮挡");
        view.hover.hovered_node = None;
        assert!(paint(&view));
        assert_eq!(view.render_caches.pan_cache.borrow().rebuilds, builds);
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn selection_and_wire_drag_keep_pan_cache_without_rebuilds() {
        let mut graph = BlueprintEditor::new();
        let a = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 60.));
        let b = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(320., 60.));
        let c = graph.add_node(blueprint_editor::NodeTemplate::PrintString, Vec2::new(600., 60.));
        graph.connect(a, 0, b, 0).unwrap();
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(a), "select-cache".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(1280., 860.), Default::default());
        let mut font = eui::FontAtlas::default();
        let mut paint_once = |scene: &eui::UiScene| {
            let mut renderer = Renderer::new(&mut font, None);
            scene.root().render(&mut renderer);
            renderer.into_mesh()
        };
        let mesh_a = paint_once(&scene);
        let before = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.render_caches.cache_presented.get());
            view.render_caches.pan_cache.borrow().rebuilds
        };

        // 切换选区到 b、多选 [a, b, c]、清空选区都不应重建静态平移缓存。
        views.sync(Some(graph.clone()), Some(b), "select-b".into());
        let mesh_b = paint_once(&scene);
        assert_ne!(mesh_a.vertices, mesh_b.vertices, "selection outline must still render dynamically");
        views.state.borrow_mut().selection.selected_nodes = vec![a, b, c];
        let _ = paint_once(&scene);
        views.sync(Some(graph.clone()), None, "select-none".into());
        let _ = paint_once(&scene);
        let after_select = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.render_caches.cache_presented.get());
            (
                view.render_caches.pan_cache.borrow().rebuilds,
                view.render_caches.pan_cache.borrow().hits,
            )
        };
        assert_eq!(after_select.0, before, "selection changes must not rebuild PanCache");
        assert!(after_select.1 >= 3);

        // 拖拽连线手势期间应继续复用 PanCache，不退回全图重绘。
        let geometry = views.canvas_geometry().unwrap();
        scene.with_widget_mut(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.interaction.gesture = Some(Gesture::Wire {
                transfer: None,
                context: geometry.context,
                node: a,
                pin: 0,
                pointer: geometry.origin + Vec2::new(200., 220.) * geometry.scale,
                origin: geometry.origin,
                scale: geometry.scale,
            });
            view.interaction.gesture_geometry = Some(geometry);
            view.dirty = true;
        });
        let _ = paint_once(&scene);
        let after_wire_drag = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            (
                view.render_caches.cache_presented.get(),
                view.render_caches.pan_cache.borrow().rebuilds,
            )
        };
        assert!(after_wire_drag.0, "wire drag should stay on PanCache");
        assert_eq!(after_wire_drag.1, before);
    }

    #[test]
    fn multi_node_drag_reuses_static_wires_and_node_meshes() {
        let mut graph = BlueprintEditor::new();
        let a = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 60.));
        let b = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 200.));
        let c = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(320., 120.));
        let d = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(620., 120.));
        graph.connect(a, 0, c, 0).unwrap();
        graph.connect(b, 0, c, 1).unwrap();
        graph.connect(c, 2, d, 0).unwrap();
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(a), "multi-drag".into());
        views.state.borrow_mut().selection.selected_nodes = vec![a, b];
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(1280., 860.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        let geometry = views.canvas_geometry().unwrap();
        let mut others = BTreeMap::new();
        others.insert(b, graph.node(b).unwrap().position);
        let start = geometry.origin + graph.node(a).unwrap().position * geometry.scale;
        scene.with_widget_mut(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.interaction.gesture = Some(Gesture::Node {
                duplicate: false,
                context: geometry.context,
                node: a,
                start: graph.node(a).unwrap().position,
                position: graph.node(a).unwrap().position + Vec2::new(20., 10.),
                others: others.clone(),
                pointer: start,
                origin: geometry.origin,
                scale: geometry.scale,
                dragging: true,
                value_click: None,
            });
            view.interaction.gesture_geometry = Some(geometry);
            view.dirty = true;
        });
        let mut font = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        scene.root().render(&mut renderer);
        scene.with_widget_mut(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            if let Some(Gesture::Node { position, .. }) = view.interaction.gesture.as_mut() {
                *position += Vec2::new(36., 18.);
            }
            view.dirty = true;
        });
        let mut renderer = Renderer::new(&mut font, None);
        scene.root().render(&mut renderer);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let cache = view.render_caches.canvas_cache.borrow();
        assert_eq!(cache.rebuilds, 1);
        assert_eq!(cache.hits, 1);
    }

    #[test]
    fn hover_and_wire_candidates_reuse_node_spatial_cache_across_pan_and_selection() {
        let mut graph = BlueprintEditor::new();
        let mut ids = Vec::new();
        for idx in 0..48 {
            let col = (idx % 8) as f32;
            let row = (idx / 8) as f32;
            ids.push(graph.add_node(
                blueprint_editor::NodeTemplate::Add,
                Vec2::new(40. + col * 240., 40. + row * 160.),
            ));
        }
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(ids[0]), "spatial-cache".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(1280., 860.), Default::default());
        let mut font = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        scene.root().render(&mut renderer);

        let geometry = views.canvas_geometry().unwrap();
        let target_a = geometry.origin + (graph.node(ids[1]).unwrap().position + Vec2::new(40., 30.)) * geometry.scale;
        let target_b = geometry.origin + (graph.node(ids[10]).unwrap().position + Vec2::new(40., 30.)) * geometry.scale;

        scene.with_widget_mut(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            let (origin, scale) = view.transform(&graph);
            view.update_hover(&graph, target_a, origin, scale);
            assert_eq!(view.hover.hovered_node, Some(ids[1]));
            view.update_hover(&graph, target_b, origin, scale);
            assert_eq!(view.hover.hovered_node, Some(ids[10]));
            // 平移相机不应使节点空间索引缓存失效。
            view.camera.pan += Vec2::new(72., -36.);
            let (origin2, scale2) = view.transform(&graph);
            let shifted_a = origin2 + (graph.node(ids[1]).unwrap().position + Vec2::new(40., 30.)) * scale2;
            view.update_hover(&graph, shifted_a, origin2, scale2);
            assert_eq!(view.hover.hovered_node, Some(ids[1]));
            // 拖线候选查询同样复用空间索引。
            let pin_pos = view.pin_position(graph.node(ids[2]).unwrap(), 0, origin2, scale2);
            let candidate = view.wire_candidate(&graph, ids[1], 2, pin_pos, origin2, scale2);
            assert_eq!(candidate.map(|c| (c.node, c.pin)), Some((ids[2], 0)));
        });

        // 切换选区也不应重建空间索引。
        views.sync(Some(graph.clone()), Some(ids[5]), "spatial-select".into());
        scene.with_widget_mut(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            let (origin, scale) = view.transform(&graph);
            let shifted_b = origin + (graph.node(ids[10]).unwrap().position + Vec2::new(40., 30.)) * scale;
            view.update_hover(&graph, shifted_b, origin, scale);
            assert_eq!(view.hover.hovered_node, Some(ids[10]));
            let spatial = view.render_caches.node_spatial.borrow();
            assert_eq!(spatial.rebuilds, 1, "pan and selection must not rebuild node spatial index");
            assert!(spatial.hits >= 4);
        });
    }

    #[test]
    fn vfx_overlay_renders_and_expires_without_rebuilding_pan_cache() {
        let mut graph = BlueprintEditor::new();
        let a = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(60., 80.));
        let b = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(340., 80.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(a), "vfx-overlay".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(1280., 860.), Default::default());
        let mut font = eui::FontAtlas::default();
        let mut paint_once = |scene: &eui::UiScene| {
            let mut renderer = Renderer::new(&mut font, None);
            scene.root().render(&mut renderer);
            renderer.into_mesh()
        };
        let baseline_mesh = paint_once(&scene);
        let geometry = views.canvas_geometry().unwrap();
        let rebuilds_before = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(!view.widget_policy().needs_frame);
            assert!(view.render_caches.cache_presented.get());
            view.render_caches.pan_cache.borrow().rebuilds
        };

        scene.with_widget_mut(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            let accent = view.colors().palette.accent;
            view.vfx.spawn_click_ripple(Vec2::new(180., 140.), accent);
            view.vfx.spawn_pin_burst(Vec2::new(260., 120.), accent);
            view.vfx.spawn_node_pulse(b, accent);
            assert_eq!(view.vfx.len(), 3);
            assert!(view.widget_policy().needs_frame);
            view.dirty = true;
        });

        let vfx_mesh = paint_once(&scene);
        assert_ne!(baseline_mesh.vertices, vfx_mesh.vertices, "VFX overlay must emit visible geometry");
        {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.render_caches.cache_presented.get());
            assert_eq!(
                view.render_caches.pan_cache.borrow().rebuilds,
                rebuilds_before,
                "VFX overlay must never rebuild PanCache"
            );
        }

        // 推进超过生命周期后自动结束，不再请求动画帧。
        let motion = eui::MotionTheme::default();
        scene.with_widget_mut(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.update_frame(0.5, motion);
            assert!(!view.vfx.is_active());
            assert!(!view.widget_policy().needs_frame);
            // 减少动效模式下立即清空。
            view.vfx.spawn_click_ripple(Vec2::new(100., 100.), Color32::white());
            assert!(view.vfx.is_active());
            view.update_frame(0.016, eui::MotionTheme { reduced_motion: true, ..motion });
            assert!(!view.vfx.is_active());
            assert!(!view.widget_policy().needs_frame);
        });
    }

    #[test]
    fn node_press_grab_feedback_lifts_idles_when_held_and_settles_without_rebuilding_pan_cache() {
        let mut graph = BlueprintEditor::new();
        let a = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(80., 90.));
        let _b = graph.add_node(blueprint_editor::NodeTemplate::PrintString, Vec2::new(360., 90.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(a), "node-grab-vfx".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(1280., 860.), Default::default());
        let mut font = eui::FontAtlas::default();
        let mut paint_once = |scene: &eui::UiScene| {
            let mut renderer = Renderer::new(&mut font, None);
            scene.root().render(&mut renderer);
            renderer.into_mesh()
        };
        let baseline_mesh = paint_once(&scene);
        let geometry = views.canvas_geometry().unwrap();
        let header_pt = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let rect = view.node_rect(graph.node(a).unwrap(), geometry.origin, geometry.scale);
            Vec2::new(rect.min.x + rect.width() * 0.5, rect.min.y + 10.0 * geometry.scale)
        };
        let pan_rebuilds = |scene: &eui::UiScene| {
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .render_caches
                .pan_cache
                .borrow()
                .rebuilds
        };

        // 按下节点顶栏：首帧即进入抬起抓握微反馈并输出可见抬升/扫光几何。
        scene.update_with_event(
            Vec2::new(1280., 860.),
            Default::default(),
            UiEventKind::Pointer(eui::PointerEvent {
                kind: PointerEventKind::Down,
                button: eui::PointerButton::Primary,
                position: header_pt,
                pressed: true,
                modifiers: Default::default(),
            }),
        );
        {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.vfx.has_node_grab());
            assert!(view.vfx.node_grab_lift().is_some_and(|lift| lift > 0.2));
            assert!(view.widget_policy().needs_frame);
        }
        let grabbed_mesh = paint_once(&scene);
        assert_ne!(baseline_mesh.vertices, grabbed_mesh.vertices);
        let rebuilds_while_held = pan_rebuilds(&scene);

        // 按住静止超过 0.24s 后，抬升与扫光完成，停止请求多余动画帧（零空闲唤醒），但保持锁定视觉态且不重建缓存。
        let motion = eui::MotionTheme::default();
        scene.with_widget_mut(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.update_frame(0.30, motion);
            assert!(view.vfx.has_node_grab());
            assert_eq!(view.vfx.node_grab_lift(), Some(1.0));
            assert!(!view.vfx.is_active(), "holding stationary must not spin idle frames");
            assert!(!view.widget_policy().needs_frame);
        });
        let _held_steady_mesh = paint_once(&scene);
        assert_eq!(
            pan_rebuilds(&scene),
            rebuilds_while_held,
            "holding press-grab feedback must not rebuild PanCache"
        );

        // 松手后平滑回落并在 0.2s 内彻底清空，回落动画帧之间不重建静态 PanCache。
        scene.update_with_event(
            Vec2::new(1280., 860.),
            Default::default(),
            UiEventKind::Pointer(eui::PointerEvent {
                kind: PointerEventKind::Up,
                button: eui::PointerButton::Primary,
                position: header_pt,
                pressed: false,
                modifiers: Default::default(),
            }),
        );
        {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.vfx.is_active(), "release should animate smooth drop settle");
        }
        let _settling_mesh = paint_once(&scene);
        let rebuilds_during_settle = pan_rebuilds(&scene);
        scene.with_widget_mut(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.update_frame(0.20, motion);
            assert!(!view.vfx.has_node_grab());
            assert!(!view.vfx.is_active());
            assert!(!view.widget_policy().needs_frame);
        });
        let _settled_mesh = paint_once(&scene);
        assert_eq!(
            pan_rebuilds(&scene),
            rebuilds_during_settle,
            "drop-settle VFX frames must not rebuild PanCache"
        );
    }

    #[test]
    fn dense_node_drag_reuses_static_wires_and_node_meshes() {
        let mut graph = BlueprintEditor::new();
        let mut first = None;
        for index in 0..96 {
            let row = index / 12;
            let column = index % 12;
            let source = graph.add_node(
                blueprint_editor::NodeTemplate::Float,
                Vec2::new(column as f32 * 280., row as f32 * 180.),
            );
            let target = graph.add_node(
                blueprint_editor::NodeTemplate::Add,
                Vec2::new(column as f32 * 280. + 150., row as f32 * 180. + 42.),
            );
            graph.connect(source, 0, target, 0).unwrap();
            first.get_or_insert(source);
        }
        let first = first.unwrap();
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(first), "dense".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(1280., 860.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        let geometry = views.canvas_geometry().unwrap();
        let start = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        scene.with_widget_mut(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.interaction.gesture = Some(Gesture::Node {
                duplicate: false,
                context: geometry.context,
                node: first,
                start: graph.node(first).unwrap().position,
                position: graph.node(first).unwrap().position + Vec2::new(24., 12.),
                others: Default::default(),
                pointer: start,
                origin: geometry.origin,
                scale: geometry.scale,
                dragging: false,
                value_click: None,
            });
            view.interaction.gesture_geometry = Some(geometry);
            view.dirty = true;
        });
        let mut font = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        scene.root().render(&mut renderer);
        let first_cache = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .render_caches.canvas_cache
            .borrow();
        assert_eq!(first_cache.rebuilds, 1);
        assert!(!first_cache.static_wires.is_empty());
        assert!(!first_cache.nodes_after_moving.is_empty());
        drop(first_cache);
        for delta in [
            Vec2::new(42., 20.),
            Vec2::new(60., 28.),
            Vec2::new(78., 36.),
        ] {
            scene.with_widget_mut(geometry.widget, |widget| {
                let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
                let Some(Gesture::Node { position, .. }) = &mut view.interaction.gesture else {
                    panic!("node Draft must remain active");
                };
                *position = graph.node(first).unwrap().position + delta / geometry.scale;
                view.dirty = true;
            });
            let mut renderer = Renderer::new(&mut font, None);
            scene.root().render(&mut renderer);
        }
        let cache = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .render_caches.canvas_cache
            .borrow();
        assert_eq!(
            cache.rebuilds, 1,
            "static graph must not repaint per drag update"
        );
        assert!(
            cache.hits >= 3,
            "later drag frames must replay cached mesh slices"
        );
        assert!(
            views.take_edit_actions().is_empty(),
            "Draft moves do not write author data"
        );
    }
    #[test]
    fn committed_positions_keep_the_drop_transform_and_zero_bounds_are_not_targets() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let before = views.canvas_geometry().unwrap();
        let mut committed = graph.as_ref().clone();
        committed.move_node(first, Vec2::new(-900., 1200.));
        views.sync(Some(Arc::new(committed)), Some(first), "committed".into());
        let mut context = before.context;
        context.document_revision += 1;
        views.set_edit_context(Some(context), false, false);
        views.invalidate_changed_views(&mut scene);
        scene.update(Vec2::new(800., 600.), Default::default());
        eui::UiRuntime::new(scene).render(Vec2::new(800., 600.));
        let after = views.canvas_geometry().unwrap();
        assert_eq!((after.origin, after.scale), (before.origin, before.scale));
        assert_ne!(after.context, before.context);
        let point = after.origin + Vec2::new(100., 100.) * after.scale;
        assert_eq!(
            views.canvas_hit(point).unwrap().screen_to_document(point),
            Some(Vec2::new(100., 100.))
        );
        let zero = CanvasGeometry {
            bounds: Rect::from_min_max(point, point),
            ..after
        };
        assert!(zero.screen_to_document(point).is_none());
    }
    #[test]
    fn deletion_is_an_intent_and_inspector_old_revision_cannot_submit() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let p = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        pointer_event(&mut scene, p, PointerEventKind::Down, false);
        pointer_event(&mut scene, p, PointerEventKind::Up, false);
        key_event(&mut scene, eui::UiKey::Delete);
        let edits = views.take_edit_actions();
        assert_eq!(edits.len(), 1);
        assert!(matches!(edits[0].kind,BlueprintEditKind::Delete { node } if node==first));
        assert!(graph.node(first).is_some());
        let before = views.state.borrow().author.context.unwrap();
        views.sync_author_snapshot(graph.clone(), before, Some(first), "ready".into());
        assert!(views.inspector_snapshot().unwrap().editable);
        let mut context = before;
        context.document_revision += 1;
        views.set_edit_context(Some(context), false, false);
        assert_eq!(
            views.submit_inspector_field(before, first, Field::Title, "旧修订的标题".into()),
            Ok(false)
        );
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn provisional_layout_preserves_lease_and_drag_but_presented_resize_cancels() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let original = views.canvas_geometry().unwrap();
        let point = original.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * original.scale;
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        scene.with_widget_mut(original.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
            let _measurement_transform = view.transform(&graph);
            assert_eq!(views.canvas_geometry(), Some(original));
            assert!(view.interaction.gesture.is_some());
            view.arrange_in_slot(original.bounds);
            view.publish_geometry(); // 与最终绘制开始时使用同一调用。
        });
        assert_eq!(views.canvas_geometry(), Some(original));
        pointer_event(
            &mut scene,
            point + Vec2::new(30., 20.),
            PointerEventKind::Move,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        pointer_event(
            &mut scene,
            point + Vec2::new(30., 20.),
            PointerEventKind::Up,
            false,
        );
        assert!(
            matches!(views.take_edit_actions().as_slice(), [BlueprintEditAction { kind: BlueprintEditKind::Move { node, .. }, .. }] if *node==first)
        );
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        scene.with_widget_mut(original.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.arrange_in_slot(Rect::from_min_max(
                original.bounds.min,
                original.bounds.max - Vec2::new(90., 0.),
            ));
            view.publish_geometry();
        });
        assert_ne!(views.canvas_geometry().unwrap().lease, original.lease);
        pointer_event(
            &mut scene,
            point + Vec2::new(30., 20.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .interaction.gesture
                .is_none()
        );
    }
    #[test]
    fn semantic_navigation_anchors_zoom_preserves_document_and_suppresses_duplicate_wheel() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let point = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        let anchor = geometry.screen_to_document(point).unwrap();
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        assert!(views.navigate_canvas(&mut scene, point, Vec2::ZERO, 1.25, true));
        let transform = |scene: &eui::UiScene| {
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .transform(&graph)
        };
        let (origin, scale) = transform(&scene);
        assert!((origin + anchor * scale - point).length() < 0.001);
        assert!((scale / geometry.scale - 1.25).abs() < 0.001);
        scene.update_with_event(
            Vec2::new(800., 600.),
            Default::default(),
            UiEventKind::Wheel(eui::UiWheelEvent {
                position: point,
                delta: Vec2::new(0., 120.),
            }),
        );
        assert_eq!(transform(&scene), (origin, scale));
        pointer_event(
            &mut scene,
            point + Vec2::new(80., 0.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
        views.begin_navigation_frame();
        scene.update_with_event(
            Vec2::new(800., 600.),
            Default::default(),
            UiEventKind::Wheel(eui::UiWheelEvent {
                position: point,
                delta: Vec2::new(0., 120.),
            }),
        );
        assert!(
            transform(&scene).1 > scale,
            "standalone EUI wheel fallback remains available next frame"
        );
    }
    fn present_zoom(views: &BlueprintViews, scene: &mut eui::UiScene) {
        views.invalidate_changed_views(scene);
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
    }

    #[test]
    fn titlebar_zoom_absolute_scale_reaches_one_to_one_after_large_graph_fit() {
        let (views, mut scene, original, first, second) = editable_fixture(Kind::Canvas);
        let mut large = (*original).clone();
        assert!(large.move_node(second, Vec2::new(20000., 10000.)));
        let large = Arc::new(large);
        let context = views.state.borrow().author.context.unwrap();
        views.sync_author_snapshot(large.clone(), context, Some(first), String::new());
        let display = views.state.borrow().author.document.clone().unwrap();
        assert!(!Arc::ptr_eq(&display, &large));
        views.fit_canvas(&mut scene);
        present_zoom(&views, &mut scene);
        let fitted = views.canvas_geometry().unwrap();
        assert!(fitted.scale < MIN_CANVAS_ZOOM, "fit may show less than 10%");
        assert!(!views.zoom_by(1.));
        let center = (fitted.bounds.min + fitted.bounds.max) * 0.5;
        assert!(views.navigate_canvas(&mut scene, center, Vec2::new(18., -6.), 1., true));
        present_zoom(&views, &mut scene);
        let before = views.canvas_geometry().unwrap();
        assert_eq!(
            before.scale, fitted.scale,
            "pan does not clamp a fitted view's scale"
        );
        assert_eq!(views.zoom_factor(), before.scale);
        let center = (before.bounds.min + before.bounds.max) * 0.5;
        let anchor = before.screen_to_document(center).unwrap();
        assert!(views.set_zoom_factor(1.));
        assert_eq!(views.requested_zoom_factor(), Some(1.));
        assert_eq!(
            views.zoom_factor(),
            before.scale,
            "pending intent is not yet painted"
        );
        present_zoom(&views, &mut scene);
        let after = views.canvas_geometry().unwrap();
        assert!((views.zoom_factor() - 1.).abs() < 0.0001);
        assert!((after.origin + anchor * after.scale - center).length() < 0.01);
        assert_eq!(views.requested_zoom_factor(), None);
        assert!(Arc::ptr_eq(
            views.state.borrow().author.document.as_ref().unwrap(),
            &display
        ));
        assert_eq!(views.state.borrow().author.context, Some(context));
        assert_eq!(
            large.node(first).unwrap().position,
            original.node(first).unwrap().position
        );
        assert_eq!(
            large.node(second).unwrap().position,
            Vec2::new(20000., 10000.)
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(views.take_selection_actions().is_empty());
        views.fit_canvas(&mut scene);
        present_zoom(&views, &mut scene);
        assert!((views.zoom_factor() - before.scale).abs() < 0.0001);
    }

    #[test]
    fn titlebar_zoom_limits_invalid_values_and_composes_requests_without_author_edits() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        assert!(views.set_zoom_factor(8.));
        present_zoom(&views, &mut scene);
        assert!((views.zoom_factor() - 8.).abs() < 0.0001);
        assert!(!views.set_zoom_factor(99.));
        assert!(!views.zoom_by(2.));
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0., -1.] {
            assert!(!views.set_zoom_factor(invalid));
            assert!(!views.zoom_by(invalid));
        }
        assert!(views.set_zoom_factor(0.01));
        present_zoom(&views, &mut scene);
        assert!((views.zoom_factor() - 0.1).abs() < 0.0001);
        assert!(!views.zoom_by(0.5));
        assert!(views.set_zoom_factor(1.));
        assert!(views.zoom_by(1.5));
        assert!(views.zoom_by(0.5));
        assert_eq!(views.requested_zoom_factor(), Some(0.75));
        present_zoom(&views, &mut scene);
        assert!((views.zoom_factor() - 0.75).abs() < 0.0001);
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn titlebar_zoom_cancels_pointer_draft_and_matches_device_navigation() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let down = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        pointer_event(&mut scene, down, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            down + Vec2::new(30., 20.),
            PointerEventKind::Move,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(views.set_zoom_factor(1.5));
        pointer_event(
            &mut scene,
            down + Vec2::new(50., 30.),
            PointerEventKind::Up,
            false,
        );
        present_zoom(&views, &mut scene);
        assert!(views.take_edit_actions().is_empty());
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .interaction.gesture
                .is_none()
        );
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
        let after = views.canvas_geometry().unwrap();
        let (device_views, mut device_scene, _, _, _) = editable_fixture(Kind::Canvas);
        let device_before = device_views.canvas_geometry().unwrap();
        let center = (device_before.bounds.min + device_before.bounds.max) * 0.5;
        assert!(device_views.navigate_canvas(
            &mut device_scene,
            center,
            Vec2::ZERO,
            1.5 / device_before.scale,
            true
        ));
        present_zoom(&device_views, &mut device_scene);
        let device_after = device_views.canvas_geometry().unwrap();
        assert!((after.scale - device_after.scale).abs() < 0.0001);
        assert!((after.origin - device_after.origin).length() < 0.001);
    }

    #[test]
    fn titlebar_zoom_noop_is_constant_time_and_stale_requests_do_not_retarget() {
        let (views, mut scene, _, _, _) = editable_fixture(Kind::Canvas);
        assert!(views.set_zoom_factor(2.));
        present_zoom(&views, &mut scene);
        scene.root_mut().mark_clean();
        let epoch = views.state.borrow().epoch;
        for _ in 0..10000 {
            assert!(!views.set_zoom_factor(2.));
            assert!(!views.zoom_by(1.));
        }
        assert_eq!(views.state.borrow().epoch, epoch);
        assert!(!scene.root().is_dirty());
        assert!(views.set_zoom_factor(3.));
        let mut context = views.state.borrow().author.context.unwrap();
        context.document_revision += 1;
        views.set_edit_context(Some(context), false, false);
        present_zoom(&views, &mut scene);
        assert!((views.zoom_factor() - 2.).abs() < 0.0001);
        assert_eq!(views.requested_zoom_factor(), None);
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn titlebar_zoom_projects_before_immediate_host_render_and_pending_work_needs_a_frame() {
        let (views, mut scene, graph, _, _) = editable_fixture(Kind::Canvas);
        let size = Vec2::new(800., 600.);
        scene.render(size);
        let before = views.zoom_factor();
        let context = views.state.borrow().author.context;
        assert!(views.set_zoom_factor(1.75));
        assert_eq!(views.requested_zoom_factor(), Some(1.75));
        assert!(scene.root().needs_frame());
        // 模拟 CellEditor 动作处理：先使视图失效，再立即绘制；请求与绘制之间故意不调用 scene.update。
        views.invalidate_changed_views(&mut scene);
        scene.render(size);
        assert!((views.zoom_factor() - 1.75).abs() < 0.0001);
        assert_ne!(views.zoom_factor(), before);
        assert_eq!(views.requested_zoom_factor(), None);
        assert!(!scene.root().needs_frame());

        assert!(views.set_zoom_factor(2.));
        // 仅清理绘制状态不能抹去尚未处理的导航。
        scene.root_mut().mark_clean();
        assert!(scene.root().needs_frame());
        scene.update(size, Default::default());
        scene.render(size);
        assert!((views.zoom_factor() - 2.).abs() < 0.0001);
        assert_eq!(views.requested_zoom_factor(), None);
        assert_eq!(views.state.borrow().author.context, context);
        assert!(Arc::ptr_eq(
            views.state.borrow().author.document.as_ref().unwrap(),
            &graph
        ));
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn semantic_pan_is_transient_and_navigation_rejects_nonvisible_canvas() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let point = geometry.bounds.min + Vec2::new(200., 200.);
        let pan = Vec2::new(18., 24.);
        assert!(views.navigate_canvas(&mut scene, point, pan, 1., true));
        let (origin, scale) = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .transform(&graph);
        assert!((origin - geometry.origin - pan * 0.65).length() < 0.001);
        assert_eq!(scale, geometry.scale);
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
        assert!(views.state.borrow().viewport.suppress_wheel);
        let mut context = geometry.context;
        context.project_revision = cell_project::ProjectRevision::new(2);
        views.set_edit_context(Some(context), false, false);
        assert!(!views.state.borrow().viewport.suppress_wheel);
        scene.with_widget_mut(geometry.widget, |widget| {
            widget.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO))
        });
        assert!(!views.navigate_canvas(&mut scene, point, pan, 1.2, true));
        assert!(!views.navigate_canvas(&mut scene, point, pan, f32::NAN, true));
    }

    #[test]
    fn stationary_and_noncanvas_pan_ticks_preserve_idle_mesh() {
        let size = Vec2::new(800., 600.);
        for kind in [Kind::Canvas, Kind::Hierarchy] {
            let (views, mut scene, _, _, _) = editable_fixture(kind);
            if !matches!(kind, Kind::Canvas) {
                // 已注册的非画布视图不能当作相机驱动。
                scene.with_widget_mut_preserving_structure(scene.root().id(), |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<View>()
                        .unwrap()
                        .camera.pan_inertia
                        .push(Vec2::new(10., 5.), 1. / 60.);
                });
            }
            for _ in 0..3 {
                scene.update(size, Default::default());
            }
            for _ in 0..8 {
                views.tick_pan_inertia(&mut scene, 1. / 60.);
                let frame = scene.update(size, Default::default());
                assert!(!frame.mesh_changed);
                assert!(frame.timings.base_mesh_reused);
                assert_eq!(frame.timings.layout_passes, 0);
                assert!(!views.pan_inertia_active());
            }
        }
    }

    #[test]
    fn active_pan_ticks_advance_then_return_to_clean_idle() {
        let (views, mut scene, _, _, _) = editable_fixture(Kind::Canvas);
        let size = Vec2::new(800., 600.);
        assert!(views.navigate_canvas(
            &mut scene,
            Vec2::new(200., 200.),
            Vec2::new(18., 24.),
            1.,
            true
        ));
        scene.update(size, Default::default());
        let before = scene.root().as_any().downcast_ref::<View>().unwrap().camera.pan;
        views.tick_pan_inertia(&mut scene, 0.);
        assert!(views.pan_inertia_active());
        assert!(!scene.update(size, Default::default()).mesh_changed);
        views.tick_pan_inertia(&mut scene, 1. / 60.);
        let frame = scene.update(size, Default::default());
        let after = scene.root().as_any().downcast_ref::<View>().unwrap().camera.pan;
        assert!(after.x > before.x && after.y > before.y);
        assert!(frame.mesh_changed);
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(views.pan_inertia_active());
        // 按实际帧率推进两秒。惯性积分会将单帧时间截断到 50 ms。
        for _ in 0..120 {
            views.tick_pan_inertia(&mut scene, 1. / 60.);
        }
        assert!(!views.pan_inertia_active());
        scene.update(size, Default::default());
        views.tick_pan_inertia(&mut scene, 1. / 60.);
        let frame = scene.update(size, Default::default());
        assert!(!frame.mesh_changed);
        assert!(frame.timings.base_mesh_reused);
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn semantic_pan_keeps_gliding_after_navigation_input_stops() {
        let (views, mut scene, _, _, _) = editable_fixture(Kind::Canvas);
        let point = Vec2::new(200., 200.);
        let pan = Vec2::new(18., 24.);
        assert!(views.navigate_canvas(&mut scene, point, pan, 1., true));
        let direct = scene.root().as_any().downcast_ref::<View>().unwrap().camera.pan;
        views.tick_pan_inertia(&mut scene, 1. / 60.);
        let after_release = scene.root().as_any().downcast_ref::<View>().unwrap().camera.pan;
        assert!(after_release.x > direct.x && after_release.y > direct.y);
        assert!((after_release - direct).length() < pan.length() * 0.12);
        for _ in 0..120 {
            views.tick_pan_inertia(&mut scene, 1. / 60.);
        }
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert!((view.camera.pan - direct).length() < pan.length() * 1.25);
        assert!(!views.pan_inertia_active());
    }
    #[test]
    fn execution_pin_paint_and_hit_use_separate_directional_rows_at_every_zoom() {
        let views = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(blueprint_editor::NodeTemplate::Branch, Vec2::new(30., 40.));
        let node = graph.node(id).unwrap();
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(2000., 1600.)));
        let origin = Vec2::new(80., 120.);
        for scale in [0.5, 1., 2.] {
            let expected = [
                Vec2::new(0., 48.),
                Vec2::new(0., 72.),
                Vec2::new(node.size.x, 48.),
                Vec2::new(node.size.x, 72.),
            ];
            for (index, offset) in expected.into_iter().enumerate() {
                let point = origin + (node.position + offset) * scale;
                assert_eq!(view.pin_position(node, index, origin, scale), point);
                assert_eq!(
                    view.hit_pin(&graph, point, origin, scale),
                    Some((id, index))
                );
            }
        }
    }

    #[test]
    fn wire_candidate_reports_type_fit_and_allows_release_snap() {
        let views = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let text = graph.add_node(blueprint_editor::NodeTemplate::String, Vec2::new(30., 40.));
        let print = graph.add_node(
            blueprint_editor::NodeTemplate::PrintString,
            Vec2::new(360., 40.),
        );
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(1000., 800.)));
        let origin = Vec2::new(80., 80.);
        let scale = 1.;
        let string_pin = view.pin_position(graph.node(print).unwrap(), 1, origin, scale);
        let candidate = view
            .wire_candidate(
                &graph,
                text,
                0,
                string_pin + Vec2::new(20., 0.),
                origin,
                scale,
            )
            .expect("nearby String input should be a candidate");
        assert_eq!(candidate.node, print);
        assert_eq!(candidate.pin, 1);
        assert!(candidate.compatible);

        // 兼容引脚优先：指针更靠近不兼容的 Boolean 引脚，但同在感应半径内的 String 引脚应被优先吸附。
        let bool_pin = view.pin_position(graph.node(print).unwrap(), 2, origin, scale);
        let preferred = view
            .wire_candidate(
                &graph,
                text,
                0,
                bool_pin + Vec2::new(20., 0.),
                origin,
                scale,
            )
            .expect("compatible String input inside snap radius should be preferred");
        assert_eq!(preferred.node, print);
        assert_eq!(preferred.pin, 1);
        assert!(preferred.compatible);

        // 当感应半径内不存在兼容引脚时，仍应回退到最近的不兼容引脚用于红圈反馈。
        let branch = graph.add_node(
            blueprint_editor::NodeTemplate::Branch,
            Vec2::new(360., 360.),
        );
        let branch_bool = view.pin_position(graph.node(branch).unwrap(), 1, origin, scale);
        let invalid = view
            .wire_candidate(
                &graph,
                text,
                0,
                branch_bool + Vec2::new(20., 0.),
                origin,
                scale,
            )
            .expect("nearby incompatible Boolean input should be visible as an invalid candidate");
        assert_eq!(invalid.node, branch);
        assert_eq!(invalid.pin, 1);
        assert!(!invalid.compatible);

        // 缩小画布时感应半径随缩放收敛（0.5x 下为 24 px），超出 24 px 不再误吸附。
        let half_scale = 0.5;
        let zoomed_out_pin = view.pin_position(graph.node(print).unwrap(), 1, origin, half_scale);
        assert!(view
            .wire_candidate(
                &graph,
                text,
                0,
                zoomed_out_pin + Vec2::new(30., 0.),
                origin,
                half_scale,
            )
            .is_none());
        assert!(view
            .wire_candidate(
                &graph,
                text,
                0,
                zoomed_out_pin + Vec2::new(20., 0.),
                origin,
                half_scale,
            )
            .is_some_and(|c| c.compatible));
    }

    fn expand_print(scene: &mut eui::UiScene, graph: &BlueprintEditor, print: NodeId, geometry: CanvasGeometry) {
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let source = graph.node(print).unwrap();
        let rect = view.node_rect(source, geometry.origin, geometry.scale);
        assert!(view.hidden_pin(source, 2));
        assert!(!view.hidden_pin(source, 1));
        let toggle = BlueprintPaint::print_toggle(rect, geometry.scale);
        let at = (toggle.min + toggle.max) * 0.5;
        pointer_event(scene, at, PointerEventKind::Down, false);
        pointer_event(scene, at, PointerEventKind::Up, false);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert!(!view.hidden_pin(source, 2));
        assert!(view.node_rect(source, geometry.origin, geometry.scale).height() > rect.height());
    }

    #[test]
    fn wired_print_keeps_advanced_inputs_visible() {
        let mut graph = BlueprintEditor::new();
        let source = graph.add_node(blueprint_editor::NodeTemplate::Boolean, Vec2::ZERO);
        let print = graph.add_node(blueprint_editor::NodeTemplate::PrintString, Vec2::new(300., 0.));
        graph.connect(source, 0, print, 2).unwrap();
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), None, String::new());
        let view = View::new(Kind::Canvas, views.state.clone());
        let node = graph.node(print).unwrap();
        assert!(!view.hidden_pin(node, 2));
        assert_eq!(view.node_size(node), node.size);
    }

    #[test]
    fn short_wire_drag_at_print_to_screen_pin_stays_between_the_endpoints() {
        let mut graph = BlueprintEditor::new();
        let print = graph.add_node(
            blueprint_editor::NodeTemplate::PrintString,
            Vec2::new(360., 160.),
        );
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(print), "test".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(800., 600.), Default::default());
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        view.publish_geometry();
        let geometry = views.canvas_geometry().unwrap();
        expand_print(&mut scene, &graph, print, geometry);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let print = graph.node(print).unwrap();
        let pin = 2;
        let definition = print.pin(pin).unwrap();
        assert_eq!(definition.data_type, blueprint_editor::PinType::Boolean);
        let fixed = view.pin_position(print, pin, geometry.origin, geometry.scale);
        let wire_color = crate::blueprint_paint::pin_color(definition.data_type).with_alpha(230);

        pointer_event(&mut scene, fixed, PointerEventKind::Down, false);
        assert!(matches!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .interaction.gesture,
            Some(Gesture::Wire { pin: 2, .. })
        ));
        let mut font = eui::FontAtlas::default();
        let ring_radius = 5.5 * geometry.scale;
        for offset in [
            Vec2::ZERO,
            Vec2::new(-2., 0.),
            Vec2::new(2., 0.),
            Vec2::new(-2., 3.),
            Vec2::new(0., 3.),
            Vec2::new(-8., 0.),
            Vec2::new(8., 0.),
            Vec2::new(-8., 3.),
            Vec2::new(0., 8.),
        ] {
            let pointer = fixed + offset;
            if offset != Vec2::ZERO {
                pointer_event(&mut scene, pointer, PointerEventKind::Move, false);
            }
            let mut painter = Renderer::new(&mut font, None);
            scene.root().render(&mut painter);
            let mesh = painter.into_mesh();
            let vertices: Vec<_> = mesh
                .vertices
                .iter()
                .filter(|v| v.color == wire_color && v.mode == 0.)
                .collect();
            // 自由端连线会裁切到游标空心圆边缘，指针位移未超出圆半径时不绘制伸入圆内的线段。
            assert_eq!(vertices.is_empty(), offset.length() <= ring_radius);
            let bounds = Rect::from_center_size(
                fixed.lerp(pointer, 0.5),
                Vec2::new(offset.x.abs(), offset.y.abs()) + Vec2::splat(4.),
            );
            assert!(vertices.iter().all(|vertex| contains(bounds, vertex.pos)));
        }
        pointer_event(&mut scene, fixed, PointerEventKind::Up, false);
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn wire_release_inside_snap_radius_commits_the_compatible_connection() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let start = view.pin_position(
            graph.node(first).unwrap(),
            0,
            geometry.origin,
            geometry.scale,
        );
        let target = view.pin_position(
            graph.node(second).unwrap(),
            0,
            geometry.origin,
            geometry.scale,
        );
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        assert_eq!(views.node_drag_cursor(&scene), Some(eui::CursorIcon::Hidden));
        let near_target = target + Vec2::new(14. * geometry.scale, 0.);
        pointer_event(&mut scene, near_target, PointerEventKind::Move, false);
        assert_eq!(views.node_drag_cursor(&scene), Some(eui::CursorIcon::Hidden));
        assert!(
            views.take_edit_actions().is_empty(),
            "drag updates never submit"
        );
        assert!(graph.connections.is_empty());
        // 检查实际绘制输出：预览贝塞尔曲线终止于带平滑磁吸偏移的视觉端点。
        let visual_tip = crate::blueprint_paint::WireFusion::magnetic_tip(
            near_target,
            target,
            geometry.scale,
        );
        assert!(visual_tip.distance(target) < near_target.distance(target));
        let mut font = eui::FontAtlas::default();
        let mut painter = eui::Renderer::new(&mut font, None);
        scene.root().render(&mut painter);
        let actual = painter.into_mesh();
        let source_pin = graph.node(first).unwrap().pin(0).unwrap();
        let target_pin = graph.node(second).unwrap().pin(0).unwrap();
        let fusion_strength = crate::blueprint_paint::WireFusion::at(
            near_target.distance(target),
            geometry.scale,
        )
        .strength;
        let expected_sense = crate::blueprint_paint::DragWireSense {
            endpoint: target,
            target_direction: target_pin.direction,
            compatible: true,
            strength: (0.45 + 0.55 * fusion_strength).clamp(0.0, 1.0),
        };
        let mut expected = eui::Renderer::new(&mut font, None);
        expected.push_clip(geometry.bounds);
        BlueprintPaint::draw_wire_drag_routed(
            Default::default(),
            &mut expected,
            start,
            visual_tip,
            source_pin.direction,
            source_pin.data_type,
            geometry.scale,
            Some(expected_sense),
            &[],
            5.5 * geometry.scale,
        );
        let wire = expected.into_mesh();
        assert!(
            actual
                .vertices
                .windows(wire.vertices.len())
                .any(|vertices| vertices == wire.vertices.as_slice()),
            "preview must follow the magnetic tip with dynamic curvature alignment through fusion"
        );
        assert!(actual.vertices.iter().any(|v| v.mode < -3.5));
        pointer_event(&mut scene, near_target, PointerEventKind::Up, false);
        assert_eq!(views.node_drag_cursor(&scene), None);
        assert!(matches!(
            views.take_edit_actions().as_slice(),
            [BlueprintEditAction {
                kind: BlueprintEditKind::Connect { from_node, to_node, .. },
                ..
            }] if *from_node == first && *to_node == second
        ));
    }

    #[test]
    fn drag_wire_avoids_intermediate_node_and_reuses_pan_cache() {
        let mut graph = BlueprintEditor::new();
        let source = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(60., 180.));
        let blocker = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(320., 160.));
        let target = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(620., 180.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(source), "wire-avoid".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(1280., 860.), Default::default());

        let mut font = eui::FontAtlas::default();
        let mut paint_once = |scene: &eui::UiScene| {
            let mut renderer = Renderer::new(&mut font, None);
            scene.root().render(&mut renderer);
            renderer.into_mesh()
        };
        let _baseline = paint_once(&scene);
        let geometry = views.canvas_geometry().unwrap();
        let (start, target_pin, blocker_rect, wire_color) = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let start = view.pin_position(
                graph.node(source).unwrap(),
                0,
                geometry.origin,
                geometry.scale,
            );
            let target_pin = view.pin_position(
                graph.node(target).unwrap(),
                0,
                geometry.origin,
                geometry.scale,
            );
            let blocker_rect = view.node_rect(
                graph.node(blocker).unwrap(),
                geometry.origin,
                geometry.scale,
            );
            let data_type = graph.node(source).unwrap().pin(0).unwrap().data_type;
            let wire_color = crate::blueprint_paint::pin_color(data_type).with_alpha(230);
            (start, target_pin, blocker_rect, wire_color)
        };
        let rebuilds_before = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .render_caches
            .pan_cache
            .borrow()
            .rebuilds;

        let send_ptr = |scene: &mut eui::UiScene, position: Vec2, kind: PointerEventKind, pressed: bool| {
            scene.update_with_event(
                Vec2::new(1280., 860.),
                Default::default(),
                UiEventKind::Pointer(eui::PointerEvent {
                    kind,
                    button: eui::PointerButton::Primary,
                    position,
                    pressed,
                    modifiers: Default::default(),
                }),
            );
        };
        send_ptr(&mut scene, start, PointerEventKind::Down, true);
        // 指针拖过中间节点来到目标引脚外围预感应区（既触发节点避让与曲度预对齐，又保持 PanCache 零重建）。
        send_ptr(
            &mut scene,
            target_pin - Vec2::new(64. * geometry.scale, 0.),
            PointerEventKind::Move,
            true,
        );
        let dragged_mesh = paint_once(&scene);
        let wire_vertices: Vec<_> = dragged_mesh
            .vertices
            .iter()
            .filter(|v| v.color == wire_color && v.mode == 0.)
            .collect();
        assert!(!wire_vertices.is_empty(), "dragged wire should render core stroke");
        let inner_blocker = Rect::from_min_max(
            blocker_rect.min + Vec2::splat(3.0),
            blocker_rect.max - Vec2::splat(3.0),
        );
        assert!(
            wire_vertices.iter().all(|v| !contains(inner_blocker, v.pos)),
            "dragged wire vertices must route around the intermediate blocker node"
        );
        let (first_side, rebuilds_during_drag) = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let side = view
                .render_caches
                .drag_wire_sides
                .borrow()
                .get(&blocker)
                .copied();
            assert!(
                side.is_some(),
                "detour side should be remembered for hysteresis"
            );
            assert!(
                view.render_caches.cache_presented.get(),
                "routed wire drag should stay on static PanCache"
            );
            (side.unwrap(), view.render_caches.pan_cache.borrow().rebuilds)
        };
        let _ = rebuilds_before;
        // 继续微调拖拽终点位置：连续绘制帧之间应保持 PanCache 零重建、绕行侧滞回稳定且持续避开中间节点。
        scene.with_widget_mut(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            if let Some(Gesture::Wire { pointer, .. }) = &mut view.interaction.gesture {
                *pointer = target_pin - Vec2::new(58. * geometry.scale, -3. * geometry.scale);
            }
            view.dirty = true;
        });
        let dragged_mesh_2 = paint_once(&scene);
        let wire_vertices_2: Vec<_> = dragged_mesh_2
            .vertices
            .iter()
            .filter(|v| v.color == wire_color && v.mode == 0.)
            .collect();
        assert!(
            !wire_vertices_2.is_empty()
                && wire_vertices_2.iter().all(|v| !contains(inner_blocker, v.pos)),
            "continued wire drag must keep routing around the intermediate blocker node"
        );
        {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert_eq!(
                view.render_caches.drag_wire_sides.borrow().get(&blocker).copied(),
                Some(first_side),
                "small vertical pointer motion should keep the same detour side via hysteresis"
            );
            assert_eq!(
                view.render_caches.pan_cache.borrow().rebuilds,
                rebuilds_during_drag,
                "dragging a routed wire across frames must reuse static PanCache"
            );
        }
        send_ptr(&mut scene, start, PointerEventKind::Up, false);
    }

    #[test]
    fn wire_sensed_release_keeps_feedback_until_fully_merged() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let g = views.canvas_geometry().unwrap();
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let start = view.pin_position(graph.node(first).unwrap(), 0, g.origin, g.scale);
        let destination = view.pin_position(graph.node(second).unwrap(), 0, g.origin, g.scale);
        let end = destination - Vec2::new(40., 0.);
        let candidate = view
            .wire_candidate(&graph, first, 0, end, g.origin, g.scale)
            .unwrap();
        assert!(candidate.compatible);
        assert!(!crate::blueprint_paint::WireFusion::at(candidate.distance, g.scale).connected);
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        pointer_event(&mut scene, end, PointerEventKind::Move, false);
        assert!(views.take_edit_actions().is_empty());
        pointer_event(&mut scene, end, PointerEventKind::Up, false);
        assert_eq!(views.take_edit_actions().len(), 1);
        assert!(graph.connections.is_empty());
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let effect = view
            .interaction.released_fusion
            .expect("release feedback must survive pointer Up");
        assert_eq!(
            effect.position(),
            crate::blueprint_paint::WireFusion::magnetic_tip(end, destination, g.scale)
        );
        assert!(view.needs_frame());
        scene.with_widget_mut(g.widget, |w| {
            let view = w.as_any_mut().downcast_mut::<View>().unwrap();
            view.update_frame(0.11, eui::MotionTheme::default());
            let effect = view.interaction.released_fusion.unwrap();
            assert!(effect.position().distance(destination) < end.distance(destination));
            assert_eq!(effect.opacity(), 1.);
            view.update_frame(0.11, eui::MotionTheme::default());
            let effect = view.interaction.released_fusion.unwrap();
            assert_eq!(effect.position(), destination);
            assert_eq!(effect.opacity(), 1., "must finish merging before fading");
            view.update_frame(0.15, eui::MotionTheme::default());
            assert!(view.interaction.released_fusion.is_none());
            assert!(!view.needs_frame());
            view.interaction.released_fusion = Some(effect);
            view.update_frame(0., eui::MotionTheme::disabled());
            assert!(view.interaction.released_fusion.is_none());
            view.interaction.released_fusion = Some(effect);
            view.state.borrow_mut().author.context = None;
            view.update_frame(0., eui::MotionTheme::default());
            assert!(
                view.interaction.released_fusion.is_none(),
                "old document feedback must not return"
            );
        });
        assert!(
            views.take_edit_actions().is_empty(),
            "animation must never reissue a Command"
        );
    }

    #[test]
    fn wire_release_without_a_candidate_cancels_without_a_command() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let start = view.pin_position(
            graph.node(first).unwrap(),
            0,
            geometry.origin,
            geometry.scale,
        );
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            geometry.bounds.max - Vec2::new(24., 24.),
            PointerEventKind::Move,
            false,
        );
        pointer_event(
            &mut scene,
            geometry.bounds.max - Vec2::new(24., 24.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .interaction.gesture
                .is_none()
        );
    }
    #[test]
    fn inactive_canvas_keeps_painted_grid_geometry_without_an_edit_lease() {
        let (views, scene, _, _, _) = editable_fixture(Kind::Canvas);
        let painted = views.state.borrow().viewport.painted_canvas.unwrap();
        views.set_edit_context(None, true, false);
        assert!(views.canvas_geometry().is_none());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        assert_eq!(views.state.borrow().viewport.painted_canvas, Some(painted));
        assert!(
            views
                .canvas_hit((painted.bounds.min + painted.bounds.max) * 0.5)
                .is_none()
        );
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn hierarchy_focus_centers_and_selects_existing_node_without_editing_it() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let first_position = graph.node(first).unwrap().position;
        let second_position = graph.node(second).unwrap().position;
        assert!(views.focus_node(&mut scene, second));
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let (origin, scale) = view.transform(&graph);
        let node = graph.node(second).unwrap();
        let rect = view.node_rect(node, origin, scale);
        let projected = (rect.min + rect.max) * 0.5;
        let visible_center = (view.bounds.min + view.bounds.max) * 0.5;
        assert!((projected - visible_center).length() < 0.001);
        assert_eq!(views.take_actions(), vec![Some(second)]);
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(graph.node(first).unwrap().position, first_position);
        assert_eq!(graph.node(second).unwrap().position, second_position);
    }

    #[test]
    fn math_expression_single_click_previews_rejects_errors_and_commits_once() {
        use blueprint_editor::NodeTemplate;
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(NodeTemplate::MathExpression, Vec2::new(300., 80.));
        let value = graph.add_node(NodeTemplate::Float, Vec2::new(10., 80.));
        graph.connect(value, 0, id, 1).unwrap();
        let graph = Arc::new(graph);
        let baseline = graph.node(id).unwrap().property.clone();
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), None, String::new());
        let context = edit_context();
        views.set_edit_context(Some(context), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        let size = Vec2::new(800., 600.);
        scene.update(size, Default::default());
        fn canvas(scene: &eui::UiScene) -> &View {
            scene.root().as_any().downcast_ref::<View>().unwrap()
        }
        canvas(&scene).publish_geometry();
        let geometry = views.canvas_geometry().unwrap();
        let node = graph.node(id).unwrap();
        let area = BlueprintPaint::value_rect(node, node.position, geometry.origin, geometry.scale)
            .unwrap();
        let edit = |scene: &mut eui::UiScene, source: &str| {
            let point = (area.min + area.max) * 0.5;
            pointer_event(scene, point, PointerEventKind::Down, false);
            pointer_event(scene, point, PointerEventKind::Up, false);
            scene.update(size, Default::default());
            let input = &canvas(scene).inline_editor.field_input;
            assert_eq!(scene.focused_widget(), Some(input.id()));
            assert_eq!(input.text(), baseline.display_value());
            let editor = canvas(scene).inline_editor.field_inline.unwrap();
            let card = canvas(scene).node_rect(node, geometry.origin, geometry.scale);
            assert!(editor.min.y >= card.max.y || editor.max.y <= card.min.y);
            assert!(input.bounds().min.y >= editor.min.y && input.bounds().max.y <= editor.max.y);
            assert!(editor.min.y >= 0. && editor.max.y <= size.y);
            scene.update_with_event(
                size,
                Default::default(),
                UiEventKind::Text(eui::UiTextEvent {
                    text: source.into(),
                }),
            );
            assert!(views.take_edit_actions().is_empty());
            assert_eq!(graph.node(id).unwrap().property, baseline);
            assert_eq!(graph.connections.len(), 1);
        };
        edit(&mut scene, "y=");
        assert!(canvas(&scene).inline_editor.field_error.is_some());
        key_event(&mut scene, eui::UiKey::Enter);
        assert!(canvas(&scene).inline_editor.field.is_some());
        let frame = scene.update_with_event(
            size,
            Default::default(),
            UiEventKind::Command(eui::UiCommandEvent {
                command: eui::UiCommand::Paste,
                text: None,
            }),
        );
        let request = frame.clipboard_requests.into_iter().next().unwrap();
        scene.complete_clipboard(request.completion(Ok(Some("x^2".into()))));
        scene.update(size, Default::default());
        assert_eq!(
            canvas(&scene)
                .inline_editor
                .formula
                .as_ref()
                .unwrap()
                .source,
            "y=x^2"
        );
        assert!(canvas(&scene).inline_editor.field_error.is_none());
        key_event(&mut scene, eui::UiKey::Escape);
        assert!(views.take_edit_actions().is_empty());
        edit(&mut scene, "y=a+b+a+b+a+b+a+b+a+b");
        scene.update(size, Default::default());
        let expanded = canvas(&scene).node_rect(node, geometry.origin, geometry.scale);
        assert!(expanded.width() > node.size.x * geometry.scale);
        let output = canvas(&scene).pin_position(node, 2, geometry.origin, geometry.scale);
        assert!((output.x - expanded.max.x).abs() < 0.001);
        key_event(&mut scene, eui::UiKey::Escape);
        assert_eq!(
            canvas(&scene).node_size(node),
            BlueprintPaint::projected_size(node)
        );
        assert!(views.take_edit_actions().is_empty());
        edit(&mut scene, "y=a(x-h)^2+k");
        let draft = canvas(&scene).inline_editor.formula.as_ref().unwrap();
        assert_eq!(draft.source, "y=a(x-h)^2+k");
        assert_eq!(draft.warning.as_deref(), Some("确认将断开 1 条连线"));
        key_event(&mut scene, eui::UiKey::Escape);
        assert!(canvas(&scene).inline_editor.formula.is_none());
        assert!(views.take_edit_actions().is_empty());
        edit(&mut scene, "y=a(x-x_1)(x-x_2)");
        scene.request_focus(geometry.widget);
        scene.update(size, Default::default());
        assert!(views.take_edit_actions().is_empty());
        edit(&mut scene, "y=ax^2+bx+c");
        let draft = canvas(&scene).inline_editor.formula.as_ref().unwrap();
        assert!(draft.warning.is_none());
        key_event(&mut scene, eui::UiKey::Enter);
        scene.update(size, Default::default());
        assert!(matches!(views.take_edit_actions().as_slice(),
            [BlueprintEditAction { context: lease, kind: BlueprintEditKind::SetProperty {
                node: target, name, value: cell_semantics::SemanticValue::Text(value)
            }}] if *target == id && name == "blueprint.math_expression"
                && value == "y=ax^2+bx+c" && *lease == context));
        assert_eq!(graph.node(id).unwrap().property, baseline);
    }

    #[test]
    fn inline_value_editor_keeps_screen_size_filters_types_and_commits_on_focus_loss() {
        assert_eq!(
            sanitize_field_text(FieldEditorKind::Integer, "-12.3abc"),
            "-123"
        );
        assert_eq!(
            sanitize_field_text(FieldEditorKind::Decimal, "-12.3.4abc"),
            "-12.34"
        );
        assert_eq!(
            sanitize_field_text(FieldEditorKind::NumericList, "1, x-2.5, 3"),
            "1, -2.5, 3"
        );

        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let anchor = BlueprintPaint::value_rect(
            graph.node(first).unwrap(),
            graph.node(first).unwrap().position,
            geometry.origin,
            0.12,
        )
        .unwrap();
        let context = views.state.borrow().author.context.unwrap();
        let field_id = scene
            .with_widget_mut(geometry.widget, |widget| {
                let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
                let id = view.activate_field(
                    FieldLease {
                        context,
                        node: first,
                        field: Field::Value,
                    },
                    "1".into(),
                    anchor,
                );
                assert_eq!(view.inline_editor.field_input.bounds().width(), 184.);
                assert_eq!(view.inline_editor.field_input.bounds().height(), 32.);
                view.inline_editor.field_input.set_text("2.5.7x");
                view.validate_field_draft();
                assert_eq!(view.inline_editor.field_input.text(), "2.57");
                assert!(view.inline_editor.field_error.is_some());
                id
            })
            .unwrap();
        scene.request_focus(field_id);
        scene.update(Vec2::new(800., 600.), Default::default());
        scene.with_widget_mut(field_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("2.5");
        });
        scene.request_focus(geometry.widget);
        scene.update(Vec2::new(800., 600.), Default::default());
        assert!(matches!(
            views.take_edit_actions().as_slice(),
            [BlueprintEditAction {
                kind: BlueprintEditKind::SetProperty {
                    node,
                    name,
                    value: cell_semantics::SemanticValue::Number(value),
                },
                ..
            }] if *node == first && name == "blueprint.value" && *value == 2.5
        ));
    }

    #[test]
    fn continuous_zoom_then_inline_edit_stays_bounded_and_commits() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let point = Vec2::new(420., 260.);
        for _ in 0..240 {
            assert!(views.navigate_canvas(&mut scene, point, Vec2::ZERO, 1.02, false));
            scene.update(Vec2::new(800., 600.), Default::default());
        }
        let geometry = views.canvas_geometry().unwrap();
        let anchor = BlueprintPaint::value_rect(
            graph.node(first).unwrap(),
            graph.node(first).unwrap().position,
            geometry.origin,
            geometry.scale,
        )
        .unwrap();
        let context = views.state.borrow().author.context.unwrap();
        let field_id = scene
            .with_widget_mut(geometry.widget, |widget| {
                let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
                let id = view.activate_field(
                    FieldLease {
                        context,
                        node: first,
                        field: Field::Value,
                    },
                    "1".into(),
                    anchor,
                );
                assert_eq!(view.inline_editor.field_input.bounds().size(), Vec2::new(184., 32.));
                id
            })
            .unwrap();
        scene.request_focus(field_id);
        scene.update(Vec2::new(800., 600.), Default::default());
        scene.with_widget_mut(field_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("4.25");
        });
        scene.request_focus(geometry.widget);
        scene.update(Vec2::new(800., 600.), Default::default());
        let (_, atlas_height) = scene.font_atlas().borrow().texture_dimensions();
        assert!(atlas_height <= 8192, "glyph atlas grew to {atlas_height}px");
        assert!(matches!(
            views.take_edit_actions().as_slice(),
            [BlueprintEditAction {
                kind: BlueprintEditKind::SetProperty {
                    node,
                    name,
                    value: cell_semantics::SemanticValue::Number(value),
                },
                ..
            }] if *node == first && name == "blueprint.value" && *value == 4.25
        ));
    }

    #[test]
    fn inline_print_color_accepts_the_full_rgba_value() {
        let mut graph = BlueprintEditor::new();
        let print = graph.add_node(
            blueprint_editor::NodeTemplate::PrintString,
            Vec2::new(40., 40.),
        );
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph), Some(print), "test".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.)));
        let context = views.state.borrow().author.context.unwrap();
        let focus = view.activate_field(
            FieldLease {
                context,
                node: print,
                field: Field::PrintColor,
            },
            "0.1, 0.2, 0.3, 0.4".into(),
            Rect::from_min_max(Vec2::new(80., 80.), Vec2::new(100., 84.)),
        );
        assert_eq!(focus, view.inline_editor.field_input.id());
        assert_eq!(view.inline_editor.field_input.text(), "0.1, 0.2, 0.3, 0.4");
    }

    #[test]
    fn print_fields_report_their_native_editor_kinds() {
        let mut graph = BlueprintEditor::new();
        let boolean = graph.add_node(blueprint_editor::NodeTemplate::Boolean, Vec2::ZERO);
        let print = graph.add_node(
            blueprint_editor::NodeTemplate::PrintString,
            Vec2::new(40., 40.),
        );
        let print_node = graph.node(print).unwrap();
        assert_eq!(
            field_editor_kind(graph.node(boolean).unwrap(), Field::Value),
            FieldEditorKind::Boolean
        );
        assert_eq!(
            field_editor_kind(print_node, Field::PrintScreen),
            FieldEditorKind::Boolean
        );
        assert_eq!(
            field_editor_kind(print_node, Field::PrintColor),
            FieldEditorKind::Color
        );
    }

    #[test]
    fn idle_node_pin_and_wire_hover_are_distinct_and_leave_clears_feedback() {
        let mut graph = BlueprintEditor::new();
        let value = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 60.));
        let add = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(420., 60.));
        graph.connect(value, 0, add, 0).unwrap();
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(value), "test".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(800., 600.), Default::default());
        let geometry = views.canvas_geometry().unwrap();
        let body = geometry.origin
            + (graph.node(value).unwrap().position + Vec2::new(70., 18.)) * geometry.scale;
        pointer_event(&mut scene, body, PointerEventKind::Move, false);
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .hover.hovered_node,
            Some(value)
        );
        let pin = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .pin_position(
                graph.node(value).unwrap(),
                0,
                geometry.origin,
                geometry.scale,
            );
        pointer_event(&mut scene, pin, PointerEventKind::Move, false);
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .hover.hovered_pin,
            Some((value, 0))
        );
        let destination = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .pin_position(graph.node(add).unwrap(), 0, geometry.origin, geometry.scale);
        let points = BlueprintPaint::wire_points(pin, destination);
        pointer_event(
            &mut scene,
            points[points.len() / 2],
            PointerEventKind::Move,
            false,
        );
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .hover.hovered_wire,
            Some(graph.connections[0])
        );
        let wire_point = points[points.len() / 2];
        pointer_event(&mut scene, wire_point, PointerEventKind::Down, false);
        pointer_event(&mut scene, wire_point, PointerEventKind::Up, false);
        assert!(views.has_selected_wire());
        assert!(matches!(
            views.selected_wire_delete_action(),
            Some(BlueprintEditAction {
                kind: BlueprintEditKind::Disconnect { node, .. },
                ..
            }) if node == add
        ));
        pointer_event(
            &mut scene,
            geometry.bounds.max + Vec2::splat(10.),
            PointerEventKind::Leave,
            false,
        );
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert_eq!(
            (
                view.hover.hovered_node,
                view.hover.hovered_value,
                view.hover.hovered_pin,
                view.hover.hovered_wire,
            ),
            (None, None, None, None)
        );
        assert!(
            views.has_selected_wire(),
            "leaving clears hover, not selection"
        );
    }
    #[test]
    fn stale_revision_and_readonly_cannot_commit_node_gestures() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let point = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        let mut context = geometry.context;
        context.document_revision += 1;
        views.set_edit_context(Some(context), false, false);
        pointer_event(
            &mut scene,
            point + Vec2::new(40., 0.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        views.set_edit_context(Some(context), true, false);
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            point + Vec2::new(40., 0.),
            PointerEventKind::Up,
            false,
        );
        key_event(&mut scene, eui::UiKey::Delete);
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn pin_drag_and_alt_disconnect_emit_stable_pin_identities_on_release() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let (a, b) = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let (origin, scale) = view.transform(&graph);
            (
                view.pin_position(graph.node(first).unwrap(), 0, origin, scale),
                view.pin_position(graph.node(second).unwrap(), 0, origin, scale),
            )
        };
        pointer_event(&mut scene, a, PointerEventKind::Down, false);
        pointer_event(&mut scene, b, PointerEventKind::Move, false);
        assert!(views.take_edit_actions().is_empty());
        pointer_event(&mut scene, b, PointerEventKind::Up, false);
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(actions[0].kind, BlueprintEditKind::Connect { from_node,from_pin,to_node,to_pin } if from_node==first && to_node==second && from_pin==graph.node(first).unwrap().pin_id(0).unwrap() && to_pin==graph.node(second).unwrap().pin_id(0).unwrap())
        );
        assert!(graph.connections.is_empty());
        // 第二次写入不能越过尚未确认的连接操作。
        pointer_event(&mut scene, a, PointerEventKind::Down, true);
        pointer_event(&mut scene, a, PointerEventKind::Up, true);
        assert!(views.take_edit_actions().is_empty());
        views.move_submission_result(&actions[0], true);
        let mut connected = (*graph).clone();
        connected.connect(first, 0, second, 0).unwrap();
        let confirmed = BlueprintEditContext {
            project_revision: cell_project::ProjectRevision::new(
                actions[0].context.project_revision.value() + 1,
            ),
            document_revision: actions[0].context.document_revision + 1,
            ..actions[0].context
        };
        views.set_edit_context(Some(confirmed), false, false);
        views.sync_author_snapshot(
            Arc::new(connected),
            confirmed,
            Some(first),
            "confirmed connection".into(),
        );
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        pointer_event(&mut scene, a, PointerEventKind::Down, true);
        assert!(views.take_edit_actions().is_empty());
        pointer_event(&mut scene, a, PointerEventKind::Up, true);
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(actions[0].kind, BlueprintEditKind::Disconnect { node,pin } if node==first && pin==graph.node(first).unwrap().pin_id(0).unwrap())
        );
    }
    #[test]
    fn queued_pin_creation_rechecks_capabilities_before_handoff() {
        let (views, _scene, graph, _, add) = editable_fixture(Kind::Canvas);
        let context = views.state.borrow().author.context.unwrap();
        views.state.borrow_mut().edits.push(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::CreateConnected {
                template: blueprint_editor::NodeTemplate::Float,
                node: add,
                pin: graph.node(add).unwrap().pin_id(0).unwrap(),
                binding: blueprint_editor::author_commands::ConnectedBinding::Literal("1".into()),
                position: Vec2::ZERO,
            },
        });
        views.set_operation_availability(crate::blueprint_availability::BlueprintAvailability {
            context: Some(context),
            connected_create: true,
            operations: [(NODE_CREATE.into(), crate::blueprint_availability::BlueprintOperationState {
                enabled: true,
                reason: None,
            })].into(),
            ..Default::default()
        });
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn numeric_pin_cancel_then_confirm_queues_only_one_connected_constant() {
        let (views, mut scene, graph, first, add) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let node = graph.node(add).unwrap();
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let chip = view.input_chip(&graph, node, 1, geometry.origin, geometry.scale).unwrap();
        let point = (chip.min + chip.max) * 0.5;
        let mut connected = (*graph).clone();
        connected.connect(first, 0, add, 1).unwrap();
        assert!(view.input_chip(&connected, node, 1, geometry.origin, geometry.scale).is_none());
        for key in [eui::UiKey::Escape, eui::UiKey::Enter] {
            pointer_event(&mut scene, point, PointerEventKind::Down, false);
            pointer_event(&mut scene, point, PointerEventKind::Up, false);
            scene.update(Vec2::new(800., 600.), Default::default());
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert_eq!(view.inline_editor.literal_pin, node.pin_id(1));
            assert_eq!(scene.focused_widget(), Some(view.inline_editor.field_input.id()));
            scene.update_with_event(
                Vec2::new(800., 600.),
                Default::default(),
                UiEventKind::Text(eui::UiTextEvent { text: "-2.5".into() }),
            );
            assert!(views.take_edit_actions().is_empty());
            key_event(&mut scene, key);
            if key == eui::UiKey::Escape {
                assert!(views.take_edit_actions().is_empty());
            }
        }
        assert!(matches!(views.take_edit_actions().as_slice(),
            [BlueprintEditAction { kind: BlueprintEditKind::CreateConnected {
                template: blueprint_editor::NodeTemplate::Float, node: target, pin,
                binding: blueprint_editor::author_commands::ConnectedBinding::Literal(value), ..
            }, .. }] if *target == add && Some(*pin) == node.pin_id(1) && value == "-2.5"));
        assert!(graph.connections.is_empty());
        assert_eq!(graph.nodes.len(), 2);
    }

    #[test]
    fn math_expression_number_chip_skips_wired_pins_and_connects_the_selected_input() {
        use blueprint_editor::NodeTemplate;
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(NodeTemplate::MathExpression, Vec2::new(280., 100.));
        let value = graph.add_node(NodeTemplate::Float, Vec2::ZERO);
        graph.connect(value, 0, id, 0).unwrap();
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(id), String::new());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        let size = Vec2::new(800., 600.);
        scene.update(size, Default::default());
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        view.publish_geometry();
        let node = graph.node(id).unwrap();
        let (origin, scale) = view.transform(&graph);
        assert!(view.input_chip(&graph, node, 0, origin, scale).is_none());
        assert!(view.input_chip(&graph, node, 2, origin, scale).is_none());
        let chip = view.input_chip(&graph, node, 1, origin, scale).unwrap();
        let formula = BlueprintPaint::value_rect(node, node.position, origin, scale).unwrap();
        assert!(chip.max.x <= formula.min.x + 0.001);
        assert!(chip.min.x >= origin.x + (node.position.x + 30.) * scale - 0.001);
        let point = (chip.min + chip.max) * 0.5;
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        scene.update(size, Default::default());
        scene.update_with_event(
            size,
            Default::default(),
            UiEventKind::Text(eui::UiTextEvent { text: "3.5".into() }),
        );
        assert!(views.take_edit_actions().is_empty());
        key_event(&mut scene, eui::UiKey::Enter);
        assert!(matches!(views.take_edit_actions().as_slice(),
            [BlueprintEditAction { kind: BlueprintEditKind::CreateConnected {
                template: NodeTemplate::Float, node: target, pin,
                binding: blueprint_editor::author_commands::ConnectedBinding::Literal(value), ..
            }, .. }] if *target == id && Some(*pin) == node.pin_id(1) && value == "3.5"));
    }

    #[test]
    fn numeric_pin_empty_commit_cancels_without_error_or_edit() {
        let (views, mut scene, graph, _first, add) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let node = graph.node(add).unwrap();
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let chip = view.input_chip(&graph, node, 1, geometry.origin, geometry.scale).unwrap();
        let point = (chip.min + chip.max) * 0.5;
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        scene.update(Vec2::new(800., 600.), Default::default());
        key_event(&mut scene, eui::UiKey::Enter);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert!(view.inline_editor.field.is_none());
        assert!(view.inline_editor.literal_pin.is_none());
        assert!(view.inline_editor.field_error.is_none());
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn expanded_duration_uses_existing_property_without_creating_a_node() {
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(blueprint_editor::NodeTemplate::PrintString, Vec2::new(40., 150.));
        let graph = Arc::new(graph);
        let node = graph.node(id).unwrap();
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(id), String::new());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        let size = Vec2::new(800., 600.);
        scene.update(size, Default::default());
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        view.publish_geometry();
        let geometry = views.canvas_geometry().unwrap();
        assert!(view.input_chip(&graph, node, 5, geometry.origin, geometry.scale).is_none());
        expand_print(&mut scene, &graph, id, geometry);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let chip = view.input_chip(&graph, node, 5, geometry.origin, geometry.scale).unwrap();
        let point = (chip.min + chip.max) * 0.5;
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        scene.update(size, Default::default());
        scene.update_with_event(size, Default::default(),
            UiEventKind::Text(eui::UiTextEvent { text: "5.25".into() }));
        key_event(&mut scene, eui::UiKey::Enter);
        assert!(matches!(views.take_edit_actions().as_slice(),
            [BlueprintEditAction { kind: BlueprintEditKind::SetProperty { node, name, value: cell_semantics::SemanticValue::Number(value) }, .. }]
                if *node == id && name == "blueprint.duration" && *value == 5.25));
    }

    #[test]
    fn canvas_value_double_click_edits_a_float_through_the_shared_field_contract() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let value_rect = BlueprintPaint::value_rect(
            graph.node(first).unwrap(),
            graph.node(first).unwrap().position,
            geometry.origin,
            geometry.scale,
        )
        .unwrap();
        let point = (value_rect.min + value_rect.max) * 0.5;
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        assert_eq!(views.state.borrow().selection.selected, Some(first));
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        // 确定性场景测试在重建文字资源时可能超过真实双击间隔；保留首击，并在配置间隔内模拟第二击。
        scene.with_widget_mut(geometry.widget, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<View>()
                .unwrap()
                .inline_editor.last_value_click = Some((first, Instant::now(), point));
        });
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .inline_editor.field
                .is_some()
        );
        scene.update(Vec2::new(800., 600.), Default::default());
        let input = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .inline_editor.field_input
            .id();
        assert_eq!(scene.focused_widget(), Some(input));
        scene.update_with_event(
            Vec2::new(800., 600.),
            Default::default(),
            UiEventKind::Text(eui::UiTextEvent { text: "2.5".into() }),
        );
        key_event(&mut scene, eui::UiKey::Enter);
        assert!(matches!(
            views.take_edit_actions().as_slice(),
            [BlueprintEditAction { kind: BlueprintEditKind::SetProperty { node, name, value: cell_semantics::SemanticValue::Number(value) }, .. }]
                if *node == first && name == "blueprint.value" && *value == 2.5
        ));
        assert!(matches!(
            graph.node(first).unwrap().property,
            blueprint_editor::NodeProperty::Float(1.0)
        ));
    }
    #[test]
    fn print_string_inline_editor_sits_below_key_and_submits_the_text_field() {
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(
            blueprint_editor::NodeTemplate::PrintString,
            Vec2::new(40., 150.),
        );
        let graph = Arc::new(graph);
        let node = graph.node(id).unwrap();
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(id), "test".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        let size = Vec2::new(800., 600.);
        scene.update(size, Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        let geometry = views.canvas_geometry().unwrap();
        expand_print(&mut scene, &graph, id, geometry);
        let key_index = (0..node.pin_count())
            .find(|&index| node.pin(index).unwrap().id == "key")
            .unwrap();
        let value =
            BlueprintPaint::value_rect(node, node.position, geometry.origin, geometry.scale)
                .unwrap();
        let point = (value.min + value.max) * 0.5;
        for scale in [0.5, 1.0, geometry.scale, 2.0] {
            let rect =
                BlueprintPaint::value_rect(node, node.position, geometry.origin, scale).unwrap();
            let key = BlueprintPaint::pin_screen_position(
                node,
                node.position,
                key_index,
                geometry.origin,
                scale,
            )
            .unwrap();
            let key_y = key.y;
            assert!(rect.min.y - key_y >= 17.0 * scale - 0.001);
            assert!(rect.max.y < geometry.origin.y + (node.position.y + node.size.y) * scale);
        }

        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        scene.with_widget_mut(geometry.widget, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<View>()
                .unwrap()
                .inline_editor.last_value_click = Some((id, Instant::now(), point));
        });
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        scene.update(size, Default::default());
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert_eq!(view.inline_editor.field.unwrap().field, Field::PrintText);
        let key = BlueprintPaint::pin_screen_position(
            node,
            node.position,
            key_index,
            geometry.origin,
            geometry.scale,
        )
        .unwrap();
        assert!(view.inline_editor.field_input.bounds().min.y > key.y);
        assert!(view.inline_editor.field_input.bounds().min.y <= value.max.y);
        assert_eq!(scene.focused_widget(), Some(view.inline_editor.field_input.id()));
        assert!(views.take_edit_actions().is_empty());
        scene.update_with_event(
            size,
            Default::default(),
            UiEventKind::Text(eui::UiTextEvent {
                text: "Updated print text".into(),
            }),
        );
        key_event(&mut scene, eui::UiKey::Enter);
        assert!(matches!(
            views.take_edit_actions().as_slice(),
            [BlueprintEditAction { kind: BlueprintEditKind::SetProperty { node, name, value: cell_semantics::SemanticValue::Text(text) }, .. }]
                if *node == id && name == "blueprint.value" && text == "Updated print text"
        ));
    }

    #[test]
    fn canvas_boolean_switch_toggles_once_without_opening_an_editor() {
        use blueprint_editor::{NodeProperty, NodeTemplate};

        for (template, checked) in [(NodeTemplate::Boolean, false), (NodeTemplate::Branch, true)] {
            let mut graph = BlueprintEditor::new();
            let node = graph.add_node(template, Vec2::new(330., 40.));
            graph.node_mut(node).unwrap().property = NodeProperty::Boolean(checked);
            if template == NodeTemplate::Branch {
                let source = graph.add_node(NodeTemplate::Boolean, Vec2::new(40., 40.));
                graph.connect(source, 0, node, 1).unwrap();
            }
            let graph = Arc::new(graph);
            let views = BlueprintViews::new();
            views.sync(Some(graph.clone()), None, "test".into());
            views.set_edit_context(Some(edit_context()), false, false);
            let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
            scene.update(Vec2::new(800., 600.), Default::default());
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .publish_geometry();
            let geometry = views.canvas_geometry().unwrap();
            let target = graph.node(node).unwrap();
            let row = BlueprintPaint::value_rect(
                target,
                target.position,
                geometry.origin,
                geometry.scale,
            )
            .unwrap();
            let point = row.max - Vec2::new(18., 12.) * geometry.scale;
            if template == NodeTemplate::Branch {
                let label = row.min + Vec2::new(30., 12.) * geometry.scale;
                pointer_event(&mut scene, label, PointerEventKind::Move, false);
                let view = scene.root().as_any().downcast_ref::<View>().unwrap();
                assert!(view.hover.hovered_value.is_none());
                assert!(view.hover.hovered_node.is_none());
                pointer_event(&mut scene, label, PointerEventKind::Down, false);
                let view = scene.root().as_any().downcast_ref::<View>().unwrap();
                assert!(view.interaction.gesture.is_none());
                assert!(!view.vfx.has_node_grab());
                pointer_event(&mut scene, label, PointerEventKind::Up, false);
                assert!(views.take_edit_actions().is_empty());

                // 在开关上按下后拖出，不能转成节点拖动或提交切换。
                pointer_event(&mut scene, point, PointerEventKind::Move, false);
                let view = scene.root().as_any().downcast_ref::<View>().unwrap();
                assert_eq!(view.hover.hovered_value, Some(node));
                pointer_event(&mut scene, point, PointerEventKind::Down, false);
                pointer_event(&mut scene, label, PointerEventKind::Move, false);
                let view = scene.root().as_any().downcast_ref::<View>().unwrap();
                assert_eq!(view.node_position(target), target.position);
                assert!(!view.vfx.has_node_grab());
                pointer_event(&mut scene, label, PointerEventKind::Up, false);
                assert!(views.take_edit_actions().is_empty());
            }
            pointer_event(&mut scene, point, PointerEventKind::Down, false);
            {
                let view = scene.root().as_any().downcast_ref::<View>().unwrap();
                assert!(matches!(
                    view.interaction.gesture,
                    Some(Gesture::BooleanSwitch { .. })
                ));
                assert!(!view.vfx.has_node_grab());
                assert_eq!(views.state.borrow().selection.selected, None);
                assert!(views.take_actions().is_empty());
                assert!(views.take_selection_actions().is_empty());
            }
            assert!(views.take_edit_actions().is_empty());
            pointer_event(&mut scene, point, PointerEventKind::Up, false);
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.inline_editor.field.is_none());
            assert!(matches!(
                views.take_edit_actions().as_slice(),
                [BlueprintEditAction { kind: BlueprintEditKind::SetProperty { node: changed, name, value: cell_semantics::SemanticValue::Bool(value) }, .. }]
                    if *changed == node && name == "blueprint.value" && *value != checked
            ));
            // 首次命令尚未收到回执时，重复点击不能再次入队。
            pointer_event(&mut scene, point, PointerEventKind::Down, false);
            pointer_event(&mut scene, point, PointerEventKind::Up, false);
            assert!(views.take_edit_actions().is_empty());
        }
    }

    #[test]
    fn field_validation_rejects_nonfinite_numbers_and_maps_advanced_fields() {
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        assert!(parse_field(graph.node(id).unwrap(), Field::Value, "NaN").is_err());
        assert!(parse_field(graph.node(id).unwrap(), Field::Value, "2.5").is_ok());
        let integer = graph.add_node(blueprint_editor::NodeTemplate::Integer, Vec2::ZERO);
        assert!(parse_field(graph.node(integer).unwrap(), Field::Value, "2.5").is_err());
        let string = graph.add_node(blueprint_editor::NodeTemplate::String, Vec2::ZERO);
        assert!(matches!(
            parse_field(graph.node(string).unwrap(), Field::Title, "玩家名称").unwrap(),
            BlueprintEditKind::SetProperty { name, value: cell_semantics::SemanticValue::Text(value), .. }
                if name == "blueprint.title" && value == "玩家名称"
        ));
        assert!(parse_field(graph.node(id).unwrap(), Field::X, "1e100").is_err());
        let print = graph.add_node(blueprint_editor::NodeTemplate::PrintString, Vec2::ZERO);
        assert!(
            matches!(parse_field(graph.node(print).unwrap(), Field::PrintColor, "Yellow").unwrap(), BlueprintEditKind::SetProperty { name, value:cell_semantics::SemanticValue::Text(value), .. } if name=="blueprint.text_color" && value=="yellow")
        );
        let format = graph.add_node(blueprint_editor::NodeTemplate::FormatText, Vec2::ZERO);
        assert!(parse_field(graph.node(format).unwrap(), Field::Arguments, "9").is_err());
        assert!(parse_field(graph.node(format).unwrap(), Field::Arguments, "2").is_ok());
    }
    #[test]
    fn replacing_document_discards_previous_document_selection_actions() {
        let views = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        views.sync(Some(Arc::new(graph)), Some(node), "loaded".into());
        views.state.borrow_mut().selection.actions.push(Some(node));
        views.sync(Some(Arc::new(BlueprintEditor::new())), None, "empty".into());
        assert!(views.take_actions().is_empty());
        assert!(
            views
                .state
                .borrow()
                .author.document
                .as_ref()
                .unwrap()
                .nodes
                .is_empty()
        );
        assert_eq!(views.state.borrow().selection.selected, None);
    }
    #[test]
    fn canvas_fits_off_origin_author_nodes_without_mutating_positions() {
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(
            blueprint_editor::NodeTemplate::Float,
            Vec2::new(-1400., 800.),
        );
        let mut view = View::new(Kind::Canvas, Rc::new(RefCell::new(State::default())));
        view.arrange_in_slot(Rect::from_min_max(
            Vec2::new(150., 70.),
            Vec2::new(950., 670.),
        ));
        let (origin, scale) = view.transform(&graph);
        let node = graph.node(id).unwrap();
        let rect = view.node_rect(node, origin, scale);
        assert!(contains(view.bounds, rect.min));
        assert!(contains(view.bounds, rect.max));
        assert_eq!(node.position, Vec2::new(-1400., 800.));
    }
    #[test]
    fn document_canvas_zoom_isolated_and_pointer_anchored() {
        let a = BlueprintViews::new();
        let b = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(300., 200.));
        let graph = Arc::new(graph);
        a.sync(Some(graph.clone()), None, String::new());
        b.sync(Some(graph.clone()), None, String::new());
        let mut wa = a.canvas_widget();
        let mut wb = b.canvas_widget();
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.));
        wa.arrange_in_slot(rect);
        wb.arrange_in_slot(rect);
        let va = wa.as_any_mut().downcast_mut::<View>().unwrap();
        let vb = wb.as_any_mut().downcast_mut::<View>().unwrap();
        let point = Vec2::new(200., 150.);
        let (origin, scale) = va.transform(&graph);
        let anchor = (point - origin) / scale;
        let b_before = vb.transform(&graph);
        va.zoom_at(point, 200., &graph);
        let (new_origin, new_scale) = va.transform(&graph);
        let projected = new_origin + anchor * new_scale;
        assert!((projected.x - point.x).abs() < 0.001 && (projected.y - point.y).abs() < 0.001);
        assert!(new_scale > scale);
        assert_eq!(vb.transform(&graph), b_before);
        assert_eq!(graph.nodes[0].position, Vec2::new(300., 200.));
    }
    #[test]
    fn sidebar_rebind_clears_stale_actions_but_preserves_document_and_selection() {
        let a = BlueprintViews::new();
        let b = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        let graph = Arc::new(graph);
        b.sync(Some(graph.clone()), Some(node), String::new());
        a.state.borrow_mut().selection.actions.push(None);
        b.state.borrow_mut().selection.actions.push(Some(node));
        let mut sidebar = View::new(Kind::Hierarchy, a.state.clone());
        sidebar.camera.scroll = 100.;
        sidebar.rebind(b.state.clone());
        assert!(Rc::ptr_eq(&sidebar.state, &b.state));
        assert_eq!(sidebar.camera.scroll, 0.);
        assert!(a.take_actions().is_empty());
        assert!(b.take_actions().is_empty());
        assert!(Arc::ptr_eq(
            b.state.borrow().author.document.as_ref().unwrap(),
            &graph
        ));
        assert_eq!(b.state.borrow().selection.selected, Some(node));
        sidebar.camera.scroll = 28.;
        sidebar.rebind(b.state.clone());
        assert_eq!(sidebar.camera.scroll, 28.);
    }
}

#[cfg(test)]
#[path = "blueprint_pending_move_selection_tests.rs"]
mod pending_move_selection_tests;

#[cfg(test)]
#[path = "blueprint_immediate_drag_tests.rs"]
mod immediate_drag_tests;

#[cfg(test)]
#[path = "blueprint_press_drag_tests.rs"]
mod press_drag_tests;

#[cfg(test)]
#[path = "blueprint_drag_admission_tests.rs"]
mod drag_admission_tests;

#[cfg(test)]
#[path = "blueprint_pointer_intent_tests.rs"]
mod pointer_intent_tests;

#[cfg(test)]
#[path = "blueprint_group_edit_tests.rs"]
mod group_edit_tests;

#[cfg(test)]
#[path = "blueprint_event_once_tests.rs"]
mod event_once_tests;

#[cfg(test)]
mod canvas_lifecycle_tests {
    use super::*;
    #[test]
    fn closing_last_canvas_releases_snapshot_while_sidebar_observers_remain() {
        let (canvas, document) = crate::document::BlueprintDocument::new();
        let views = document.views;
        let source = Arc::new(BlueprintEditor::new());
        let weak = Arc::downgrade(&source);
        views.sync(Some(source), None, "loaded".into());
        let sidebar = View::new(Kind::Hierarchy, views.state.clone());
        drop(canvas);
        assert!(
            weak.upgrade().is_none(),
            "a closed document retained its author snapshot through sidebar handles"
        );
        assert_eq!(views.state.borrow().view_ids, vec![sidebar.id]);
    }
    #[test]
    fn shared_and_embedded_canvases_retain_the_source_until_each_real_owner_closes() {
        let (first, document) = crate::document::BlueprintDocument::new();
        let shared = document.views;
        let (other, document) = crate::document::BlueprintDocument::new();
        let embedded = document.views;
        let source = Arc::new(BlueprintEditor::new());
        let weak = Arc::downgrade(&source);
        shared.sync(Some(source.clone()), None, "shared".into());
        embedded.sync(Some(source), None, "embedded".into());
        let second = View::new(Kind::Canvas, shared.state.clone());
        drop(first);
        assert!(shared.state.borrow().author.document.is_some());
        drop(second);
        assert!(
            embedded.state.borrow().author.document.is_some(),
            "closing standalone split views must not retire the embedded frontend"
        );
        assert!(weak.upgrade().is_some());
        drop(other);
        assert!(
            weak.upgrade().is_none(),
            "the last embedded document canvas must also release its snapshot"
        );
    }
    #[test]
    fn a_retired_document_canvas_can_be_recreated_with_a_fresh_authorized_source() {
        let (root, document) = crate::document::BlueprintDocument::new();
        let views = document.views;
        let source = Arc::new(BlueprintEditor::new());
        let old = Arc::downgrade(&source);
        views.sync(Some(source), None, "first".into());
        drop(root);
        assert!(old.upgrade().is_none());
        let canvas = View::new(Kind::Canvas, views.state.clone());
        assert!(
            views.state.borrow().author.document.is_none(),
            "recreation cannot restore retired authority"
        );
        let source = Arc::new(BlueprintEditor::new());
        let fresh = Arc::downgrade(&source);
        views.sync(Some(source), None, "fresh authorized source".into());
        assert!(fresh.upgrade().is_some());
        drop(canvas);
        assert!(fresh.upgrade().is_none());
    }
    #[test]
    fn generic_sidebar_only_views_keep_their_explicit_source_lifetime() {
        let views = BlueprintViews::new();
        let source = Arc::new(BlueprintEditor::new());
        let weak = Arc::downgrade(&source);
        views.sync(Some(source), None, "sidebar only".into());
        let sidebar = View::new(Kind::Hierarchy, views.state.clone());
        let canvas = View::new(Kind::Canvas, views.state.clone());
        drop(canvas);
        assert!(
            weak.upgrade().is_some(),
            "general Views must not inherit document close semantics"
        );
        assert_eq!(views.state.borrow().view_ids, vec![sidebar.id]);
        views.sync(None, None, String::new());
        assert!(weak.upgrade().is_none());
    }
}

#[cfg(test)]
mod inspector_identity_tests {
    use super::*;

    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn identity_requires_the_single_current_author_selection() {
        let views = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let first = graph.add_node(blueprint_editor::NodeTemplate::Boolean, Vec2::ZERO);
        let second = graph.add_node(blueprint_editor::NodeTemplate::Boolean, Vec2::ZERO);
        let context = BlueprintEditContext {
            graph: crate::test_support::current_graph(&graph),
            project: db::ProjectId::from_bytes([1; 16]).unwrap(),
            asset: db::AssetId::from_bytes([2; 16]).unwrap(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        };
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(Arc::new(graph), context, Some(first), String::new());
        views.set_selections(&[first], Some(first));
        assert_eq!(views.inspector_identity(), Some((context, first)));
        views.set_selections(&[first, second], Some(first));
        assert!(views.inspector_identity().is_none());
        views.set_selections(&[], None);
        assert!(views.inspector_identity().is_none());
        views.set_selections(&[first], Some(first));
        assert_eq!(views.inspector_identity(), Some((context, first)));
        let mut next = context;
        next.document_revision += 1;
        views.set_edit_context(Some(next), false, false);
        assert!(views.inspector_identity().is_none());
    }
}

#[cfg(test)]
mod camera_ux_tests {
    use super::*;
    use eui::PointerEventKind;

    fn canvas_fixture() -> (
        BlueprintViews,
        eui::UiScene,
        Arc<BlueprintEditor>,
        NodeId,
        NodeId,
    ) {
        let mut graph = BlueprintEditor::new();
        let first = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
        let second = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(400., 80.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(first), "camera-ux".into());
        let context = BlueprintEditContext {
            graph: crate::test_support::current_graph(&graph),
            project: db::ProjectId::from_bytes([9; 16]).unwrap(),
            asset: db::AssetId::from_bytes([10; 16]).unwrap(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        };
        views.set_edit_context(Some(context), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        (views, scene, graph, first, second)
    }

    #[test]
    fn rubber_band_overscroll_resists_and_bounces_back_to_nodes_bounds() {
        let (views, mut scene, graph, _, _) = canvas_fixture();
        // 空图不应施加边界限制。
        let empty = BlueprintEditor::new();
        {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.canvas_pan_bounds(&empty).is_none());
            assert!(view.canvas_pan_bounds(&graph).is_some());
        }

        // 图能放下时保留整图，放大后两端仍可抵达。
        for zoom in [1., 3.] {
            scene.with_widget_mut(scene.root().id(), |widget| {
                let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
                view.camera.zoom = zoom;
                let (origin, scale) = view.transform(&graph);
                let art = view.content_bounds_document(&graph).unwrap();
                let (lo, hi) = view.canvas_pan_bounds(&graph).unwrap();
                let (left, right) = if zoom == 1. { (lo, hi) } else { (hi, lo) };
                assert!((origin.x + left.x + art.min.x * scale - 32.).abs() < 0.01);
                assert!((origin.x + right.x + art.max.x * scale - 768.).abs() < 0.01);
                view.camera.zoom = 1.;
            });
        }
        // 连续大幅向右平移超出节点包围框安全边界，验证橡皮筋阻尼与回弹。
        let center = Vec2::new(400., 300.);
        for _ in 0..8 {
            assert!(views.navigate_canvas(
                &mut scene,
                center,
                Vec2::new(300., 0.),
                1.0,
                false
            ));
        }
        let (overscrolled_pan, max_pan_x) = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let (_, max_pan) = view.canvas_pan_bounds(&graph).unwrap();
            assert!(view.camera.pan.x > max_pan.x, "应允许适度越界产生橡皮筋拉伸");
            assert!(
                view.camera.pan.x - max_pan.x <= 180.5,
                "橡皮筋越界应受软上限约束"
            );
            assert!(view.camera.pan_bouncing, "越界平移后应触发回弹标志");
            (view.camera.pan, max_pan.x)
        };
        assert!(views.pan_inertia_active());

        // 推进弹簧帧，验证平滑回弹至安全边界内并收敛静止。
        for _ in 0..80 {
            views.tick_pan_inertia(&mut scene, 1. / 60.);
        }
        let settled_pan = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .camera
            .pan;
        assert!(settled_pan.x < overscrolled_pan.x);
        assert!(
            (settled_pan.x - max_pan_x).abs() <= 0.5,
            "回弹应收敛至安全边界: settled={settled_pan:?}, max_x={max_pan_x}"
        );
        assert!(!views.pan_inertia_active());
    }

    #[test]
    fn readonly_monitored_canvas_enforces_pan_bounds_and_zoom_bounce_back() {
        let mut graph = BlueprintEditor::new();
        graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(60., 60.));
        graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(340., 180.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), None, "运行冻结代码 · 只读".into());
        views.configure_graph_trial();
        let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
        scene.update(Vec2::new(800., 600.), Default::default());
        scene.render(Vec2::new(800., 600.));

        let center = Vec2::new(400., 300.);
        for _ in 0..8 {
            assert!(views.navigate_canvas(
                &mut scene,
                center,
                Vec2::new(300., 0.),
                1.0,
                false
            ));
        }
        let max_pan_x = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let (_, max_pan) = view.canvas_pan_bounds(&graph).unwrap();
            assert!(view.camera.pan.x > max_pan.x);
            assert!(view.camera.pan.x - max_pan.x <= 180.5);
            assert!(view.camera.pan_bouncing);
            max_pan.x
        };
        assert!(views.pan_inertia_active());
        for _ in 0..80 {
            views.tick_pan_inertia(&mut scene, 1. / 60.);
        }
        let settled = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .camera
            .pan;
        assert!((settled.x - max_pan_x).abs() <= 0.5);
        assert!(!views.pan_inertia_active());

        // 在安全边界附近缩小视图若导致越界，也应自动触发回弹归位。
        assert!(views.navigate_canvas(&mut scene, Vec2::new(100., 300.), Vec2::ZERO, 0.5, false));
        let zoom_bouncing = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .camera
            .pan_bouncing;
        if zoom_bouncing {
            assert!(views.pan_inertia_active());
            for _ in 0..80 {
                views.tick_pan_inertia(&mut scene, 1. / 60.);
            }
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.pan_overscroll(&graph).length() <= 0.5);
            assert!(!views.pan_inertia_active());
        }
    }

    #[test]
    fn focus_node_if_outside_viewport_eases_offscreen_node_and_respects_manual_cancel() {
        let mut graph = BlueprintEditor::new();
        let near = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
        let far = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(2600., 1800.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(near), "focus-ux".into());
        let context = BlueprintEditContext {
            graph: crate::test_support::current_graph(&graph),
            project: db::ProjectId::from_bytes([11; 16]).unwrap(),
            asset: db::AssetId::from_bytes([12; 16]).unwrap(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        };
        views.set_edit_context(Some(context), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        // 放大并聚焦近处节点，使远处节点明确位于视口之外。
        scene.with_widget_mut(scene.root().id(), |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.camera.zoom = 4.0;
        });
        assert!(views.focus_node(&mut scene, near));
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();

        // 已在视口内的节点不应移动相机。
        assert!(!views.focus_node_if_outside_viewport(&mut scene, near));
        assert!(!views.pan_inertia_active());

        // 视口外的节点应启动平滑缓动并附带脉冲高亮。
        assert!(views.focus_node_if_outside_viewport(&mut scene, far));
        assert!(views.pan_inertia_active());
        {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.camera.pan_target.is_some());
            assert_eq!(view.camera.focus_pulse.map(|(id, _)| id), Some(far));
        }

        // 推进若干帧使相机到位。
        for _ in 0..90 {
            views.tick_pan_inertia(&mut scene, 1. / 60.);
        }
        {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let (origin, scale) = view.transform(&graph);
            let rect = view.node_rect(graph.node(far).unwrap(), origin, scale);
            let node_center = (rect.min + rect.max) * 0.5;
            let view_center = (view.bounds.min + view.bounds.max) * 0.5;
            assert!(
                (node_center - view_center).length() < 1.0,
                "缓动结束后目标节点应位于视口中心: node={node_center:?}, view={view_center:?}"
            );
            assert!(view.camera.pan_target.is_none());
        }

        // 手动平移应立即打断进行中的聚焦缓动。
        assert!(views.focus_node_if_outside_viewport(&mut scene, near));
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .camera
                .pan_target
                .is_some()
        );
        assert!(views.navigate_canvas(
            &mut scene,
            Vec2::new(400., 300.),
            Vec2::new(12., 0.),
            1.0,
            false
        ));
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .camera
                .pan_target
                .is_none()
        );
    }

    #[test]
    fn focus_shortcut_and_return_pill_recover_offscreen_graph() {
        let (views, mut scene, graph, first, _) = canvas_fixture();
        // 手动将相机移到所有节点都不可见的位置，验证「回到节点 (F)」胶囊出现且可点击回正。
        scene.with_widget_mut(scene.root().id(), |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.camera.pan = Vec2::new(3000., 2000.);
            view.camera.zoom = 1.5;
        });
        let pill_center = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.return_pill_visible(&graph));
            let pill = camera_motion::return_to_nodes_pill_rect(view.bounds);
            (pill.min + pill.max) * 0.5
        };

        // 点击悬浮胶囊触发平滑全览回正。
        for (kind, pressed) in [(PointerEventKind::Down, true), (PointerEventKind::Up, false)] {
            scene.update_with_event(
                Vec2::new(800., 600.),
                Default::default(),
                UiEventKind::Pointer(eui::PointerEvent {
                    kind,
                    button: eui::PointerButton::Primary,
                    position: pill_center,
                    pressed,
                    modifiers: Default::default(),
                }),
            );
        }
        {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.camera.pan_target.is_some());
            assert!(view.camera.zoom_target.is_some());
        }

        // 清空动画后测试 F 快捷键：有选中节点时平滑聚焦到选中节点，无选中时平滑全览。
        scene.with_widget_mut(scene.root().id(), |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.camera.cancel_animations();
            view.camera.pan = Vec2::new(1500., 900.);
            view.camera.zoom = 0.25;
        });
        views.set_selections(&[first], Some(first));
        scene.update_with_event(
            Vec2::new(800., 600.),
            Default::default(),
            UiEventKind::KeyState {
                key: input::UiInputKey::Character("f".into()),
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            },
        );
        {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.camera.pan_target.is_some());
            assert_eq!(view.camera.focus_pulse.map(|(id, _)| id), Some(first));
        }

        for _ in 0..100 {
            views.tick_pan_inertia(&mut scene, 1. / 60.);
        }
        {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let (origin, scale) = view.transform(&graph);
            let rect = view.node_rect(graph.node(first).unwrap(), origin, scale);
            assert!((scale - 1.5).abs() < 0.001);
            assert!(((rect.min + rect.max) * 0.5 - Vec2::new(400., 300.)).length() < 0.1);
            assert_eq!(view.pan_overscroll(&graph), Vec2::ZERO);
        }
        scene.with_widget_mut(scene.root().id(), |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.camera.zoom = 6.;
        });
        views.set_selections(&[], None);
        scene.update_with_event(
            Vec2::new(800., 600.),
            Default::default(),
            UiEventKind::KeyState {
                key: input::UiInputKey::Character("f".into()),
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            },
        );
        {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            assert!(view.camera.pan_target.is_some());
            assert!(view.camera.zoom_target.is_some());
        }
        for _ in 0..100 {
            views.tick_pan_inertia(&mut scene, 1. / 60.);
        }
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let (origin, scale) = view.transform(&graph);
        let content = view.content_bounds_document(&graph).unwrap();
        let center = origin + (content.min + content.max) * (scale * 0.5);
        assert!((center - Vec2::new(400., 300.)).length() < 0.1);
        assert!((content.width() * scale - 720.).abs() < 0.1);
    }
}
