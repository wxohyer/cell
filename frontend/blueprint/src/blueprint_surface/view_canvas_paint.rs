//! 蓝图画布 `View` 的连线、节点、拖拽缓存、图标与视口坐标变换绘制实现。

use super::*;

impl View {
    pub(super) fn transient_nodes(&self, state: &State) -> BTreeSet<NodeId> {
        let mut ids = BTreeSet::new();
        for drag in self.interaction.deferred_drag.iter().chain(self.interaction.queued_drags.iter()) {
            ids.insert(drag.expected.id);
            ids.extend(drag.others.keys().copied());
        }
        if let Some(Gesture::Node {
            context,
            node,
            others,
            ..
        }) = self.interaction.gesture.as_ref()
            && self.editable(*context)
            && self.gesture_at_presented_bounds()
        {
            ids.insert(*node);
            ids.extend(others.keys().copied());
        }
        if let Some(pending) = &state.pending.pending_move {
            ids.insert(pending.node);
            ids.extend(pending.others.keys().copied());
        }
        if let Some(field) = self.inline_editor.field
            && field.field == Field::MathExpression
        {
            ids.insert(field.node);
        }
        if let Some(pending) = state.pending.pending_field.as_ref().filter(|p| {
            matches!(
                p.lease.field,
                Field::Width | Field::Height | Field::MathExpression
            ) || matches!(p.lease.field, Field::Title | Field::Enabled)
                && state
                    .author
                    .document
                    .as_ref()
                    .and_then(|doc| doc.node(p.lease.node))
                    .is_some_and(|node| {
                        node.template == blueprint_editor::NodeTemplate::MathExpression
                    })
        }) {
            ids.insert(pending.lease.node);
        }
        if let Some(preview) = state
            .inspector
            .inspector_number_preview
            .as_ref()
            .filter(|p| state.author.context == Some(p.context))
        {
            ids.insert(preview.node);
        }
        ids
    }

    pub(super) fn wire_visible(&self, start: Vec2, end: Vec2) -> bool {
        let handle = (end.x - start.x).abs().max(90.) * 0.52;
        let min = Vec2::new(
            start.x.min(end.x).min(start.x + handle).min(end.x - handle),
            start.y.min(end.y),
        );
        let max = Vec2::new(
            start.x.max(end.x).max(start.x + handle).max(end.x - handle),
            start.y.max(end.y),
        );
        // 连线宽度和羽化边缘可能先于中心线进入视口。
        !(max.x + 3. < self.bounds.min.x
            || max.y + 3. < self.bounds.min.y
            || min.x - 3. > self.bounds.max.x
            || min.y - 3. > self.bounds.max.y)
    }

    pub(super) fn draw_connections(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        transform: (Vec2, f32),
        moving: Option<(&BTreeSet<NodeId>, bool)>,
        skip: Option<ReleasedFusion>,
        paint: WirePaint,
    ) {
        if paint == WirePaint::PinHover && !self.hover.pin_hover.is_visible() {
            return;
        }
        let (origin, scale) = transform;
        let nodes: std::collections::BTreeMap<_, _> =
            document.nodes.iter().map(|n| (n.id, n)).collect();
        let group_positions = self.organization_group_positions(document);
        let group_sizes = self.organization_group_size_preview();
        let state = self.state.borrow();
        for connection in presented_edges(document, self.wire_preview(document)) {
            if skip.is_some_and(|effect| effect.matches_edge(document, &connection)) {
                continue;
            }
            if moving.is_some_and(|(nodes, include)| {
                (nodes.contains(&connection.from_node) || nodes.contains(&connection.to_node))
                    != include
            }) {
                continue;
            }
            let (Some(from), Some(to)) = (
                nodes.get(&connection.from_node).copied(),
                nodes.get(&connection.to_node).copied(),
            ) else {
                continue;
            };
            let hover = if paint == WirePaint::PinHover {
                self.hover.pin_hover
                    .strength(from, connection.from_pin)
                    .max(self.hover.pin_hover.strength(to, connection.to_pin))
            } else {
                0.
            };
            if paint == WirePaint::PinHover && hover == 0. {
                continue;
            }
            let start = self.pin_position(from, connection.from_pin, origin, scale);
            let end = self.pin_position(to, connection.to_pin, origin, scale);
            let Some((start, end)) = crate::organization_view::wire_endpoints_with_geometry(
                document,
                self.state.borrow().org.group_scope,
                &connection,
                (start, end),
                (origin, scale),
                &group_positions,
                &group_sizes,
            ) else {
                continue;
            };
            let route = self.presented_wire_route(document, &connection, state.pending_route());
            if route.is_some() || self.wire_visible(start, end) {
                let route_origin = self.route_origin(&connection, origin, scale);
                match paint {
                    WirePaint::Base => BlueprintPaint::draw_themed_routed_wire(
                        self.colors(),
                        renderer,
                        start,
                        end,
                        connection.data_type,
                        route,
                        (route_origin, scale),
                        crate::blueprint_paint::WireEmphasis::Normal,
                    ),
                    WirePaint::PinHover => BlueprintPaint::draw_pin_wire_highlight(
                        self.colors(),
                        renderer,
                        (start, end),
                        connection.data_type,
                        route,
                        (route_origin, scale),
                        hover,
                    ),
                }
                if let Some(target) = to.pin(connection.to_pin) {
                    BlueprintPaint::draw_conversion_mark(
                        self.colors(),
                        renderer,
                        end,
                        connection.data_type,
                        target.data_type,
                        scale,
                    );
                }
            }
        }
    }

