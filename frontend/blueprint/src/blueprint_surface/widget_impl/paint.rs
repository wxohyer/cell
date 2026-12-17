//! 按展示代次绘制视图。只有基础节点和连线参与平移缓存，动态反馈保持独立层序。

use super::*;

mod debug;
mod wires;

struct CanvasFrame<'a> {
    state: &'a State,
    document: &'a Arc<BlueprintEditor>,
    origin: Vec2,
    scale: f32,
}

impl View {
    pub(super) fn paint_surface(&self, r: &mut Renderer) {
        self.publish_geometry();
        self.interaction.previous_edge_origin.set(None);
        self.publish_organization_controls();
        self.publish_organization_properties_controls();
        self.render_caches.cache_presented.set(false);
        self.render_caches.gpu_presented.set(false);
        let s = self.state.borrow();
        self.painted.set(s.epoch);
        self.painted_debug.set(s.debug_surface.debug.epoch);
        self.painted_pin_effects.set(s.pin_effects.epoch);
        r.push_clip(self.bounds);
        match self.kind {
            Kind::Hierarchy => self.paint_hierarchy(r, &s),
            Kind::Canvas => r.render_live_region(|r| {
                r.draw_rect(
                    self.bounds,
                    Some(self.colors().grid_style().background),
                    None,
                );
                if let Some(document) = &s.author.document {
                    let (raw_origin, scale) = self.transform(document);
                    let overscroll = self.pan_overscroll(document);
                    let origin = raw_origin - overscroll;
                    let stretch = camera_motion::CanvasStretchTransform::from_overscroll(
                        self.bounds,
                        overscroll,
                    );
                    let _ = r.render_stretched_clipped(
                        self.bounds,
                        stretch.pivot,
                        stretch.scale,
                        |r| {
                            r.draw_external_image(
                                s.viewport.grid.image,
                                self.bounds,
                                Color32::white(),
                            );
                            self.paint_canvas(
                                r,
                                &CanvasFrame {
                                    state: &s,
                                    document,
                                    origin,
                                    scale,
                                },
                            );
                        },
                    );
                    self.paint_wire_insertion(r, document);
                    self.paint_return_to_nodes_pill(r, document);
                    if let Some(rect) = self.start_hint_rect(document) {
                        let palette = self.colors().palette;
                        r.draw_rounded_rect(
                            rect,
                            6.,
                            Some(palette.surface),
                            Some(stroke(palette.border, 1.)),
                        );
                        r.draw_text(
                            rect.min + Vec2::new(12., 7.),
                            "从执行引脚拖出添加节点，或右键空白处搜索",
                            palette.text,
                            13.,
                            None,
                        );
                        r.draw_text(
                            rect.min + Vec2::new(12., 28.),
                            "单按 F 聚焦　·　按住 F 点击空白处创建 ForEach",
                            palette.muted,
                            12.,
                            None,
                        );
                        r.draw_text(
                            rect.min + Vec2::new(rect.width() - 34., 7.),
                            "关闭",
                            palette.accent,
                            12.,
                            None,
                        );
                    }
                } else {
                    r.draw_external_image(s.viewport.grid.image, self.bounds, Color32::white());
                }
                if let Some(point) = s.viewport.disconnect_cursor {
                    r.draw_icon(
                        &cell_icons::builtin::editor::PIN_DISCONNECT,
                        disconnect_icon_rect(point),
                        self.colors().palette.danger,
                    );
                }
                self.org.organization_controls.render(r, self.colors());
                self.draw_organization_properties_controls(r);
            }),
        }
        r.pop_clip();
    }

    fn paint_hierarchy(&self, r: &mut Renderer, s: &State) {
        r.draw_rect(self.bounds, Some(self.colors().palette.surface), None);
        let p = self.bounds.min;
        self.text(r, p + Vec2::new(14., 12.), &s.status, 12.);
        if let Some(d) = &s.author.document {
            for (i, n) in d.nodes.iter().enumerate() {
                let y = 42. + i as f32 * 28. - self.camera.scroll;
                if y < 39. {
                    continue;
                }
                if p.y + y > self.bounds.max.y {
                    break;
                }
                if s.selection.selected_nodes.contains(&n.id) {
                    r.draw_rect(
                        Rect::from_min_max(
                            p + Vec2::new(4., y - 3.),
                            Vec2::new(self.bounds.max.x - 4., p.y + y + 23.),
                        ),
                        Some(self.colors().selection()),
                        None,
                    );
                }
                self.text(r, p + Vec2::new(38., y), &n.title, 13.);
            }
        }
        for (icon, rect, tint) in self.icons(s) {
            r.draw_icon(&icon, rect, tint);
        }
    }

