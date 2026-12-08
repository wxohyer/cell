use crate::widgets::widget::WidgetSurface;
use super::*;

/// 保存格式选择、通道字段和 Alpha 标签在一次排列中的矩形与总高度。
pub(super) struct ColorValueLayout {
    pub(super) format: Rect,
    pub(super) fields: Vec<(usize, Rect)>,
    pub(super) alpha_label: Option<Rect>,
    pub(super) height: f32,
}

impl ColorPicker {
    /// 为完整显示字符串分配空间，包含单位和步进按钮装饰。
    /// 颜色变化不改变这些最长字符串的空间预算。
    pub(super) fn value_layout(&self, width: f32) -> ColorValueLayout {
        let width = width.max(0.);
        let height = self.style.value_row_height;
        let gap = 4.;
        let row_gap = 8.;
        let count = self.field_count();
        let format_width = if self.model.disabled_format {
            0.
        } else {
            self.style.format_width.min(width)
        };
        let alpha_width = if self.model.show_alpha {
            self.children.fields[3]
                .readable_width("100%", 52.)
                .min(width)
        } else {
            0.
        };
        let minimums: Vec<f32> = (0..count)
            .map(|index| {
                let (sample, minimum) = match (self.model.format, index) {
                    (ColorFormat::Hex, _) => ("FFFFFF", 64.),
                    (ColorFormat::Hsb, 0) => ("360", 40.),
                    (ColorFormat::Hsb, _) => ("100%", 52.),
                    _ => ("255", 40.),
                };
                self.field(index).readable_width(sample, minimum)
            })
            .collect();
        let rect = |x: f32, y: f32, w: f32| {
            Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + w.max(0.), y + height))
        };
        let mut result = ColorValueLayout {
            format: rect(0., 0., format_width),
            fields: Vec::with_capacity(4),
            alpha_label: None,
            height,
        };
        let color_minimum = minimums.iter().sum::<f32>() + (count - 1) as f32 * gap;
        let leading = if format_width > 0. {
            format_width + gap
        } else {
            0.
        };
        let trailing = if self.model.show_alpha {
            alpha_width + gap
        } else {
            0.
        };
        if leading + color_minimum + trailing <= width {
            let extra = (width - leading - trailing - color_minimum) / count as f32;
            let mut x = leading;
            for (index, minimum) in minimums.iter().enumerate() {
                let field_width = minimum + extra;
                result.fields.push((index, rect(x, 0., field_width)));
                x += field_width + gap;
            }
            if self.model.show_alpha {
                result
                    .fields
                    .push((3, rect(width - alpha_width, 0., alpha_width)));
            }
            return result;
        }

        // 格式与 Alpha 控件保持在同一行，通道控件另起一行；
        // 窄宿主通过通道换行适配，不缩小字形。
        let mut y = 0.;
        if format_width > 0. || self.model.show_alpha {
            if self.model.show_alpha {
                let alpha_y = if format_width > 0. && format_width + gap + alpha_width > width {
                    height + row_gap
                } else {
                    0.
                };
                let alpha_x = width - alpha_width;
                result.fields.push((3, rect(alpha_x, alpha_y, alpha_width)));
                let label_width = estimate_text_size("透明度", 12.).x;
                if alpha_y == 0. && alpha_x - gap - label_width >= leading {
                    result.alpha_label = Some(rect(alpha_x - gap - label_width, 0., label_width));
                }
                y = alpha_y;
            }
            y += height + row_gap;
        }
        let mut start = 0;
        while start < count {
            let mut end = start + 1;
            let mut used = minimums[start].min(width);
            while end < count && used + gap + minimums[end] <= width {
                used += gap + minimums[end];
                end += 1;
            }
            let extra = (width - used).max(0.) / (end - start) as f32;
            let mut x = 0.;
            for (index, minimum) in minimums.iter().enumerate().take(end).skip(start) {
                let field_width = minimum.min(width) + extra;
                result.fields.push((index, rect(x, y, field_width)));
                x += field_width + gap;
            }
            start = end;
            if start < count {
                y += height + row_gap;
            }
        }
        result.height = y + height;
        result
    }

    pub(super) fn popup_height(&self) -> f32 {
        self.popup_height_for_width(self.style.popup_width)
    }

    pub(super) fn popup_height_for_width(&self, width: f32) -> f32 {
        let mut height = self.style.popup_padding.y * 2.
            + self.style.palette_height
            + self.style.section_gap * 2.
            + self
                .value_layout((width - self.style.popup_padding.x * 2.).max(0.))
                .height;
        height += if self.model.show_alpha {
            self.style.bar_height * 2. + self.style.bar_gap
        } else {
            self.style.bar_height
        };
        if self.model.mode == ColorPickerMode::Both || self.model.allow_clear {
            height += 28. + self.style.section_gap;
        }
        if self.is_gradient() {
            height += 24. + self.style.section_gap + 28. + self.style.section_gap;
        }
        if self.model.groups.is_empty() {
            if !self.model.presets.is_empty() {
                let rows = self
                    .model
                    .presets
                    .len()
                    .div_ceil(self.style.preset_columns.max(1));
                height += self.style.section_gap
                    + rows as f32 * (self.style.preset_size + self.style.preset_gap)
                    - self.style.preset_gap;
            }
        } else {
            for (g, open) in self.model.groups.iter().zip(&self.model.group_open) {
                height += 28.;
                if *open && !g.colors.is_empty() {
                    let rows = g.colors.len().div_ceil(self.style.preset_columns.max(1));
                    height += rows as f32 * (self.style.preset_size + self.style.preset_gap);
                }
            }
        }
        height
    }

    pub(super) fn update_popup_bounds(&mut self) {
        if self.model.inline_palette {
            self.geometry.popup_bounds = self.geometry.trigger_bounds;
            self.update_sub_bounds();
            return;
        }
        if !self.model.open {
            self.geometry.popup_bounds = Rect::from_min_max(
                self.geometry.trigger_bounds.max,
                self.geometry.trigger_bounds.max,
            );
            return;
        }
        let width = self
            .geometry
            .available_bounds
            .map_or(self.style.popup_width, |viewport| {
                self.style.popup_width.min(viewport.width().max(0.))
            });
        let size = Vec2::new(width, self.popup_height_for_width(width));
        let right = matches!(
            self.model.placement,
            ColorPickerPlacement::BottomRight | ColorPickerPlacement::TopRight
        );
        let top = matches!(
            self.model.placement,
            ColorPickerPlacement::TopLeft | ColorPickerPlacement::TopRight
        );
        let mut min = Vec2::new(
            if right {
                self.geometry.trigger_bounds.max.x - size.x
            } else {
                self.geometry.trigger_bounds.min.x
            },
            if top {
                self.geometry.trigger_bounds.min.y - self.style.popup_gap - size.y
            } else {
                self.geometry.trigger_bounds.max.y + self.style.popup_gap
            },
        );
        if let Some(viewport) = self.geometry.available_bounds {
            if min.y + size.y > viewport.max.y
                && self.geometry.trigger_bounds.min.y - self.style.popup_gap - size.y
                    >= viewport.min.y
            {
                min.y = self.geometry.trigger_bounds.min.y - self.style.popup_gap - size.y;
            }
            if min.y < viewport.min.y {
                min.y = self.geometry.trigger_bounds.max.y + self.style.popup_gap;
            }
            min.y = min.y.clamp(
                viewport.min.y,
                (viewport.max.y - size.y).max(viewport.min.y),
            );
            min.x = min.x.clamp(
                viewport.min.x,
                (viewport.max.x - size.x).max(viewport.min.x),
            );
        }
        self.geometry.popup_bounds = Rect::from_min_max(min, min + size);
        self.update_sub_bounds();
    }

    pub(super) fn update_sub_bounds(&mut self) {
        if !self.palette_visible() {
            return;
        }
        let panel_bounds = if self.model.inline_palette {
            let width = self.geometry.popup_bounds.width();
            Rect::from_min_max(
                self.geometry.popup_bounds.min,
                self.geometry.popup_bounds.min
                    + Vec2::new(width, self.popup_height_for_width(width)),
            )
        } else {
            self.geometry.popup_bounds
        };
        let content_min = panel_bounds.min + self.style.popup_padding;
        let max_x = panel_bounds.max.x - self.style.popup_padding.x;
        let mut y = content_min.y;
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + w, y + h))
        };
        let width = (max_x - content_min.x).max(0.);
        self.geometry.mode_bounds = rect(
            content_min.x,
            y,
            if self.model.mode == ColorPickerMode::Both {
                156.
            } else {
                0.
            },
            28.,
        );
        self.geometry.clear_bounds = rect(max_x - 28., y, 28., 28.);
        if self.model.mode == ColorPickerMode::Both || self.model.allow_clear {
            y += 28. + self.style.section_gap;
        }
        self.geometry.gradient_bounds = rect(content_min.x, y, width, 16.);
        if self.is_gradient() {
            y += 24. + self.style.section_gap;
            let half = (width - 8.) / 2.;
            self.children.fields[4].arrange_in_slot(rect(content_min.x, y, half, 28.));
            self.children.fields[5].arrange_in_slot(rect(
                content_min.x + half + 8.,
                y,
                half - 24.,
                28.,
            ));
            self.geometry.remove_stop_bounds = rect(max_x - 24., y, 24., 28.);
            y += 28. + self.style.section_gap;
        }
        self.geometry.palette_bounds = rect(content_min.x, y, width, self.style.palette_height);
        y += self.style.palette_height + self.style.section_gap;
        let preview = if self.model.show_alpha {
            28.
        } else {
            self.style.bar_height
        };
        let track_width = (width - 40.).max(0.);
        self.geometry.hue_bounds = rect(content_min.x, y, track_width, self.style.bar_height);
        self.geometry.alpha_bounds = self.model.show_alpha.then(|| {
            rect(
                content_min.x,
                y + self.style.bar_height + self.style.bar_gap,
                track_width,
                self.style.bar_height,
            )
        });
        self.geometry.preview_bounds = rect(max_x - 28., y, 28., preview);
        y += if self.model.show_alpha {
            self.style.bar_height * 2. + self.style.bar_gap
        } else {
            self.style.bar_height
        };
        y += self.style.section_gap;
        let values = self.value_layout(width);
        let translate = |bounds: Rect| {
            Rect::from_min_max(
                bounds.min + Vec2::new(content_min.x, y),
                bounds.max + Vec2::new(content_min.x, y),
            )
        };
        self.geometry.format_bounds = translate(values.format);
        self.children
            .format_select
            .layout(self.geometry.format_bounds.min, self.geometry.format_bounds.size());
        self.geometry.alpha_label_bounds = values.alpha_label.map(translate);
        for (index, bounds) in values.fields {
            self.field_mut(index).arrange_in_slot(translate(bounds));
        }
        y += values.height + self.style.section_gap;
        let columns = self.style.preset_columns.max(1);
        let cell = self.style.preset_size + self.style.preset_gap;
        if self.model.groups.is_empty() {
            for (i, bounds) in self.geometry.preset_bounds.iter_mut().enumerate() {
                *bounds = rect(
                    content_min.x + (i % columns) as f32 * cell,
                    y + (i / columns) as f32 * cell,
                    self.style.preset_size,
                    self.style.preset_size,
                );
            }
        } else {
            let mut offset = 0;
            for (i, g) in self.model.groups.iter().enumerate() {
                self.geometry.group_bounds[i] = rect(content_min.x, y, width, 28.);
                y += 28.;
                for j in 0..g.colors.len() {
                    self.geometry.preset_bounds[offset + j] = if self.model.group_open[i] {
                        rect(
                            content_min.x + (j % columns) as f32 * cell,
                            y + (j / columns) as f32 * cell,
                            self.style.preset_size,
                            self.style.preset_size,
                        )
                    } else {
                        rect(-10000., -10000., 0., 0.)
                    };
                }
                if self.model.group_open[i] {
                    y += g.colors.len().div_ceil(columns) as f32 * cell;
                }
                offset += g.colors.len();
            }
        }
        if self.model.inline_palette {
            let scale = Vec2::new(
                (self.geometry.popup_bounds.width() / panel_bounds.width().max(1.)).min(1.),
                (self.geometry.popup_bounds.height() / panel_bounds.height().max(1.)).min(1.),
            );
            let transform = |bounds: &mut Rect| {
                let min = bounds.min - panel_bounds.min;
                let max = bounds.max - panel_bounds.min;
                *bounds = Rect::from_min_max(
                    panel_bounds.min + Vec2::new(min.x * scale.x, min.y * scale.y),
                    panel_bounds.min + Vec2::new(max.x * scale.x, max.y * scale.y),
                );
            };
            for bounds in [
                &mut self.geometry.palette_bounds,
                &mut self.geometry.hue_bounds,
                &mut self.geometry.format_bounds,
                &mut self.geometry.clear_bounds,
                &mut self.geometry.preview_bounds,
                &mut self.geometry.gradient_bounds,
                &mut self.geometry.mode_bounds,
                &mut self.geometry.remove_stop_bounds,
            ] {
                transform(bounds);
            }
            if let Some(bounds) = &mut self.geometry.alpha_bounds {
                transform(bounds);
            }
            if let Some(bounds) = &mut self.geometry.alpha_label_bounds {
                transform(bounds);
            }
            for bounds in &mut self.geometry.preset_bounds {
                if bounds.width() > 0. {
                    transform(bounds);
                }
            }
            for bounds in &mut self.geometry.group_bounds {
                transform(bounds);
            }
            self.children
                .format_select
                .layout(self.geometry.format_bounds.min, self.geometry.format_bounds.size());
            for index in self.active_field_indices() {
                let mut bounds = self.field(index).bounds();
                transform(&mut bounds);
                self.field_mut(index).arrange_in_slot(bounds);
            }
        }
    }

    pub(super) fn preferred_size_impl(&self) -> Vec2 {
        if self.model.inline_palette {
            Vec2::new(self.style.popup_width, self.popup_height())
        } else if self.model.show_text {
            self.style.trigger_size
        } else {
            Vec2::new(self.style.trigger_size.y, self.style.trigger_size.y)
        }
    }

    pub(super) fn layout_impl(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size_impl();
        let size = Vec2::new(
            preferred.x.min(max_size.x.max(0.0)),
            preferred.y.min(max_size.y.max(0.0)),
        );
        let bounds = Rect::from_min_max(origin, origin + size);
        if self.geometry.trigger_bounds != bounds {
            self.geometry.trigger_bounds = bounds;
            self.model.layout_dirty = true;
            self.model.dirty = true;
        }
        self.geometry.trigger_clear_bounds = Rect::from_min_max(
            Vec2::new(
                self.geometry.trigger_bounds.max.x - self.style.action_width,
                self.geometry.trigger_bounds.min.y,
            ),
            self.geometry.trigger_bounds.max,
        );
        self.update_popup_bounds();
        self.model.layout_dirty = false;
    }
}
