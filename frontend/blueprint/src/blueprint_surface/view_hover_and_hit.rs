//! 蓝图画布 `View` 的几何发布、悬停反馈、引脚/连线命中测试与缩放导航。

use super::*;

impl View {
    pub(super) fn publish_geometry(&self) {
        if !matches!(self.kind, Kind::Canvas) {
            return;
        }
        let (context, document) = {
            let s = self.state.borrow();
            (s.author.context, s.author.document.clone())
        };
        let Some(document) = document else {
            let mut s = self.state.borrow_mut();
            s.viewport.painted_canvas = None;
            s.viewport.geometry = None;
            return;
        };
        // 只有最终绘制提交自动适配基线；临时测量矩形不能替代已呈现相机或几何租约。
        if self
            .camera.fitted
            .get()
            .is_none_or(|(_, _, size)| size != self.bounds.size())
        {
            let (origin, scale) = self.transform(&document);
            self.camera.fitted.set(Some((
                (origin - self.bounds.min - self.camera.pan) / self.camera.zoom,
                scale / self.camera.zoom,
                self.bounds.size(),
            )));
        }
        let (raw_origin, scale) = self.transform(&document);
        let origin = raw_origin - self.pan_overscroll(&document);
        // 不能在每个节点拖动帧重建全部命中曲线；活动手势持有原目标，仅为静止作者投影预热。
        if self.interaction.gesture.is_none()
            && self.state.borrow().pending.pending_move.is_none()
            && self.state.borrow().pending_route().is_none()
            && self.interaction.deferred_drag.is_none()
            && self.interaction.queued_drags.is_empty()
        {
            self.render_caches.wire_hit_cache.borrow_mut().prepare_scope(
                &document,
                scale,
                None,
                self.state.borrow().org.group_scope,
            );
        }
        let mut s = self.state.borrow_mut();
        let painted_context = s
            .author.author_context
            .or(context)
            .or_else(|| s.viewport.painted_canvas.and_then(|painted| painted.context));
        s.viewport.painted_canvas = Some(PaintedCanvas {
            context: painted_context,
            widget: self.id,
            bounds: self.bounds,
            origin,
            scale,
        });
        let Some(context) = context else {
            s.viewport.geometry = None;
            return;
        };
        let same = s.viewport.geometry.is_some_and(|g| {
            g.widget == self.id
                && g.bounds == self.bounds
                && g.origin == origin
                && g.scale == scale
                && g.context == context
        });
        if !same {
            s.viewport.geometry_lease = s.viewport.geometry_lease.wrapping_add(1);
            s.viewport.geometry = Some(CanvasGeometry {
                widget: self.id,
                bounds: self.bounds,
                origin,
                scale,
                context,
                lease: s.viewport.geometry_lease,
            });
        }
    }
    pub(super) fn node_position(&self, node: &BlueprintNode) -> Vec2 {
        if let Some(position) = self.organization_node_position(node.id) {
            return position;
        }
        if let Some(p) = self
            .interaction.deferred_drag
            .as_ref()
            .and_then(|d| d.position_for(node.id))
        {
            return p;
        }
        if let Some(p) = self
            .interaction.queued_drags
            .iter()
            .rev()
            .find_map(|d| d.position_for(node.id))
        {
            return p;
        }
        if let Some(Gesture::Node {
            duplicate: false,
            context,
            node: id,
            start,
            position,
            others,
            ..
        }) = &self.interaction.gesture
            && self.editable(*context)
            && self.gesture_at_presented_bounds()
        {
            if *id == node.id {
                return *position;
            }
            if let Some(original) = others.get(&node.id) {
                return *original + (*position - *start);
            }
        }
        let state = self.state.borrow();
        let mut position = state
            .pending.pending_move
            .as_ref()
            .and_then(|p| p.position_for(node.id))
            .unwrap_or(node.position);
        if let Some(preview) = state
            .inspector
            .inspector_number_preview
            .as_ref()
            .filter(|p| p.node == node.id && state.author.context == Some(p.context))
        {
            match preview.field {
                Field::X => position.x = preview.value as f32,
                Field::Y => position.y = preview.value as f32,
                _ => {}
            }
        }
        position
    }

    pub(super) fn print_folded(&self, node: &BlueprintNode, state: &State) -> bool {
        node.template == blueprint_editor::NodeTemplate::PrintString
            && !state.pin_effects.manual
            && state.pin_effects.preview.is_none()
            && state.author.document.as_ref().is_some_and(|doc| {
                self.render_caches.pan_cache.borrow().print_folded(node.id, doc)
            })
    }

    pub(super) fn hidden_pin(&self, node: &BlueprintNode, pin: usize) -> bool {
        BlueprintPaint::PRINT_ADVANCED.contains(&pin)
            && self.print_folded(node, &self.state.borrow())
    }

    /// Find the nearest unobstructed vertical slot in document space, including on zoomed canvases.
    pub(super) fn free_node_position(
        &self, document: &BlueprintEditor, desired: Vec2, template: blueprint_editor::NodeTemplate,
    ) -> Vec2 {
        let [w, h] = BlueprintPaint::creation_size(template);
        let mut blocked = Vec::new();
        for n in &document.nodes {
            let r = self.node_rect(n, Vec2::ZERO, 1.);
            if r.min.x < desired.x + w + 12. && r.max.x > desired.x - 12. {
                blocked.push((r.min.y - h - 12., r.max.y + 12.));
            }
        }
        blocked.sort_by(|a,b| a.0.total_cmp(&b.0));
        let mut below = desired.y;
        for &(min,max) in &blocked {
            if min < below && below < max {below = max;}
        }
        if below == desired.y {return desired;}
        let mut above = desired.y;
        for &(min,max) in blocked.iter().rev() {
            if min < above && above < max {above = min;}
        }
        Vec2::new(desired.x, if desired.y - above < below - desired.y {above} else {below})
    }