    fn paint_canvas(&self, r: &mut Renderer, frame: &CanvasFrame<'_>) {
        let CanvasFrame {
            state: s,
            document: d,
            origin,
            scale,
        } = *frame;
        self.draw_organization_comments(r, d, origin, scale);
        let marquee_selection = self
            .interaction
            .marquee
            .as_ref()
            .map(|m| m.selection(self, d));
        let selection = marquee_selection
            .as_deref()
            .unwrap_or(&s.selection.selected_nodes);
        let effects = self.canvas_wire_effects(frame);
        self.paint_graph_base(r, frame, selection, &effects);
        self.paint_retracting_wires(r);
        self.draw_organization_groups(r, d, origin, scale);
        self.paint_debug_overlay(r, frame);
        self.paint_widget_labels(r, frame);
        self.paint_wire_feedback(r, frame, selection, effects);
        self.paint_alignment_guides(r, d, origin, scale);
        self.paint_duplicate_preview(r, d, origin, scale);
        s.pin_effects.dissolve.draw(
            r,
            self.bounds,
            origin,
            scale,
            s.pin_effects.tuning.dissolve,
            self.colors(),
        );
        if let Some(marquee) = &self.interaction.marquee {
            let tint = if marquee.crossing() {
                self.colors().palette.success
            } else {
                self.colors().palette.accent
            };
            r.draw_rect(
                marquee.rect(),
                Some(tint.with_alpha(36)),
                Some(stroke(tint, 1.)),
            );
        }
        self.paint_focus_pulse(r, d, origin, scale);
        self.vfx
            .paint(r, d, self.bounds, origin, scale, |node| self.node_rect(node, origin, scale));

    }

    fn paint_focus_pulse(&self, r: &mut Renderer, d: &BlueprintEditor, origin: Vec2, scale: f32) {
        let Some((node_id, elapsed)) = self.camera.focus_pulse else {
            return;
        };
        let group_scope = self.state.borrow().org.group_scope;
        if !crate::organization_view::node_visible(d, group_scope, node_id) {
            return;
        }
        let Some(node) = d.node(node_id) else {
            return;
        };
        let rect = self.node_rect(node, origin, scale);
        if !rects_overlap(rect, self.bounds) {
            return;
        }
        let t = (elapsed / camera_motion::FOCUS_PULSE_DURATION).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        let expand = 4.0 + 14.0 * eased;
        let alpha = ((1.0 - t).powi(2) * 210.0).round() as u8;
        if alpha == 0 {
            return;
        }
        let pulse_rect = Rect::from_min_max(
            rect.min - Vec2::splat(expand),
            rect.max + Vec2::splat(expand),
        );
        r.draw_rounded_rect(
            pulse_rect,
            10.0 * scale.clamp(0.6, 1.4),
            None,
            Some(stroke(self.colors().palette.accent.with_alpha(alpha), 2.0)),
        );
    }

    pub(crate) fn start_hint_rect(&self, document: &BlueprintEditor) -> Option<Rect> {
        let [entry] = document.nodes.as_slice() else {
            return None;
        };
        let state = self.state.borrow();
        if entry.template != blueprint_editor::NodeTemplate::BeginPlay
            || !matches!(self.kind, Kind::Canvas)
            || self.camera.dismissed_start_hint
            || self.bounds.width() < 388.
            || self.bounds.height() < 184.
            || self.interaction.gesture.is_some()
            || self.node_search.visible()
            || state.debug_surface.graph_trial
            || state.org.organization_layout.is_some()
            || !self.editable(state.author.context?)
        {
            return None;
        }
        let (origin, scale) = self.transform(document);
        let card = self.node_rect(entry, origin, scale);
        let min = self.bounds.min
            + Vec2::new(
                (self.bounds.width() - 360.) * 0.5,
                self.bounds.height() - 70.,
            );
        let hint = Rect::from_min_max(min, min + Vec2::new(360., 54.));
        (rects_overlap(card, self.bounds) && card.max.y + 16. < hint.min.y).then_some(hint)
    }

