use super::*;

/// 控件捕获导出只观察独立于作者状态的绘制状态；
/// 新生成的几何不得替换常规 Scene 当前的命中快照。
struct RestoreNumberExport<'a> {
    input: &'a InputNumber,
    caret: Option<Rect>,
    caret_stamp: Option<crate::font::MeasurementStamp>,
    query: Option<NumberGeometry>,
    painted: Option<NumberGeometry>,
    scroll: f32,
}

impl Drop for RestoreNumberExport<'_> {
    fn drop(&mut self) {
        self.input.geometry.caret_rect.set(self.caret);
        self.input.geometry.caret_stamp.set(self.caret_stamp);
        *self.input.geometry.text_geometry.borrow_mut() = self.query.take();
        *self.input.geometry.painted_geometry.borrow_mut() = self.painted.take();
        self.input.geometry.text_scroll.set(self.scroll);
    }
}

/// 汇集单个步进按钮的悬停与按压状态，供绘制和动画采样。
#[derive(Clone, Copy)]
struct SpinnerInteraction {
    hovered: bool,
    pressed: bool,
    hover_amount: f32,
    press_amount: f32,
    opacity: f32,
}

impl InputNumber {
    pub(super) fn render_impl(&self, renderer: &mut Renderer) {
        let _export_restore = renderer
            .is_recording_widgets()
            .then(|| RestoreNumberExport {
                input: self,
                caret: self.geometry.caret_rect.get(),
                caret_stamp: self.geometry.caret_stamp.get(),
                query: self.geometry.text_geometry.borrow().clone(),
                painted: self.geometry.painted_geometry.borrow().clone(),
                scroll: self.geometry.text_scroll.get(),
            });
        self.geometry.caret_rect.set(None);
        self.geometry.painted_geometry.borrow_mut().take();
        let mut painted_candidate = None;
        let mut border_color = if !self.model.enabled {
            self.style.border_disabled
        } else if self.edit.focus_visible {
            self.style.focused_border_color
        } else {
            self.style.border_color
        };

        let (field_background, text_color) = if !self.model.enabled {
            (self.style.background_disabled, self.style.text_disabled)
        } else if self.model.read_only {
            (self.style.background_read_only, self.style.text_read_only)
        } else {
            let background = lerp_color(
                lerp_color(
                    self.style.background_color,
                    self.style.background_hover,
                    self.motion.field.hover(),
                ),
                self.style.background_focus,
                self.motion.field.press(),
            );
            let background = lerp_color(
                background,
                self.style.background_focus,
                self.motion.field.focus(),
            );
            (background, self.style.text_color)
        };

        if self.has_error() {
            border_color = self.style.border_error;
        }

        if self.motion.field.focus() > 0.0 {
            let focus_extent = self.style.focus_ring_gap + self.style.focus_ring_width * 0.5;
            renderer.draw_rounded_rect_aa(
                expand_rect(self.geometry.control_bounds, focus_extent),
                expand_radii(self.style.corner_radii, focus_extent),
                None,
                Some(StrokeStyle::new(
                    multiply_alpha(self.style.focus_ring_color, self.motion.field.focus()),
                    self.style.focus_ring_width,
                )),
            );
        }

        renderer.draw_rounded_rect_aa(
            self.geometry.control_bounds,
            self.style.corner_radii,
            Some(field_background),
            None,
        );
        let visibility = self.motion.spinner.hover();
        if self.style.spinner_width > 0.0
            && self.model.enabled
            && !self.model.read_only
            && visibility > 0.0
        {
            let (upper, lower) = self.spinner_rects();
            let mut spinner_style = self.style;
            spinner_style.spinner_background = multiply_alpha(field_background, visibility);
            spinner_style.spinner_hover_background =
                multiply_alpha(self.style.spinner_hover_background, visibility);
            spinner_style.spinner_pressed_background =
                multiply_alpha(self.style.spinner_pressed_background, visibility);
            let active_region = self.gesture.active_region();
            draw_spinner_button(
                renderer,
                upper,
                true,
                &spinner_style,
                SpinnerInteraction {
                    hovered: self.hovered == Some(InputRegion::Increment),
                    pressed: active_region == Some(InputRegion::Increment),
                    hover_amount: self.motion.upper.hover(),
                    press_amount: self.motion.field.press(),
                    opacity: visibility,
                },
            );
            draw_spinner_button(
                renderer,
                lower,
                false,
                &spinner_style,
                SpinnerInteraction {
                    hovered: self.hovered == Some(InputRegion::Decrement),
                    pressed: active_region == Some(InputRegion::Decrement),
                    hover_amount: self.motion.lower.hover(),
                    press_amount: self.motion.field.press(),
                    opacity: visibility,
                },
            );
            let color = multiply_alpha(self.style.spinner_separator_color, visibility);
            let width = self.style.separator_width.max(0.0);
            let inset = self.style.border_width.max(0.0);
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(
                        self.geometry.field_bounds.max.x,
                        self.geometry.control_bounds.min.y + inset,
                    ),
                    Vec2::new(
                        self.geometry.field_bounds.max.x + width,
                        self.geometry.control_bounds.max.y - inset,
                    ),
                ),
                Some(color),
                None,
            );
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(self.geometry.field_bounds.max.x + width, lower.min.y),
                    Vec2::new(
                        self.geometry.control_bounds.max.x - inset,
                        lower.min.y + width,
                    ),
                ),
                Some(color),
                None,
            );
        }

        // 先绘制内部步进按钮表面，最后绘制外描边，
        // 防止不透明的悬停／按压填充覆盖描边。
        if self.style.border_width > 0.0 {
            let half = self.style.border_width * 0.5;
            let border_bounds = Rect::from_min_max(
                self.geometry.control_bounds.min + Vec2::splat(half),
                self.geometry.control_bounds.max - Vec2::splat(half),
            );
            renderer.draw_rounded_rect_aa(
                border_bounds,
                self.style.corner_radii.shrink(half),
                None,
                Some(StrokeStyle::new(border_color, self.style.border_width)),
            );
        }

        let mut text_rect = Rect::from_min_max(
            Vec2::new(
                self.geometry.field_bounds.min.x + self.style.padding.x,
                self.geometry.field_bounds.min.y + self.style.padding.y,
            ),
            Vec2::new(
                self.geometry.field_bounds.max.x - self.style.padding.x,
                self.geometry.field_bounds.max.y - self.style.padding.y,
            ),
        );
        let mut prefix_reusable = true;
        if !self.model.prefix.is_empty() && text_rect.width() > 0.0 && text_rect.height() > 0.0 {
            let Ok(prefix_layout) = renderer.measure_text_with_request(
                &self.model.prefix,
                self.style.font_size,
                crate::font::TextLayoutOptions::default(),
                &crate::font::FontRequest::default(),
            ) else {
                self.geometry.text_geometry.borrow_mut().take();
                self.geometry.caret_rect.set(None);
                return;
            };
            prefix_reusable = prefix_layout.is_reusable();
            let prefix_size = prefix_layout.bounds.size();
            let origin = Vec2::new(
                text_rect.min.x,
                text_rect.min.y + (text_rect.height() - prefix_size.y).max(0.0) * 0.5,
            );
            let column = self.prefix_column_width(prefix_layout.bounds.width());
            let prefix_clip = Rect::from_min_max(
                text_rect.min,
                Vec2::new(
                    (text_rect.min.x + column - 6.0).min(text_rect.max.x),
                    text_rect.max.y,
                ),
            );
            renderer.push_clip(prefix_clip);
            let draw_result = renderer.draw_measured_text(
                &prefix_layout,
                origin,
                if self.model.enabled {
                    self.model.prefix_color.unwrap_or(text_color)
                } else {
                    self.style.text_disabled
                },
            );
            renderer.pop_clip();
            if draw_result.is_err() {
                self.geometry.text_geometry.borrow_mut().take();
                self.geometry.caret_rect.set(None);
                return;
            }
            text_rect.min.x = (text_rect.min.x + column).min(text_rect.max.x);
        }
        if text_rect.max.x > text_rect.min.x && text_rect.max.y > text_rect.min.y {
            let show_mixed =
                self.model.mixed && !self.edit.focused && !self.gesture.is_dragging();
            let display_value = if self.edit.focused {
                self.edit.edit_buffer.clone()
            } else if show_mixed {
                "—".to_owned()
            } else {
                self.format_value()
            };
            let display_color = if show_mixed {
                if self.model.enabled {
                    self.style.text_read_only
                } else {
                    self.style.text_disabled
                }
            } else {
                text_color
            };
            let Ok(text_layout) = renderer.measure_text_with_request(
                &display_value,
                self.style.font_size,
                crate::font::TextLayoutOptions::default().with_tabular_nums(true),
                &crate::font::FontRequest::default(),
            ) else {
                self.geometry.text_geometry.borrow_mut().take();
                self.geometry.caret_rect.set(None);
                return;
            };
            let text_size = text_layout.bounds.size();
            let mut text_origin = Vec2::new(
                text_rect.min.x,
                text_rect.min.y + (text_rect.height() - text_size.y).max(0.0) * 0.5,
            );
            let scroll = if self.edit.focused {
                let caret = text_layout
                    .geometry
                    .caret(self.edit.cursor.min(display_value.len()))
                    .min
                    .x;
                let width = (text_rect.width() - self.style.caret_width).max(1.0);
                let previous = self
                    .geometry
                    .text_scroll
                    .get()
                    .clamp(0.0, (text_layout.bounds.width() - width).max(0.0));
                if caret < previous {
                    caret.max(0.0)
                } else if caret > previous + width {
                    (caret - width).max(0.0)
                } else {
                    previous.min((text_layout.bounds.width() - width).max(0.0))
                }
            } else {
                0.0
            };
            self.geometry.text_scroll.set(scroll);
            if scroll > 0.0 {
                text_origin.x -= scroll;
            }
            self.cache_geometry(&display_value, &text_layout, text_origin, prefix_reusable);
            // 数字按物理像素吸附；裁剪边缘也向外对齐，避免分数列宽切掉首尾字形。
            // 只借用字段内边距，不侵入步进按钮或前缀。
            let scale = renderer.paint_device_scale();
            let mut text_clip = text_rect;
            if scale.is_finite() && scale > 0.0 {
                text_clip.min.x = ((text_rect.min.x * scale).floor() / scale)
                    .max(self.geometry.field_bounds.min.x);
                text_clip.max.x = ((text_rect.max.x * scale).ceil() / scale)
                    .min(self.geometry.field_bounds.max.x);
            }
            renderer.push_clip(text_clip);
            if self.edit.focused
                && self.model.enabled
                && let Some(range) = self.selection_range()
            {
                for rect in text_layout.geometry.selection(range.start, range.end) {
                    renderer.draw_rect(
                        Rect::from_min_max(rect.min + text_origin, rect.max + text_origin),
                        Some(multiply_alpha(self.style.focused_border_color, 0.28)),
                        None,
                    );
                }
            }
            if renderer
                .draw_measured_text(&text_layout, text_origin, display_color)
                .is_err()
            {
                self.geometry.text_geometry.borrow_mut().take();
                self.geometry.caret_rect.set(None);
                renderer.pop_clip();
                return;
            }

            if !self.is_editing() && !show_mixed && !self.model.suffix.is_empty() {
                let suffix_x =
                    text_origin.x + text_layout.geometry.caret(display_value.len()).min.x;
                renderer.draw_text(
                    Vec2::new(suffix_x, text_origin.y),
                    &self.model.suffix,
                    text_color,
                    self.style.font_size,
                    None,
                );
            }

            if self.is_editing() {
                let caret_offset = text_layout
                    .geometry
                    .caret(self.edit.cursor.min(self.edit.edit_buffer.len()))
                    .min
                    .x;
                let caret_x =
                    (text_origin.x + caret_offset).min(self.geometry.field_bounds.max.x - 1.0);
                let caret_min = Vec2::new(
                    caret_x,
                    self.geometry.field_bounds.min.y + self.style.padding.y,
                );
                let caret_max = Vec2::new(
                    caret_x + self.style.caret_width,
                    self.geometry.field_bounds.max.y - self.style.padding.y,
                );
                let caret_rect = Rect::from_min_max(caret_min, caret_max);
                renderer.draw_rect(caret_rect, Some(self.style.caret_color), None);
                self.geometry.caret_rect.set(Some(caret_rect));
                self.geometry.caret_stamp.set(Some(text_layout.stamp));
            }
            renderer.pop_clip();
            painted_candidate = Some(self.make_geometry(&display_value, &text_layout, text_origin));
        }

        if let Some(error) = self
            .model
            .error
            .as_deref()
            .filter(|error| !error.trim().is_empty())
        {
            renderer.draw_text(
                Vec2::new(
                    self.geometry.control_bounds.min.x,
                    self.geometry.control_bounds.max.y + self.style.error_gap,
                ),
                error,
                self.style.error_color,
                self.style.error_font_size,
                None,
            );
        }
        if renderer.formula_font_atlas().last_error().is_none() {
            *self.geometry.painted_geometry.borrow_mut() = painted_candidate;
        } else {
            self.geometry.caret_rect.set(None);
        }
    }
}

