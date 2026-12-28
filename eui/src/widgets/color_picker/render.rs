use super::*;

impl ColorPicker {
    pub(super) fn render_impl(&self, renderer: &mut Renderer) {
        if self.model.inline_palette {
            render_color_picker_popup(self, renderer);
            return;
        }
        let background = if self.model.enabled {
            self.style.trigger_background
        } else {
            self.style.disabled_background
        };
        let border = if self.model.enabled
            && (self.focus_visible || self.model.open || self.trigger_hovered)
        {
            self.style.focus_border
        } else {
            self.style.border
        };
        renderer.draw_rounded_rect(
            self.geometry.trigger_bounds,
            self.style.trigger_corner_radii,
            Some(background),
            Some(StrokeStyle::new(border, self.style.border_width)),
        );
        let swatch = Rect::from_min_max(
            self.geometry.trigger_bounds.min + self.style.trigger_padding,
            Vec2::new(
                self.geometry.trigger_bounds.min.x
                    + self.style.trigger_padding.x
                    + self.style.swatch_size,
                self.geometry.trigger_bounds.max.y - self.style.trigger_padding.y,
            ),
        );
        draw_checkerboard(
            renderer,
            swatch,
            self.style.checker_size,
            self.style.checker_light,
            self.style.checker_dark,
        );
        if let Some(ColorPickerValue::Gradient { angle, stops }) = &self.model.picker_value {
            let stops: Vec<_> = stops.iter().map(|s| (s.position, s.color)).collect();
            renderer.draw_color_picker_gradient_rounded(swatch, &stops, *angle, 4.);
        } else {
            renderer.draw_rounded_rect(
                swatch,
                self.style.swatch_corner_radii,
                self.model.value,
                Some(StrokeStyle::new(self.style.border, self.style.border_width)),
            );
        }
        if self.model.picker_value.is_none() {
            renderer.draw_polyline(
                &[swatch.min, swatch.max],
                StrokeStyle::new(self.style.disabled_text_color, 1.),
                false,
            );
        }
        if self.model.show_text {
            let text_x = swatch.max.x + self.style.trigger_gap;
            let width = (self.geometry.trigger_bounds.max.x
                - text_x
                - if self.model.allow_clear {
                    self.style.action_width
                } else {
                    self.style.trigger_padding.x
                })
            .max(0.);
            let text = self.trigger_label(width);
            let origin = Vec2::new(
                text_x,
                self.geometry.trigger_bounds.min.y
                    + (self.geometry.trigger_bounds.height() - self.style.font_size) * 0.5,
            );
            let color = if self.model.enabled {
                self.style.text_color
            } else {
                self.style.disabled_text_color
            };
            renderer.push_clip(Rect::from_min_max(
                Vec2::new(text_x, self.geometry.trigger_bounds.min.y),
                Vec2::new(text_x + width, self.geometry.trigger_bounds.max.y),
            ));
            let mut layout = renderer.layout_text_with_request(
                &text,
                self.style.font_size,
                origin,
                None,
                &crate::FontRequest::role(crate::FontRole::Ui),
            );
            if !layout.glyphs.is_empty() {
                let center_y =
                    (self.geometry.trigger_bounds.min.y + self.geometry.trigger_bounds.max.y) * 0.5;
                crate::widgets::text_helpers::center_text_layout_vertically(&mut layout, center_y);
            }
            let _ = renderer.draw_text_layout(&layout, color);
            renderer.pop_clip();
        }
        if self.model.allow_clear && self.model.value.is_some() && self.model.enabled {
            draw_centered(
                renderer,
                self.geometry.trigger_clear_bounds,
                "×",
                self.style.icon_color,
                self.style.font_size + 2.0,
            );
        }
    }
}