    fn paint_return_to_nodes_pill(&self, r: &mut Renderer, d: &BlueprintEditor) {
        if !self.return_pill_visible(d) {
            return;
        }
        let pill = camera_motion::return_to_nodes_pill_rect(self.bounds);
        if pill.width() <= 0.0 || pill.height() <= 0.0 {
            return;
        }
        let bg = if self.camera.hovered_return_pill {
            self.colors().selection().with_alpha(236)
        } else {
            self.colors().palette.surface.with_alpha(224)
        };
        let border = if self.camera.hovered_return_pill {
            self.colors().palette.accent.with_alpha(220)
        } else {
            self.colors().outline().with_alpha(165)
        };
        r.draw_rounded_rect(
            pill,
            pill.height() * 0.5,
            Some(bg),
            Some(stroke(border, 1.0)),
        );
        r.draw_text(
            pill.min + Vec2::new(22.0, 6.0),
            "回到节点 (F)",
            self.colors().palette.text,
            12.0,
            Some((pill.width() - 28.0).max(0.0)),
        );
    }

    fn paint_graph_base(
        &self,
        r: &mut Renderer,
        frame: &CanvasFrame<'_>,
        selection: &[NodeId],
        effects: &wires::WireEffects,
    ) {
        let CanvasFrame {
            state: s,
            document: d,
            origin,
            scale,
        } = *frame;
        let release = effects.release;
        let fused_pin = effects.fused_pin;
        let cacheable = !effects.previewing
            && fused_pin.is_none()
            && release.is_none()
            && s.org.organization_layout.is_none()
            && self.org.organization_region_draft.is_none()
            && !crate::organization_view::organization_active(d);
        let mut moving = self.transient_nodes(s);
        // 松手淡出期间也保留这些卡片的动态绘制，不能把亮框烘进静态缓存。
        moving.extend(self.vfx.grabbed_nodes().iter().copied().filter(|id| d.node(*id).is_some()));
        if cacheable
            && self.interaction.marquee.is_none()
            // 拖动缓存按作者顺序切片，临时置顶时走统一层序。
            && self.render_caches.pan_cache.borrow().front_print.is_none()
            && !moving.is_empty()
            && moving.iter().all(|id| d.node(*id).is_some())
        {
            self.draw_cached_node_move(r, d, s, origin, scale, &moving);
            return;
        }
        if cacheable
            && self.org.organization_point_draft.is_none()
            && (self.interaction.gesture.is_none()
                || matches!(
                    self.interaction.gesture,
                    Some(
                        Gesture::Disconnect { .. }
                            | Gesture::DisconnectWire { .. }
                            | Gesture::BooleanSwitch { .. }
                            | Gesture::Wire { .. }
                    )
                ))
            && s.pending.pending_field.is_none()
            && s.pending.pending_move.is_none()
            && self.interaction.deferred_drag.is_none()
            && self.interaction.queued_drags.is_empty()
            && !s.pin_effects.manual
            && s.pin_effects.preview.is_none()
            && !self.outline_is_occluded(d, selection, origin, scale)
            && self.prepare_pan_cache(r, frame)
        {
            self.paint_pan_cache(r, d, selection, origin, scale);
            return;
        }
        self.draw_connections(r, d, (origin, scale), None, release, WirePaint::Base);
        self.draw_connections(r, d, (origin, scale), None, release, WirePaint::PinHover);
        if let Some(effect) = release {
            let (from, to) = effect.wire_ends();
            BlueprintPaint::draw_themed_wire_at_scale(
                self.colors(),
                r,
                from,
                to,
                effect.data_type,
                1.,
                scale,
            );
        }
        if self.vfx.has_node_grab() {
            let scope = s.org.group_scope;
            for node in &d.nodes {
                if !crate::organization_view::node_visible(d, scope, node.id) {
                    continue;
                }
                let painted = self.previewed_node(node, s);
                let drawn = painted.as_ref().unwrap_or(node);
                let rect = self.node_rect(node, origin, scale);
                self.vfx.paint_node_grab_underlay(r, drawn, rect, scale);
            }
        }
        let skipped = fused_pin.map(|pin| std::collections::BTreeSet::from([pin]));
        self.draw_nodes_skipping_pins(
            r,
            d,
            selection,
            origin,
            scale,
            0..d.nodes.len(),
            skipped.as_ref(),
        );
    }

