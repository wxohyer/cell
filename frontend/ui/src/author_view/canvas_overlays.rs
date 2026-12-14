//! 画布设计态覆盖层绘制：标尺、网格、拖拽重排占位框、对齐工具条、缩放条、间距测量、右键菜单与内联文本编辑。
use super::*;

pub(super) fn draw_canvas_ruler_label(r: &mut Renderer, origin: Vec2, value: f32, color: Color32, width: f32) {
    let text = canvas_ruler_value(value);
    let layout = r.layout_text_with_font(&text, 9.0, Vec2::ZERO, None, eui::FontId::default());
    let size = 9.0 * (width / layout.bounds.width().max(1.0)).min(1.0);
    // 精确坐标保持单行显示，并复用固定的字形光栅 LOD。
    r.draw_text_with_raster_lod(origin, &text, color, size, None, 9.0);
}


impl AuthorView {
    pub(super) fn draw_dashed_segment(r: &mut Renderer, start: Vec2, end: Vec2, color: Color32) {
        let delta = end - start;
        let length = delta.length();
        if !length.is_finite() || length <= f32::EPSILON {
            return;
        }
        let direction = delta / length;
        let mut offset = 0.0;
        while offset < length && offset < 4096.0 {
            let dash_end = (offset + 6.0).min(length);
            r.draw_polyline_aa(
                &[start + direction * offset, start + direction * dash_end],
                StrokeStyle::new(color, 1.0),
            );
            offset += 10.0;
        }
    }
    pub(super) fn draw_dashed_rect(r: &mut Renderer, bounds: Rect, color: Color32) {
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return;
        }
        Self::draw_dashed_segment(r, bounds.min, Vec2::new(bounds.max.x, bounds.min.y), color);
        Self::draw_dashed_segment(r, Vec2::new(bounds.max.x, bounds.min.y), bounds.max, color);
        Self::draw_dashed_segment(r, bounds.max, Vec2::new(bounds.min.x, bounds.max.y), color);
        Self::draw_dashed_segment(r, Vec2::new(bounds.min.x, bounds.max.y), bounds.min, color);
    }
    pub(super) fn render_canvas_grid(&self, r: &mut Renderer, s: &State, style: &CanvasStyle) {
        let viewport = self.bounds;
        let zoom = s.canvas.zoom;
        if !zoom.is_finite() || zoom <= 0.0 {
            return;
        }
        let step = canvas_grid_step(zoom);
        let render_pan = clamp_canvas_pan(s.canvas.pan, viewport, s.canvas.viewport, zoom, s.mode);
        let world_min = Vec2::new(-render_pan.x / zoom, -render_pan.y / zoom);
        let world_max = Vec2::new(
            (viewport.width() - render_pan.x) / zoom,
            (viewport.height() - render_pan.y) / zoom,
        );
        let first_x = (world_min.x / step).floor() - 1.0;
        let first_y = (world_min.y / step).floor() - 1.0;
        let count_x = ((world_max.x / step).ceil() - first_x)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        let count_y = ((world_max.y / step).ceil() - first_y)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        let origin = viewport.min + render_pan;
        let minor = style.minor;
        let major = style.major;
        let axis = style.axis;
        r.push_clip(viewport);
        for index in 0..=count_x {
            let grid_index = first_x + index as f32;
            let x = origin.x + grid_index * step * zoom;
            let is_axis = grid_index.abs() < 0.001;
            let is_major = (grid_index.rem_euclid(5.0)).abs() < 0.001;
            let color = if is_axis {
                axis
            } else if is_major {
                major
            } else {
                minor
            };
            let width = if is_axis {
                1.5
            } else if is_major {
                1.0
            } else {
                0.7
            };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(x - width * 0.5, viewport.min.y),
                    Vec2::new(x + width * 0.5, viewport.max.y),
                ),
                Some(color),
                None,
            );
        }
        for index in 0..=count_y {
            let grid_index = first_y + index as f32;
            let y = origin.y + grid_index * step * zoom;
            let is_axis = grid_index.abs() < 0.001;
            let is_major = (grid_index.rem_euclid(5.0)).abs() < 0.001;
            let color = if is_axis {
                axis
            } else if is_major {
                major
            } else {
                minor
            };
            let height = if is_axis {
                1.5
            } else if is_major {
                1.0
            } else {
                0.7
            };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(viewport.min.x, y - height * 0.5),
                    Vec2::new(viewport.max.x, y + height * 0.5),
                ),
                Some(color),
                None,
            );
        }
        r.pop_clip();
    }
    #[cfg(test)]
    pub(super) fn render_canvas_rulers(&self, r: &mut Renderer, s: &State, style: &CanvasStyle) {
        self.render_canvas_rulers_with_pan(r, s, style, s.canvas.pan);
    }

    pub(super) fn render_canvas_rulers_with_pan(
        &self,
        r: &mut Renderer,
        s: &State,
        style: &CanvasStyle,
        render_pan: Vec2,
    ) {
        let viewport = self.bounds;
        let zoom = s.canvas.zoom;
        if !zoom.is_finite() || zoom <= 0.0 {
            return;
        }
        let step = canvas_grid_step(zoom);
        let origin = viewport.min + render_pan;
        let top = Rect::from_min_max(
            viewport.min,
            Vec2::new(viewport.max.x, viewport.min.y + CANVAS_RULER_SIZE),
        );
        let left = Rect::from_min_max(
            viewport.min,
            Vec2::new(viewport.min.x + CANVAS_RULER_SIZE, viewport.max.y),
        );
        let ruler_fill = style.ruler;
        let ruler_line = style.ruler_line;
        let tick = style.tick;
        let text = style.ruler_text;
        r.push_clip(viewport);
        r.draw_rect(top, Some(ruler_fill), None);
        r.draw_rect(left, Some(ruler_fill), None);
        r.draw_rect(
            Rect::from_min_max(
                Vec2::new(viewport.min.x, viewport.min.y + CANVAS_RULER_SIZE - 1.0),
                Vec2::new(viewport.max.x, viewport.min.y + CANVAS_RULER_SIZE),
            ),
            Some(ruler_line),
            None,
        );
        r.draw_rect(
            Rect::from_min_max(
                Vec2::new(viewport.min.x + CANVAS_RULER_SIZE - 1.0, viewport.min.y),
                Vec2::new(viewport.min.x + CANVAS_RULER_SIZE, viewport.max.y),
            ),
            Some(ruler_line),
            None,
        );
        let world_min_x = (-render_pan.x + CANVAS_RULER_SIZE) / zoom;
        let world_max_x = (viewport.width() - render_pan.x) / zoom;
        let first_x = (world_min_x / step).floor() - 1.0;
        let count_x = ((world_max_x / step).ceil() - first_x)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        for index in 0..=count_x {
            let grid_index = first_x + index as f32;
            let x = origin.x + grid_index * step * zoom;
            if x < viewport.min.x + CANVAS_RULER_SIZE || x > viewport.max.x {
                continue;
            }
            let is_major = grid_index.rem_euclid(5.0).abs() < 0.001;
            let length = if is_major { 9.0 } else { 5.0 };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(x - 0.5, top.max.y - length),
                    Vec2::new(x + 0.5, top.max.y),
                ),
                Some(tick),
                None,
            );
            if is_major && x + 3.0 < viewport.max.x {
                draw_canvas_ruler_label(
                    r,
                    Vec2::new(x + 3.0, viewport.min.y + 4.0),
                    grid_index * step,
                    text,
                    44.0,
                );
            }
        }
        let world_min_y = (-render_pan.y + CANVAS_RULER_SIZE) / zoom;
        let world_max_y = (viewport.height() - render_pan.y) / zoom;
        let first_y = (world_min_y / step).floor() - 1.0;
        let count_y = ((world_max_y / step).ceil() - first_y)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        for index in 0..=count_y {
            let grid_index = first_y + index as f32;
            let y = origin.y + grid_index * step * zoom;
            if y < viewport.min.y + CANVAS_RULER_SIZE || y > viewport.max.y {
                continue;
            }
            let is_major = grid_index.rem_euclid(5.0).abs() < 0.001;
            let length = if is_major { 9.0 } else { 5.0 };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(left.max.x - length, y - 0.5),
                    Vec2::new(left.max.x, y + 0.5),
                ),
                Some(tick),
                None,
            );
            if is_major && y + 12.0 < viewport.max.y {
                draw_canvas_ruler_label(
                    r,
                    Vec2::new(viewport.min.x + 4.0, y + 2.0),
                    grid_index * step,
                    text,
                    CANVAS_RULER_SIZE - 6.0,
                );
            }
        }
        r.pop_clip();
    }

    pub(super) fn render_linear_reorder_overlay(
        &self,
        r: &mut Renderer,
        s: &State,
        style: &CanvasStyle,
        p: &LayoutPreview,
        g: &PreviewGeometry,
    ) {
        let Some(drag) = self.interaction.reorder_drag().filter(|d| d.active) else {
            return;
        };
        let viewport = self.bounds;
        let content_clip = Rect::from_min_max(
            viewport.min + canvas_ruler_offset(s.mode),
            viewport.max,
        );
        let render_pan = clamp_canvas_pan(s.canvas.pan, viewport, s.canvas.viewport, s.canvas.zoom, s.mode);
        let to_screen = |pt: Vec2| viewport.min + render_pan + pt * s.canvas.zoom;
        let accent = style.accent;
        r.push_clip(content_clip);

        // 1. 原位置遮罩与虚线占位框：可落入新位置时虚框消失，否则保留虚框占位
        let orig_screen = Rect::from_min_max(to_screen(drag.base.bounds.min), to_screen(drag.base.bounds.max));
        if !drag.can_drop {
            r.draw_rect(orig_screen, Some(style.background.with_alpha(235)), None);
            Self::draw_dashed_rect(r, orig_screen, accent.with_alpha(195));
        } else {
            r.draw_rect(orig_screen, Some(style.background.with_alpha(180)), None);
        }

        // 2. 跟随鼠标自由移动的控件视觉副本
        let world_delta = drag.current - drag.base.start;
        let floating_world = Rect::from_min_max(
            drag.base.bounds.min + world_delta,
            drag.base.bounds.max + world_delta,
        );
        let floating_screen =
            Rect::from_min_max(to_screen(floating_world.min), to_screen(floating_world.max));
        r.draw_rect(
            Rect::from_min_max(
                floating_screen.min + Vec2::new(3.0, 5.0),
                floating_screen.max + Vec2::new(3.0, 5.0),
            ),
            Some(style.drag_shadow),
            None,
        );
        if let Some(node_geo) = g.nodes.get(&drag.base.node) {
            let _ = r.render_scaled_translated_clipped(
                content_clip,
                viewport.min + render_pan + world_delta * s.canvas.zoom,
                s.canvas.zoom,
                |r| {
                    let _ = p.scene().with_widget(node_geo.widget, |w| r.render_widget(w));
                },
            );
        }
        r.draw_rect(
            floating_screen,
            None,
            Some(StrokeStyle::new(accent.with_alpha(230), 1.5)),
        );

        // 3. 处于有效新位置时绘制高亮插入指示线与位置提示胶囊
        if drag.can_drop
            && let Some((line_start, line_end)) = drag.indicator_line
        {
            let s0 = to_screen(line_start);
            let s1 = to_screen(line_end);
            r.draw_polyline_aa(&[s0, s1], StrokeStyle::new(accent, 2.5));
            let cap_half = Vec2::splat(3.0);
            r.draw_rect(
                Rect::from_min_max(s0 - cap_half, s0 + cap_half),
                Some(accent),
                None,
            );
            r.draw_rect(
                Rect::from_min_max(s1 - cap_half, s1 + cap_half),
                Some(accent),
                None,
            );
            let label = format!("#{} → #{}", drag.original_index + 1, drag.target_index + 1);
            let layout = r.layout_text_with_font(
                &label,
                11.0,
                Vec2::ZERO,
                None,
                eui::FontId::default(),
            );
            let pill_w = layout.bounds.width().max(44.0) + 12.0;
            let pill_h = 20.0;
            let mut pill_min = Vec2::new(
                (floating_screen.min.x + floating_screen.max.x - pill_w) * 0.5,
                floating_screen.max.y + 8.0,
            );
            if pill_min.y + pill_h > content_clip.max.y - 4.0 {
                pill_min.y = (floating_screen.min.y - pill_h - 8.0).max(content_clip.min.y + 4.0);
            }
            pill_min.x = pill_min.x.clamp(
                content_clip.min.x + 4.0,
                (content_clip.max.x - pill_w - 4.0).max(content_clip.min.x + 4.0),
            );
            let pill = Rect::from_min_max(pill_min, pill_min + Vec2::new(pill_w, pill_h));
            r.draw_rect(
                pill,
                Some(style.label_fill.with_alpha(238)),
                Some(StrokeStyle::new(accent.with_alpha(220), 1.0)),
            );
            r.draw_text(
                pill.min + Vec2::new(6.0, 4.0),
                &label,
                style.label_text,
                11.0,
                None,
            );
        }
        r.pop_clip();
    }

    pub(super) fn render_alignment_bar(&self, r: &mut Renderer, s: &State, style: &CanvasStyle) {
        let Some((bar_rect, buttons)) = self.alignment_bar_layout(s) else {
            return;
        };
        let content_clip = Rect::from_min_max(
            self.bounds.min + canvas_ruler_offset(s.mode),
            self.bounds.max,
        );
        r.push_clip(content_clip);
        style.draw_panel(r, bar_rect, false);
        let sep_color = style.toolbar_separator;
        for &(op, rect) in &buttons {
            if matches!(op, UiAlignOp::Top | UiAlignOp::DistributeH) {
                let sep_x = rect.min.x - 4.0;
                r.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(sep_x, bar_rect.min.y + 6.0),
                        Vec2::new(sep_x + 1.0, bar_rect.max.y - 6.0),
                    ),
                    Some(sep_color),
                    None,
                );
            }
            let hovered = self.hovered_align_op == Some(op);
            if hovered {
                style.draw_hover(r, rect, false);
            }
            let icon_color = if hovered {
                style.toolbar_hover
            } else {
                style.toolbar_icon
            };
            draw_align_op_glyph(r, op, rect, icon_color);
        }
        if let Some(hovered_op) = self.hovered_align_op
            && let Some((_, btn_rect)) = buttons.iter().find(|(op, _)| *op == hovered_op)
        {
            let label = hovered_op.label();
            let layout = r.layout_text_with_font(
                label,
                11.0,
                Vec2::ZERO,
                None,
                eui::FontId::default(),
            );
            let tip_w = layout.bounds.width().max(36.0) + 12.0;
            let tip_h = 20.0;
            let tip_x = ((btn_rect.min.x + btn_rect.max.x - tip_w) * 0.5).clamp(
                content_clip.min.x + 4.0,
                (content_clip.max.x - tip_w - 4.0).max(content_clip.min.x + 4.0),
            );
            let tip = Rect::from_min_max(
                Vec2::new(tip_x, bar_rect.max.y + 4.0),
                Vec2::new(tip_x + tip_w, bar_rect.max.y + 4.0 + tip_h),
            );
            r.draw_rect(
                tip,
                Some(style.label_fill.with_alpha(240)),
                Some(StrokeStyle::new(style.accent.with_alpha(180), 1.0)),
            );
            r.draw_text(
                tip.min + Vec2::new(6.0, 4.0),
                label,
                style.tooltip_text,
                11.0,
                None,
            );
        }
        r.pop_clip();
    }

    pub(super) fn render_zoom_bar(&self, r: &mut Renderer, s: &State, style: &CanvasStyle) {
        let Some((bar_rect, buttons)) = self.zoom_bar_layout(s) else {
            return;
        };
        let content_clip = Rect::from_min_max(
            self.bounds.min + canvas_ruler_offset(s.mode),
            self.bounds.max,
        );
        r.push_clip(content_clip);
        style.draw_panel(r, bar_rect, false);
        let sep_color = style.toolbar_separator;
        let pct_label = format_zoom_percentage(s.canvas.zoom);
        for (button, rect) in buttons {
            if button == ZoomBarButton::FitCanvas {
                let sep_x = rect.min.x - 4.0;
                r.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(sep_x, bar_rect.min.y + 6.0),
                        Vec2::new(sep_x + 1.0, bar_rect.max.y - 6.0),
                    ),
                    Some(sep_color),
                    None,
                );
            }
            let hovered = self.hovered_zoom_button == Some(button);
            if hovered {
                style.draw_hover(r, rect, false);
            }
            let label = match button {
                ZoomBarButton::ZoomOut => "-",
                ZoomBarButton::ResetZoom => pct_label.as_str(),
                ZoomBarButton::ZoomIn => "+",
                ZoomBarButton::FitCanvas => "适应",
            };
            let font_size = match button {
                ZoomBarButton::ZoomOut | ZoomBarButton::ZoomIn => 13.0,
                ZoomBarButton::ResetZoom | ZoomBarButton::FitCanvas => 11.0,
            };
            let layout = r.layout_text_with_font(
                label,
                font_size,
                Vec2::ZERO,
                None,
                eui::FontId::default(),
            );
            let text_pos = Vec2::new(
                (rect.min.x + (rect.width() - layout.bounds.width()) * 0.5).round(),
                (rect.min.y + (rect.height() - layout.bounds.height()) * 0.5).round(),
            );
            let text_color = if hovered {
                style.toolbar_hover
            } else {
                style.toolbar_text
            };
            r.draw_text(text_pos, label, text_color, font_size, None);
        }
        r.pop_clip();
    }

    pub(super) fn render_distance_measurements(
        &self,
        r: &mut Renderer,
        s: &State,
        style: &CanvasStyle,
        g: &PreviewGeometry,
    ) {
        let Some((source, target)) = self.distance_measure_pair(s, g) else {
            return;
        };
        let guides = compute_distance_measurements(source, target);
        if guides.is_empty() {
            return;
        }
        let viewport = self.bounds;
        let content_clip = Rect::from_min_max(
            viewport.min + canvas_ruler_offset(s.mode),
            viewport.max,
        );
        let render_pan = clamp_canvas_pan(s.canvas.pan, viewport, s.canvas.viewport, s.canvas.zoom, s.mode);
        let to_screen = |pt: Vec2| viewport.min + render_pan + pt * s.canvas.zoom;
        let line_color = style.measurement;
        let ext_color = style.measurement.with_alpha(120);
        r.push_clip(content_clip);
        // 高亮目标参考轮廓
        let target_screen = Rect::from_min_max(to_screen(target.min), to_screen(target.max));
        Self::draw_dashed_rect(r, target_screen, line_color.with_alpha(165));
        for guide in guides {
            let s0 = to_screen(guide.start);
            let s1 = to_screen(guide.end);
            if let Some((e0, e1)) = guide.extension {
                Self::draw_dashed_segment(r, to_screen(e0), to_screen(e1), ext_color);
            }
            r.draw_polyline_aa(&[s0, s1], StrokeStyle::new(line_color, 1.0));
            // 两端垂直短刻度（T-cap）
            let horizontal = (s1.y - s0.y).abs() < (s1.x - s0.x).abs();
            let cap = if horizontal {
                Vec2::new(0.0, 3.5)
            } else {
                Vec2::new(3.5, 0.0)
            };
            r.draw_polyline_aa(&[s0 - cap, s0 + cap], StrokeStyle::new(line_color, 1.0));
            r.draw_polyline_aa(&[s1 - cap, s1 + cap], StrokeStyle::new(line_color, 1.0));
            // 中点像素距离胶囊
            let label = format!("{:.0}", guide.distance.round());
            let layout = r.layout_text_with_font(
                &label,
                10.0,
                Vec2::ZERO,
                None,
                eui::FontId::default(),
            );
            let pill_w = layout.bounds.width().max(14.0) + 8.0;
            let pill_h = 16.0;
            let mid = (s0 + s1) * 0.5;
            let pill_min = Vec2::new(
                (mid.x - pill_w * 0.5).round(),
                (mid.y - pill_h * 0.5).round(),
            );
            let pill = Rect::from_min_max(pill_min, pill_min + Vec2::new(pill_w, pill_h));
            r.draw_rect(
                pill,
                Some(style.measurement_fill),
                Some(StrokeStyle::new(line_color.with_alpha(220), 1.0)),
            );
            let text_pos = Vec2::new(
                (pill.min.x + (pill.width() - layout.bounds.width()) * 0.5).round(),
                (pill.min.y + (pill.height() - layout.bounds.height()) * 0.5).round(),
            );
            r.draw_text(text_pos, &label, style.measurement_text, 10.0, None);
        }
        r.pop_clip();
    }

    pub(super) fn render_context_menu(&self, r: &mut Renderer, s: &State, style: &CanvasStyle) {
        let Some(menu) = self.interaction.context_menu() else {
            return;
        };
        let Some((menu_rect, rows)) = self.context_menu_layout() else {
            return;
        };
        let content_clip = Rect::from_min_max(
            self.bounds.min + canvas_ruler_offset(s.mode),
            self.bounds.max,
        );
        r.push_clip(content_clip);
        style.draw_panel(r, menu_rect, true);
        let sep_color = style.menu_separator;
        for (i, (item, rect)) in menu.items.iter().zip(rows.iter()).enumerate() {
            if item.separator_before && i > 0 {
                let sep_y = rect.min.y - 4.0;
                r.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(menu_rect.min.x + 8.0, sep_y),
                        Vec2::new(menu_rect.max.x - 8.0, sep_y + 1.0),
                    ),
                    Some(sep_color),
                    None,
                );
            }
            let hovered = menu.hovered_index == Some(i) && item.enabled;
            if hovered {
                style.draw_hover(r, *rect, item.danger);
            }
            let text_color = if !item.enabled {
                style.menu_disabled
            } else if item.danger {
                if hovered {
                    style.menu_danger_hover
                } else {
                    style.menu_danger
                }
            } else if hovered {
                style.menu_hover
            } else {
                style.menu_text
            };
            r.draw_text(
                rect.min + Vec2::new(8.0, 5.0),
                &item.label,
                text_color,
                12.0,
                None,
            );
        }
        r.pop_clip();
    }

    pub(super) fn render_inline_text_edit(
        &self,
        r: &mut Renderer,
        s: &State,
        style: &CanvasStyle,
        g: &PreviewGeometry,
    ) {
        let Some(edit) = self.interaction.inline_text_edit() else {
            return;
        };
        if !Self::valid_inline_edit(s, edit) {
            return;
        }
        let Some(rect) = self.inline_edit_screen_rect_in_geometry(s, g, edit) else {
            return;
        };
        let content_clip = Rect::from_min_max(
            self.bounds.min + canvas_ruler_offset(s.mode),
            self.bounds.max,
        );
        r.push_clip(content_clip);
        r.draw_rect(
            rect,
            Some(style.input_fill),
            Some(StrokeStyle::new(style.accent, 1.5)),
        );
        let inner_clip = Rect::from_min_max(
            rect.min + Vec2::new(4.0, 2.0),
            Vec2::new((rect.max.x - 4.0).max(rect.min.x + 4.0), (rect.max.y - 2.0).max(rect.min.y + 2.0)),
        );
        r.push_clip(inner_clip);
        let font_size = (13.0 * s.canvas.zoom).clamp(11.0, 20.0);
        let display = edit.display_text();
        let full_layout = r.layout_text_with_font(
            &display,
            font_size,
            Vec2::ZERO,
            None,
            eui::FontId::default(),
        );
        let prefix_len = edit.cursor.min(edit.draft.len());
        let mut prefix = String::from(&edit.draft[..prefix_len]);
        let preedit_start_w = r
            .layout_text_with_font(&prefix, font_size, Vec2::ZERO, None, eui::FontId::default())
            .bounds
            .width();
        if let Some(preedit) = &edit.preedit {
            prefix.push_str(preedit);
        }
        let caret_offset_x = r
            .layout_text_with_font(&prefix, font_size, Vec2::ZERO, None, eui::FontId::default())
            .bounds
            .width();
        let visible_w = (inner_clip.width() - 4.0).max(1.0);
        let scroll_x = (caret_offset_x - visible_w).max(0.0);
        let text_x = inner_clip.min.x + 2.0 - scroll_x;
        let text_h = full_layout.bounds.height().max(font_size);
        let text_y = (rect.min.y + (rect.height() - text_h) * 0.5).round();
        if edit.select_all && !edit.draft.is_empty() {
            let sel_w = full_layout.bounds.width().max(4.0);
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(text_x, text_y - 1.0),
                    Vec2::new(text_x + sel_w, text_y + text_h + 1.0),
                ),
                Some(style.input_selection),
                None,
            );
        }
        r.draw_text(
            Vec2::new(text_x, text_y),
            &display,
            style.input_text,
            font_size,
            None,
        );
        if let Some(preedit) = &edit.preedit
            && !preedit.is_empty()
        {
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(text_x + preedit_start_w, text_y + text_h),
                    Vec2::new(text_x + caret_offset_x, text_y + text_h + 1.5),
                ),
                Some(style.preedit),
                None,
            );
        }
        let caret_x = (text_x + caret_offset_x).round();
        r.draw_rect(
            Rect::from_min_max(
                Vec2::new(caret_x, text_y),
                Vec2::new(caret_x + 1.5, text_y + text_h),
            ),
            Some(style.caret),
            None,
        );
        r.pop_clip();
        r.pop_clip();
    }
}