    pub(super) fn node_size(&self, node: &BlueprintNode) -> Vec2 {
        let state = self.state.borrow();
        if node.template == blueprint_editor::NodeTemplate::MathExpression {
            let preview = self.previewed_node(node, &state);
            return BlueprintPaint::projected_size(preview.as_ref().unwrap_or(node));
        }
        let mut size = state
            .pending
            .pending_field
            .as_ref()
            .and_then(|pending| field_feedback::pending_size_override(node, pending))
            .unwrap_or(node.size);
        if let Some(preview) = state
            .inspector
            .inspector_number_preview
            .as_ref()
            .filter(|p| p.node == node.id && state.author.context == Some(p.context))
        {
            match preview.field {
                Field::Width => size.x = preview.value as f32,
                Field::Height => size.y = preview.value as f32,
                _ => {}
            }
        }
        if node.template == blueprint_editor::NodeTemplate::PrintString {
            size.y = BlueprintPaint::print_height(self.print_folded(node, &state), size.y);
        }
        BlueprintPaint::compact_size(node).unwrap_or(size)
    }

    pub(super) fn previewed_node(
        &self,
        node: &BlueprintNode,
        state: &State,
    ) -> Option<BlueprintNode> {
        let pending = state
            .pending
            .pending_field
            .as_ref()
            .filter(|p| p.lease.node == node.id);
        let mut painted = pending.and_then(|p| field_feedback::painted_node(node, p));
        if let Some(draft) = self.formula_draft(node.id) {
            let target = painted.get_or_insert_with(|| node.clone());
            target.property = blueprint_editor::NodeProperty::Text(draft.source.clone());
        }
        if let Some(preview) = state
            .inspector
            .inspector_number_preview
            .as_ref()
            .filter(|p| p.node == node.id && state.author.context == Some(p.context))
            && matches!(preview.field, Field::Width | Field::Height)
        {
            let target = painted.get_or_insert_with(|| node.clone());
            match preview.field {
                Field::Width => target.size.x = preview.value as f32,
                Field::Height => target.size.y = preview.value as f32,
                _ => {}
            }
        }
        if node.template == blueprint_editor::NodeTemplate::PrintString {
            let target = painted.get_or_insert_with(|| node.clone());
            target.size.y = BlueprintPaint::print_height(self.print_folded(node, state), target.size.y);
        }
        painted
    }

    /// 只冻结当前选择；移动节点时不能读取后来的选择。
    pub(super) fn drag_others(
        &self,
        node: NodeId,
        document: &BlueprintEditor,
    ) -> std::collections::BTreeMap<NodeId, BlueprintNode> {
        let s = self.state.borrow();
        if !s.selection.selected_nodes.contains(&node) {
            return Default::default();
        }
        let ids: BTreeSet<_> = s
            .selection.selected_nodes
            .iter()
            .copied()
            .filter(|id| *id != node)
            .collect();
        document
            .nodes
            .iter()
            .filter(|n| ids.contains(&n.id))
            .map(|n| {
                let mut n = n.clone();
                n.position = self.node_position(&n);
                (n.id, n)
            })
            .collect()
    }

    pub(super) fn pin_position(
        &self,
        node: &BlueprintNode,
        pin: usize,
        origin: Vec2,
        scale: f32,
    ) -> Vec2 {
        let state = self.state.borrow();
        if let Some(document) = state.author.document.as_ref()
            && let Some(point) = crate::organization_view::projected_pin(
                document,
                state.org.group_scope,
                node.id,
                pin,
                origin,
                scale,
            )
        {
            return point;
        }
        let painted = self.previewed_node(node, &state);
        drop(state);
        BlueprintPaint::pin_screen_position(
            painted.as_ref().unwrap_or(node),
            self.node_position(node),
            pin,
            origin,
            scale,
        )
        .unwrap_or(origin)
    }

    pub(super) fn clear_hover(&mut self) -> bool {
        self.hover.pin_hover.target = None;
        let changed = self.hover.hovered_node.take().is_some()
            | self.hover.hovered_value.take().is_some()
            | self.hover.hovered_flow_add.take().is_some()
            | self.hover.hovered_pin.take().is_some()
            | self.hover.hovered_wire.take().is_some();
        self.dirty |= changed;
        changed
    }

    fn has_transient_geometry(&self, state: &State) -> bool {
        self.inline_editor.formula.is_some()
            || state.pending.pending_move.is_some()
            || state.pending.pending_field.is_some()
            || state.inspector.inspector_number_preview.is_some()
            || state.org.organization_layout.is_some()
            || self.interaction.deferred_drag.is_some()
            || !self.interaction.queued_drags.is_empty()
            || matches!(self.interaction.gesture, Some(Gesture::Node { .. }))
    }