    fn paint_retracting_wires(&self, r: &mut Renderer) {
        for effect in &self.interaction.retracting_wires {
            if !self.retracting_wire_valid(effect) {
                continue;
            }
            let opacity = effect.opacity();
            for path in effect.retracted_paths() {
                BlueprintPaint::draw_wire_polyline(
                    self.colors(),
                    r,
                    &path,
                    effect.data_type,
                    opacity,
                    effect.scale,
                );
            }
        }
    }

    fn prepare_pan_cache(&self, r: &mut Renderer, frame: &CanvasFrame<'_>) -> bool {
        let CanvasFrame {
            state: s,
            document: d,
            scale,
            ..
        } = *frame;
        let preview = self.wire_preview(d);
        let icons = s.input_event_icons();
        let titles = s.variable_access_titles();
        let mut cache = self.render_caches.pan_cache.borrow_mut();
        cache.set_colors(self.colors());
        cache.prepare_selection_with_wires(
            r,
            d,
            // 代际用于请求重绘；选区高亮由动态覆盖层绘制，切换选区不重建静态底图。
            0,
            &[],
            scale,
            preview,
            icons,
            titles,
        )
    }

    fn paint_pan_cache(
        &self,
        r: &mut Renderer,
        d: &Arc<BlueprintEditor>,
        selection: &[NodeId],
        origin: Vec2,
        scale: f32,
    ) {
        self.render_caches.cache_presented.set(true);
        let has_hovered_wire = self
            .hover
            .pin_hover
            .has_connected_wire(d, self.wire_preview(d));
        if self
            .render_caches
            .pan_gpu
            .borrow()
            .ready_for(self.render_caches.pan_cache.borrow().mesh())
        {
            // Host 将不可变静态图与网格合成到带脏键缓存的目标；悬停连线仅在上方轻量叠绘，不再退回 CPU。
            self.render_caches.gpu_presented.set(true);
            if has_hovered_wire {
                self.draw_connections(r, d, (origin, scale), None, None, WirePaint::PinHover);
            }
        } else if has_hovered_wire {
            if !self
                .render_caches
                .pan_cache
                .borrow()
                .paint_with_wire_overlay(r, d, self.bounds, origin, |r| {
                    self.draw_connections(r, d, (origin, scale), None, None, WirePaint::PinHover)
                })
            {
                self.render_caches.cache_presented.set(false);
                self.draw_connections(r, d, (origin, scale), None, None, WirePaint::Base);
                self.draw_connections(r, d, (origin, scale), None, None, WirePaint::PinHover);
                self.draw_nodes(r, d, selection, origin, scale, 0..d.nodes.len());
            }
        } else {
            // 无窗口绘制和首个 GPU 帧保留 CPU 路径。
            if r.draw_mesh_translated_clipped(
                self.render_caches.pan_cache.borrow().mesh(),
                self.bounds,
                origin,
            )
            .is_err()
            {
                self.render_caches.cache_presented.set(false);
                self.draw_connections(r, d, (origin, scale), None, None, WirePaint::Base);
                self.draw_nodes(r, d, selection, origin, scale, 0..d.nodes.len());
            }
        }
    }

    fn paint_widget_labels(&self, r: &mut Renderer, frame: &CanvasFrame<'_>) {
        let CanvasFrame {
            state: s,
            document: d,
            origin,
            scale,
        } = *frame;
        if s.widget_refs.widget_reference_label_context.is_some()
            && s.widget_refs.widget_reference_label_context
                == s.author.context.or(s.author.author_context)
        {
            for node in &d.nodes {
                if !crate::organization_view::node_visible(d, s.org.group_scope, node.id) {
                    continue;
                }
                if let Some((label, missing)) = s.widget_refs.widget_reference_labels.get(&node.id)
                {
                    let rect = self.node_rect(node, origin, scale);
                    if !rects_overlap(rect, self.bounds) {
                        continue;
                    }
                    let display: String = label.chars().take(48).collect();
                    let node_size = self.node_size(node);
                    let label_origin = rect.min + Vec2::new(10., node_size.y - 20.) * scale;
                    let label_width = (node_size.x - 20.).max(0.) * scale;
                    r.push_clip(Rect::from_min_max(
                        label_origin,
                        label_origin + Vec2::new(label_width, 16. * scale),
                    ));
                    r.draw_text(
                        label_origin,
                        &display,
                        if *missing {
                            self.colors().palette.danger
                        } else {
                            self.colors().palette.muted
                        },
                        11. * scale,
                        Some(label_width),
                    );
                    r.pop_clip();
                }
            }
        }
    }
}
