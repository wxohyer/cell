//! 蓝图画布 `View` 的 `Widget` 事件响应、布局与渲染协议实现。

use super::*;

impl Widget for View {
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.event_once_theme = *theme;
        self.event_once_menu.apply_theme(theme);
        self.node_search.apply_theme(theme);
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(280., 400.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.organization_layout_pending() {
            return eui::WidgetInvalidation::Layout;
        }
        let dirty = self.dirty
            || self.painted.get() != self.state.borrow().epoch
            || (matches!(self.kind, Kind::Canvas)
                && self.painted_debug.get() != self.state.borrow().debug.epoch)
            || (self.event_once_menu.is_visible() && !self.event_once_menu_valid());
        if !dirty {
            return eui::WidgetInvalidation::Clean;
        }
        if matches!(self.kind, Kind::Canvas) && self.field.is_none() {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Layout
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        // 只有 render 确认实际绘制的代际；清理较早 Web 帧不能丢失迟到作者回执。
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        self.publish_geometry();
        self.publish_organization_controls();
        self.publish_organization_properties_controls();
        self.cache_presented.set(false);
        self.gpu_presented.set(false);
        let s = self.state.borrow();
        self.painted.set(s.epoch);
        self.painted_debug.set(s.debug.epoch);
        r.push_clip(self.bounds);
        if matches!(self.kind, Kind::Canvas) {
            r.draw_rect(
                self.bounds,
                Some(crate::blueprint_paint::grid_style().background),
                None,
            );
            r.draw_external_image(s.grid.image, self.bounds, Color32::white());
        } else {
            r.draw_rect(self.bounds, Some(Color32::from_rgb(24, 27, 33)), None);
        }
        let p = self.bounds.min;
        if !matches!(self.kind, Kind::Canvas) {
            text(r, p + Vec2::new(14., 12.), &s.status, 12.);
        }
        if let Some(d) = &s.document {
            match self.kind {
                Kind::Hierarchy => {
                    for (i, n) in d.nodes.iter().enumerate() {
                        let y = 42. + i as f32 * 28. - self.scroll;
                        if y < 39. {
                            continue;
                        }
                        if p.y + y > self.bounds.max.y {
                            break;
                        }
                        if s.selected_nodes.contains(&n.id) {
                            r.draw_rect(
                                Rect::from_min_max(
                                    p + Vec2::new(4., y - 3.),
                                    Vec2::new(self.bounds.max.x - 4., p.y + y + 23.),
                                ),
                                Some(Color32::from_rgb(43, 62, 89)),
                                None,
                            );
                        }
                        text(r, p + Vec2::new(38., y), &n.title, 13.);
                    }
                }
                Kind::Canvas => {
                    let (origin, scale) = self.transform(d);
                    self.draw_organization_comments(r, d, origin, scale);
                    let marquee_selection = self.marquee.as_ref().map(|m| m.selection(self, d));
                    let selection = marquee_selection.as_deref().unwrap_or(&s.selected_nodes);
                    let mut wire_overlay = None;
                    let release = self
                        .released_fusion
                        .filter(|effect| self.released_fusion_valid(*effect));
                    let cacheable_move = (release.is_none()
                        && self.marquee.is_none()
                        && s.organization_layout.is_none()
                        && self.organization_region_draft.is_none()
                        && !crate::organization_view::organization_active(d))
                    .then(|| self.transient_node(&s))
                    .flatten();
                    if let Some(moving) = cacheable_move {
                        self.draw_cached_node_move(r, d, &s, origin, scale, moving);
                    } else if !crate::organization_view::organization_active(d)
                        && s.organization_layout.is_none()
                        && self.organization_region_draft.is_none()
                        && self.organization_point_draft.is_none()
                        && (self.gesture.is_none()
                            || matches!(
                                self.gesture,
                                Some(Gesture::Disconnect { .. } | Gesture::DisconnectWire { .. })
                            ))
                        && s.pending_field.is_none()
                        && s.pending_move.is_none()
                        && self.deferred_drag.is_none()
                        && self.queued_drags.is_empty()
                        && release.is_none()
                        && self.field.is_none()
                        && self.pan_cache.borrow_mut().prepare_selection_with_wires(
                            r,
                            d,
                            // 代际用于请求重绘；不可变几何只依赖作者 Arc、选择、缩放、图集和连线投影。
                            0,
                            selection,
                            scale,
                            self.wire_preview(d),
                            s.input_event_icons(),
                        )
                    {
                        self.cache_presented.set(true);
                        if self.pin_hover.has_connected_wire(d, self.wire_preview(d)) {
                            if !self.pan_cache.borrow().paint_with_wire_overlay(
                                r,
                                d,
                                self.bounds,
                                origin,
                                |r| {
                                    self.draw_connections(
                                        r,
                                        d,
                                        (origin, scale),
                                        None,
                                        None,
                                        WirePaint::PinHover,
                                    )
                                },
                            ) {
                                self.cache_presented.set(false);
                                self.draw_connections(
                                    r,
                                    d,
                                    (origin, scale),
                                    None,
                                    None,
                                    WirePaint::Base,
                                );
                                self.draw_connections(
                                    r,
                                    d,
                                    (origin, scale),
                                    None,
                                    None,
                                    WirePaint::PinHover,
                                );
                                self.draw_nodes(r, d, selection, origin, scale, 0..d.nodes.len());
                            }
                        } else if self
                            .pan_gpu
                            .borrow()
                            .ready_for(self.pan_cache.borrow().mesh())
                        {
                            // Host 先将此不可变 Mesh 绘入已有网格目标，再组合 Workbench；不移动顶点。
                            self.gpu_presented.set(true);
                        } else {
                            // 无窗口绘制和首个 GPU 帧保留 CPU 路径。
                            if r.draw_mesh_translated_clipped(
                                self.pan_cache.borrow().mesh(),
                                self.bounds,
                                origin,
                            )
                            .is_err()
                            {
                                self.cache_presented.set(false);
                                self.draw_connections(
                                    r,
                                    d,
                                    (origin, scale),
                                    None,
                                    None,
                                    WirePaint::Base,
                                );
                                self.draw_nodes(r, d, selection, origin, scale, 0..d.nodes.len());
                            }
                        }
                    } else {
                        self.draw_connections(
                            r,
                            d,
                            (origin, scale),
                            None,
                            release,
                            WirePaint::Base,
                        );
                        self.draw_connections(
                            r,
                            d,
                            (origin, scale),
                            None,
                            release,
                            WirePaint::PinHover,
                        );
                        if let Some(effect) = release {
                            let (from, to) = effect.wire_ends();
                            BlueprintPaint::draw_wire_at_scale(
                                r,
                                from,
                                to,
                                effect.data_type,
                                1.,
                                scale,
                            );
                        }
                        self.draw_nodes(r, d, selection, origin, scale, 0..d.nodes.len());
                    }
                    self.draw_organization_groups(r, d, origin, scale);
                    // 动态调试绘制不进入 NodeSlice 或平移/移动 Mesh。
                    if let Some(node) = s.debug.last_executed.and_then(|id| d.node(id))
                        && crate::organization_view::node_visible(d, s.group_scope, node.id)
                    {
                        let rect = self.node_rect(node, origin, scale);
                        if rects_overlap(rect, self.bounds) {
                            r.draw_rect(
                                rect,
                                None,
                                Some(stroke(Color32::from_rgb(94, 226, 168), 2.)),
                            );
                        }
                    }
                    for marker in s.debug.markers.values() {
                        let Some(node) = d.node(marker.node) else {
                            continue;
                        };
                        if !crate::organization_view::node_visible(d, s.group_scope, node.id) {
                            continue;
                        }
                        let rect = self.node_rect(node, origin, scale);
                        if !rects_overlap(rect, self.bounds) {
                            continue;
                        }
                        if marker.current {
                            r.draw_rect(
                                rect,
                                None,
                                Some(stroke(Color32::from_rgb(255, 205, 82), 3.)),
                            );
                        }
                        if !marker.configured {
                            continue;
                        }
                        let tint = if !marker.enabled {
                            Color32::from_rgb(139, 148, 162)
                        } else if !marker.bound {
                            Color32::from_rgb(235, 166, 64)
                        } else {
                            Color32::from_rgb(235, 74, 87)
                        };
                        let radius = (6. * scale).clamp(4., 8.);
                        let center = Vec2::new(rect.max.x - radius - 5., rect.min.y + radius + 5.);
                        let badge = Rect::from_min_max(
                            center - Vec2::splat(radius),
                            center + Vec2::splat(radius),
                        );
                        r.draw_rect(
                            badge,
                            (marker.enabled && marker.bound).then_some(tint),
                            Some(stroke(tint, 2.)),
                        );
                        if !marker.enabled {
                            r.draw_rect(
                                Rect::from_min_max(
                                    center - Vec2::new(radius, 1.),
                                    center + Vec2::new(radius, 1.),
                                ),
                                Some(tint),
                                None,
                            );
                        }
                    }
                    if s.widget_reference_label_context.is_some()
                        && s.widget_reference_label_context == s.context.or(s.author_context)
                    {
                        for node in &d.nodes {
                            if !crate::organization_view::node_visible(d, s.group_scope, node.id) {
                                continue;
                            }
                            if let Some((label, missing)) = s.widget_reference_labels.get(&node.id)
                            {
                                let rect = self.node_rect(node, origin, scale);
                                if !rects_overlap(rect, self.bounds) {
                                    continue;
                                }
                                let display: String = label.chars().take(48).collect();
                                let label_origin =
                                    rect.min + Vec2::new(10., node.size.y - 20.) * scale;
                                let label_width = (node.size.x - 20.).max(0.) * scale;
                                r.push_clip(Rect::from_min_max(
                                    label_origin,
                                    label_origin + Vec2::new(label_width, 16. * scale),
                                ));
                                r.draw_text(
                                    label_origin,
                                    &display,
                                    if *missing {
                                        Color32::from_rgb(235, 145, 125)
                                    } else {
                                        Color32::from_rgb(165, 184, 201)
                                    },
                                    11. * scale,
                                    Some(label_width),
                                );
                                r.pop_clip();
                            }
                        }
                    }
                    if let Some(Gesture::Wire {
                        node, pin, pointer, ..
                    }) = &self.gesture
                        && self.gesture_at_presented_bounds()
                        && let Some(source) = d.node(*node)
                        && let Some(definition) = source.pin(*pin)
                    {
                        let fixed = self.pin_position(source, *pin, origin, scale);
                        let candidate =
                            self.wire_candidate(d, source.id, *pin, *pointer, origin, scale);
                        let endpoint = candidate
                            .map(|candidate| candidate.position)
                            .unwrap_or(*pointer);
                        // 即使融合期间，预览也始终终止于指针。
                        BlueprintPaint::draw_wire_drag(r, fixed, *pointer, definition.data_type);
                        wire_overlay = Some((
                            *pointer,
                            endpoint,
                            candidate.map(|candidate| candidate.compatible),
                            definition.data_type,
                        ));
                    }
                    let pin_overlay_needed = release.is_some()
                        || s.selected_wire.is_some()
                        || self.hovered_wire.is_some()
                        || wire_overlay.is_some()
                        || self.hovered_node.is_some()
                        || !s.selected_nodes.is_empty();
                    self.draw_interaction_feedback(r, d, &s, origin, scale);
                    if let Some(field) = self.field
                        && self.field_inline.is_some()
                        && s.context == Some(field.context)
                    {
                        self.render_inline_field(r);
                    }
                    if let Some((pointer, endpoint, compatible, data_type)) = wire_overlay {
                        BlueprintPaint::draw_wire_fusion_overlay(
                            r, pointer, endpoint, compatible, scale, data_type,
                        );
                    }
                    if let Some(effect) = release {
                        BlueprintPaint::draw_wire_fusion_fade(
                            r,
                            effect.position(),
                            effect.endpoint,
                            Some(true),
                            effect.scale,
                            effect.data_type,
                            effect.opacity(),
                        );
                    }
                    if pin_overlay_needed {
                        self.draw_pin_overlay(r, d, origin, scale);
                    }
                    self.draw_hovered_pins(r, d, origin, scale);
                    if let Some(marquee) = &self.marquee {
                        r.draw_rect(
                            marquee.rect(),
                            Some(Color32::from_rgba_unmultiplied(65, 142, 220, 36)),
                            Some(stroke(Color32::from_rgb(80, 167, 240), 1.)),
                        );
                    }
                }
            }
        }
        if matches!(self.kind, Kind::Canvas)
            && let Some(point) = s.disconnect_cursor
        {
            r.draw_icon(
                &cell_icons::builtin::editor::PIN_DISCONNECT,
                disconnect_icon_rect(point),
                Color32::white(),
            );
        }
        if !matches!(self.kind, Kind::Canvas) {
            for (icon, rect, tint) in self.icons(&s) {
                r.draw_icon(&icon, rect, tint);
            }
        } else {
            self.organization_controls.render(r);
            self.draw_organization_properties_controls(r);
        }
        if matches!(self.kind, Kind::Canvas)
            && let Some(error) = s.current_operation_error().or_else(|| {
                s.sequence_advisory.borrow_mut().message(s.document.as_ref()?, s.selected?)
            })
        {
            let box_rect = Rect::from_min_max(
                Vec2::new(self.bounds.min.x + 8., self.bounds.max.y - 42.),
                self.bounds.max - Vec2::new(8., 8.),
            );
            r.draw_rounded_rect(box_rect, 4., Some(Color32::from_rgb(65, 40, 40)), None);
            r.draw_text(
                box_rect.min + Vec2::new(9., 7.),
                error,
                Color32::from_rgb(255, 214, 198),
                12.,
                Some((box_rect.width() - 18.).max(0.)),
            );
        }
        r.pop_clip();
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.node_search.visible() {
            visitor(&self.node_search);
        }
        if matches!(self.kind, Kind::Canvas) {
            self.visit_organization_properties(visitor);
            self.organization_controls.visit(visitor);
            if self.organization_menu.is_visible() && self.organization_menu_valid() {
                visitor(&self.organization_menu);
            }
        }
        if self.event_once_menu.is_visible() && self.event_once_menu_valid() {
            visitor(&self.event_once_menu);
        }
        if self.field.is_some() {
            if self
                .field
                .is_some_and(|field| self.field_uses_select(field))
            {
                visitor(&self.field_select);
            } else if self
                .field
                .is_some_and(|field| self.field_uses_checkbox(field))
            {
                visitor(&self.field_checkbox);
            } else {
                visitor(&self.field_input);
            }
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.node_search.visible() {
            visitor(&mut self.node_search);
        }
        if matches!(self.kind, Kind::Canvas) {
            self.visit_organization_properties_mut(visitor);
            self.organization_controls.visit_mut(visitor);
            if self.organization_menu.is_visible() && self.organization_menu_valid() {
                visitor(&mut self.organization_menu);
            }
        }
        if self.event_once_menu.is_visible() && self.event_once_menu_valid() {
            visitor(&mut self.event_once_menu);
        }
        if self.field.is_some() {
            if self
                .field
                .is_some_and(|field| self.field_uses_select(field))
            {
                visitor(&mut self.field_select);
            } else if self
                .field
                .is_some_and(|field| self.field_uses_checkbox(field))
            {
                visitor(&mut self.field_checkbox);
            } else {
                visitor(&mut self.field_input);
            }
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        if let eui::UiEventKind::Frame { delta_seconds } = event.kind {
            let update = self.update_frame(delta_seconds, ctx.motion_theme());
            ctx.apply_widget_update(update);
            return;
        }
        self.apply_requested_zoom();
        if self.release_pointer_pending {
            self.release_pointer_pending = false;
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            ctx.release_pointer();
        }
        let was_gesture = self.gesture.is_some();
        if self.organization_layout_pending() {
            ctx.request_layout();
        }
        self.cancel_stale();
        if self.node_search.visible() && ctx.target() != self.id {
            return;
        }
        // 属性只形成本地草稿；子控件保持原事件路径，背景手势不能提交无关作者命令。
        if self.state.borrow().organization_properties.is_some() {
            if editor_input::is_key_event(event)
                && key_action(&self.state.borrow(), event, BlueprintKeyAction::Cancel)
            {
                self.state.borrow_mut().cancel_organization_properties();
                ctx.request_layout();
                ctx.stop_propagation();
                return;
            }
            if ctx.target() == self.id {
                return;
            }
        }
        if ctx.target() == self.event_once_menu.id() || ctx.target() == self.organization_menu.id()
        {
            return;
        }
        if self.gesture.is_some() && !self.gesture_at_presented_bounds() {
            self.gesture = None;
            self.dirty = true;
        }
        if was_gesture && self.gesture.is_none() {
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            ctx.release_pointer();
            ctx.request_paint();
        }
        if ctx.target() == self.field_input.id() {
            if ctx.phase() == UiEventPhase::Bubble
                && matches!(&event.kind, UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out)
            {
                if !self.commit_field() {
                    ctx.request_focus_for(self.field_input.id());
                } else {
                    self.cancel_field();
                }
                ctx.request_layout();
                return;
            }
            if ctx.phase() == UiEventPhase::Bubble {
                self.validate_field_draft();
                ctx.request_paint();
                return;
            }
            if ctx.phase() != UiEventPhase::Capture {
                return;
            }
            if self.field.is_none() {
                ctx.stop_propagation();
                return;
            }
            if editor_input::is_key_event(event) {
                if key_action(&self.state.borrow(), event, BlueprintKeyAction::Confirm) {
                    self.commit_field();
                    ctx.request_layout();
                    ctx.stop_propagation();
                    return;
                }
                if key_action(&self.state.borrow(), event, BlueprintKeyAction::Cancel) {
                    self.cancel_field();
                    ctx.request_layout();
                    ctx.request_focus();
                    ctx.stop_propagation();
                    return;
                }
            }
            return;
        }
        if ctx.target() == self.field_select.id() {
            if ctx.phase() == UiEventPhase::Bubble
                && matches!(&event.kind, UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out)
            {
                self.cancel_field();
                ctx.request_layout();
            }
            return;
        }
        if ctx.target() == self.field_checkbox.id() {
            if ctx.phase() == UiEventPhase::Bubble
                && matches!(&event.kind, UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out)
            {
                self.cancel_field();
                ctx.request_layout();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if matches!(&event.kind, UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out) {
            // 字段是活动子节点；焦点从画布移到字段也会向此组合控件发送 Out，
            // 后续焦点离开字段时，取消由字段自己的处理器负责。
            if self.field.is_some()
                || self.event_once_menu.is_visible()
                || self.organization_menu.is_visible()
                || self.node_search.visible()
            {
                return;
            }
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            self.cancel_organization_point();
            self.cancel_pointer_intents(false);
            self.gesture = None;
            self.drag = None;
            self.cancel_field();
            ctx.release_pointer();
            ctx.request_paint();
            return;
        }
        let document = self.state.borrow().document.clone();
        let Some(document) = document else {
            return;
        };
        if editor_input::is_key_event(event) {
            if matches!(self.kind, Kind::Canvas)
                && self.state.borrow().organization_layout.is_some()
                && key_action(&self.state.borrow(), event, BlueprintKeyAction::Confirm)
            {
                let mut state = self.state.borrow_mut();
                if state.operation_reason("blueprint.organize").is_none() {
                    state.confirm_layout_preview();
                }
                ctx.request_layout();
                ctx.stop_propagation();
                return;
            }
            if key_action(&self.state.borrow(), event, BlueprintKeyAction::Cancel) {
                ctx.set_cursor_icon(eui::CursorIcon::Default);
                self.cancel_pointer_intents(true);
                self.cancel_organization_point();
                self.cancel_organization_region(false);
                self.state.borrow_mut().cancel_layout_preview();
                self.gesture = None;
                self.drag = None;
                self.cancel_field();
                ctx.release_pointer();
                ctx.request_layout();
                ctx.stop_propagation();
                return;
            }
            if matches!(self.kind, Kind::Canvas | Kind::Hierarchy)
                && !self.state.borrow().input_actions.author_shortcuts_managed
                && key_action(&self.state.borrow(), event, BlueprintKeyAction::Delete)
            {
                let mut s = self.state.borrow_mut();
                if !s.read_only
                    && !s.busy
                    && s.pending_move.is_none()
                    && s.pending_field.is_none()
                    && s.pending_wire.is_none()
                    && let (Some(context), Some(_)) = (s.context, s.selected)
                {
                    let nodes = s.selected_nodes.clone();
                    s.edits.push(BlueprintEditAction {
                        context,
                        kind: if nodes.len() == 1 {
                            BlueprintEditKind::Delete { node: nodes[0] }
                        } else {
                            BlueprintEditKind::DeleteMany { nodes }
                        },
                    });
                }
                ctx.stop_propagation();
                return;
            }
            if matches!(self.kind, Kind::Hierarchy) {
                let mut s = self.state.borrow_mut();
                let count = document.nodes.len();
                if count == 0 {
                    return;
                }
                let current = document
                    .nodes
                    .iter()
                    .position(|n| Some(n.id) == s.selected)
                    .unwrap_or(0);
                let index = if key_action(&s, event, BlueprintKeyAction::NavigateUp) {
                    current.saturating_sub(1)
                } else if key_action(&s, event, BlueprintKeyAction::NavigateDown) {
                    (current + 1).min(count - 1)
                } else if key_action(&s, event, BlueprintKeyAction::NavigateHome) {
                    0
                } else if key_action(&s, event, BlueprintKeyAction::NavigateEnd) {
                    count - 1
                } else {
                    return;
                };
                if s.selected != Some(document.nodes[index].id)
                    || s.selected_nodes.as_slice() != [document.nodes[index].id]
                {
                    s.cancel_unsubmitted_move();
                }
                s.selected = Some(document.nodes[index].id);
                s.selected_nodes = vec![document.nodes[index].id];
                s.selection_actions.clear();
                let selected = s.selected;
                s.actions.push(selected);
                s.epoch = s.epoch.wrapping_add(1);
                self.scroll = (index as f32 * 28. - (self.bounds.height() - 72.).max(0.)).max(0.);
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
        }
        if let Some(wheel) = editor_input::wheel(event) {
            self.cancel_organization_point();
            self.organization_menu.set_visible(false);
            {
                let mut state = self.state.borrow_mut();
                state.organization_menu = None;
                state.context_flow_pin = None;
            }
            self.close_event_once_menu();
            if matches!(self.kind, Kind::Canvas) && self.state.borrow().suppress_wheel {
                ctx.stop_propagation();
                return;
            }
            if matches!(self.kind, Kind::Canvas) {
                self.gesture = None;
                self.drag = None;
                ctx.release_pointer();
                self.zoom_at(wheel.position, wheel.delta.y, &document);
            } else {
                self.scroll = (self.scroll - wheel.delta.y).clamp(
                    0.,
                    (document.nodes.len() as f32 * 28. - self.bounds.height() + 110.).max(0.),
                );
            }
            self.dirty = true;
            ctx.request_layout();
            ctx.stop_propagation();
            return;
        }
        let Some(pointer) = editor_input::pointer(event) else {
            return;
        };
        if matches!(self.kind, Kind::Canvas)
            && !self.state.borrow().graph_trial
            && self
                .organization_region_draft
                .as_ref()
                .is_none_or(|draft| draft.submitted)
            && let Some(position) = editor_input::context_request_position(&pointer)
        {
            let (origin, scale) = self.transform(&document);
            let node = document
                .nodes
                .iter()
                .rev()
                .find(|node| {
                    crate::organization_view::node_visible(
                        &document,
                        self.state.borrow().group_scope,
                        node.id,
                    ) && contains(self.node_rect(node, origin, scale), position)
                })
                .filter(|node| {
                    self.state.borrow().debug.context.is_some()
                        || matches!(
                            node.template,
                            blueprint_editor::NodeTemplate::BeginPlay
                                | blueprint_editor::NodeTemplate::InputEvent
                        )
                        || (node.template == blueprint_editor::NodeTemplate::GetBinding
                            && self.state.borrow().widget_reference_context
                                == self.state.borrow().context
                            && self
                                .state
                                .borrow()
                                .widget_reference_capabilities
                                .contains_key(&node.id))
                })
                .map(|node| node.id);
            if let Some(node) = node {
                let flow_pin = self
                    .hit_pin(&document, position, origin, scale)
                    .and_then(|(node_id, pin_index)| {
                        let target = document.node(node_id)?;
                        BlueprintPaint::removable_flow_output_pin(target, pin_index)
                            .map(|(key, label)| (node_id, key, label))
                    });
                self.state.borrow_mut().context_flow_pin = flow_pin;
                if self.open_event_once_menu(node, position) {
                    ctx.request_layout();
                    ctx.request_focus_for(self.event_once_menu.id());
                    ctx.stop_propagation();
                    return;
                }
                self.state.borrow_mut().context_flow_pin = None;
            }
            if self.blank_canvas_point(&document, position)
                && !self.state.borrow().can_open_node_search()
            {
                self.blocked_search_secondary = Some(position);
                self.organization_secondary_start = None;
            } else {
                self.blocked_search_secondary = None;
                self.organization_secondary_start = self
                    .state
                    .borrow()
                    .context
                    .map(|context| (position, context));
            }
        }
        if matches!(self.kind, Kind::Canvas) {
            if let Some(start) = self.blocked_search_secondary {
                if matches!(
                    pointer.phase,
                    editor_input::PointerPhase::Cancel | editor_input::PointerPhase::Leave
                ) || pointer.position.distance(start) > 4.
                {
                    self.blocked_search_secondary = None;
                } else if pointer.phase == editor_input::PointerPhase::End
                    && pointer.button == eui::PointerButton::Secondary
                {
                    self.blocked_search_secondary = None;
                    self.drag = None;
                    ctx.release_pointer();
                    self.state.borrow_mut().deny_operation(NODE_CREATE);
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }
            }
            if self.handle_organization_region(ctx, &pointer, &document) {
                return;
            }
            if self.handle_organization_point(ctx, &pointer, &document) {
                return;
            }
            if self.organization_context_release(ctx, &pointer, &document) {
                return;
            }
            if self.handle_pointer_intents(ctx, &pointer) {
                return;
            }
            match pointer.phase {
                editor_input::PointerPhase::Cancel | editor_input::PointerPhase::Leave => {
                    ctx.set_cursor_icon(eui::CursorIcon::Default);
                    self.gesture = None;
                    self.drag = None;
                    self.clear_hover();
                    self.dirty = true;
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }
                editor_input::PointerPhase::Update => {
                    if let Some(previous) = self.drag {
                        self.drag = Some(pointer.position);
                        self.pan += pointer.position - previous;
                        self.clear_hover();
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                        return;
                    }
                    self.drag = None;
                    if matches!(self.gesture, Some(Gesture::Node { .. })) {
                        ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
                    }
                    if let Some(gesture) = &mut self.gesture {
                        match gesture {
                            Gesture::Node {
                                start,
                                position,
                                pointer: down,
                                scale,
                                dragging,
                                value_click,
                                ..
                            } => {
                                *dragging |= (pointer.position - *down).length_squared() >= 16.;
                                if *dragging {
                                    // 移动优先于点击/编辑，即使指针回到原处。
                                    *value_click = None;
                                    self.last_value_click = None;
                                    *position = *start + (pointer.position - *down) / *scale;
                                }
                            }
                            Gesture::Wire { pointer: end, .. } => *end = pointer.position,
                            Gesture::Disconnect { .. } | Gesture::DisconnectWire { .. } => {}
                        }
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    } else if self.field.is_none() {
                        let (origin, scale) = self.transform(&document);
                        if self.gesture.is_none() {
                            self.update_organization_cursor(
                                ctx,
                                &document,
                                pointer.position,
                                origin,
                                scale,
                            );
                        }
                        if self.update_hover(&document, pointer.position, origin, scale) {
                            ctx.request_paint();
                        }
                    }
                    return;
                }
                editor_input::PointerPhase::End => {
                    if self.drag.take().is_some() {
                        ctx.release_pointer();
                        ctx.stop_propagation();
                        return;
                    }
                    if let Some(gesture) = self.gesture.take() {
                        ctx.set_cursor_icon(eui::CursorIcon::Default);
                        self.gesture_geometry = None;
                        let context = gesture.context();
                        if self.editable(context) {
                            let kind = match gesture {
                                Gesture::Node {
                                    node,
                                    start,
                                    others,
                                    pointer: down,
                                    scale,
                                    dragging,
                                    value_click,
                                    ..
                                } => {
                                    let delta = pointer.position - down;
                                    let position = start + delta / scale;
                                    if dragging || delta.length_squared() >= 16. {
                                        self.last_value_click = None;
                                        (position != start
                                            && position.x.is_finite()
                                            && position.y.is_finite())
                                        .then(|| {
                                            node_move_kind(
                                                node,
                                                position,
                                                others
                                                    .into_iter()
                                                    .map(|(id, p)| (id, p + delta / scale))
                                                    .collect(),
                                            )
                                        })
                                    } else {
                                        if let Some(click) = value_click {
                                            if click.double_click {
                                                if let Some(target) = document.node(node) {
                                                    if target.template
                                                        == blueprint_editor::NodeTemplate::Timeline
                                                    {
                                                        let mut s = self.state.borrow_mut();
                                                        s.timeline_edit_requests.push(
                                                            TimelineEditRequest { context, node },
                                                        );
                                                        s.epoch = s.epoch.wrapping_add(1);
                                                    } else if let Some(spec) =
                                                        BlueprintPaint::inline_value_field(target)
                                                    {
                                                        self.begin_field_at(
                                                            FieldLease {
                                                                context,
                                                                node,
                                                                field: spec.field,
                                                            },
                                                            spec.value,
                                                            click.anchor,
                                                            ctx,
                                                        );
                                                    }
                                                }
                                            } else {
                                                self.last_value_click =
                                                    Some((node, Instant::now(), down));
                                            }
                                        }
                                        None
                                    }
                                }
                                Gesture::Wire {
                                    node,
                                    pin,
                                    origin,
                                    scale,
                                    ..
                                } => self
                                    .wire_candidate(
                                        &document,
                                        node,
                                        pin,
                                        pointer.position,
                                        origin,
                                        scale,
                                    )
                                    .and_then(|candidate| {
                                        if !candidate.compatible {
                                            self.state.borrow_mut().ui_feedback.push(
                                                "无法连接：请选择方向相反且类型兼容的引脚".into(),
                                            );
                                            return None;
                                        }
                                        let other = candidate.node;
                                        let other_pin = candidate.pin;
                                        let first = document.node(node)?;
                                        let second = document.node(other)?;
                                        let a = first.pin(pin)?;
                                        let b = second.pin(other_pin)?;
                                        if node == other || a.direction == b.direction {
                                            return None;
                                        }
                                        let (from, fp, to, tp) =
                                            if a.direction == PinDirection::Output {
                                                (first, pin, second, other_pin)
                                            } else {
                                                (second, other_pin, first, pin)
                                            };
                                        if !wire_feedback::pin_types_compatible(
                                            self.state
                                                .borrow()
                                                .inspector_metadata
                                                .as_ref()
                                                .map(|metadata| metadata.definition.as_ref()),
                                            to.pin(tp)?.data_type,
                                            from.pin(fp)?.data_type,
                                        ) {
                                            return None;
                                        }
                                        let data_type = from.pin(fp)?.data_type;
                                        if document.connections.contains(&BlueprintConnection {
                                            from_node: from.id,
                                            from_pin: fp,
                                            to_node: to.id,
                                            to_pin: tp,
                                            data_type,
                                        }) {
                                            return None;
                                        }
                                        let from_pin = from.pin_id(fp)?;
                                        let to_pin = to.pin_id(tp)?;
                                        self.released_fusion = Some(ReleasedFusion {
                                            context,
                                            node: other,
                                            pin: second.pin_id(other_pin)?,
                                            pointer: pointer.position,
                                            endpoint: candidate.position,
                                            origin,
                                            scale,
                                            bounds: self.bounds,
                                            elapsed: 0.,
                                            data_type,
                                            edge: (from.id, from_pin, to.id, to_pin),
                                            fixed: self.pin_position(first, pin, origin, scale),
                                            output_drag: a.direction == PinDirection::Output,
                                        });
                                        Some(BlueprintEditKind::Connect {
                                            from_node: from.id,
                                            from_pin,
                                            to_node: to.id,
                                            to_pin,
                                        })
                                    }),
                                Gesture::DisconnectWire { node, pin, .. } => {
                                    let (origin, scale) = self.transform(&document);
                                    (self.hit_wire(&document, pointer.position, origin, scale)
                                        == Some((node, pin)))
                                    .then(|| {
                                        document
                                            .node(node)?
                                            .pin_id(pin)
                                            .map(|pin| BlueprintEditKind::Disconnect { node, pin })
                                    })
                                    .flatten()
                                }
                                Gesture::Disconnect { node, pin, .. } => {
                                    let (origin, scale) = self.transform(&document);
                                    (self.hit_pin(&document, pointer.position, origin, scale)
                                        == Some((node, pin)))
                                    .then(|| {
                                        document
                                            .node(node)?
                                            .pin_id(pin)
                                            .map(|pin| BlueprintEditKind::Disconnect { node, pin })
                                    })
                                    .flatten()
                                }
                            };
                            if let Some(kind) = kind {
                                let mut s = self.state.borrow_mut();
                                if s.deny_operation(
                                    crate::blueprint_availability::operation_for_edit(&kind),
                                ) {
                                    ctx.release_pointer();
                                    ctx.request_paint();
                                    ctx.stop_propagation();
                                    return;
                                }
                                if let Some(pending) = PendingMove::from_kind(context, &kind) {
                                    // 没有 Update 时，End 也可以携带全部位移。
                                    self.last_value_click = None;
                                    s.pending_move = Some(pending);
                                }
                                s.stage_wire(context, &kind);
                                s.edits.push(BlueprintEditAction { context, kind });
                            }
                        }
                        self.dirty = true;
                        ctx.release_pointer();
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    if self.gesture.is_none() && self.field.is_none() {
                        let (origin, scale) = self.transform(&document);
                        self.update_hover(&document, pointer.position, origin, scale);
                    }
                    return;
                }
                _ => {}
            }
        }
        if pointer.phase != editor_input::PointerPhase::Begin {
            return;
        }
        if self.organization_pointer_begin(ctx, &pointer, &document) {
            return;
        }
        self.released_fusion = None;
        self.pan_inertia.cancel();
        if matches!(self.kind, Kind::Canvas)
            && self
                .state
                .borrow()
                .operation_reason("blueprint.pin_disconnect")
                .is_none()
            && editor_input::disconnect_requested(
                self.state.borrow().input_actions.disconnect,
                self.state.borrow().input_actions.disconnect_modifiers,
                &pointer,
                self.state.borrow().input_actions.author_shortcuts_managed,
            )
        {
            let (origin, scale) = self.transform(&document);
            let context = self.state.borrow().context.filter(|c| self.editable(*c));
            if let Some(context) = context
                && let Some(geometry) = self.capture_gesture_geometry(context)
            {
                self.gesture = self
                    .hit_pin(&document, pointer.position, origin, scale)
                    .map(|(node, pin)| Gesture::Disconnect { context, node, pin })
                    .or_else(|| {
                        self.hit_wire(&document, pointer.position, origin, scale)
                            .map(|(node, pin)| Gesture::DisconnectWire { context, node, pin })
                    });
                if self.gesture.is_some() {
                    self.clear_hover();
                    self.gesture_geometry = Some(geometry);
                    let s = self.state.borrow();
                    self.gesture_selection = Some((s.selected, s.selected_nodes.clone()));
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.capture_pointer();
                    ctx.request_focus();
                    ctx.stop_propagation();
                    return;
                }
            }
        }
        if matches!(self.kind, Kind::Canvas) && pointer.button != eui::PointerButton::Primary {
            self.drag = Some(pointer.position);
            self.gesture = None;
            ctx.capture_pointer();
            ctx.request_focus();
            ctx.stop_propagation();
            return;
        }
        if pointer.button != eui::PointerButton::Primary {
            return;
        }
        let selection_intent = editor_input::selection_intent(&pointer);
        if matches!(self.kind, Kind::Canvas) {
            let (origin, scale) = self.transform(&document);
            let on_node = document
                .nodes
                .iter()
                .any(|node| contains(self.node_rect(node, origin, scale), pointer.position));
            if !on_node
                && self
                    .hit_pin(&document, pointer.position, origin, scale)
                    .is_none()
                && self
                    .hit_wire(&document, pointer.position, origin, scale)
                    .is_none()
            {
                self.begin_marquee(ctx, pointer.position, selection_intent, origin, scale);
                return;
            }
        }
        if matches!(self.kind, Kind::Canvas)
            && selection_intent != editor_input::SelectionIntent::Replace
        {
            let (origin, scale) = self.transform(&document);
            let target = document
                .nodes
                .iter()
                .rev()
                .find(|node| contains(self.node_rect(node, origin, scale), pointer.position))
                .map(|node| node.id);
            self.state
                .borrow_mut()
                .select_target(target, selection_intent);
            self.gesture = None;
            self.drag = None;
            ctx.request_focus();
            ctx.request_paint();
            ctx.stop_propagation();
            return;
        }
        if matches!(self.kind, Kind::Canvas) {
            let (origin, scale) = self.transform(&document);
            let scope = self.state.borrow().group_scope;
            if let Some(node) = document
                .nodes
                .iter()
                .rev()
                .find(|node| {
                    crate::organization_view::node_visible(&document, scope, node.id)
                        && contains(self.node_rect(node, origin, scale), pointer.position)
                })
                .filter(|node| {
                    BlueprintPaint::flow_add_pin_rect(node, self.node_position(node), origin, scale)
                        .is_some_and(|rect| contains(rect, pointer.position))
                })
            {
                let node_id = node.id;
                let context = self.state.borrow().context.filter(|c| self.editable(*c));
                if let Some(context) = context
                    && let Ok(kind) = parse_field(node, Field::FlowAdd, "activate")
                {
                    let mut state = self.state.borrow_mut();
                    state.select_target(Some(node_id), editor_input::SelectionIntent::Replace);
                    if !state.deny_operation(operation_for_edit(&kind)) {
                        state.edits.push(BlueprintEditAction { context, kind });
                        state.epoch = state.epoch.wrapping_add(1);
                    }
                } else {
                    self.state
                        .borrow_mut()
                        .select_target(Some(node_id), editor_input::SelectionIntent::Replace);
                }
                self.gesture = None;
                self.drag = None;
                self.dirty = true;
                ctx.request_focus();
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
        }
        let mut value_target = None;
        let mut value_click = None;
        let previous_value_click = self.last_value_click.take();
        if matches!(self.kind, Kind::Canvas) {
            let (origin, scale) = self.transform(&document);
            if let Some((node, value_rect)) = document
                .nodes
                .iter()
                .rev()
                .find(|node| contains(self.node_rect(node, origin, scale), pointer.position))
                .and_then(|node| {
                    if node.template == blueprint_editor::NodeTemplate::Timeline
                        && self.hit_pin(&document, pointer.position, origin, scale).is_none()
                    {
                        return Some((node.id, self.node_rect(node, origin, scale)));
                    }
                    BlueprintPaint::value_rect(node, self.node_position(node), origin, scale)
                        .filter(|rect| contains(*rect, pointer.position))
                        .map(|rect| (node.id, rect))
                })
            {
                value_target = Some(node);
                value_click = Some(NodeValueClick {
                    anchor: value_rect,
                    double_click: self.state.borrow().selected == Some(node)
                        && previous_value_click.is_some_and(|(last, at, point)| {
                            last == node
                                && Instant::now().duration_since(at).as_millis() <= 450
                                && point.distance(pointer.position) <= 8.
                        }),
                });
                // 选择后不能立即返回：共享节点路径须立刻捕获本次按下；只有未拖动的双次释放才激活输入。
            }
            if value_target.is_none()
                && self
                    .hit_pin(&document, pointer.position, origin, scale)
                    .is_none()
                && let Some((node, pin_index)) =
                    self.hit_wire(&document, pointer.position, origin, scale)
                && let Some(pin) = document.node(node).and_then(|node| node.pin_id(pin_index))
            {
                let mut state = self.state.borrow_mut();
                state.selected_wire = Some((node, pin));
                state.selected = None;
                state.selected_nodes.clear();
                state.actions.clear();
                state.actions.push(None);
                state.selection_actions.clear();
                state.epoch = state.epoch.wrapping_add(1);
                drop(state);
                self.dirty = true;
                ctx.request_focus();
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
        }
        let selected = match self.kind {
            Kind::Canvas => {
                let (origin, scale) = self.transform(&document);
                // 值区域按下属于节点按下，即使缩放后 Pin 命中半径与其重叠；不能把值拖动变成连线手势。
                let hit_pin = value_target
                    .is_none()
                    .then(|| self.hit_pin(&document, pointer.position, origin, scale))
                    .flatten();
                let selected = value_target
                    .or_else(|| hit_pin.map(|(node, _)| node))
                    .or_else(|| {
                        document
                            .nodes
                            .iter()
                            .rev()
                            .find(|node| {
                                contains(self.node_rect(node, origin, scale), pointer.position)
                            })
                            .map(|node| node.id)
                    });
                let context = {
                    let s = self.state.borrow();
                    s.context.filter(|_| {
                        !s.read_only
                            && !s.busy
                            && s.pending_move.is_none()
                            && s.pending_field.is_none()
                            && s.pending_wire.is_none()
                    })
                };
                if let Some(context) = context
                    && self.queued_drags.is_empty()
                    && let Some(geometry) = self.capture_gesture_geometry(context)
                {
                    self.gesture_geometry = Some(geometry);
                    if let Some((node, pin)) = hit_pin.filter(|_| {
                        self.state
                            .borrow()
                            .operation_reason("blueprint.pin_connect")
                            .is_none()
                    }) {
                        self.gesture = Some(Gesture::Wire {
                            context,
                            node,
                            pin,
                            pointer: pointer.position,
                            origin,
                            scale,
                        });
                    } else if let Some(node) =
                        selected.and_then(|id| document.node(id)).filter(|_| {
                            self.state
                                .borrow()
                                .operation_reason("blueprint.nodes_move")
                                .is_none()
                        })
                    {
                        self.gesture = Some(Gesture::Node {
                            context,
                            node: node.id,
                            start: node.position,
                            position: node.position,
                            others: self
                                .drag_others(node.id, &document)
                                .into_iter()
                                .map(|(id, n)| (id, n.position))
                                .collect(),
                            pointer: pointer.position,
                            origin,
                            scale,
                            dragging: false,
                            value_click,
                        });
                    }
                }
                if self.gesture.is_none()
                    && hit_pin.is_none()
                    && let Some(node) = selected.and_then(|id| document.node(id))
                {
                    self.begin_deferred_drag(node, pointer.position, origin, scale);
                }
                if self.gesture.is_some()
                    || self.deferred_drag.as_ref().is_some_and(|d| !d.released)
                {
                    self.clear_hover();
                    ctx.capture_pointer();
                    log::debug!(target: "cell_editor::blueprint_drag", "begin captured gesture: node={:?} context={:?}", selected, context);
                } else if selected.is_some() {
                    let state = self.state.borrow();
                    log::debug!(target: "cell_editor::blueprint_drag",
                        "press not armed: node={:?} busy={} readonly={} pending_move={} pending_field={} pending_wire={} command_context={:?} author_context={:?} painted_camera={:?}",
                        selected, state.busy, state.read_only, state.pending_move.is_some(),
                        state.pending_field.is_some(), state.pending_wire.is_some(), state.context,
                        state.author_context, state.painted_canvas);
                }
                selected
            }
            Kind::Hierarchy => {
                let y = pointer.position.y - self.bounds.min.y - 39. + self.scroll;
                if y < 0. {
                    return;
                }
                document.nodes.get((y / 28.) as usize).map(|n| n.id)
            }
        };
        {
            let mut s = self.state.borrow_mut();
            if matches!(self.kind, Kind::Canvas)
                && selected
                    .is_some_and(|id| s.selected_nodes.len() > 1 && s.selected_nodes.contains(&id))
            {
                s.actions.clear();
                s.selection_actions.clear();
                s.select_target(selected, editor_input::SelectionIntent::Add);
            } else {
                s.select_target(selected, editor_input::SelectionIntent::Replace);
            }
        }
        if self.gesture.is_some() {
            let s = self.state.borrow();
            self.gesture_selection = Some((s.selected, s.selected_nodes.clone()));
        }
        if matches!(self.gesture, Some(Gesture::Node { .. }))
            || self.deferred_drag.as_ref().is_some_and(|d| !d.released)
        {
            ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
        }
        ctx.request_focus();
        ctx.request_paint();
        ctx.stop_propagation();
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: eui::FocusPolicy::Strong,
            escape_cancels_pointer_capture: self.marquee.is_some()
                || matches!(
                    self.gesture,
                    Some(Gesture::Node { .. } | Gesture::Wire { .. })
                )
                || self
                    .deferred_drag
                    .as_ref()
                    .is_some_and(|drag| !drag.released),
            layout_support: eui::layout::LayoutSupport::Slot,
            needs_frame: {
                self.node_search.visible()
                    || self.released_fusion.is_some()
                    || self.pin_hover.needs_frame()
                    || (matches!(self.kind, Kind::Canvas)
                        && self
                            .state
                            .borrow()
                            .requested_zoom
                            .is_some_and(|request| request.geometry.widget == self.id))
            },
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}
