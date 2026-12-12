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
        if let Some(pending) = state
            .pending
            .pending_field
            .as_ref()
            .filter(|p| matches!(p.lease.field, Field::Width | Field::Height))
        {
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
    pub(super) fn transient_node(&self, state: &State) -> Option<NodeId> {
        let ids = self.transient_nodes(state);
        (ids.len() == 1).then(|| *ids.first().unwrap())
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
        moving: Option<(NodeId, bool)>,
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
        for connection in presented_edges(document, self.wire_preview(document)) {
            if skip.is_some_and(|effect| effect.matches_edge(document, &connection)) {
                continue;
            }
            if moving.is_some_and(|(node, include)| {
                (connection.from_node == node || connection.to_node == node) != include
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
            let route = self
                .org.organization_point_draft
                .as_ref()
                .map(|draft| &draft.route)
                .filter(|route| {
                    crate::organization_view::connection_data(document, &connection).as_ref()
                        == Some(&route.connection)
                })
                .or_else(|| crate::organization_view::route_for_edge(document, &connection));
            let route = route.filter(|_| {
                crate::organization_view::edge_inside_scope(
                    document,
                    self.state.borrow().org.group_scope,
                    &connection,
                )
            });
            if route.is_some() || self.wire_visible(start, end) {
                match paint {
                    WirePaint::Base => BlueprintPaint::draw_routed_wire(
                        renderer,
                        start,
                        end,
                        connection.data_type,
                        route,
                        (origin, scale),
                        false,
                    ),
                    WirePaint::PinHover => BlueprintPaint::draw_pin_wire_highlight(
                        renderer,
                        (start, end),
                        connection.data_type,
                        route,
                        (origin, scale),
                        hover,
                    ),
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
        self.draw_nodes_skipping_pins(renderer, document, selected, origin, scale, range, None);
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
        // 此动态阶段只计算一次连接关联，不按节点重复计算。
        let connected: BTreeSet<_> = presented_edges(document, self.wire_preview(document))
            .flat_map(|e| [(e.from_node, e.from_pin), (e.to_node, e.to_pin)])
            .collect();
        let hidden = self.state.borrow().pin_effects.dissolve.preview();
        for node in &document.nodes[range] {
            if hidden == Some(node.id) {
                continue;
            }
            if !crate::organization_view::node_visible(
                document,
                self.state.borrow().org.group_scope,
                node.id,
            ) {
                continue;
            }
            if !rects_overlap(self.node_rect(node, origin, scale), self.bounds) {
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
            BlueprintPaint::draw_node_with_pin_state_and_header_skipping(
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
            );
            if let Some(preview) = preview.filter(|p| p.field == Field::Value) {
                BlueprintPaint::draw_value_label(
                    renderer,
                    drawn,
                    position,
                    origin,
                    scale,
                    &preview.text,
                );
            } else if let Some(pending) = pending.filter(|p| {
                matches!(
                    p.lease.field,
                    Field::Value | Field::PrintText | Field::MathExpression
                )
            }) {
                BlueprintPaint::draw_value_label(
                    renderer,
                    drawn,
                    position,
                    origin,
                    scale,
                    &pending.value,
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
        moving: NodeId,
    ) {
        let key = CanvasPaintCacheKey {
            document: Arc::as_ptr(document) as usize,
            epoch: state.epoch,
            bounds: self.bounds,
            origin,
            scale,
            selected: state.selection.selected,
            moving,
        };
        let moving_index = document
            .nodes
            .iter()
            .position(|node| node.id == moving)
            .expect("moving Draft must reference a visible Blueprint node");
        let mut cache = self.render_caches.canvas_cache.borrow_mut();
        let reusable = cache.key == Some(key)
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
            self.draw_nodes(
                renderer,
                document,
                &state.selection.selected_nodes,
                origin,
                scale,
                0..moving_index,
            );
            cache.nodes_before_moving = renderer.end_capture(capture);

            let capture = renderer.begin_capture();
            self.draw_nodes(
                renderer,
                document,
                &state.selection.selected_nodes,
                origin,
                scale,
                (moving_index + 1)..document.nodes.len(),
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
        let node = &document.nodes[moving_index];
        let position = self.node_position(node);
        let painted = self.previewed_node(node, state);
        let drawn = painted.as_ref().unwrap_or(node);
        BlueprintPaint::draw_node_with_header(
            renderer,
            document,
            self.bounds,
            drawn,
            state.selection.selected_nodes.contains(&node.id),
            position,
            (origin, scale),
            crate::blueprint_paint::NodeHeader {
                icon: state.input_event_icon(node.id),
                title: state.variable_access_title(drawn),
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
                renderer,
                drawn,
                position,
                origin,
                scale,
                &preview.text,
            );
        } else if let Some(pending) = state.pending.pending_field.as_ref().filter(|p| {
            p.lease.node == node.id
                && matches!(
                    p.lease.field,
                    Field::Value | Field::PrintText | Field::MathExpression
                )
        }) {
            BlueprintPaint::draw_value_label(
                renderer,
                drawn,
                position,
                origin,
                scale,
                &pending.value,
            );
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
                    icons.push((icon, icon_rect, Color32::white()));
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
                            Color32::white()
                        } else {
                            Color32::from_rgb(156, 160, 168)
                        }
                    } else {
                        Color32::from_rgb(220, 229, 244)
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
        camera_motion::canvas_pan_bounds(self.bounds, content_doc, base_rel, scale)
    }

    pub(super) fn pan_overscroll(&self, d: &BlueprintEditor) -> Vec2 {
        camera_motion::pan_overscroll(self.camera.pan, self.canvas_pan_bounds(d))
    }

    pub(super) fn apply_rubber_band_pan(&mut self, delta: Vec2, d: &BlueprintEditor) -> Vec2 {
        let before = self.camera.pan;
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
        self.state.borrow_mut().viewport.requested_zoom = None;
        self.camera.pan_inertia.cancel();
        self.camera.drag_velocity_sample = None;
        self.camera.hovered_return_pill = false;
        self.camera.pan_target = Some(Vec2::ZERO);
        self.camera.zoom_target = Some(1.0);
        self.state.borrow_mut().viewport.pan_inertia_active = true;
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
        let (origin, scale) = self.transform(d);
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
            let rect = self.node_rect(node, origin, scale);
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
        let visible_center = (self.bounds.min + self.bounds.max) * 0.5;
        let target_center = (min + max) * 0.5;
        let raw_target = self.camera.pan + (visible_center - target_center);
        let clamped_target = camera_motion::clamp_pan(raw_target, self.canvas_pan_bounds(d));
        self.camera.pan_inertia.cancel();
        self.camera.zoom_target = None;
        self.camera.zoom_velocity = 0.0;
        self.camera.drag_velocity_sample = None;
        self.camera.hovered_return_pill = false;
        self.camera.pan_target = Some(clamped_target);
        if matched == 1 {
            self.camera.focus_pulse = single_node.map(|id| (id, 0.0));
        }
        self.state.borrow_mut().viewport.pan_inertia_active = true;
        self.dirty = true;
        true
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
        let raw_target = self.camera.pan + (visible_center - node_center);
        let clamped_target = camera_motion::clamp_pan(raw_target, self.canvas_pan_bounds(d));
        self.camera.pan_inertia.cancel();
        self.camera.zoom_target = None;
        self.camera.zoom_velocity = 0.0;
        self.camera.drag_velocity_sample = None;
        self.camera.hovered_return_pill = false;
        self.camera.pan_target = Some(clamped_target);
        self.camera.focus_pulse = Some((node, 0.0));
        self.state.borrow_mut().viewport.pan_inertia_active = true;
        self.dirty = true;
        true
    }

    pub(super) fn camera_motion_active(&self) -> bool {
        if !matches!(self.kind, Kind::Canvas) {
            return false;
        }
        if self.camera.pan_inertia.is_active()
            || self.camera.pan_target.is_some()
            || self.camera.zoom_target.is_some()
            || self.camera.pan_bounce_velocity != Vec2::ZERO
            || self.camera.focus_pulse.is_some()
        {
            return true;
        }
        if self.interaction.drag.is_none()
            && self
                .state
                .borrow()
                .author
                .document
                .as_ref()
                .is_some_and(|d| self.pan_overscroll(d).length_squared() > 0.01)
        {
            return true;
        }
        false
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
            let pending_transitions: Vec<(u64, NodeId, NodeId)> = {
                let s = self.state.borrow();
                s.debug_surface
                    .debug
                    .transitions
                    .iter()
                    .copied()
                    .filter(|&(seq, _, _)| seq > self.seen_debug_transition_seq)
                    .collect()
            };
            if let Some(&(latest, _, _)) = pending_transitions.last() {
                self.seen_debug_transition_seq = latest;
                if theme.enabled && !theme.reduced_motion {
                    for (_, from_node, to_node) in pending_transitions {
                        self.interaction.debug_wire_pulses.push(DebugWirePulse {
                            from_node,
                            to_node,
                            elapsed: 0.,
                        });
                    }
                    self.dirty = true;
                }
            }
        }
        if !self.interaction.debug_wire_pulses.is_empty() {
            if !theme.enabled || theme.reduced_motion {
                self.interaction.debug_wire_pulses.clear();
            } else {
                self.interaction.debug_wire_pulses.retain_mut(|pulse| {
                    if delta.is_finite() && delta > 0. {
                        pulse.elapsed += delta;
                    }
                    pulse.elapsed < DebugWirePulse::DURATION
                });
            }
            self.dirty = true;
        }
        if self.debug_flow_active() {
            if theme.enabled && !theme.reduced_motion && delta.is_finite() && delta > 0. {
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

    pub(super) fn has_unseen_debug_transitions(&self) -> bool {
        matches!(self.kind, Kind::Canvas)
            && self.state.borrow().debug_surface.debug.transition_seq
                > self.seen_debug_transition_seq
    }

    pub(super) fn debug_flow_active(&self) -> bool {
        if !matches!(self.kind, Kind::Canvas) {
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
        if self.interaction.debug_wire_pulses.is_empty() {
            return;
        }
        let group_scope = self.state.borrow().org.group_scope;
        for pulse in &self.interaction.debug_wire_pulses {
            if !crate::organization_view::node_visible(document, group_scope, pulse.from_node)
                || !crate::organization_view::node_visible(document, group_scope, pulse.to_node)
            {
                continue;
            }
            let (Some(from_node), Some(to_node)) = (
                document.node(pulse.from_node),
                document.node(pulse.to_node),
            ) else {
                continue;
            };
            let from_pos = self.node_position(from_node);
            let to_pos = self.node_position(to_node);
            let matching_edges: Vec<_> = document
                .connections
                .iter()
                .filter(|edge| edge.from_node == pulse.from_node && edge.to_node == pulse.to_node)
                .collect();
            if matching_edges.is_empty() {
                continue;
            }
            let has_flow = matching_edges.iter().any(|edge| {
                from_node
                    .pin(edge.from_pin)
                    .is_some_and(|pin| pin.data_type == blueprint_editor::PinType::Flow)
            });
            let progress = pulse.progress();
            for edge in matching_edges {
                if has_flow
                    && !from_node
                        .pin(edge.from_pin)
                        .is_some_and(|pin| pin.data_type == blueprint_editor::PinType::Flow)
                {
                    continue;
                }
                let (Some(start), Some(end)) = (
                    BlueprintPaint::pin_screen_position(
                        from_node,
                        from_pos,
                        edge.from_pin,
                        origin,
                        scale,
                    ),
                    BlueprintPaint::pin_screen_position(to_node, to_pos, edge.to_pin, origin, scale),
                ) else {
                    continue;
                };
                let route = crate::organization_view::route_for_edge(document, edge);
                for path in crate::organization_view::wire_paths(start, end, route, origin, scale) {
                    BlueprintPaint::draw_wire_execution_pulse(renderer, &path, progress, scale);
                }
            }
        }
    }
}