fn draw_spinner_button(
    renderer: &mut Renderer,
    rect: Rect,
    increment: bool,
    style: &InputNumberStyle,
    interaction: SpinnerInteraction,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let background = if interaction.hovered {
        lerp_color(
            style.spinner_background,
            style.spinner_hover_background,
            interaction.hover_amount,
        )
    } else {
        style.spinner_background
    };
    let background = if interaction.pressed {
        lerp_color(
            background,
            style.spinner_pressed_background,
            interaction.press_amount,
        )
    } else {
        background
    };
    let radii = if increment {
        CornerRadii::new(0.0, style.corner_radii.top_right, 0.0, 0.0)
    } else {
        CornerRadii::new(0.0, 0.0, style.corner_radii.bottom_right, 0.0)
    };
    renderer.draw_rounded_rect_aa(rect, radii, Some(background), None);

    let center = Vec2::new(
        (rect.min.x + rect.max.x) * 0.5,
        (rect.min.y + rect.max.y) * 0.5,
    );
    // AntD 使用 7px 图标框；箭头尺寸独立于
    // 动画中 50%／60% 的按钮高度，避免字形自身膨胀。
    let half_width = 3.0_f32.min((rect.width() - 2.0).max(0.0) * 0.5);
    let half_height = 1.5_f32.min((rect.height() - 2.0).max(0.0) * 0.5);
    let direction = if increment { -1.0 } else { 1.0 };
    let points = [
        Vec2::new(center.x - half_width, center.y - direction * half_height),
        Vec2::new(center.x, center.y + direction * half_height),
        Vec2::new(center.x + half_width, center.y - direction * half_height),
    ];
    let icon_color = lerp_color(
        style.spinner_icon_color,
        style.focused_border_color,
        interaction.hover_amount,
    );
    renderer.draw_polyline_aa(
        &points,
        StrokeStyle::new(multiply_alpha(icon_color, interaction.opacity), 0.8),
    );
}