    pub(super) fn draw_nodes(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        selected: &[NodeId],
        origin: Vec2,
        scale: f32,
        range: std::ops::Range<usize>,
    ) {
        self.draw_nodes_filtered(
            renderer, document, selected, origin, scale, range, None, None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_nodes_skipping_pins(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        selected: &[NodeId],
        origin: Vec2,
        scale: f32,
        range: std::ops::Range<usize>,
        skip_pins: Option<&BTreeSet<(NodeId, usize)>>,
    ) {
        self.draw_nodes_filtered(
            renderer, document, selected, origin, scale, range, None, skip_pins,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_nodes_filtered(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        selected: &[NodeId],
        origin: Vec2,
        scale: f32,
        range: std::ops::Range<usize>,
        skip_nodes: Option<&BTreeSet<NodeId>>,
        skip_pins: Option<&BTreeSet<(NodeId, usize)>>,
    ) {
        // 此动态阶段只计算一次连接关联，不按节点重复计算。
        let connected: BTreeSet<_> = presented_edges(document, self.wire_preview(document))
            .flat_map(|e| [(e.from_node, e.from_pin), (e.to_node, e.to_pin)])
            .collect();
        let hidden = self.state.borrow().pin_effects.dissolve.preview();
        let front = self.render_caches.pan_cache.borrow().front_print;
        for (_, node) in crate::blueprint_pan_cache::stacked_nodes(&document.nodes[range], front) {
            if hidden == Some(node.id)
                || skip_nodes.is_some_and(|skip| skip.contains(&node.id))
            {
                continue;
            }
            if !crate::organization_view::node_visible(
                document,
                self.state.borrow().org.group_scope,
                node.id,
            ) {
                continue;
            }
            if !BlueprintPaint::node_paint_visible(
                self.node_rect(node, origin, scale),
                self.bounds,
                scale,
            ) {
                continue;
            }
            let position = self.node_position(node);
            let state = self.state.borrow();
            let pending = state
                .pending.pending_field
                .as_ref()
                .filter(|p| p.lease.node == node.id);
            let preview = state
                .inspector
                .inspector_number_preview
                .as_ref()
                .filter(|p| p.node == node.id && state.author.context == Some(p.context));
            let painted = self.previewed_node(node, &state);
            let drawn = painted.as_ref().unwrap_or(node);
            BlueprintPaint::draw_node_with_pin_state_layers(
                self.colors(),
                renderer,
                &connected,
                self.bounds,
                drawn,
                selected.contains(&node.id),
                position,
                (origin, scale),
                crate::blueprint_paint::NodeHeader {
                    icon: state.input_event_icon(node.id),
                    title: state.variable_access_title(drawn),
                },
                skip_pins,
                Some(&self.render_caches.formulas),
                |renderer, rect| {
                    // Static parts of the drag cache never bake an animated rim.
                    if skip_nodes.is_none() {
                        self.vfx.paint_node_grab_decoration(renderer, drawn, rect, scale);
                    }
                },
            );
            if skip_nodes.is_none()
                && self.hover.hovered_node == Some(node.id)
                && !selected.contains(&node.id)
            {
                self.draw_hover_outline(
                    renderer,
                    drawn,
                    self.node_rect(node, origin, scale),
                    scale,
                );
            }
            if let Some(preview) = preview.filter(|p| p.field == Field::Value) {
                BlueprintPaint::draw_value_label(
                    self.colors(),
                    renderer,
                    drawn,
                    position,
                    origin,
                    scale,
                    &preview.text,
                    |pin| connected.contains(&(node.id, pin)),
                    Some(&self.render_caches.formulas),
                );
            } else if let Some(pending) =
                pending.filter(|p| matches!(p.lease.field, Field::Value | Field::PrintText))
            {
                BlueprintPaint::draw_value_label(
                    self.colors(),
                    renderer,
                    drawn,
                    position,
                    origin,
                    scale,
                    &pending.value,
                    |pin| connected.contains(&(node.id, pin)),
                    Some(&self.render_caches.formulas),
                );
            }
        }
    }

    pub(super) fn draw_cached_node_move(
        &self,
        renderer: &mut Renderer,
        document: &Arc<BlueprintEditor>,
        state: &State,
        origin: Vec2,
        scale: f32,
        moving: &BTreeSet<NodeId>,
    ) {
        let moving_indices: Vec<usize> = document
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(idx, node)| moving.contains(&node.id).then_some(idx))
            .collect();
        let Some(&first_moving_index) = moving_indices.first() else {
            return;
        };
        let key = CanvasPaintCacheKey {
            document: Arc::as_ptr(document) as usize,
            epoch: state.epoch,
            bounds: self.bounds,
            origin,
            scale,
            selected: state.selection.selected,
            moving: moving.iter().copied().collect(),
        };
        let mut cache = self.render_caches.canvas_cache.borrow_mut();
        let reusable = cache.key.as_ref() == Some(&key)
            && renderer.mesh_is_reusable(&cache.static_wires)
            && renderer.mesh_is_reusable(&cache.nodes_before_moving)
            && renderer.mesh_is_reusable(&cache.nodes_after_moving);
        if !reusable {
            let capture = renderer.begin_capture();
            self.draw_connections(
                renderer,
                document,
                (origin, scale),
                Some((moving, false)),
                None,
                WirePaint::Base,
            );
            cache.static_wires = renderer.end_capture(capture);

            let capture = renderer.begin_capture();
            self.draw_nodes_filtered(
                renderer,
                document,
                &state.selection.selected_nodes,
                origin,
                scale,
                0..first_moving_index,
                Some(moving),
                None,
            );
            cache.nodes_before_moving = renderer.end_capture(capture);

            let capture = renderer.begin_capture();
            self.draw_nodes_filtered(
                renderer,
                document,
                &state.selection.selected_nodes,
                origin,
                scale,
                (first_moving_index + 1)..document.nodes.len(),
                Some(moving),
                None,
            );
            cache.nodes_after_moving = renderer.end_capture(capture);
            cache.key = Some(key);
            #[cfg(test)]
            {
                cache.rebuilds = cache.rebuilds.saturating_add(1);
            }
        } else {
            #[cfg(test)]
            {
                cache.hits = cache.hits.saturating_add(1);
            }
        }
        renderer
            .draw_mesh(&cache.static_wires)
            .expect("validated static Blueprint wire mesh");
        self.draw_connections(
            renderer,
            document,
            (origin, scale),
            Some((moving, true)),
            None,
            WirePaint::Base,
        );
        self.draw_connections(
            renderer,
            document,
            (origin, scale),
            None,
            None,
            WirePaint::PinHover,
        );
        renderer
            .draw_mesh(&cache.nodes_before_moving)
            .expect("validated static Blueprint node mesh");
        let connected: BTreeSet<_> = presented_edges(document, self.wire_preview(document))
            .flat_map(|e| [(e.from_node, e.from_pin), (e.to_node, e.to_pin)])
            .collect();
        for moving_index in moving_indices {
            let node = &document.nodes[moving_index];
            let position = self.node_position(node);
            let painted = self.previewed_node(node, state);
            let drawn = painted.as_ref().unwrap_or(node);
            if self.vfx.has_node_grab() {
                let rect = self.node_rect(node, origin, scale);
                self.vfx.paint_node_grab_underlay(renderer, drawn, rect, scale);
            }
            BlueprintPaint::draw_node_with_pin_state_layers(
                self.colors(),
                renderer,
                &connected,
                self.bounds,
                drawn,
                state.selection.selected_nodes.contains(&node.id),
                position,
                (origin, scale),
                crate::blueprint_paint::NodeHeader {
                    icon: state.input_event_icon(node.id),
                    title: state.variable_access_title(drawn),
                },
                None,
                Some(&self.render_caches.formulas),
                |renderer, rect| {
                    self.vfx.paint_node_grab_decoration(renderer, drawn, rect, scale);
                },
            );
            if let Some(preview) = state
                .inspector
                .inspector_number_preview
                .as_ref()
                .filter(|p| {
                    p.node == node.id
                        && state.author.context == Some(p.context)
                        && p.field == Field::Value
                })
            {
                BlueprintPaint::draw_value_label(
                    self.colors(),
                    renderer,
                    drawn,
                    position,
                    origin,
                    scale,
                    &preview.text,
                    |pin| connected.contains(&(node.id, pin)),
                    Some(&self.render_caches.formulas),
                );
            } else if let Some(pending) = state.pending.pending_field.as_ref().filter(|p| {
                p.lease.node == node.id && matches!(p.lease.field, Field::Value | Field::PrintText)
            }) {
                BlueprintPaint::draw_value_label(
                    self.colors(),
                    renderer,
                    drawn,
                    position,
                    origin,
                    scale,
                    &pending.value,
                    |pin| connected.contains(&(node.id, pin)),
                    Some(&self.render_caches.formulas),
                );
            }
        }
        renderer
            .draw_mesh(&cache.nodes_after_moving)
            .expect("validated static Blueprint node mesh");
    }

    pub(super) fn icons(&self, s: &State) -> Vec<(eui::IconRef, Rect, Color32)> {
        let mut icons = Vec::new();
        let p = self.bounds.min;
        if let Some(d) = &s.author.document {
            let (origin, scale) = self.transform(d);
            for (i, n) in d.nodes.iter().enumerate() {
                if matches!(self.kind, Kind::Canvas)
                    && !crate::organization_view::node_visible(d, s.org.group_scope, n.id)
                {
                    continue;
                }
                if matches!(self.kind, Kind::Canvas)
                    && BlueprintPaint::is_method_boundary(n.template)
                {
                    let rect = self.node_rect(n, origin, scale);
                    let (icon, icon_rect) = BlueprintPaint::boundary_icon(
                        rect,
                        n.template == blueprint_editor::NodeTemplate::Return,
                        scale,
                    );
                    icons.push((icon, icon_rect, self.colors().palette.text));
                    continue;
                }
                if matches!(self.kind, Kind::Canvas)
                    && n.template == blueprint_editor::NodeTemplate::MathExpression
                    && BlueprintPaint::headerless_formula(
                        self.previewed_node(n, s).as_ref().unwrap_or(n),
                    )
                {
                    continue;
                }
                let input_icon = s.input_event_icon(n.id);
                let icon = if matches!(self.kind, Kind::Canvas) {
                    let Some(icon) = input_icon
                        .cloned()
                        .or_else(|| crate::blueprint_paint::default_header_icon(n.template))
                    else {
                        continue;
                    };
                    icon
                } else {
                    input_icon.cloned().unwrap_or_else(|| node_icon(n.template))
                };
                let (min, size) = match self.kind {
                    Kind::Canvas => (
                        self.node_rect(n, origin, scale).min + Vec2::new(11., 7.) * scale,
                        16. * scale,
                    ),
                    Kind::Hierarchy => {
                        let y = 42. + i as f32 * 28. - self.camera.scroll;
                        if y < 39. || p.y + y > self.bounds.max.y {
                            continue;
                        }
                        (p + Vec2::new(14., y), 16.)
                    }
                };
                icons.push((
                    icon,
                    Rect::from_min_max(min, min + Vec2::new(size, size)),
                    if matches!(self.kind, Kind::Canvas) {
                        if n.enabled {
                            self.colors().palette.text
                        } else {
                            self.colors().palette.muted
                        }
                    } else {
                        self.colors().palette.muted
                    },
                ));
            }
        }
        icons
    }
    pub(super) fn content_bounds_document(&self, d: &BlueprintEditor) -> Option<Rect> {
        let group_scope = self.state.borrow().org.group_scope;
        let mut min = Vec2::new(f32::INFINITY, f32::INFINITY);
        let mut max = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for n in &d.nodes {
            if !crate::organization_view::node_visible(d, group_scope, n.id) {
                continue;
            }
            let rect = self.node_rect(n, Vec2::ZERO, 1.);
            min.x = min.x.min(rect.min.x);
            min.y = min.y.min(rect.min.y);
            max.x = max.x.max(rect.max.x);
            max.y = max.y.max(rect.max.y);
        }
        for group in d
            .presentation
            .groups
            .values()
            .filter(|g| g.parent == group_scope)
        {
            min.x = min.x.min(group.position[0]);
            min.y = min.y.min(group.position[1]);
            max.x = max.x.max(group.position[0] + group.size[0]);
            max.y = max.y.max(group.position[1] + group.size[1]);
        }
        for comment in d.presentation.comments.values().filter(|c| {
            c.members.is_empty()
                || c.members
                    .iter()
                    .any(|id| crate::organization_view::node_visible(d, group_scope, *id))
        }) {
            min.x = min.x.min(comment.position[0]);
            min.y = min.y.min(comment.position[1]);
            max.x = max.x.max(comment.position[0] + comment.size[0]);
            max.y = max.y.max(comment.position[1] + comment.size[1]);
        }
        if let Some(group) = group_scope.and_then(|id| d.presentation.groups.get(&id)) {
            for output in [false, true] {
                let rect =
                    crate::organization_view::interface_rect(d, group, output, Vec2::ZERO, 1.);
                min.x = min.x.min(rect.min.x);
                min.y = min.y.min(rect.min.y);
                max.x = max.x.max(rect.max.x);
                max.y = max.y.max(rect.max.y);
            }
        }
        min.x.is_finite().then(|| Rect::from_min_max(min, max))
    }

    pub(super) fn transform(&self, d: &BlueprintEditor) -> (Vec2, f32) {
        if let Some(
            Gesture::Node {
                context,
                origin,
                scale,
                ..
            }
            | Gesture::Wire {
                context,
                origin,
                scale,
                ..
            },
        ) = &self.interaction.gesture
            && self.editable(*context)
            && self.gesture_at_presented_bounds()
        {
            return (*origin, *scale);
        }
        let size = self.bounds.size();
        if let Some((origin, scale, fitted_size)) = self.camera.fitted.get()
            && size == fitted_size
        {
            return (
                self.bounds.min + origin * self.camera.zoom + self.camera.pan,
                scale * self.camera.zoom,
            );
        }
        let (origin, scale) = if d.nodes.is_empty() {
            (Vec2::ZERO, 1.)
        } else {
            let content = self
                .content_bounds_document(d)
                .unwrap_or_else(|| Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 110.)));
            let min = content.min;
            let max = content.max;
            // 在首节点上方预留图空间开始框选。
            let top = 32.;
            let scale = ((size.x - 64.) / (max.x - min.x).max(1.))
                .min((size.y - top - 40.).max(1.) / (max.y - min.y).max(1.))
                .clamp(0.05, 1.);
            (Vec2::new(32., top) - min * scale, scale)
        };
        (
            self.bounds.min + origin * self.camera.zoom + self.camera.pan,
            scale * self.camera.zoom,
        )
    }

    pub(super) fn canvas_pan_bounds(&self, d: &BlueprintEditor) -> Option<(Vec2, Vec2)> {
        if !matches!(self.kind, Kind::Canvas) {
            return None;
        }
        let content_doc = self.content_bounds_document(d)?;
        let (origin, scale) = self.transform(d);
        let base_rel = origin - self.bounds.min - self.camera.pan;
        let (lo, hi) = camera_motion::canvas_pan_bounds(self.bounds, content_doc, base_rel, scale)?;
        // 缩放锚点或选区聚焦可能已越过普通平移范围，首次拖动不能跳回。
        let Some(anchor) = self.camera.pan_anchor else {
            return Some((lo, hi));
        };
        Some((
            Vec2::new(lo.x.min(anchor.x), lo.y.min(anchor.y)),
            Vec2::new(hi.x.max(anchor.x), hi.y.max(anchor.y)),
        ))
    }

    pub(super) fn pan_overscroll(&self, d: &BlueprintEditor) -> Vec2 {
        if self.camera.pan_anchor.is_none() {
            return Vec2::ZERO;
        }
        camera_motion::pan_overscroll(self.camera.pan, self.canvas_pan_bounds(d))
    }

    pub(super) fn apply_rubber_band_pan(&mut self, delta: Vec2, d: &BlueprintEditor) -> Vec2 {
        if delta == Vec2::ZERO {
            return Vec2::ZERO;
        }
        let before = self.camera.pan;
        if !self.camera.pan_bouncing && self.camera.drag_velocity_sample.is_none() {
            self.camera.pan_anchor = Some(before);
        }
        let pan_bounds = self.canvas_pan_bounds(d);
        self.camera.pan = camera_motion::apply_rubber_band_pan_delta(before, delta, pan_bounds);
        self.camera.pan - before
    }

    pub(super) fn return_pill_visible(&self, d: &BlueprintEditor) -> bool {
        if !matches!(self.kind, Kind::Canvas)
            || self.bounds.width() < 160.0
            || self.bounds.height() < 80.0
            || self.interaction.gesture.is_some()
            || self.interaction.marquee.is_some()
            || self.inline_editor.field.is_some()
        {
            return false;
        }
        let group_scope = self.state.borrow().org.group_scope;
        let (origin, scale) = self.transform(d);
        let mut has_any = false;
        for node in &d.nodes {
            if !crate::organization_view::node_visible(d, group_scope, node.id) {
                continue;
            }
            has_any = true;
            if rects_overlap(self.node_rect(node, origin, scale), self.bounds) {
                return false;
            }
        }
        has_any
    }

    pub(super) fn smooth_fit_canvas(&mut self, d: &BlueprintEditor) -> bool {
        if !matches!(self.kind, Kind::Canvas)
            || self.bounds.width() <= 0.0
            || self.bounds.height() <= 0.0
            || d.nodes.is_empty()
        {
            return false;
        }
        let Some(content) = self.content_bounds_document(d) else {
            return false;
        };
        self.frame_document_rect(d, content, None)
    }

    fn frame_document_rect(
        &mut self,
        d: &BlueprintEditor,
        rect: Rect,
        pulse: Option<NodeId>,
    ) -> bool {
        let (origin, scale) = self.transform(d);
        let size = self.bounds.size();
        let inset = 40.0_f32.min(size.x.min(size.y) * 0.1);
        let target_scale = ((size.x - 2. * inset) / rect.width().max(1.))
            .min((size.y - 2. * inset) / rect.height().max(1.))
            .clamp(0.05, 1.5);
        // zoom 相对首次绘制的适配基线，平移目标必须按最终比例换算。
        self.remember_view(d);
        let ratio = target_scale / scale;
        let base = origin - self.bounds.min - self.camera.pan;
        let center = (rect.min + rect.max) * 0.5;
        self.camera.cancel_animations();
        self.camera.hovered_return_pill = false;
        self.camera.pan_target = Some(size * 0.5 - base * ratio - center * target_scale);
        self.camera.zoom_target = Some(self.camera.zoom * ratio);
        self.camera.focus_pulse = pulse.map(|id| (id, 0.0));
        let mut state = self.state.borrow_mut();
        state.viewport.requested_zoom = None;
        state.viewport.pan_inertia_active = true;
        self.dirty = true;
        true
    }

    pub(super) fn smooth_focus_nodes(&mut self, d: &BlueprintEditor, nodes: &[NodeId]) -> bool {
        if !matches!(self.kind, Kind::Canvas)
            || self.bounds.width() <= 0.0
            || self.bounds.height() <= 0.0
        {
            return false;
        }
        let group_scope = self.state.borrow().org.group_scope;
        let mut min = Vec2::new(f32::INFINITY, f32::INFINITY);
        let mut max = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut matched = 0usize;
        let mut single_node = None;
        for &id in nodes {
            let Some(node) = d.node(id) else {
                continue;
            };
            if !crate::organization_view::node_visible(d, group_scope, id) {
                continue;
            }
            let rect = self.node_rect(node, Vec2::ZERO, 1.);
            min.x = min.x.min(rect.min.x);
            min.y = min.y.min(rect.min.y);
            max.x = max.x.max(rect.max.x);
            max.y = max.y.max(rect.max.y);
            matched += 1;
            single_node = Some(id);
        }
        if matched == 0 || !min.x.is_finite() {
            return false;
        }
        let pulse = single_node.filter(|_| matched == 1);
        self.frame_document_rect(d, Rect::from_min_max(min, max), pulse)
    }

    pub(super) fn smooth_focus_node_if_outside(&mut self, d: &BlueprintEditor, node: NodeId) -> bool {
        if !matches!(self.kind, Kind::Canvas)
            || self.bounds.width() <= 0.0
            || self.bounds.height() <= 0.0
        {
            return false;
        }
        if d.node(node).is_none() {
            return false;
        }
        let mut scope = None;
        for _ in 0..64 {
            let Some(group) = crate::organization_view::group_for_node(d, scope, node) else {
                break;
            };
            scope = Some(group.id);
        }
        let scope_changed = self.state.borrow().org.group_scope != scope;
        if scope_changed {
            self.remember_view(d);
            self.state.borrow_mut().org.group_scope = scope;
            self.sync_organization_controls();
        }
        let Some(target) = d.node(node) else {
            return false;
        };
        let (origin, scale) = self.transform(d);
        let rect = self.node_rect(target, origin, scale);
        if !scope_changed && camera_motion::node_visible_in_viewport(rect, self.bounds) {
            return false;
        }
        let visible_center = (self.bounds.min + self.bounds.max) * 0.5;
        let node_center = (rect.min + rect.max) * 0.5;
        if !scope_changed {
            self.remember_view(d);
        }
        let raw_target = self.camera.pan + (visible_center - node_center);
        self.camera.cancel_animations();
        self.camera.hovered_return_pill = false;
        self.camera.pan_target = Some(raw_target);
        self.camera.focus_pulse = Some((node, 0.0));
        self.state.borrow_mut().viewport.pan_inertia_active = true;
        self.dirty = true;
        true
    }

    pub(super) fn camera_motion_active(&self) -> bool {
        matches!(self.kind, Kind::Canvas)
            && (self.edge_velocity() != Vec2::ZERO
                || self.camera.pan_inertia.is_active()
                || self.camera.pan_bouncing
                || self.camera.pan_target.is_some()
                || self.camera.zoom_target.is_some()
                || self.camera.focus_pulse.is_some())
    }
    pub(super) fn node_rect(&self, n: &BlueprintNode, origin: Vec2, scale: f32) -> Rect {
        if matches!(self.kind, Kind::Canvas)
            && self.state.borrow().author.document.as_ref().is_some_and(|d| {
                !crate::organization_view::node_visible(d, self.state.borrow().org.group_scope, n.id)
            })
        {
            return Rect::from_min_max(Vec2::splat(1e20), Vec2::splat(1e20));
        }
        let pos = self.node_position(n);
        if BlueprintPaint::is_get(n) {
            return BlueprintPaint::get_rect(
                n,
                self.state.borrow().variable_access_title(n),
                origin + pos * scale,
                scale,
            );
        }
        Rect::from_min_max(
            origin + pos * scale,
            origin + (pos + self.node_size(n)) * scale,
        )
    }
}

impl View {
    pub(crate) fn update_frame(
        &mut self,
        delta: f32,
        theme: eui::MotionTheme,
    ) -> eui::WidgetUpdate {
        if matches!(self.kind, Kind::Canvas) {
            let mut state = self.state.borrow_mut();
            let fx = &mut state.pin_effects;
            self.dirty |= fx.dissolve.advance(delta, theme, fx.tuning.dissolve.duration);
        }
        let search_was_open = self.node_search.visible();
        let variable_menu_was_open = self.variable_access_menu.is_visible();
        let organization_layout_pending = self.organization_layout_pending();
        self.cancel_stale();
        if self.inline_editor.event_once_menu.is_visible() && !self.event_once_menu_valid() {
            self.close_event_once_menu();
        }
        self.apply_requested_zoom();
        self.cancel_stale_variable_access_menu();
        self.dirty |= self.hover.pin_hover.update(delta, theme);
        let holding_node = matches!(self.interaction.gesture, Some(Gesture::Node { .. }))
            || self
                .interaction
                .deferred_drag
                .as_ref()
                .is_some_and(|d| !d.released);
        self.vfx.sync_node_grab_held(holding_node);
        self.dirty |= self.vfx.advance(delta, theme);
        if let Some(mut effect) = self.interaction.released_fusion {
            if !self.released_fusion_valid(effect) || !theme.enabled || theme.reduced_motion {
                self.interaction.released_fusion = None;
            } else if delta.is_finite() && delta > 0. {
                effect.elapsed += delta;
                self.interaction.released_fusion = (effect.elapsed
                    < ReleasedFusion::MERGE + ReleasedFusion::HOLD + ReleasedFusion::FADE)
                    .then_some(effect);
            }
            self.dirty = true;
        }
        if !self.interaction.retracting_wires.is_empty() {
            if !theme.enabled || theme.reduced_motion {
                self.interaction.retracting_wires.clear();
            } else {
                let mut active = std::mem::take(&mut self.interaction.retracting_wires);
                active.retain_mut(|effect| {
                    if !self.retracting_wire_valid(effect) {
                        return false;
                    }
                    if delta.is_finite() && delta > 0. {
                        effect.elapsed += delta;
                    }
                    effect.elapsed < RetractingWire::DURATION
                });
                self.interaction.retracting_wires = active;
            }
            self.dirty = true;
        }
        if matches!(self.kind, Kind::Canvas) {
            // Frame 的动效偏好也可能由宿主单独更新。
            self.sync_debug_motion(theme);
            let state = self.state.borrow();
            let debug = &state.debug_surface.debug;
            let pulses = &mut self.interaction.debug_wire_pulses;
            let animate = theme.enabled && !theme.reduced_motion;
            for &(sequence, from, to) in &debug.transitions {
                if sequence <= self.seen_debug_transition_seq {
                    continue;
                }
                self.seen_debug_transition_seq = sequence;
                if animate
                    && let Some(document) = &state.author.document
                    && let Some(edge) = execution_edge(document, from, to)
                {
                    // 同一条边的重复跳转重新点亮一次，避免叠加出不透明辉光。
                    pulses.retain(|pulse| pulse.edge != edge);
                    pulses.push(DebugWirePulse {
                        sequence,
                        edge,
                        elapsed: 0.,
                    });
                }
            }
            if !pulses.is_empty() {
                pulses.retain_mut(|pulse| {
                    if delta.is_finite() && delta > 0. {
                        pulse.elapsed += delta;
                    }
                    animate && pulse.elapsed < DebugWirePulse::DURATION && pulse.is_current(debug)
                });
                self.dirty = true;
            }
        }
        if self.debug_flow_active() {
            if delta.is_finite() && delta > 0. {
                // 约 2.4s 绕节点边框顺时针完整滑行一周。
                const DEBUG_FLOW_ORBITS_PER_SEC: f32 = 0.42;
                self.debug_flow_phase =
                    (self.debug_flow_phase + delta * DEBUG_FLOW_ORBITS_PER_SEC).fract();
                self.dirty = true;
            }
        } else if self.debug_flow_phase != 0. {
            self.debug_flow_phase = 0.;
        }
        eui::WidgetUpdate {
            layout_requested: search_was_open && !self.node_search.visible()
                || variable_menu_was_open && !self.variable_access_menu.is_visible()
                || organization_layout_pending,
            ..Default::default()
        }
    }

