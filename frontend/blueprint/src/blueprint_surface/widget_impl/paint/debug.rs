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
                let corner_radius = if BlueprintPaint::is_method_boundary(node.template) {
                    6.0 * scale
                } else {
                    7.0 * scale
                };
                BlueprintPaint::draw_debug_flowing_border(
                    r,
                    rect,
                    corner_radius,
                    scale,
                    self.debug_flow_phase,
                );
            }
        }
        let has_paused_node = s.debug_surface.debug.markers.values().any(|m| m.current);
        let connected_for_paused = has_paused_node.then(|| {
            presented_edges(d, self.wire_preview(d))
                .flat_map(|e| [(e.from_node, e.from_pin), (e.to_node, e.to_pin)])
                .collect::<std::collections::BTreeSet<_>>()
        });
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
                let corner_radius = if BlueprintPaint::is_get(node) {
                    rect.height() * 0.5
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
                    Some(stroke(Color32::from_rgb(255, 205, 82), border_width)),
                );
                if let Some(connected) = connected_for_paused.as_ref() {
                    let pos = self.node_position(node);
                    for pin_index in 0..node.pin_count() {
                        if self.hidden_pin(node, pin_index) {
                            continue;
                        }
                        BlueprintPaint::draw_themed_pin_with_pin_state(
                            self.colors(),
                            r,
                            connected,
                            self.bounds,
                            node,
                            pos,
                            (origin, scale),
                            pin_index,
                        );
                    }
                }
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
                let fill = Color32::from_rgb(235, 64, 76);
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
                let muted = Color32::from_rgb(139, 148, 162);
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
}