    fn stacked_nodes<'a>(
        &self,
        document: &'a BlueprintEditor,
    ) -> impl DoubleEndedIterator<Item = (usize, &'a BlueprintNode)> + use<'a> {
        crate::blueprint_pan_cache::stacked_nodes(
            &document.nodes, self.render_caches.pan_cache.borrow().front_print
        )
    }

    fn node_above(&self, document: &BlueprintEditor, candidate: usize, index: usize) -> bool {
        let raised = self.render_caches.pan_cache.borrow().front_print;
        let order = |i: usize| (Some(document.nodes[i].id) == raised, i);
        order(candidate) > order(index)
    }

    pub(super) fn ensure_node_spatial_cache(
        &self,
        document: &BlueprintEditor,
        scale: f32,
    ) -> bool {
        if !matches!(self.kind, Kind::Canvas) || !scale.is_finite() || scale <= 0.0 {
            return false;
        }
        let (author_doc, key) = {
            let state = self.state.borrow();
            if self.has_transient_geometry(&state) {
                return false;
            }
            let Some(author_doc) = state
                .author
                .document
                .as_ref()
                .filter(|doc| std::ptr::eq(doc.as_ref(), document))
                .cloned()
            else {
                return false;
            };
            let key = NodeSpatialKey {
                scale_bits: scale.to_bits(),
                group_scope: state.org.group_scope,
                variable_titles: state
                    .variable_access_titles()
                    .map(|titles| Arc::as_ptr(titles) as usize),
                print_effects_override: state.pin_effects.manual
                    || state.pin_effects.preview.is_some(),
                expanded_print_revision: self
                    .render_caches
                    .pan_cache
                    .borrow()
                    .expanded_print_revision(),
            };
            (author_doc, key)
        };
        let scope = key.group_scope;
        self.render_caches
            .node_spatial
            .borrow_mut()
            .prepare(&author_doc, key, || {
            let mut visible_indices = Vec::with_capacity(document.nodes.len());
            let mut rects = Vec::with_capacity(document.nodes.len());
            for (index, node) in self.stacked_nodes(document) {
                if !crate::organization_view::node_visible(document, scope, node.id) {
                    continue;
                }
                visible_indices.push(index);
                rects.push(self.node_rect(node, Vec2::ZERO, scale));
            }
            (visible_indices, rects)
        });
        true
    }

    pub(super) fn hit_node_at(
        &self,
        document: &BlueprintEditor,
        point: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<NodeId> {
        if self.ensure_node_spatial_cache(document, scale) {
            return self
                .render_caches
                .node_spatial
                .borrow()
                .hit_test_topmost(point - origin)
                .and_then(|idx| document.nodes.get(idx))
                .map(|node| node.id);
        }
        let scope = self.state.borrow().org.group_scope;
        self.stacked_nodes(document).rev()
            .find(|(_, node)| crate::organization_view::node_visible(document, scope, node.id)
                && contains(self.node_rect(node, origin, scale), point))
            .map(|(_, node)| node.id)
    }

    pub(super) fn update_hover(
        &mut self,
        document: &Arc<BlueprintEditor>,
        point: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> bool {
        let pin = self.hit_pin(document, point, origin, scale);
        self.hover.pin_hover.target =
            pin.and_then(|(node, index)| Some((node, document.node(node)?.pin_id(index)?)));
        let wire = pin
            .is_none()
            .then(|| self.hit_wire_edge(document, point, origin, scale))
            .flatten();
        let (node, value, flow_add) = if let Some(id) =
            self.hit_node_at(document, point, origin, scale)
            && let Some(target) = document.node(id)
        {
            let painted = {
                let state = self.state.borrow();
                self.previewed_node(target, &state)
            };
            let drawn = painted.as_ref().unwrap_or(target);
            let pos = self.node_position(target);
            let row = BlueprintPaint::value_rect(drawn, pos, origin, scale)
                .filter(|rect| contains(*rect, point));
            let (node, value) = match row {
                Some(row) if drawn.template == blueprint_editor::NodeTemplate::Boolean => {
                    if contains(BlueprintPaint::boolean_switch_rect(row, scale), point) {
                        (None, Some(id))
                    } else {
                        (Some(id), None)
                    }
                }
                Some(row) if drawn.template == blueprint_editor::NodeTemplate::Branch => {
                    let track = BlueprintPaint::boolean_switch_rect(row, scale);
                    (None, contains(track, point).then_some(id))
                }
                _ => (Some(id), row.map(|_| id)),
            };
            let flow_add = BlueprintPaint::flow_add_pin_rect(drawn, pos, origin, scale)
                .filter(|rect| contains(*rect, point))
                .map(|_| id);
            (node, value, flow_add)
        } else {
            (None, None, None)
        };
        let changed = (
            self.hover.hovered_node,
            self.hover.hovered_value,
            self.hover.hovered_flow_add,
            self.hover.hovered_pin,
            self.hover.hovered_wire,
        ) != (node, value, flow_add, pin, wire);
        if changed {
            self.hover.hovered_node = node;
            self.hover.hovered_value = value;
            self.hover.hovered_flow_add = flow_add;
            self.hover.hovered_pin = pin;
            self.hover.hovered_wire = wire;
            self.dirty = true;
        }
        changed
    }

    // 缓存只包含静态卡片。若前景卡片遮挡描边，必须按节点层序合成整帧。
    pub(super) fn outline_is_occluded(
        &self,
        document: &BlueprintEditor,
        selection: &[NodeId],
        origin: Vec2,
        scale: f32,
    ) -> bool {
        let mut ids = selection.iter().copied().chain(self.hover.hovered_node);
        if ids.clone().next().is_none() {
            return false;
        }
        if !self.ensure_node_spatial_cache(document, scale) {
            return true;
        }
        let spatial = self.render_caches.node_spatial.borrow();
        let margin = Vec2::splat(scale.max(1.));
        ids.any(|id| {
            let Some(index) = document.nodes.iter().position(|n| n.id == id) else {
                return false;
            };
            let rect = self.node_rect(&document.nodes[index], Vec2::ZERO, scale);
            let bounds = Rect::from_min_max(rect.min - margin, rect.max + margin);
            if !rects_overlap(
                Rect::from_min_max(bounds.min + origin, bounds.max + origin),
                self.bounds,
            ) {
                return false;
            }
            spatial.query_rect(bounds).into_iter().any(|other| {
                self.node_above(document, other, index)
                    && rects_overlap(
                        bounds,
                        self.node_rect(&document.nodes[other], Vec2::ZERO, scale),
                    )
            })
        })
    }

    pub(super) fn draw_hover_outline(
        &self,
        renderer: &mut Renderer,
        node: &BlueprintNode,
        rect: Rect,
        scale: f32,
    ) {
        renderer.draw_rounded_rect(
            rect,
            BlueprintPaint::node_corner_radius(node, rect, scale),
            None,
            Some(stroke(
                self.colors().palette.accent.with_alpha(220),
                (1.55 * scale).max(1.),
            )),
        );
    }

    pub(super) fn draw_interaction_feedback(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        state: &State,
        selection: &[NodeId],
        origin: Vec2,
        scale: f32,
    ) {
        self.draw_organized_wire_emphasis(renderer, document, state, origin, scale);
        // 静态底图缓存命中时，选区亮边在轻量动态层绘制，切换选区无需重建底图或重传 GPU 缓冲。
        if self.render_caches.cache_presented.get() {
            let scope = state.org.group_scope;
            for &id in selection {
                let Some(node) = document.node(id) else {
                    continue;
                };
                if !crate::organization_view::node_visible(document, scope, id) {
                    continue;
                }
                let rect = self.node_rect(node, origin, scale);
                if !rects_overlap(rect, self.bounds) {
                    continue;
                }
                let painted = self.previewed_node(node, state);
                let drawn = painted.as_ref().unwrap_or(node);
                BlueprintPaint::draw_selection_outline(
                    self.colors(),
                    renderer,
                    drawn,
                    rect,
                    scale,
                );
            }
        }
        if self.render_caches.cache_presented.get()
            && let Some(node) = self.hover.hovered_node.and_then(|node| document.node(node))
            && !selection.contains(&node.id)
        {
            let painted = self.previewed_node(node, state);
            self.draw_hover_outline(
                renderer,
                painted.as_ref().unwrap_or(node),
                self.node_rect(node, origin, scale),
                scale,
            );
        }
        self.draw_input_chips(renderer, document, state, origin, scale);
        if let Some(node) = self
            .hover
            .hovered_value
            .and_then(|node| document.node(node))
            && node.template != blueprint_editor::NodeTemplate::MathExpression
        {
            let painted = self.previewed_node(node, state);
            let drawn = painted.as_ref().unwrap_or(node);
            if let Some(row) =
                BlueprintPaint::value_rect(drawn, self.node_position(node), origin, scale)
            {
                let (rect, radius) = if matches!(
                    drawn.template,
                    blueprint_editor::NodeTemplate::Branch
                        | blueprint_editor::NodeTemplate::Boolean
                ) {
                    let track = BlueprintPaint::boolean_switch_rect(row, scale);
                    (track, track.height() * 0.5)
                } else {
                    (row, (4. * scale).max(3.))
                };
                renderer.draw_rounded_rect(
                    rect,
                    radius,
                    Some(self.colors().palette.accent.with_alpha(24)),
                    Some(stroke(
                        self.colors().palette.accent.with_alpha(230),
                        (1.4 * scale).max(1.),
                    )),
                );
            }
        }
        if let Some(node) = self.hover.hovered_flow_add.and_then(|node| document.node(node)) {
            let painted = self.previewed_node(node, state);
            let drawn = painted.as_ref().unwrap_or(node);
            if let Some(rect) =
                BlueprintPaint::flow_add_pin_rect(drawn, self.node_position(node), origin, scale)
            {
                renderer.draw_rounded_rect(
                    rect,
                    (4. * scale).max(3.),
                    Some(self.colors().palette.accent.with_alpha(32)),
                    Some(stroke(
                        self.colors().palette.accent.with_alpha(230),
                        (1.4 * scale).max(1.),
                    )),
                );
            }
        }
        // 所选节点在自己的节点绘制阶段、Pin 之前绘制亮边和外发光；
        // 此处不能再加全局边框，否则会破坏文档节点层次顺序。
    }

    /// 仅重绘受选区/悬停边框或高亮连线覆盖的少数节点引脚，避免每帧扫描全图重建空间索引。
    pub(super) fn draw_targeted_pin_overlay(
        &self,
        renderer: &mut Renderer,
        document: &Arc<BlueprintEditor>,
        selection: &[NodeId],
        origin: Vec2,
        scale: f32,
        fused_pin: Option<(NodeId, usize)>,
    ) {
        let mut affected: BTreeSet<NodeId> = BTreeSet::new();
        if self.render_caches.cache_presented.get() {
            affected.extend(selection.iter().copied());
        }
        if let Some(node) = self.hover.hovered_node {
            affected.insert(node);
        }
        if let Some(wire) = self.hover.hovered_wire {
            affected.insert(wire.from_node);
            affected.insert(wire.to_node);
        }
        if let Some((to_node, pin_id)) = self.state.borrow().selection.selected_wire
            && let Some(to_pin) = document.node(to_node).and_then(|node| node.pin_index(pin_id))
            && let Some(edge) = document
                .connections
                .iter()
                .find(|edge| edge.to_node == to_node && edge.to_pin == to_pin)
        {
            affected.insert(edge.from_node);
            affected.insert(edge.to_node);
        }
        for &((node, _), motion) in &self.hover.pin_hover.tracks {
            if motion.hover() > 0. {
                affected.insert(node);
            }
        }
        if affected.is_empty() {
            return;
        }
        let scope = self.state.borrow().org.group_scope;
        let cull_margin = (24.0 * scale).max(16.0);
        let expanded_viewport = Rect::from_min_max(
            self.bounds.min - Vec2::splat(cull_margin),
            self.bounds.max + Vec2::splat(cull_margin),
        );
        let preview = self.wire_preview(document);
        let mut fallback_connected: Option<BTreeSet<(NodeId, usize)>> = None;
        for (index, node) in self.stacked_nodes(document) {
            if !affected.contains(&node.id)
                || !crate::organization_view::node_visible(document, scope, node.id)
            {
                continue;
            }
            let rect = self.node_rect(node, origin, scale);
            if !rects_overlap(rect, expanded_viewport) {
                continue;
            }
            let position = self.node_position(node);
            let painted = {
                let state = self.state.borrow();
                self.previewed_node(node, &state)
            };
            let drawn = painted.as_ref().unwrap_or(node);
            let cached_pins: Option<Vec<usize>> = self
                .render_caches
                .pan_cache
                .borrow()
                .connected_pins(document, preview, node.id)
                .map(|pins| pins.to_vec());
            let connected_set = if cached_pins.is_some() {
                None
            } else {
                Some(fallback_connected.get_or_insert_with(|| {
                    presented_edges(document, preview)
                        .flat_map(|edge| [(edge.from_node, edge.from_pin), (edge.to_node, edge.to_pin)])
                        .collect()
                }))
            };
            for pin_index in 0..drawn.pin_count() {
                if BlueprintPaint::hidden_print_pin(drawn, pin_index)
                    || fused_pin == Some((node.id, pin_index))
                {
                    continue;
                }
                if self.pin_is_covered_by_later_node(
                    document,
                    index,
                    node,
                    position,
                    pin_index,
                    (origin, scale),
                ) {
                    continue;
                }
                if let Some(pins) = cached_pins.as_ref() {
                    let is_connected = pins.contains(&pin_index);
                    if let (Some(pin), Some(center)) = (
                        drawn.pin(pin_index),
                        BlueprintPaint::pin_screen_position(drawn, position, pin_index, origin, scale),
                    ) {
                        BlueprintPaint::draw_pin_marker(
                            self.colors(),
                            renderer,
                            center,
                            pin.data_type,
                            is_connected,
                            scale,
                            2.3,
                            0.,
                        );
                    }
                } else if let Some(connected) = connected_set.as_deref() {
                    BlueprintPaint::draw_themed_pin_with_pin_state(
                        self.colors(),
                        renderer,
                        connected,
                        self.bounds,
                        drawn,
                        position,
                        (origin, scale),
                        pin_index,
                    );
                }
            }
        }
    }

    pub(super) fn draw_pin_overlay(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        origin: Vec2,
        scale: f32,
        fused_pin: Option<(NodeId, usize)>,
    ) {
        let connected: BTreeSet<_> = presented_edges(document, self.wire_preview(document))
            .flat_map(|edge| [(edge.from_node, edge.from_pin), (edge.to_node, edge.to_pin)])
            .collect();
        let scope = self.state.borrow().org.group_scope;
        let cull_margin = (24.0 * scale).max(16.0);
        let expanded_viewport = Rect::from_min_max(
            self.bounds.min - Vec2::splat(cull_margin),
            self.bounds.max + Vec2::splat(cull_margin),
        );
        let mut visible_indices: Vec<usize> = Vec::new();
        let mut visible_rects: Vec<Rect> = Vec::new();
        for (index, node) in self.stacked_nodes(document) {
            if !crate::organization_view::node_visible(document, scope, node.id) {
                continue;
            }
            let rect = self.node_rect(node, origin, scale);
            if rects_overlap(rect, expanded_viewport) {
                visible_indices.push(index);
                visible_rects.push(rect);
            }
        }
        if visible_indices.is_empty() {
            return;
        }
        let spatial_index = crate::spatial_index::CanvasSpatialIndex::build(visible_rects);
        for &index in &visible_indices {
            let node = &document.nodes[index];
            let position = self.node_position(node);
            let painted = {
                let state = self.state.borrow();
                self.previewed_node(node, &state)
            };
            let drawn = painted.as_ref().unwrap_or(node);
            for pin_index in 0..drawn.pin_count() {
                if BlueprintPaint::hidden_print_pin(drawn, pin_index) || fused_pin == Some((node.id, pin_index)) {
                    continue;
                }
                if let Some(pin_bounds) =
                    BlueprintPaint::pin_screen_bounds(drawn, position, pin_index, origin, scale)
                {
                    let covered = spatial_index
                        .query_rect(pin_bounds)
                        .into_iter()
                        .any(|hit| self.node_above(document, visible_indices[hit], index));
                    if covered {
                        continue;
                    }
                }
                BlueprintPaint::draw_themed_pin_with_pin_state(
                    self.colors(),
                    renderer,
                    &connected,
                    self.bounds,
                    drawn,
                    position,
                    (origin, scale),
                    pin_index,
                );
            }
        }
    }

    pub(super) fn pin_is_covered_by_later_node(
        &self,
        document: &BlueprintEditor,
        index: usize,
        node: &BlueprintNode,
        position: Vec2,
        pin_index: usize,
        transform: (Vec2, f32),
    ) -> bool {
        let (origin, scale) = transform;
        let painted = {
            let state = self.state.borrow();
            self.previewed_node(node, &state)
        };
        let drawn = painted.as_ref().unwrap_or(node);
        let Some(pin_bounds) =
            BlueprintPaint::pin_screen_bounds(drawn, position, pin_index, origin, scale)
        else {
            return false;
        };
        if self.ensure_node_spatial_cache(document, scale) {
            let local_bounds =
                Rect::from_min_max(pin_bounds.min - origin, pin_bounds.max - origin);
            return self
                .render_caches
                .node_spatial
                .borrow()
                .query_rect(local_bounds)
                .into_iter()
                .any(|hit| {
                    self.node_above(document, hit, index)
                        && document.nodes.get(hit).is_some_and(|front| {
                            rects_overlap(pin_bounds, self.node_rect(front, origin, scale))
                        })
                });
        }
        let scope = self.state.borrow().org.group_scope;
        self.stacked_nodes(document).rev().take_while(|(i, _)| *i != index).any(|(_, front)| {
            crate::organization_view::node_visible(document, scope, front.id)
                && rects_overlap(pin_bounds, self.node_rect(front, origin, scale))
        })
    }

    pub(super) fn draw_hovered_pins(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        origin: Vec2,
        scale: f32,
        fused_pin: Option<(NodeId, usize)>,
    ) {
        for &(pin, motion) in &self.hover.pin_hover.tracks {
            if motion.hover() > 0. {
                self.draw_pin_hover(
                    renderer,
                    document,
                    pin,
                    (origin, scale),
                    motion.hover(),
                    fused_pin,
                );
            }
        }
    }

    pub(super) fn draw_pin_hover(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        (id, pin_id): PinEndpoint,
        (origin, scale): (Vec2, f32),
        strength: f32,
        fused_pin: Option<(NodeId, usize)>,
    ) {
        let Some((order, node)) = document
            .nodes
            .iter()
            .enumerate()
            .find(|(_, node)| node.id == id)
        else {
            return;
        };
        let Some(index) = node.pin_index(pin_id) else {
            return;
        };
        if self.hidden_pin(node, index) || fused_pin == Some((id, index)) {
            return;
        }
        let Some(pin) = node.pin(index) else { return };
        let scope = self.state.borrow().org.group_scope;
        if crate::organization_view::node_visible(document, scope, id) {
            if self.pin_is_covered_by_later_node(
                document,
                order,
                node,
                self.node_position(node),
                index,
                (origin, scale),
            ) {
                return;
            }
            let connected = presented_edges(document, self.wire_preview(document))
                .any(|edge| edge_touches_pin(&edge, (id, index)));
            let painted = {
                let state = self.state.borrow();
                self.previewed_node(node, &state)
            };
            let drawn = painted.as_ref().unwrap_or(node);
            let Some(center) = BlueprintPaint::pin_screen_position(
                drawn,
                self.node_position(node),
                index,
                origin,
                scale,
            ) else {
                return;
            };
            BlueprintPaint::draw_pin_marker(
                self.colors(),
                renderer,
                center,
                pin.data_type,
                connected,
                scale,
                2.3,
                strength,
            );
        } else if let Some(center) =
            crate::organization_view::projected_pin(document, scope, id, index, origin, scale)
        {
            if crate::organization_view::group_for_node(document, scope, id).is_some() {
                let radius = (4. * scale).max(2.);
                let rect =
                    Rect::from_min_max(center - Vec2::splat(radius), center + Vec2::splat(radius));
                let color = self.colors().pin(pin.data_type);
                BlueprintPaint::draw_pin_glow(renderer, rect, radius, color, scale, strength);
                renderer.draw_circle(center, radius, Some(color), None);
            } else {
                BlueprintPaint::draw_pin_marker(
                    self.colors(),
                    renderer,
                    center,
                    pin.data_type,
                    true,
                    scale,
                    2.0,
                    strength,
                );
            }
        }
    }

    pub(super) fn hit_pin(
        &self,
        document: &BlueprintEditor,
        point: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<(NodeId, usize)> {
        if !contains(self.bounds, point) {
            return None;
        }
        let scope = self.state.borrow().org.group_scope;
        let pad = 16.0;
        // 无折叠分组且无瞬态几何偏移时，直接用持久化空间索引缩小到指针附近 16px 内的候选节点。
        if document.presentation.groups.is_empty() && self.ensure_node_spatial_cache(document, scale) {
            let local_point = point - origin;
            let query = Rect::from_min_max(
                local_point - Vec2::splat(pad),
                local_point + Vec2::splat(pad),
            );
            let candidates = self.render_caches.node_spatial.borrow().query_rect(query);
            return candidates.into_iter().rev().find_map(|order| {
                let node = document.nodes.get(order)?;
                let pos = self.node_position(node);
                (0..node.pin_count())
                    .filter_map(|pin| {
                        if self.hidden_pin(node, pin) {
                            return None;
                        }
                        let distance =
                            (self.pin_position(node, pin, origin, scale) - point).length_squared();
                        (distance <= 12_f32.powi(2)
                            && !self.pin_is_covered_by_later_node(
                                document,
                                order,
                                node,
                                pos,
                                pin,
                                (origin, scale),
                            ))
                            .then_some((pin, distance))
                    })
                    .min_by(|(_, left), (_, right)| left.total_cmp(right))
                    .map(|(pin, _)| (node.id, pin))
            });
        }
        self.stacked_nodes(document).rev().find_map(|(order, node)| {
            let node_visible = crate::organization_view::node_visible(document, scope, node.id);
            if node_visible {
                let rect = self.node_rect(node, origin, scale);
                if point.x < rect.min.x - pad
                    || point.x > rect.max.x + pad
                    || point.y < rect.min.y - pad
                    || point.y > rect.max.y + pad
                {
                    return None;
                }
            }
            (0..node.pin_count())
                .filter_map(|pin| {
                    if node_visible && self.hidden_pin(node, pin) {
                        return None;
                    }
                    if !node_visible
                        && crate::organization_view::projected_pin(
                            document, scope, node.id, pin, origin, scale,
                        )
                        .is_none()
                    {
                        return None;
                    }
                    let distance =
                        (self.pin_position(node, pin, origin, scale) - point).length_squared();
                    (distance <= 12_f32.powi(2)
                        && (!node_visible || !self.pin_is_covered_by_later_node(
                            document, order, node, self.node_position(node), pin, (origin, scale),
                        )))
                        .then_some((pin, distance))
                })
                .min_by(|(_, left), (_, right)| left.total_cmp(right))
                .map(|(pin, _)| (node.id, pin))
        })
    }
    pub(super) fn hit_wire(
        &self,
        document: &Arc<BlueprintEditor>,
        point: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<(NodeId, usize)> {
        // 选择和断开仍以输入 Pin 为单位，悬停单独使用精确命中边。
        self.hit_wire_edge(document, point, origin, scale)
            .map(|edge| (edge.to_node, edge.to_pin))
    }

    pub(super) fn hit_wire_edge(
        &self,
        document: &Arc<BlueprintEditor>,
        point: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<BlueprintConnection> {
        if !contains(self.bounds, point) {
            return None;
        }
        let moving = {
            let state = self.state.borrow();
            let ids = self.transient_nodes(&state);
            ids.into_iter()
                .filter_map(|id| document.node(id).map(|node| (id, self.node_position(node))))
                .collect::<Vec<_>>()
        };
        let mut cache = self.render_caches.wire_hit_cache.borrow_mut();
        let state = self.state.borrow();
        if !cache.prepare_many_scope(
            document,
            scale,
            &moving,
            state.org.group_scope,
            state.pending_route(),
        ) {
            return None;
        }
        // 捕获的断开操作仍需原目标校验释放；已提交删除不同于按下草稿，不应继续可点击。
        let preview = self.state.borrow().pending.pending_wire.as_ref().and_then(|p| {
            WirePreview::resolve(
                document,
                &p.kind,
                self.state
                    .borrow()
                    .inspector.inspector_metadata
                    .as_ref()
                    .map(|metadata| metadata.definition.as_ref()),
            )
        });
        cache.hit(point - origin, preview)
    }

    pub(super) fn wire_candidates_in_range(
        &self,
        document: &BlueprintEditor,
        source_node: NodeId,
        source_pin: usize,
        pointer: Vec2,
        (origin, scale): (Vec2, f32),
        snap_radius: f32,
    ) -> Vec<WireCandidate> {
        if !contains(self.bounds, pointer) {
            return Vec::new();
        }
        let Some(source) = document.node(source_node).and_then(|n| n.pin(source_pin)) else {
            return Vec::new();
        };
        let (scope, definition) = {
            let state = self.state.borrow();
            (
                state.org.group_scope,
                state
                    .inspector
                    .inspector_metadata
                    .as_ref()
                    .map(|metadata| metadata.definition.clone()),
            )
        };
        let candidate_orders: Vec<usize> = if document.presentation.groups.is_empty()
            && self.ensure_node_spatial_cache(document, scale)
        {
            let local_pointer = pointer - origin;
            let pad = snap_radius + (16.0 * scale).max(16.0);
            let query = Rect::from_min_max(
                local_pointer - Vec2::splat(pad),
                local_pointer + Vec2::splat(pad),
            );
            self.render_caches
                .node_spatial
                .borrow()
                .query_rect(query)
                .into_iter()
                .rev()
                .collect()
        } else {
            self.stacked_nodes(document).rev().map(|(i, _)| i).collect()
        };
        let mut results = Vec::new();
        for order in candidate_orders {
            let Some(node) = document.nodes.get(order) else {
                continue;
            };
            let node_visible = crate::organization_view::node_visible(document, scope, node.id);
            let node_pos = node_visible.then(|| self.node_position(node));
            for pin in 0..node.pin_count() {
                if node_visible && self.hidden_pin(node, pin) {
                    continue;
                }
                if !node_visible
                    && crate::organization_view::projected_pin(
                        document, scope, node.id, pin, origin, scale,
                    )
                    .is_none()
                {
                    continue;
                }
                let Some(target) = node.pin(pin) else {
                    continue;
                };
                let position = self.pin_position(node, pin, origin, scale);
                let distance = position.distance(pointer);
                if distance > snap_radius
                    || !distance.is_finite()
                    || (node_visible
                        && self.pin_is_covered_by_later_node(
                            document,
                            order,
                            node,
                            node_pos.unwrap_or(node.position),
                            pin,
                            (origin, scale),
                        ))
                {
                    continue;
                }
                results.push(WireCandidate {
                    contour: crate::blueprint_paint::Contact::marker(
                        position,
                        target.data_type,
                        scale,
                        !node_visible,
                        !node_visible
                            && crate::organization_view::group_for_node(document, scope, node.id)
                                .is_some(),
                    ),
                    node: node.id,
                    pin,
                    position,
                    distance,
                    data_type: target.data_type,
                    compatible: match (source.direction, target.direction) {
                        (PinDirection::Output, PinDirection::Input) => {
                            wire_feedback::pin_types_compatible(
                                definition.as_deref(),
                                target.data_type,
                                source.data_type,
                            )
                        }
                        (PinDirection::Input, PinDirection::Output) => {
                            wire_feedback::pin_types_compatible(
                                definition.as_deref(),
                                source.data_type,
                                target.data_type,
                            )
                        }
                        _ => false,
                    },
                });
            }
        }
        results
    }

    pub(super) fn wire_candidate(
        &self,
        document: &BlueprintEditor,
        source_node: NodeId,
        source_pin: usize,
        pointer: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<WireCandidate> {
        let radius = crate::blueprint_paint::WireFusion::range_for_scale(scale);
        self.wire_candidates_in_range(
            document,
            source_node,
            source_pin,
            pointer,
            (origin, scale),
            radius,
        )
        .into_iter()
        .filter(|c| c.node != source_node)
        .min_by(|a, b| {
            b.compatible
                .cmp(&a.compatible)
                .then_with(|| a.distance.total_cmp(&b.distance))
        })
    }

    /// 选择绘制目标，视觉感应范围不参与连接命令的资格判断。
    pub(super) fn wire_visual_candidate(
        &self,
        document: &BlueprintEditor,
        source: (NodeId, usize),
        pointer: Vec2,
        (origin, scale): (Vec2, f32),
        tuning: PinEffectsTuning,
        target: WireVisualTarget,
    ) -> (
        Option<WireCandidate>,
        Vec2,
        Option<crate::blueprint_paint::Repulsion>,
    ) {
        use crate::blueprint_paint::WireFusion;

        let Some(pin) = document.node(source.0).and_then(|node| node.pin(source.1)) else {
            return (None, pointer, None);
        };
        let fusion = tuning.fusion.for_pin(pin.data_type);
        let attraction = WireFusion::scaled_range(fusion.range, scale);
        let repulsion = tuning.repulsion.range * scale;
        let candidates = self.wire_candidates_in_range(
            document,
            source.0,
            source.1,
            pointer,
            (origin, scale),
            attraction.max(repulsion + 12. * scale + 2.),
        );
        let available = candidates.iter().copied().filter(|c| c.node != source.0);
        let compatible = available
            .clone()
            .filter(|c| c.compatible && c.distance <= attraction)
            .min_by(|a, b| a.distance.total_cmp(&b.distance));
        let nearest = available
            .clone()
            .filter(|c| !c.compatible && c.distance <= repulsion)
            .min_by(|a, b| a.distance.total_cmp(&b.distance));
        let primary = match target {
            WireVisualTarget::Fixed(node, pin) => available.clone().find(|c| {
                (c.node, c.pin) == (node, pin)
                    && c.distance <= if c.compatible { attraction } else { repulsion }
            }),
            WireVisualTarget::Drag | WireVisualTarget::Nearest => compatible
                .filter(|c| {
                    nearest.is_none()
                        || (pin.data_type == blueprint_editor::PinType::Flow
                            && nearest.is_some_and(|n| c.distance < n.distance))
                        || WireFusion::at_with_config(c.distance, scale, fusion).connected
                        || (matches!(target, WireVisualTarget::Nearest)
                            && nearest.is_some_and(|n| c.distance < n.distance))
                })
                .or(nearest),
        };
        let Some(primary) = primary else {
            return (None, pointer, None);
        };
        let mut tip = pointer;
        if primary.compatible {
            tip = WireFusion::magnetic_tip_with_config(
                pointer,
                primary.position,
                scale,
                fusion,
            );
            if !WireFusion::at_with_config(tip.distance(primary.position), scale, fusion)
                .connected
            {
                return (Some(primary), tip, None);
            }
        }

        // Sense from the displayed droplet after magnetic pull. The compatible
        // target stays in the obstacle set but never contributes brush pressure.
        let nearby = available.filter(|c| !c.compatible && c.position.distance(tip) <= repulsion);
        let by_tip = |a: &WireCandidate, b: &WireCandidate| {
            a.position
                .distance(tip)
                .total_cmp(&b.position.distance(tip))
        };
        let first = if primary.compatible {
            nearby.clone().min_by(by_tip)
        } else {
            Some(primary)
        };
        let Some(first) = first else {
            return (Some(primary), tip, None);
        };
        let second = nearby.filter(|c| *c != first).min_by(by_tip);
        let solve = |position| {
            crate::blueprint_paint::Repulsion::solve(
                position,
                first.contour,
                second.map(|c| c.contour),
                scale,
                tuning.repulsion,
                candidates.iter().map(|c| c.contour),
                primary.compatible.then_some(fusion.cursor_radius),
            )
        };
        let mut effect = solve(tip);
        if primary.compatible {
            // Crossing a repelling pin can project the droplet onto its far side.
            // Keep contact on the side facing the connected pin in that case.
            let connected = |p: Vec2| {
                WireFusion::at_with_config(p.distance(primary.position), scale, fusion)
                    .connected
            };
            if !connected(effect.tip) {
                let facing = solve(first.position.lerp(primary.position, 0.01));
                if !connected(facing.tip) {
                    return (Some(primary), tip, None);
                }
                effect = facing;
            }
            effect.strength *= tuning.repulsion.fusion_pressure / 100.;
        }
        (Some(primary), effect.tip, Some(effect))
    }
    pub(super) fn zoom_at(&mut self, point: Vec2, delta: f32, d: &BlueprintEditor) {
        self.zoom_by(point, (delta * 0.002).exp(), d);
    }
    pub(super) fn zoom_by(&mut self, point: Vec2, factor: f32, d: &BlueprintEditor) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        if (factor - 1.).abs() <= f32::EPSILON {
            return;
        }
        // 回弹中的渲染原点扣除了越界量，缩放也要沿用同一个屏幕锚点。
        self.camera.pan -= self.pan_overscroll(d);
        self.camera.cancel_animations();
        let (old_origin, old_scale) = self.transform(d);
        let next_scale = (old_scale * factor).clamp(MIN_CANVAS_ZOOM, MAX_CANVAS_ZOOM);
        // `zoom` 相对缓存自动适配基线；限制实际比例，使较小适配基线下的 100% 仍是 1:1。
        self.camera.zoom *= next_scale / old_scale;
        let (new_origin, new_scale) = self.transform(d);
        self.camera.pan += point - new_origin - (point - old_origin) * (new_scale / old_scale);
        self.dirty = true;
    }

    pub(super) fn sync_graph_navigation(&mut self) {
        if !matches!(self.kind, Kind::Canvas) {
            return;
        }
        let key = self
            .state
            .borrow()
            .author.context
            .or(self.state.borrow().author.author_context)
            .map(BlueprintEditContext::view_key);
        // 作者上下文临时不可用不能重置正在交互的相机。
        let Some(key) = key else {
            return;
        };
        if self.camera.graph_view_key == Some(key) {
            return;
        }
        if let Some(previous) = self.camera.graph_view_key {
            if self.camera.graph_navigation.len() >= 128
                && !self.camera.graph_navigation.contains_key(&previous)
                && let Some(oldest) = self.camera.graph_navigation.keys().next().copied()
            {
                self.camera.graph_navigation.remove(&oldest);
            }
            self.camera.graph_navigation
                .insert(previous, (self.camera.pan, self.camera.zoom));
        }
        (self.camera.pan, self.camera.zoom) = self
            .camera.graph_navigation
            .get(&key)
            .copied()
            .unwrap_or((Vec2::ZERO, 1.));
        self.camera.graph_view_key = Some(key);
        self.camera.navigation = Default::default();
        self.camera.fitted.set(None);
        self.camera.cancel_animations();
        self.camera.focus_pulse = None;
        self.camera.hovered_return_pill = false;
        self.state.borrow_mut().viewport.pan_inertia_active = false;
        self.cancel_pointer_intents(true);
        self.interaction.release_pointer_pending |= self.interaction.gesture.is_some() || self.interaction.drag.is_some();
        self.interaction.gesture = None;
        self.interaction.drag = None;
        self.interaction.released_fusion = None;
        self.interaction.retracting_wires.clear();
        self.inline_editor.last_value_click = None;
        self.cancel_field();
        self.clear_hover();
        self.hover.pin_hover = PinHover::default();
        self.dirty = true;
    }

    pub(super) fn apply_requested_zoom(&mut self) {
        self.sync_graph_navigation();
        if !matches!(self.kind, Kind::Canvas) {
            return;
        }
        let (request, context, document) = {
            let mut state = self.state.borrow_mut();
            (
                state.viewport.requested_zoom.take(),
                state.author.context,
                state.author.document.clone(),
            )
        };
        let Some(request) = request else {
            return;
        };
        if request.geometry.widget != self.id
            || request.geometry.bounds != self.bounds
            || context != Some(request.geometry.context)
            || self.bounds.width() <= 0.
            || self.bounds.height() <= 0.
        {
            return;
        }
        let Some(document) = document else {
            return;
        };
        self.cancel_pointer_intents(false);
        self.interaction.release_pointer_pending |= self.interaction.gesture.is_some() || self.interaction.drag.is_some();
        self.interaction.gesture = None;
        self.interaction.drag = None;
        self.clear_hover();
        let current = self.transform(&document).1;
        let center = (self.bounds.min + self.bounds.max) * 0.5;
        self.zoom_by(center, request.factor / current, &document);
        self.state.borrow_mut().viewport.pan_inertia_active = false;
    }
}