    pub(super) fn sync_debug_motion(&mut self, theme: eui::MotionTheme) {
        let previous = self.theme.motion;
        self.theme.motion = theme;
        if !matches!(self.kind, Kind::Canvas)
            || (previous.enabled && !previous.reduced_motion)
                == (theme.enabled && !theme.reduced_motion)
        {
            return;
        }
        // 减少动效期间无需请求动画帧。恢复动效时也跳过这期间观察到的跳转。
        let state = self.state.borrow();
        let debug = &state.debug_surface.debug;
        self.seen_debug_transition_seq = debug.transition_seq;
        self.dirty |=
            debug.last_executed.is_some() || !self.interaction.debug_wire_pulses.is_empty();
        self.interaction.debug_wire_pulses.clear();
        self.debug_flow_phase = 0.;
    }

    pub(super) fn has_unseen_debug_transitions(&self) -> bool {
        matches!(self.kind, Kind::Canvas)
            && self.theme.motion.enabled
            && !self.theme.motion.reduced_motion
            && self
                .state
                .borrow()
                .debug_surface
                .debug
                .transitions
                .back()
                .is_some_and(|&(sequence, _, _)| sequence > self.seen_debug_transition_seq)
    }

    pub(super) fn debug_flow_active(&self) -> bool {
        if !matches!(self.kind, Kind::Canvas)
            || !self.theme.motion.enabled
            || self.theme.motion.reduced_motion
        {
            return false;
        }
        let s = self.state.borrow();
        let Some(d) = s.author.document.as_ref() else {
            return false;
        };
        let Some(id) = s.debug_surface.debug.last_executed else {
            return false;
        };
        if s.debug_surface
            .debug
            .markers
            .get(&id)
            .is_some_and(|marker| marker.current)
        {
            return false;
        }
        d.node(id).is_some() && crate::organization_view::node_visible(d, s.org.group_scope, id)
    }