/// 由 Scene 在普通内容之后绘制，避免颜色面板被父容器裁剪。
pub(crate) fn render_color_picker_popup(picker: &ColorPicker, renderer: &mut Renderer<'_>) {
    if !picker.palette_visible() {
        return;
    }
    renderer.draw_rounded_rect_with_shadow(
        picker.geometry.popup_bounds,
        picker.style.popup_corner_radii,
        Some(picker.style.popup_background),
        Some(StrokeStyle::new(
            picker.style.popup_border,
            picker.style.border_width,
        )),
        (!picker.model.inline_palette).then_some(picker.style.popup_shadow),
    );
    if picker.model.arrow && !picker.model.inline_palette {
        let above = picker.geometry.popup_bounds.max.y <= picker.geometry.trigger_bounds.min.y;
        let y = if above {
            picker.geometry.popup_bounds.max.y
        } else {
            picker.geometry.popup_bounds.min.y
        };
        let x = (picker.geometry.trigger_bounds.min.x
            + picker.geometry.trigger_bounds.width() * 0.5)
            .clamp(
                picker.geometry.popup_bounds.min.x + 12.,
                picker.geometry.popup_bounds.max.x - 12.,
            );
        let sign = if above { 1. } else { -1. };
        renderer.draw_polygon(
            &[
                Vec2::new(x - 6., y),
                Vec2::new(x, y + sign * 6.),
                Vec2::new(x + 6., y),
            ],
            Some(picker.style.popup_background),
            None,
        );
    }
    renderer.draw_color_picker_palette_rounded(
        picker.geometry.palette_bounds,
        picker.model.hue,
        1.,
        4.,
    );
    let palette_position = Vec2::new(
        picker.geometry.palette_bounds.min.x
            + picker.geometry.palette_bounds.width() * picker.model.saturation,
        picker.geometry.palette_bounds.min.y
            + picker.geometry.palette_bounds.height() * (1.0 - picker.model.brightness),
    );
    draw_selector(renderer, palette_position, picker);

    renderer.draw_color_picker_hue_bar_rounded(picker.geometry.hue_bounds, 1., 4.);
    draw_bar_handle(
        renderer,
        Vec2::new(
            picker.geometry.hue_bounds.min.x
                + picker.geometry.hue_bounds.width() * picker.model.hue,
            picker.geometry.hue_bounds.min.y + picker.geometry.hue_bounds.height() * 0.5,
        ),
        picker,
    );
    if let Some(alpha_bounds) = picker.geometry.alpha_bounds {
        draw_checkerboard(
            renderer,
            alpha_bounds,
            picker.style.checker_size,
            picker.style.checker_light,
            picker.style.checker_dark,
        );
        renderer.draw_color_picker_alpha_bar_rounded(
            alpha_bounds,
            picker.model.hue,
            picker.model.saturation,
            picker.model.brightness,
            4.,
        );
        draw_bar_handle(
            renderer,
            Vec2::new(
                alpha_bounds.min.x + alpha_bounds.width() * picker.model.alpha,
                alpha_bounds.min.y + alpha_bounds.height() * 0.5,
            ),
            picker,
        );
    }

    if !picker.model.disabled_format {
        picker.children.format_select.render(renderer);
    }
    for index in picker.active_field_indices() {
        picker.field(index).render(renderer);
    }
    if let Some(bounds) = picker.geometry.alpha_label_bounds {
        draw_centered(renderer, bounds, "透明度", picker.style.text_color, 12.);
    }
    draw_checkerboard(
        renderer,
        picker.geometry.preview_bounds,
        picker.style.checker_size,
        picker.style.checker_light,
        picker.style.checker_dark,
    );
    renderer.draw_rounded_rect(
        picker.geometry.preview_bounds,
        CornerRadii::same(4.),
        picker.model.value,
        Some(StrokeStyle::new(picker.style.border, 1.)),
    );
    if picker.model.mode == ColorPickerMode::Both {
        for (i, label) in ["单色", "渐变"].iter().enumerate() {
            let half = picker.geometry.mode_bounds.width() * 0.5;
            let rect = Rect::from_min_max(
                picker.geometry.mode_bounds.min + Vec2::new(i as f32 * half, 0.),
                picker.geometry.mode_bounds.min + Vec2::new((i + 1) as f32 * half, 28.),
            );
            if picker.is_gradient() == (i == 1) {
                renderer.draw_rounded_rect(
                    rect,
                    CornerRadii::same(4.),
                    Some(picker.style.value_background),
                    Some(StrokeStyle::new(picker.style.accent_color, 1.)),
                );
            }
            draw_centered(renderer, rect, label, picker.style.text_color, 14.);
        }
    }
    if picker.model.allow_clear {
        draw_centered(
            renderer,
            picker.geometry.clear_bounds,
            "⊘",
            picker.style.icon_color,
            18.,
        );
    }
    if let Some(ColorPickerValue::Gradient { stops, .. }) = &picker.model.picker_value {
        let stops_render: Vec<_> = stops.iter().map(|s| (s.position, s.color)).collect();
        draw_checkerboard(
            renderer,
            picker.geometry.gradient_bounds,
            picker.style.checker_size,
            picker.style.checker_light,
            picker.style.checker_dark,
        );
        renderer.draw_color_picker_gradient_rounded(
            picker.geometry.gradient_bounds,
            &stops_render,
            90.,
            4.,
        );
        for (i, stop) in stops.iter().enumerate() {
            let center = Vec2::new(
                picker.geometry.gradient_bounds.min.x
                    + picker.geometry.gradient_bounds.width() * stop.position,
                picker.geometry.gradient_bounds.max.y,
            );
            renderer.draw_circle(
                center,
                6.,
                Some(stop.color),
                Some(StrokeStyle::new(
                    if i == picker.model.active_stop {
                        picker.style.accent_color
                    } else {
                        picker.style.handle_fill
                    },
                    2.,
                )),
            );
        }
        draw_centered(
            renderer,
            picker.geometry.remove_stop_bounds,
            "×",
            if stops.len() > 2 {
                picker.style.icon_color
            } else {
                picker.style.disabled_text_color
            },
            18.,
        );
    }
    for (index, group) in picker.model.groups.iter().enumerate() {
        let bounds = picker.geometry.group_bounds[index];
        draw_centered(
            renderer,
            Rect::from_min_max(bounds.min, bounds.min + Vec2::new(16., bounds.height())),
            if picker.model.group_open[index] {
                "⌄"
            } else {
                "›"
            },
            picker.style.icon_color,
            14.,
        );
        renderer.draw_text(
            bounds.min + Vec2::new(20., 6.),
            &group.label,
            picker.style.text_color,
            14.,
            Some((bounds.width() - 20.).max(0.)),
        );
    }
    for (index, bounds) in picker.geometry.preset_bounds.iter().enumerate() {
        if bounds.width() <= 0. || bounds.min.x < picker.geometry.popup_bounds.min.x {
            continue;
        }
        let Some(color) = picker.model.presets.get(index).copied() else {
            continue;
        };
        let selected = picker.model.value == Some(color);
        let hovered = picker.hovered == Some(ColorPickerPart::Preset(index));
        renderer.draw_rounded_rect(
            *bounds,
            picker.style.preset_corner_radii,
            Some(color),
            Some(StrokeStyle::new(
                if selected || hovered {
                    picker.style.accent_color
                } else {
                    picker.style.border
                },
                if selected {
                    2.0
                } else {
                    picker.style.border_width
                },
            )),
        );
    }
}

