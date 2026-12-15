//! BlueprintViews 画布缩放平移惯性、网格编码、焦点定位与 UI 动作分发方法。

use super::*;

impl BlueprintViews {
    pub fn begin_navigation_frame(&self) {
        self.state.borrow_mut().viewport.suppress_wheel = false;
    }

    pub fn tick_pan_inertia(&self, scene: &mut eui::UiScene, delta_seconds: f32) {
        let pending_focus = self.state.borrow_mut().viewport.pending_focus_node.take();
        if let Some(node) = pending_focus {
            self.focus_node_if_outside_viewport(scene, node);
        }
        let ids = self.state.borrow().view_ids.clone();
        let mut active = false;
        for id in ids {
            let has_motion = scene
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<View>()
                        .is_some_and(|view| view.camera_motion_active())
                })
                .unwrap_or(false);
            if !has_motion {
                continue;
            }
            if !delta_seconds.is_finite() || delta_seconds <= 0. {
                active = true;
                continue;
            }
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
                let document = view.state.borrow().author.document.clone();
                let mut moved = view.tick_edge_pan(delta_seconds);
                if view.camera.zoom_target.is_some() || view.camera.pan_target.is_some() {
                    if let Some(target_zoom) = view.camera.zoom_target {
                        let (z_moved, z_settled) = camera_motion::step_zoom_to_target(
                            &mut view.camera.zoom,
                            &mut view.camera.zoom_velocity,
                            target_zoom,
                            delta_seconds,
                        );
                        moved |= z_moved;
                        if z_settled {
                            view.camera.zoom_target = None;
                        }
                    }
                    if let Some(target_pan) = view.camera.pan_target {
                        let (p_moved, p_settled) = camera_motion::step_pan_to_target(
                            &mut view.camera.pan,
                            &mut view.camera.pan_bounce_velocity,
                            target_pan,
                            delta_seconds,
                        );
                        moved |= p_moved;
                        if p_settled {
                            view.camera.pan_target = None;
                        }
                    }
                    if view.camera.pan_target.is_none()
                        && view.camera.zoom_target.is_none()
                        && view.camera.pan == Vec2::ZERO
                        && (view.camera.zoom - 1.0).abs() <= camera_motion::ZOOM_STOP_EPSILON
                    {
                        view.camera.fitted.set(None);
                    }
                } else if view.camera.pan_inertia.is_active() {
                    let pan_bounds = document
                        .as_deref()
                        .and_then(|doc| view.canvas_pan_bounds(doc));
                    let (step_moved, entered_bounce) =
                        camera_motion::step_pan_inertia_with_overscroll(
                            &mut view.camera.pan,
                            &mut view.camera.pan_inertia,
                            &mut view.camera.pan_bounce_velocity,
                            pan_bounds,
                            delta_seconds,
                        );
                    moved |= step_moved;
                    if entered_bounce
                        || (!view.camera.pan_inertia.is_active()
                            && camera_motion::pan_overscroll(view.camera.pan, pan_bounds)
                                .length_squared()
                                > 0.01)
                    {
                        view.camera.pan_bouncing = true;
                    }
                } else if view.camera.pan_bouncing && view.interaction.drag.is_none() {
                    if let Some(doc) = document.as_deref() {
                        let pan_bounds = view.canvas_pan_bounds(doc);
                        let stepped = camera_motion::step_pan_bounce_back(
                            &mut view.camera.pan,
                            &mut view.camera.pan_bounce_velocity,
                            pan_bounds,
                            delta_seconds,
                        );
                        moved |= stepped;
                        if camera_motion::pan_overscroll(view.camera.pan, pan_bounds)
                            .length_squared()
                            <= 0.01
                            && view.camera.pan_bounce_velocity == Vec2::ZERO
                        {
                            view.camera.pan_bouncing = false;
                        }
                    } else {
                        view.camera.pan_bouncing = false;
                        view.camera.pan_bounce_velocity = Vec2::ZERO;
                    }
                }
                if !view.camera.pan_bouncing
                    && !view.camera.pan_inertia.is_active()
                    && view.interaction.drag.is_none()
                {
                    view.camera.pan_anchor = None;
                }
                if let Some((node_id, elapsed)) = view.camera.focus_pulse {
                    let next = elapsed + delta_seconds.min(0.05);
                    if next >= camera_motion::FOCUS_PULSE_DURATION {
                        view.camera.focus_pulse = None;
                    } else {
                        view.camera.focus_pulse = Some((node_id, next));
                    }
                    view.dirty = true;
                }
                if moved {
                    view.clear_hover();
                    view.dirty = true;
                }
                active |= view.camera_motion_active();
            });
        }
        self.state.borrow_mut().viewport.pan_inertia_active = active;
    }

    pub fn pan_inertia_active(&self) -> bool {
        self.state.borrow().viewport.pan_inertia_active
    }
    pub fn pan_counters_for_test(&self, scene: &eui::UiScene) -> (u64, u64, u64) {
        let Some(geometry) = self.state.borrow().viewport.painted_canvas else {
            return (0, 0, 0);
        };
        scene
            .with_widget(geometry.widget, |widget| {
                let view = widget.as_any().downcast_ref::<View>().unwrap();
                let cache = view.render_caches.pan_cache.borrow();
                (cache.rebuilds, cache.hits, view.render_caches.pan_gpu.borrow().uploads)
            })
            .unwrap_or_default()
    }
    pub fn reset_pan_gpu_for_test(&self, scene: &mut eui::UiScene) {
        let Some(geometry) = self.state.borrow().viewport.painted_canvas else {
            return;
        };
        scene.with_widget_mut_preserving_structure(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            *view.render_caches.pan_gpu.get_mut() = Default::default();
            view.dirty = true;
        });
    }
    pub fn pan_gpu_stats_for_test(&self, scene: &eui::UiScene) -> Option<render::UiRenderStats> {
        let geometry = self.state.borrow().viewport.painted_canvas?;
        scene
            .with_widget(geometry.widget, |widget| {
                let view = widget.as_any().downcast_ref::<View>().unwrap();
                let gpu = view.render_caches.pan_gpu.borrow();
                gpu.ready()
                    .then(|| gpu.renderer().current_frame_stats(false))
            })
            .flatten()
    }
    /// 提供指针前，由 Host 先解析可见性与浮层路由。
    pub fn update_disconnect_cursor(&self, point: Option<Vec2>) -> Option<eui::CursorIcon> {
        let mut s = self.state.borrow_mut();
        let before = s.viewport.disconnect_cursor;
        s.viewport.disconnect_cursor = point.filter(|_| {
            s.input_actions.disconnect
                && (!s.input_actions.author_shortcuts_managed
                    || s.input_actions.disconnect_modifiers.is_some())
                && s.author.context.is_some()
                && !s.read_only
                && !s.busy
        });
        if before != s.viewport.disconnect_cursor {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.viewport.disconnect_cursor.is_some() {
            Some(eui::CursorIcon::Hidden)
        } else if before.is_some() {
            Some(eui::CursorIcon::Default)
        } else {
            None
        }
    }

    /// 每个有序输入边沿临时设置，由目标作者画布消费。
    pub fn set_quick_create_input(
        &self,
        spawn_node: Option<blueprint_editor::NodeTemplate>,
        create_comment: bool,
        focus_selection: bool,
    ) {
        let mut state = self.state.borrow_mut();
        state.input_actions.spawn_node = spawn_node;
        state.input_actions.create_comment = create_comment;
        state.input_actions.focus_selection = focus_selection;
    }

    pub fn set_input_actions(&self, actions: BlueprintInputActions) {
        let mut state = self.state.borrow_mut();
        if state.input_actions != actions {
            state.input_actions = actions;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// 最近已呈现画布的实际逻辑像素缩放，1 表示 100%（1:1）。
    /// 大图适配可低于 10%；排队请求尚未呈现，观察交接时使用 `requested_zoom_factor`。
    pub fn zoom_factor(&self) -> f32 {
        self.state
            .borrow()
            .viewport.painted_canvas
            .map_or(1., |geometry| geometry.scale)
    }

    /// 待处理视图意图，由 Host 失效通知或下一输入/帧投影。
    pub fn requested_zoom_factor(&self) -> Option<f32> {
        self.state
            .borrow()
            .viewport.requested_zoom
            .map(|request| request.factor)
    }

    /// 以画布中心排队绝对 10%–800% 视图缩放；无效输入、画布不可用或无实际变化返回 false。
    /// Host 接受请求后调用 `invalidate_changed_views` 让保留场景观察到变化；不使用作者数据、历史或写权限。
    pub fn set_zoom_factor(&self, factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0. {
            return false;
        }
        let mut state = self.state.borrow_mut();
        let Some(geometry) = state.viewport.geometry else {
            return false;
        };
        if geometry.bounds.width() <= 0. || geometry.bounds.height() <= 0. {
            return false;
        }
        let factor = factor.clamp(MIN_CANVAS_ZOOM, MAX_CANVAS_ZOOM);
        let current = state
            .viewport.requested_zoom
            .map_or(geometry.scale, |request| request.factor);
        if (current - factor).abs() <= f32::EPSILON {
            return false;
        }
        state.viewport.requested_zoom = Some(CanvasZoomRequest { geometry, factor });
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    /// 相对缩放与已排队请求组合，遵循相同绝对范围。
    pub fn zoom_by(&self, factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0. || (factor - 1.).abs() <= f32::EPSILON {
            return false;
        }
        let current = self
            .requested_zoom_factor()
            .unwrap_or_else(|| self.zoom_factor());
        self.set_zoom_factor((current * factor).clamp(MIN_CANVAS_ZOOM, MAX_CANVAS_ZOOM))
    }
    pub fn navigate_canvas(
        &self,
        scene: &mut eui::UiScene,
        point: Vec2,
        pan: Vec2,
        zoom_factor: f32,
        suppress_wheel: bool,
    ) -> bool {
        if !point.x.is_finite()
            || !point.y.is_finite()
            || !pan.x.is_finite()
            || !pan.y.is_finite()
            || !zoom_factor.is_finite()
            || zoom_factor <= 0.
        {
            return false;
        }
        let target = self
            .canvas_hit(point)
            .map(|g| (g.widget, g.bounds))
            .or_else(|| {
                let state = self.state.borrow();
                state
                    .viewport.painted_canvas
                    .filter(|g| {
                        state.read_only
                            && state.author.context.is_none()
                            && g.bounds.width() > 0.
                            && g.bounds.height() > 0.
                            && contains(g.bounds, point)
                    })
                    .map(|g| (g.widget, g.bounds))
            });
        let Some((canvas, bounds)) = target else {
            return false;
        };
        fn visible(widget: &dyn Widget, target: WidgetId) -> bool {
            if widget.id() == target {
                return widget.bounds().width() > 0. && widget.bounds().height() > 0.;
            }
            let mut found = false;
            widget.visit_children(&mut |child| {
                if !found {
                    found = visible(child, target);
                }
            });
            found
        }
        if !visible(scene.root(), canvas) {
            return false;
        }
        let (moved, motion_active) = scene
            .with_widget_mut_preserving_structure(canvas, |widget| {
                let Some(view) = widget.as_any_mut().downcast_mut::<View>() else {
                    return (false, false);
                };
                if !matches!(view.kind, Kind::Canvas) || view.bounds != bounds {
                    return (false, false);
                }
                let Some(document) = view.state.borrow().author.document.clone() else {
                    return (false, false);
                };
                view.apply_requested_zoom();
                view.cancel_pointer_intents(false);
                view.interaction.release_pointer_pending |= view.interaction.gesture.is_some() || view.interaction.drag.is_some();
                view.interaction.gesture = None;
                view.interaction.drag = None;
                view.clear_hover();
                view.camera.pan_target = None;
                view.camera.zoom_target = None;
                view.camera.zoom_velocity = 0.0;
                view.camera.pan_bounce_velocity = Vec2::ZERO;
                view.camera.drag_velocity_sample = None;
                view.camera.hovered_return_pill = false;
                view.zoom_by(point, zoom_factor, &document);
                let pan = pan * camera_motion::SCROLL_PAN_GAIN;
                let applied = view.apply_rubber_band_pan(pan, &document);
                if view.pan_overscroll(&document).length_squared() > 0.01 {
                    view.camera.pan_inertia.cancel();
                    view.camera.pan_bouncing = true;
                } else if pan != Vec2::ZERO && applied != Vec2::ZERO {
                    view.camera.pan_bouncing = false;
                    camera_motion::push_pan_inertia(&mut view.camera.pan_inertia, applied);
                }
                view.dirty = true;
                if suppress_wheel {
                    view.state.borrow_mut().viewport.suppress_wheel = true;
                }
                (true, view.camera_motion_active())
            })
            .unwrap_or((false, false));
        if moved && motion_active {
            self.state.borrow_mut().viewport.pan_inertia_active = true;
        }
        moved
    }
    pub fn invalidate_changed_views(&self, scene: &mut eui::UiScene) {
        let ids = self.state.borrow().view_ids.clone();
        for id in ids {
            let Some(invalidation) = scene.with_widget(id, |widget| widget.invalidation()) else {
                continue;
            };
            let sync = |widget: &mut dyn Widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<View>() {
                    // Host 可在处理动作后立即绘制；先投影已排队的视图意图。
                    view.apply_requested_zoom();
                    view.cancel_stale();
                    view.reveal_created_nodes();
                }
            };
            if invalidation.needs_layout() {
                scene.with_widget_mut(id, sync);
            } else if invalidation != eui::WidgetInvalidation::Clean {
                scene.with_widget_mut_preserving_structure(id, sync);
            }
        }
    }
    pub fn fit_canvas(&self, scene: &mut eui::UiScene) {
        self.state.borrow_mut().viewport.requested_zoom = None;
        let ids = self.state.borrow().view_ids.clone();
        for id in ids {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<View>()
                    && matches!(view.kind, Kind::Canvas)
                {
                    view.cancel_pointer_intents(false);
                    let document = view.state.borrow().author.document.clone();
                    if let Some(document) = document {
                        view.remember_view(&document);
                    }
                    view.camera.pan = Vec2::ZERO;
                    view.camera.zoom = 1.;
                    view.camera.fitted.set(None);
                    view.camera.cancel_animations();
                    view.camera.focus_pulse = None;
                    view.camera.hovered_return_pill = false;
                    view.interaction.gesture = None;
                    view.interaction.drag = None;
                    view.clear_hover();
                    view.dirty = true;
                    view.state.borrow_mut().viewport.geometry = None;
                }
            });
        }
    }
    /// 仅移动本文档临时相机，使已有节点可见。
    pub fn focus_node(&self, scene: &mut eui::UiScene, node: NodeId) -> bool {
        self.focus_node_impl(scene, node, true)
    }

    /// 声明侧栏已负责同步选择，不能再发一次画布点选动作将其切回属性页。
    pub fn focus_variable_reference(
        &self,
        scene: &mut eui::UiScene,
        context: BlueprintEditContext,
        node: NodeId,
    ) -> bool {
        let canvas = self.canvas_geometry().filter(|g| g.context == context);
        let current = self.state.borrow().author.context;
        if current != Some(context) || !self.focus_node_impl(scene, node, false) {
            return false;
        }
        if let Some(canvas) = canvas {
            scene.request_focus(canvas.widget);
        }
        true
    }

    fn focus_node_impl(&self, scene: &mut eui::UiScene, node: NodeId, notify: bool) -> bool {
        let (document, ids) = {
            let s = self.state.borrow();
            (s.author.document.clone(), s.view_ids.clone())
        };
        let Some(document) = document else {
            return false;
        };
        let Some(target) = document.node(node) else {
            return false;
        };
        let center = target.position + BlueprintPaint::projected_size(target) * 0.5;
        let mut focused = false;
        for id in ids {
            // Focusing a node may expose or replace the group navigation controls.
            scene.with_widget_mut(id, |widget| {
                let Some(view) = widget.as_any_mut().downcast_mut::<View>() else {
                    return;
                };
                if !matches!(view.kind, Kind::Canvas)
                    || view.bounds.width() <= 0.
                    || view.bounds.height() <= 0.
                {
                    return;
                }
                view.remember_view(&document);
                view.cancel_pointer_intents(false);
                view.camera.cancel_animations();
                view.camera.focus_pulse = None;
                view.camera.hovered_return_pill = false;
                view.interaction.release_pointer_pending |= view.interaction.gesture.is_some() || view.interaction.drag.is_some();
                view.interaction.gesture = None;
                view.interaction.drag = None;
                view.clear_hover();
                let mut scope = None;
                for _ in 0..64 {
                    let Some(group) =
                        crate::organization_view::group_for_node(&document, scope, node)
                    else {
                        break;
                    };
                    scope = Some(group.id);
                }
                view.state.borrow_mut().org.group_scope = scope;
                view.sync_organization_controls();
                let (origin, scale) = view.transform(&document);
                let visible_center = (view.bounds.min + view.bounds.max) * 0.5;
                let node_center = if BlueprintPaint::is_get(target) {
                    let rect = view.node_rect(target, origin, scale);
                    (rect.min + rect.max) * 0.5
                } else {
                    origin + center * scale
                };
                view.camera.pan += visible_center - node_center;
                view.dirty = true;
                focused = true;
            });
        }
        if focused {
            let mut s = self.state.borrow_mut();
            if s.selection.selected != Some(node) || s.selection.selected_nodes.as_slice() != [node] {
                s.cancel_unsubmitted_move();
            }
            s.selection.selected = Some(node);
            s.selection.selected_nodes = vec![node];
            s.selection.selection_actions.clear();
            if notify {
                s.selection.actions.push(Some(node));
            }
            s.viewport.geometry = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        focused
    }

    /// Highlight/select all `GetBinding` nodes bound to `binding` (for Hierarchy -> Blueprint sync).
    /// Returns the primary selected `NodeId` if at least one matching node exists.
    pub fn select_nodes_for_binding(
        &self,
        scene: &mut eui::UiScene,
        binding: blueprint_editor::BindingId,
    ) -> Option<NodeId> {
        let (nodes, ids) = {
            let s = self.state.borrow();
            let document = s.author.document.as_ref()?;
            let matched = document
                .nodes
                .iter()
                .filter(|n| {
                    n.template == blueprint_editor::NodeTemplate::GetBinding
                        && n.property == blueprint_editor::NodeProperty::Binding(Some(binding))
                })
                .map(|n| n.id)
                .collect::<Vec<_>>();
            (matched, s.view_ids.clone())
        };
        let primary = *nodes.first()?;
        {
            let mut s = self.state.borrow_mut();
            if s.selection.selected_nodes == nodes && s.selection.selected == Some(primary) {
                return Some(primary);
            }
            s.cancel_unsubmitted_move();
            s.selection.selected = Some(primary);
            s.selection.selected_nodes = nodes;
            s.epoch = s.epoch.wrapping_add(1);
        }
        for id in ids {
            scene.with_widget_mut(id, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<View>() {
                    view.dirty = true;
                }
            });
        }
        Some(primary)
    }

    /// Clear canvas node selection (e.g., when selecting a hierarchy item with no blueprint binding).
    pub fn clear_selection(&self, scene: &mut eui::UiScene) {
        let ids = {
            let mut s = self.state.borrow_mut();
            if s.selection.selected.is_none() && s.selection.selected_nodes.is_empty() {
                return;
            }
            s.cancel_unsubmitted_move();
            s.selection.selected = None;
            s.selection.selected_nodes.clear();
            s.epoch = s.epoch.wrapping_add(1);
            s.view_ids.clone()
        };
        for id in ids {
            scene.with_widget_mut(id, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<View>() {
                    view.dirty = true;
                }
            });
        }
    }

    /// Return the `BindingId` if the primary selected node on the canvas is a `GetBinding` node.
    pub fn selected_binding_id(&self) -> Option<blueprint_editor::BindingId> {
        let s = self.state.borrow();
        let selected = s.selection.selected?;
        let node = s.author.document.as_ref()?.node(selected)?;
        if node.template == blueprint_editor::NodeTemplate::GetBinding
            && let blueprint_editor::NodeProperty::Binding(Some(binding)) = node.property
        {
            Some(binding)
        } else {
            None
        }
    }
    /// 若节点当前不在画布视口内（或位于其他分组作用域），启动平滑缓动将其移至视口中心；已在视口内则保持静止。
    pub fn focus_node_if_outside_viewport(&self, scene: &mut eui::UiScene, node: NodeId) -> bool {
        let (document, ids) = {
            let s = self.state.borrow();
            (s.author.document.clone(), s.view_ids.clone())
        };
        let Some(document) = document else {
            return false;
        };
        if document.node(node).is_none() {
            return false;
        }
        let mut triggered = false;
        for id in ids {
            scene.with_widget_mut(id, |widget| {
                let Some(view) = widget.as_any_mut().downcast_mut::<View>() else {
                    return;
                };
                if view.smooth_focus_node_if_outside(&document, node) {
                    triggered = true;
                }
            });
        }
        if triggered {
            self.state.borrow_mut().viewport.pan_inertia_active = true;
        }
        triggered
    }
    pub fn grid_image(&self) -> eui::ExternalImageId {
        self.state.borrow().viewport.grid.image
    }

    pub fn encode_grid(
        &self,
        scene: &eui::UiScene,
        frame: &mut crate::blueprint_paint::BlueprintGpuFrame<'_, '_>,
    ) -> Result<bool, String> {
        let Some(geometry) = self.state.borrow().viewport.painted_canvas else {
            return Ok(false);
        };
        fn visible(widget: &dyn Widget, id: WidgetId) -> bool {
            if widget.id() == id {
                return widget.bounds().width() > 0. && widget.bounds().height() > 0.;
            }
            let mut found = false;
            widget.visit_children(&mut |child| {
                if !found {
                    found = visible(child, id);
                }
            });
            found
        }
        if !visible(scene.root(), geometry.widget)
            || !scene
                .with_widget(geometry.widget, |widget| widget.bounds() == geometry.bounds)
                .unwrap_or(false)
        {
            return Ok(false);
        }
        let font = scene.font_atlas();
        let images = scene.image_atlas();
        scene
            .with_widget(geometry.widget, |widget| -> Result<(), String> {
                let view = widget
                    .as_any()
                    .downcast_ref::<View>()
                    .ok_or("蓝图视图已变化")?;
                let mut gpu = view.render_caches.pan_gpu.borrow_mut();
                let result = (|| {
                    if view.render_caches.cache_presented.get() {
                        let outcome = gpu.prepare(
                            frame.context,
                            &font,
                            &images,
                            view.render_caches.pan_cache.borrow().mesh(),
                            geometry.bounds.size(),
                            geometry.origin - geometry.bounds.min,
                        )?;
                        frame.resources.report_renderer_preparation(outcome);
                        if matches!(
                            outcome,
                            render::core::frame_resources::RendererPreparationOutcome::Deferred(_)
                        ) {
                            gpu.invalidate();
                            view.render_caches.gpu_presented.set(false);
                            let mut state = self.state.borrow_mut();
                            state.viewport.grid.invalidate();
                            frame.images.unregister(state.viewport.grid.image);
                            state.epoch = state.epoch.wrapping_add(1);
                            return Ok(());
                        }
                        if view.render_caches.gpu_presented.get() {
                            gpu.renderer()
                                .pin_frame(frame.pins)
                                .map_err(|error| error.to_string())?;
                        }
                    }
                    let gpu_active = view.render_caches.gpu_presented.get();
                    let mesh_key = gpu_active.then(|| {
                        gpu.content_key(&font, &images, geometry.origin - geometry.bounds.min)
                    }).flatten();
                    self.state.borrow_mut().viewport.grid.encode_styled_with_key(
                        frame,
                        geometry.bounds,
                        geometry.origin,
                        geometry.scale,
                        gpu_active.then(|| gpu.renderer()),
                        mesh_key,
                        view.colors().grid_style(),
                    )?;
                    Ok(())
                })();
                if result.is_err() {
                    // 目标或图集失败时，不能把旧节点留在网格目标内，影响下一帧 CPU 回退。
                    gpu.invalidate();
                    view.render_caches.gpu_presented.set(false);
                    let mut state = self.state.borrow_mut();
                    state.viewport.grid.invalidate();
                    frame.images.unregister(state.viewport.grid.image);
                    state.epoch = state.epoch.wrapping_add(1);
                }
                result
            })
            .unwrap_or(Ok(()))?;
        Ok(true)
    }
    pub fn take_edit_actions(&self) -> Vec<BlueprintEditAction> {
        let mut state = self.state.borrow_mut();
        let edits = std::mem::take(&mut state.edits);
        edits
            .into_iter()
            .filter(|edit| {
                if matches!(
                    edit.kind,
                    BlueprintEditKind::CreateVariableAccess { .. }
                        | BlueprintEditKind::CreateInterfaceCall { .. }
                ) && !state.variable_access_allowed(edit.context)
                {
                    return false;
                }
                if let BlueprintEditKind::CreateConnected { template, binding, .. } = &edit.kind {
                    let promotion = !matches!(binding, blueprint_editor::author_commands::ConnectedBinding::Variable(_)) && matches!(
                        template,
                        blueprint_editor::NodeTemplate::GetVariable
                            | blueprint_editor::NodeTemplate::SetVariable
                    );
                    let can_connect = match binding {
                        blueprint_editor::author_commands::ConnectedBinding::HostTarget(_) => {
                            state.can_connect_host()
                        }
                        _ => state.can_create_connected(),
                    };
                    if !state.variable_access_allowed(edit.context)
                        || !can_connect
                        || (promotion && state.deny_operation("behavior.variable_create"))
                    {
                        return false;
                    }
                }
                let op = operation_for_edit(&edit.kind);
                if state.deny_operation(op) {
                    // 尚未交给 Host 的本地候选才退役；已提交回执不在此队列中。
                    if state
                        .pending.pending_move
                        .as_ref()
                        .is_some_and(|p| !p.accepted && p.matches(edit))
                    {
                        state.pending.pending_move = None;
                    }
                    if state.pending.pending_wire.as_ref().is_some_and(|p| {
                        !p.accepted && p.context == edit.context && p.kind == edit.kind
                    }) {
                        state.pending.pending_wire = None;
                    }
                    if state.pending.pending_field.as_ref().is_some_and(|p| {
                        !p.accepted
                            && p.lease.context == edit.context
                            && field_feedback::same_field_edit(&p.kind, &edit.kind)
                    }) {
                        state.pending.pending_field = None;
                    }
                    false
                } else {
                    true
                }
            })
            .collect()
    }
    pub fn take_event_once_requests(&self) -> Vec<EventOnceRequest> {
        std::mem::take(&mut self.state.borrow_mut().event_once_requests)
    }
    pub fn take_widget_getter_requests(&self) -> Vec<WidgetGetterRequest> {
        std::mem::take(&mut self.state.borrow_mut().widget_refs.widget_getter_requests)
    }
    pub fn request_timeline_editor(&self, context: BlueprintEditContext, node: NodeId) {
        let mut state = self.state.borrow_mut();
        state
            .timeline_edit_requests
            .push(TimelineEditRequest { context, node });
        state.epoch = state.epoch.wrapping_add(1);
    }
    pub fn take_timeline_edit_requests(&self) -> Vec<TimelineEditRequest> {
        std::mem::take(&mut self.state.borrow_mut().timeline_edit_requests)
    }
    /// 获取当前画布中指定 Timeline 节点的实时快照（上下文、标题、序列化定义、是否只读）。
    pub fn timeline_node_snapshot(
        &self,
        graph: crate::blueprint_actions::BlueprintGraphViewKey,
        node: NodeId,
    ) -> Option<(BlueprintEditContext, String, String, bool)> {
        let state = self.state.borrow();
        let context = state.author.context.or(state.author.author_context)?;
        if context.view_key() != graph {
            return None;
        }
        let target = state.author.document.as_ref()?.node(node)?;
        if target.template != blueprint_editor::NodeTemplate::Timeline {
            return None;
        }
        let serialized = blueprint_editor::inspector_schema::field(
            target,
            blueprint_editor::inspector_schema::Field::Timeline,
        )
        .map(|spec| spec.value)
        .unwrap_or_default();
        let read_only = state.read_only
            || state.busy
            || state
                .operation_reason(crate::blueprint_availability::PROPERTY_SET)
                .is_some();
        Some((context, target.title.clone(), serialized, read_only))
    }
    pub fn has_pending_widget_getter_requests(&self) -> bool {
        !self.state.borrow().widget_refs.widget_getter_requests.is_empty()
    }
    pub fn set_binding_object_kinds(
        &self,
        context: Option<BlueprintEditContext>,
        kinds: std::collections::BTreeMap<blueprint_editor::BindingId, blueprint::ObjectKind>,
    ) {
        let mut state = self.state.borrow_mut();
        if state.widget_refs.binding_object_kinds_context != context
            || state.widget_refs.binding_object_kinds != kinds
        {
            state.widget_refs.binding_object_kinds_context = context;
            state.widget_refs.binding_object_kinds = kinds;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    pub fn set_widget_reference_capabilities(
        &self,
        context: Option<BlueprintEditContext>,
        capabilities: std::collections::BTreeMap<NodeId, (bool, bool)>,
    ) {
        let mut state = self.state.borrow_mut();
        if state.widget_refs.widget_reference_context != context
            || state.widget_refs.widget_reference_capabilities != capabilities
        {
            state.event_once_menu = None;
            state.widget_refs.widget_getter_requests.clear();
            state.widget_refs.widget_reference_context = context;
            state.widget_refs.widget_reference_capabilities = capabilities;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// 实时名称和就绪状态只是投影，作者标题与绑定身份保持不变。
    pub fn set_widget_reference_labels(
        &self,
        context: Option<BlueprintEditContext>,
        labels: std::collections::BTreeMap<NodeId, (String, bool)>,
    ) {
        let mut state = self.state.borrow_mut();
        let labels = if context.is_some() && state.author.context.or(state.author.author_context) == context {
            labels
        } else {
            Default::default()
        };
        if state.widget_refs.widget_reference_labels != labels
            || state.widget_refs.widget_reference_label_context != context
        {
            state.widget_refs.widget_reference_labels = labels;
            state.widget_refs.widget_reference_label_context = context;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// Host 隐藏逻辑表面时调用，不改变作者状态。
    pub fn retire_event_once_menu(&self) {
        let mut state = self.state.borrow_mut();
        let debug_menu = state.debug_surface.debug_menu.take().is_some();
        if state.event_once_menu.take().is_some() || debug_menu {
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// 选择控件表达设备无关选择，经与文字字段相同的版本绑定编辑意图转换。
    pub fn handle_action(&self, action: &UiAction) -> bool {
        if self.handle_organization_action(action) {
            return true;
        }
        let mut s = self.state.borrow_mut();
        if let Some(lease) = s.debug_surface.debug_menu.filter(|lease| lease.menu == action.source) {
            let selected = match &action.value {
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::StableId(id)),
                    ..
                } if action.kind == UiActionKind::SelectionChanged => Some(*id),
                _ => None,
            };
            let debug_action = selected.and_then(|id| {
                if id == lease.toggle_or_remove {
                    Some(if lease.remove {
                        BlueprintDebugAction::Remove
                    } else {
                        BlueprintDebugAction::Toggle
                    })
                } else {
                    lease
                        .enabled
                        .filter(|(item, _)| *item == id)
                        .map(|(_, enabled)| BlueprintDebugAction::SetEnabled(enabled))
                }
            });
            if let Some(debug_action) = debug_action {
                if lease.valid(&s) {
                    s.debug_surface.debug.enqueue(BlueprintDebugRequest {
                        context: lease.context,
                        node: lease.node,
                        action: debug_action,
                    });
                }
                s.debug_surface.debug_menu = None;
                s.event_once_menu = None;
                s.debug_surface.debug.epoch = s.debug_surface.debug.epoch.wrapping_add(1);
                return true;
            }
            if action.kind == UiActionKind::Dismissed || selected.is_some() {
                s.debug_surface.debug_menu = None;
                s.debug_surface.debug.epoch = s.debug_surface.debug.epoch.wrapping_add(1);
                if s.event_once_menu.is_none() {
                    return true;
                }
            }
        }
        if let Some(lease) = s
            .event_once_menu
            .filter(|lease| lease.menu == action.source)
        {
            if action.kind == UiActionKind::Dismissed {
                s.event_once_menu = None;
                s.epoch = s.epoch.wrapping_add(1);
                return true;
            }
            if action.kind == UiActionKind::SelectionChanged {
                let selected = matches!(&action.value,
                    UiActionValue::Selection { key: Some(UiSelectionKey::StableId(id)), .. }
                        if *id == lease.item);
                if selected
                    && lease.valid(&s)
                    && s.author.document.as_ref().is_some_and(|document| {
                        document.node(lease.request.node).is_some_and(|node| {
                            matches!(
                                node.template,
                                blueprint_editor::NodeTemplate::BeginPlay
                                    | blueprint_editor::NodeTemplate::InputEvent
                            )
                        })
                    })
                {
                    s.event_once_requests.push(lease.request);
                }
                if lease.valid(&s) {
                    let operation = match &action.value {
                        UiActionValue::Selection {
                            key: Some(UiSelectionKey::StableId(id)),
                            ..
                        } if Some(*id) == lease.get_value => Some(WidgetGetterOperation::Value),
                        UiActionValue::Selection {
                            key: Some(UiSelectionKey::StableId(id)),
                            ..
                        } if Some(*id) == lease.get_text => Some(WidgetGetterOperation::Text),
                        _ => None,
                    };
                    if let Some(operation) = operation {
                        s.widget_refs.widget_getter_requests.push(WidgetGetterRequest {
                            context: lease.request.context,
                            node: lease.request.node,
                            operation,
                            geometry: lease.geometry,
                        });
                    }
                }
                s.event_once_menu = None;
                s.epoch = s.epoch.wrapping_add(1);
                return true;
            }
        }
        let (
            UiActionKind::SelectionChanged,
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(value)),
                ..
            },
        ) = (&action.kind, &action.value)
        else {
            return false;
        };
        let Some((source, lease)) = s.pending.field_select else {
            return false;
        };
        if source != action.source
            || s.author.context != Some(lease.context)
            || s.read_only
            || s.busy
            || s.pending.pending_field.is_some()
            || s.pending.pending_wire.is_some()
        {
            return false;
        }
        let Some(node) = s
            .author.document
            .as_ref()
            .and_then(|document| document.node(lease.node))
        else {
            s.pending.field_select = None;
            return true;
        };
        let Ok(kind) = parse_field(node, lease.field, value) else {
            return false;
        };
        if !field_feedback::unchanged(node, lease.field, &kind) {
            s.queue_field(lease, value.clone(), kind);
        }
        s.pending.field_select = None;
        true
    }
    pub fn canvas_hit(&self, point: Vec2) -> Option<CanvasGeometry> {
        self.state
            .borrow()
            .viewport.geometry
            .filter(|g| g.screen_to_document(point).is_some())
    }
    pub fn canvas_geometry(&self) -> Option<CanvasGeometry> {
        self.state.borrow().viewport.geometry
    }
    pub fn take_actions(&self) -> Vec<Option<NodeId>> {
        std::mem::take(&mut self.state.borrow_mut().selection.actions)
    }
}
