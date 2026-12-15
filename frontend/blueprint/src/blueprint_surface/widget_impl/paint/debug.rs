//! 调试执行流、暂停边框和断点标记。

use super::*;

impl View {
    pub(super) fn paint_debug_overlay(&self, r: &mut Renderer, frame: &CanvasFrame<'_>) {
        let CanvasFrame {
            state: s,
            document: d,
            origin,
            scale,
        } = *frame;
        // 动态调试绘制不进入 NodeSlice 或平移/移动 Mesh。
        self.draw_debug_wire_pulses(r, d, origin, scale);
        if let Some(node) = s
            .debug_surface
            .debug
            .last_executed
            .and_then(|id| d.node(id))
            && !s
                .debug_surface
                .debug
                .markers
                .get(&node.id)
                .is_some_and(|marker| marker.current)
            && crate::organization_view::node_visible(d, s.org.group_scope, node.id)
        {
            let rect = self.node_rect(node, origin, scale);
            if rects_overlap(rect, self.bounds) {
                let corner_radius = if BlueprintPaint::is_get(node)
                    || BlueprintPaint::constant_size(node).is_some()
                {
                    BlueprintPaint::node_corner_radius(node, rect, scale)
                } else if BlueprintPaint::is_method_boundary(node.template) {
                    6.0 * scale
                } else {
                    7.0 * scale
                };
                BlueprintPaint::draw_debug_flowing_border(
                    r,
                    rect,
                    corner_radius,
                    scale,
                    (self.theme.motion.enabled && !self.theme.motion.reduced_motion)
                        .then_some(self.debug_flow_phase),
                    self.colors(),
                );
                self.paint_debug_node_pins(r, frame, node);
            }
        }
        for marker in s.debug_surface.debug.markers.values() {
            let Some(node) = d.node(marker.node) else {
                continue;
            };
            if !crate::organization_view::node_visible(d, s.org.group_scope, node.id) {
                continue;
            }
            let rect = self.node_rect(node, origin, scale);
            if !rects_overlap(rect, self.bounds) {
                continue;
            }
            let is_boundary = BlueprintPaint::is_method_boundary(node.template);
            if marker.current {
                // 暂停态直接将原节点自身圆角边框着色为黄色（不再外加直角框），并重绘引脚保持层序。
                let corner_radius = if BlueprintPaint::is_get(node)
                    || BlueprintPaint::constant_size(node).is_some()
                {
                    BlueprintPaint::node_corner_radius(node, rect, scale)
                } else if is_boundary {
                    6.0 * scale
                } else {
                    7.0 * scale
                };
                let border_width = (if is_boundary { 1.5 } else { 2.0 }) * scale;
                r.draw_rounded_rect(
                    rect,
                    corner_radius,
                    None,
                    Some(stroke(self.colors().palette.warning, border_width)),
                );
                self.paint_debug_node_pins(r, frame, node);
            }
            if !marker.configured {
                continue;
            }
            let radius = (5.5 * scale).clamp(3.8, 7.5);
            let header_height = if is_boundary {
                BlueprintPaint::interface_header_height(node.size.y) * scale
            } else {
                crate::blueprint_theme::BlueprintCanvasTheme::DEFAULT.node_header_height * scale
            };
            let center = Vec2::new(
                rect.max.x - radius - 8.0 * scale,
                rect.min.y + header_height * 0.5,
            );
            let badge =
                Rect::from_min_max(center - Vec2::splat(radius), center + Vec2::splat(radius));
            if marker.enabled {
                let fill = self
                    .colors()
                    .effect(self.theme.palette.danger, Color32::from_rgb(235, 64, 76));
                if marker.current {
                    // 走到断点暂停时边缘柔和发光，发光范围收敛紧凑。
                    let glow = eui::Shadow {
                        offset: Vec2::ZERO,
                        spread: (radius * 0.12).clamp(0.6, 1.3),
                        blur: (radius * 0.60).clamp(2.2, 4.2),
                        color: Color32::from_rgba_unmultiplied(255, 255, 255, 210),
                    };
                    r.draw_rounded_rect_with_shadow(badge, radius, Some(fill), None, Some(glow));
                } else {
                    // 未走到断点时显示黑色半透明描边框，不发光。
                    let rim = Color32::from_rgba_unmultiplied(0, 0, 0, 140);
                    r.draw_rounded_rect(
                        badge,
                        radius,
                        Some(fill),
                        Some(stroke(rim, (1.35 * scale).clamp(1.0, 2.2))),
                    );
                }
            } else {
                let muted = self
                    .colors()
                    .effect(self.theme.palette.muted, Color32::from_rgb(139, 148, 162));
                r.draw_rounded_rect(badge, radius, None, Some(stroke(muted, 1.8)));
                let bar_half = radius * 0.65;
                r.draw_rect(
                    Rect::from_min_max(
                        center - Vec2::new(bar_half, 0.9),
                        center + Vec2::new(bar_half, 0.9),
                    ),
                    Some(muted),
                    None,
                );
            }
        }
    }