    pub(super) fn draw_debug_wire_pulses(
        &self,
        renderer: &mut Renderer<'_>,
        document: &BlueprintEditor,
        origin: Vec2,
        scale: f32,
    ) {
        if self.interaction.debug_wire_pulses.is_empty()
            || !self.theme.motion.enabled
            || self.theme.motion.reduced_motion
        {
            return;
        }
        let state = self.state.borrow();
        let scope = state.org.group_scope;
        let preview = self.wire_preview(document);
        for pulse in &self.interaction.debug_wire_pulses {
            let edge = &pulse.edge;
            if !pulse.is_current(&state.debug_surface.debug)
                || preview.is_some_and(|pending| pending.hides(edge))
                || !crate::organization_view::node_visible(document, scope, edge.from_node)
                || !crate::organization_view::node_visible(document, scope, edge.to_node)
            {
                continue;
            }
            let (Some(from), Some(to)) =
                (document.node(edge.from_node), document.node(edge.to_node))
            else {
                continue;
            };
            let start = self.pin_position(from, edge.from_pin, origin, scale);
            let end = self.pin_position(to, edge.to_pin, origin, scale);
            let route = self.presented_wire_route(document, edge, state.pending_route());
            let paths = crate::organization_view::wire_paths(
                start,
                end,
                route,
                self.route_origin(edge, origin, scale),
                scale,
            );
            // 命名连线分成两段等长短线，前锋依次通过两端，绝不跨空白连线。
            for (index, path) in paths.iter().enumerate() {
                let progress = pulse.progress() * paths.len() as f32 - index as f32;
                if (0.0..1.0).contains(&progress) {
                    BlueprintPaint::draw_wire_execution_pulse(
                        renderer,
                        path,
                        progress,
                        scale,
                        self.colors().pin(edge.data_type),
                        self.colors(),
                    );
                }
            }
            // 流光恢复线芯时会经过端口中心，最后重绘箭头。当前节点稍后与边框一起绘制。
            for (id, center) in [(edge.from_node, start), (edge.to_node, end)] {
                if Some(id) != state.debug_surface.debug.last_executed {
                    BlueprintPaint::draw_pin_marker(
                        self.colors(),
                        renderer,
                        center,
                        edge.data_type,
                        true,
                        scale,
                        2.3,
                        0.,
                    );
                }
            }
        }
    }
}

impl DebugWirePulse {
    fn is_current(&self, debug: &DebugProjection) -> bool {
        debug
            .transitions
            .contains(&(self.sequence, self.edge.from_node, self.edge.to_node))
    }
}

/// 调试投影只有相邻节点，没有输出 Pin 身份。多条执行边到达同一目标时不能猜测分支。
fn execution_edge(
    document: &BlueprintEditor,
    from: NodeId,
    to: NodeId,
) -> Option<BlueprintConnection> {
    use blueprint_editor::PinType;
    let mut edges = document.connections.iter().filter(|edge| {
        edge.from_node == from && edge.to_node == to && edge.data_type == PinType::Flow
    });
    let edge = *edges.next()?;
    let output = document.node(from)?.pin(edge.from_pin)?;
    let input = document.node(to)?.pin(edge.to_pin)?;
    (edges.next().is_none()
        && output.direction == PinDirection::Output
        && input.direction == PinDirection::Input
        && output.data_type == PinType::Flow
        && input.data_type == PinType::Flow)
        .then_some(edge)
}