fn draw_selector(renderer: &mut Renderer<'_>, center: Vec2, picker: &ColorPicker) {
    renderer.draw_circle(
        center,
        picker.style.selector_radius + 1.5,
        Some(picker.color()),
        Some(StrokeStyle::new(Color32::from_rgb(255, 255, 255), 2.0)),
    );
}

fn draw_bar_handle(renderer: &mut Renderer<'_>, center: Vec2, picker: &ColorPicker) {
    renderer.draw_circle(
        center,
        picker.style.handle_radius,
        Some(picker.style.handle_fill),
        Some(StrokeStyle::new(picker.style.border, 1.0)),
    );
}

fn draw_checkerboard(
    renderer: &mut Renderer<'_>,
    rect: Rect,
    size: f32,
    light: Color32,
    dark: Color32,
) {
    renderer.draw_color_picker_checkerboard_rounded(rect, size, light, dark, 4.);
}

fn draw_centered(
    renderer: &mut Renderer<'_>,
    rect: Rect,
    text: &str,
    color: Color32,
    font_size: f32,
) {
    let measured = estimate_text_size(text, font_size);
    let origin = Vec2::new(
        rect.min.x + (rect.width() - measured.x) * 0.5,
        rect.min.y + (rect.height() - measured.y) * 0.5,
    );
    let mut layout = renderer.layout_text_with_request(
        text,
        font_size,
        origin,
        None,
        &crate::FontRequest::role(crate::FontRole::Ui),
    );
    if !layout.glyphs.is_empty() {
        let center_y = (rect.min.y + rect.max.y) * 0.5;
        crate::widgets::text_helpers::center_text_layout_vertically(&mut layout, center_y);
    }
    let _ = renderer.draw_text_layout(&layout, color);
}