    /// 节点轮廓经过左右边沿时仍须保留箭头、类型色和空心状态。
    fn paint_debug_node_pins(
        &self,
        r: &mut Renderer,
        frame: &CanvasFrame<'_>,
        node: &BlueprintNode,
    ) {
        let CanvasFrame {
            document,
            origin,
            scale,
            ..
        } = *frame;
        let preview = self.wire_preview(document);
        let cache = self.render_caches.pan_cache.borrow();
        let mut fallback;
        let connected = match cache.connected_pins(document, preview, node.id) {
            Some(pins) => pins,
            None => {
                // 组织视图等不走平移缓存的路径只取当前节点，避免每帧构造全图端口集合。
                fallback = presented_edges(document, preview)
                    .flat_map(|e| [(e.from_node, e.from_pin), (e.to_node, e.to_pin)])
                    .filter_map(|(id, pin)| (id == node.id).then_some(pin))
                    .collect::<Vec<_>>();
                fallback.sort_unstable();
                &fallback
            }
        };
        let Some(order) = document.nodes.iter().position(|n| n.id == node.id) else {
            return;
        };
        let pos = self.node_position(node);
        for index in 0..node.pin_count() {
            if self.hidden_pin(node, index)
                || self.pin_is_covered_by_later_node(
                    document,
                    order,
                    node,
                    pos,
                    index,
                    (origin, scale),
                )
            {
                continue;
            }
            let Some(pin) = node.pin(index) else {
                continue;
            };
            BlueprintPaint::draw_pin_marker(
                self.colors(),
                r,
                self.pin_position(node, index, origin, scale),
                pin.data_type,
                connected.binary_search(&index).is_ok(),
                scale,
                2.3,
                0.,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::{NodeTemplate, PinType};

    fn canvas(document: BlueprintEditor) -> (BlueprintViews, View) {
        let views = BlueprintViews::new();
        views.sync(Some(Arc::new(document)), None, String::new());
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.layout(Vec2::ZERO, Vec2::new(900., 600.));
        (views, view)
    }

    #[test]
    fn node_observations_never_light_data_wires_or_guess_a_branch() {
        let mut graph = BlueprintEditor::new();
        let value = graph.add_node(NodeTemplate::Float, Vec2::ZERO);
        let sum = graph.add_node(NodeTemplate::Add, Vec2::new(350., 0.));
        graph.connect(value, 0, sum, 0).unwrap();
        let branch = graph.add_node(NodeTemplate::Branch, Vec2::new(20., 250.));
        let print = graph.add_node(NodeTemplate::PrintString, Vec2::new(420., 250.));
        for (index, pin) in NodeTemplate::Branch.pins().iter().enumerate() {
            if pin.direction == PinDirection::Output && pin.data_type == PinType::Flow {
                graph.connect(branch, index, print, 0).unwrap();
            }
        }
        assert_eq!(graph.connections.len(), 3);
        let (views, mut view) = canvas(graph);
        for id in [value, sum, branch, print] {
            views.set_last_executed_node(Some(id));
        }
        view.update_frame(0.1, eui::MotionTheme::default());
        assert!(view.interaction.debug_wire_pulses.is_empty());
        assert!(!view.has_unseen_debug_transitions());
    }

    #[test]
    fn debug_pulses_keep_the_static_mesh_and_retire_on_reduced_motion_or_source_change() {
        let mut graph = BlueprintEditor::new();
        let event = graph.add_node(NodeTemplate::BeginPlay, Vec2::new(30., 100.));
        let print = graph.add_node(NodeTemplate::PrintString, Vec2::new(460., 100.));
        graph.connect(event, 0, print, 0).unwrap();
        let (views, mut view) = canvas(graph);
        let light = eui::Theme::light();
        view.apply_theme(&light);
        let mut atlas = eui::FontAtlas::default();
        view.render(&mut Renderer::new(&mut atlas, None));
        let base = view.render_caches.pan_cache.borrow().mesh().clone();
        assert!(!base.vertices.is_empty());

        views.set_last_executed_node(Some(event));
        views.set_last_executed_node(Some(print));
        view.update_frame(0.25, light.motion);
        let mut renderer = Renderer::new(&mut atlas, None);
        view.render(&mut renderer);
        let mesh = renderer.into_mesh();
        let crest = mesh.vertices.iter().rposition(|v| v.mode == -3.).unwrap();
        let flow = view.colors().pin(PinType::Flow);
        assert!(
            mesh.vertices[crest + 1..].iter().any(|v| v.color == flow),
            "调试光带上方须再画执行端口"
        );
        assert_eq!(view.interaction.debug_wire_pulses.len(), 1);
        assert!(Arc::ptr_eq(
            &base,
            view.render_caches.pan_cache.borrow().mesh()
        ));

        let reduced = light.with_reduced_motion(true);
        view.mark_clean();
        view.apply_theme(&reduced);
        assert!(view.dirty);
        assert!(view.interaction.debug_wire_pulses.is_empty());
        assert!(!view.widget_policy().needs_frame);
        let mut renderer = Renderer::new(&mut atlas, None);
        view.render(&mut renderer);
        assert!(renderer.into_mesh().vertices.iter().any(|v| {
            v.mode == -2. && v.color == Color32::from_rgba_unmultiplied(0, 115, 115, 230)
        }));
        assert!(Arc::ptr_eq(
            &base,
            view.render_caches.pan_cache.borrow().mesh()
        ));
        views.set_last_executed_node(Some(event));
        views.set_last_executed_node(Some(print));
        assert!(!view.widget_policy().needs_frame);
        view.apply_theme(&light);
        view.update_frame(0.01, light.motion);
        assert!(view.interaction.debug_wire_pulses.is_empty());

        views.set_last_executed_node(Some(event));
        views.set_last_executed_node(Some(print));
        view.update_frame(0.1, light.motion);
        assert_eq!(view.interaction.debug_wire_pulses.len(), 1);
        views.set_last_executed_node(None);
        view.update_frame(0.01, light.motion);
        assert!(!view.widget_policy().needs_frame);
        assert!(views.take_edit_actions().is_empty());
    }
}