fn draw_align_op_glyph(r: &mut Renderer, op: UiAlignOp, rect: Rect, color: Color32) {
    let cx = ((rect.min.x + rect.max.x) * 0.5).round();
    let cy = ((rect.min.y + rect.max.y) * 0.5).round();
    let axis_color = color.with_alpha(190);
    let mut bar = |x0: f32, y0: f32, w: f32, h: f32, c: Color32| {
        r.draw_rect(
            Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(x0 + w, y0 + h)),
            Some(c),
            None,
        );
    };
    match op {
        UiAlignOp::Left => {
            bar(cx - 6.0, cy - 6.0, 1.5, 12.0, axis_color);
            bar(cx - 3.0, cy - 4.0, 8.0, 3.0, color);
            bar(cx - 3.0, cy + 1.0, 5.0, 3.0, color);
        }
        UiAlignOp::CenterH => {
            bar(cx - 0.5, cy - 6.0, 1.5, 12.0, axis_color);
            bar(cx - 5.0, cy - 4.0, 10.0, 3.0, color);
            bar(cx - 3.0, cy + 1.0, 6.0, 3.0, color);
        }
        UiAlignOp::Right => {
            bar(cx + 4.5, cy - 6.0, 1.5, 12.0, axis_color);
            bar(cx - 5.0, cy - 4.0, 8.0, 3.0, color);
            bar(cx - 2.0, cy + 1.0, 5.0, 3.0, color);
        }
        UiAlignOp::Top => {
            bar(cx - 6.0, cy - 6.0, 12.0, 1.5, axis_color);
            bar(cx - 4.0, cy - 3.0, 3.0, 8.0, color);
            bar(cx + 1.0, cy - 3.0, 3.0, 5.0, color);
        }
        UiAlignOp::CenterV => {
            bar(cx - 6.0, cy - 0.5, 12.0, 1.5, axis_color);
            bar(cx - 4.0, cy - 5.0, 3.0, 10.0, color);
            bar(cx + 1.0, cy - 3.0, 3.0, 6.0, color);
        }
        UiAlignOp::Bottom => {
            bar(cx - 6.0, cy + 4.5, 12.0, 1.5, axis_color);
            bar(cx - 4.0, cy - 5.0, 3.0, 8.0, color);
            bar(cx + 1.0, cy - 2.0, 3.0, 5.0, color);
        }
        UiAlignOp::DistributeH => {
            bar(cx - 6.0, cy - 6.0, 1.5, 12.0, axis_color);
            bar(cx + 4.5, cy - 6.0, 1.5, 12.0, axis_color);
            bar(cx - 2.0, cy - 4.0, 4.0, 8.0, color);
        }
        UiAlignOp::DistributeV => {
            bar(cx - 6.0, cy - 6.0, 12.0, 1.5, axis_color);
            bar(cx - 6.0, cy + 4.5, 12.0, 1.5, axis_color);
            bar(cx - 4.0, cy - 2.0, 8.0, 4.0, color);
        }
    }
}
