use super::*;

/// 专用网格导出可在正常 Scene 网格仍缓存时准备新文本；
/// 观察性绘制结束时恢复全部编辑投影。
struct RestoreTextInputExport<'a> {
    input: &'a TextInput,
    caret: Option<Rect>,
    caret_stamp: Option<crate::font::MeasurementStamp>,
    query: Option<EditingGeometry>,
    painted: Option<PaintedEditingGeometry>,
    scroll: Vec2,
}

impl Drop for RestoreTextInputExport<'_> {
    fn drop(&mut self) {
        self.input.geometry.caret_rect.set(self.caret);
        self.input.geometry.caret_stamp.set(self.caret_stamp);
        *self.input.geometry.editing_geometry.borrow_mut() = self.query.take();
        *self.input.geometry.painted_geometry.borrow_mut() = self.painted.take();
        self.input.geometry.text_scroll.set(self.scroll);
    }
}

impl TextInput {
    pub(super) fn render_impl(&self, renderer: &mut Renderer) {
        let _export_restore = renderer
            .is_recording_widgets()
            .then(|| RestoreTextInputExport {
                input: self,
                caret: self.geometry.caret_rect.get(),
                caret_stamp: self.geometry.caret_stamp.get(),
                query: self.geometry.editing_geometry.borrow().clone(),
                painted: self.geometry.painted_geometry.borrow().clone(),
                scroll: self.geometry.text_scroll.get(),
            });
        self.geometry.caret_rect.set(None);
        self.geometry.painted_geometry.borrow_mut().take();

        let active_status = if self.model.error.is_some() || self.count_exceeded() {
            TextInputStatus::Error
        } else {
            self.model.status
        };
        let focus = self.motion.focus();
        let (mut background, mut border_color, text_color, placeholder_color) =
            if !self.model.enabled {
                (
                    self.style.background_disabled,
                    self.style.border_disabled,
                    self.style.text_disabled,
                    self.style.text_disabled,
                )
            } else {
                let base = if self.model.variant == TextInputVariant::Filled {
                    self.style.background_filled
                } else {
                    self.style.background
                };
                let hover = if self.model.variant == TextInputVariant::Filled {
                    self.style.background_filled_hover
                } else {
                    self.style.background_hover
                };
                let background = if self.model.read_only {
                    self.style.background_read_only
                } else {
                    lerp_color(
                        lerp_color(base, hover, self.motion.hover()),
                        self.style.background_focus,
                        focus,
                    )
                };
                let border = lerp_color(
                    lerp_color(
                        self.style.border_color,
                        self.style.border_hover,
                        self.motion.hover(),
                    ),
                    self.style.border_focus,
                    focus,
                );
                (
                    background,
                    border,
                    if self.model.read_only {
                        self.style.text_read_only
                    } else {
                        self.style.text_color
                    },
                    self.style.placeholder_color,
                )
            };
        if self.model.enabled {
            border_color = match active_status {
                TextInputStatus::Error => self.style.border_error,
                TextInputStatus::Warning => self.style.border_warning,
                TextInputStatus::None => border_color,
            };
            if self.model.variant == TextInputVariant::Filled
                && active_status == TextInputStatus::None
            {
                border_color = multiply_alpha(border_color, focus);
            }
        }
        if self.model.variant == TextInputVariant::Borderless {
            background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        }
        if focus > 0.0
            && self.model.enabled
            && self.model.variant == TextInputVariant::Outlined
            && self.style.focus_ring_width > 0.0
        {
            let color = match active_status {
                TextInputStatus::Error => self.style.focus_ring_error,
                TextInputStatus::Warning => self.style.focus_ring_warning,
                TextInputStatus::None => self.style.focus_ring_color,
            };
            let extent = self.style.focus_ring_gap + self.style.focus_ring_width * 0.5;
            renderer.draw_rounded_rect_aa(
                expand_rect(self.geometry.field_bounds, extent),
                expand_radii(self.style.corner_radii, extent),
                None,
                Some(StrokeStyle::new(
                    multiply_alpha(color, focus),
                    self.style.focus_ring_width,
                )),
            );
        }

        // 背景铺满控件；描边向内缩半个线宽，避免贴着父级裁剪边界时
        // 左边或上边只剩半条线，从而出现四边粗细不一致。
        renderer.draw_rounded_rect_aa(
            self.geometry.field_bounds,
            self.style.corner_radii,
            Some(background),
            None,
        );
        if self.style.border_width > 0.0 && self.model.variant == TextInputVariant::Underlined {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(
                        self.geometry.field_bounds.min.x,
                        self.geometry.field_bounds.max.y - self.style.border_width,
                    ),
                    self.geometry.field_bounds.max,
                ),
                Some(border_color),
                None,
            );
        } else if self.style.border_width > 0.0
            && self.model.variant != TextInputVariant::Borderless
        {
            let half = self.style.border_width * 0.5;
            let border_bounds = Rect::from_min_max(
                self.geometry.field_bounds.min + Vec2::splat(half),
                self.geometry.field_bounds.max - Vec2::splat(half),
            );
            renderer.draw_rounded_rect_aa(
                border_bounds,
                self.style.corner_radii.shrink(half),
                None,
                Some(StrokeStyle::new(border_color, self.style.border_width)),
            );
        }

        let padding = self.style.padding;
        self.render_decorations(renderer, text_color, placeholder_color);
        let content = self.content_rect();
        let available_width = content.width().max(1.0);

        let composition = (!self.edit.preedit.is_empty()).then(|| {
            let mut text = self.model.text.clone();
            text.replace_range(self.composition_range(), &self.edit.preedit);
            text
        });
        let source_text = composition.as_deref().unwrap_or(&self.model.text);
        let display = self.display_text(source_text);
        let visual_text = &*display;
        let Ok((base_layout, base_origin)) =
            self.layout_text_at_field(renderer, visual_text, available_width)
        else {
            self.geometry.editing_geometry.borrow_mut().take();
            self.geometry.caret_rect.set(None);
            return;
        };
        let caret_byte = if composition.is_some() {
            self.composition_range().start
        } else {
            self.edit.cursor
        } + self
            .edit
            .preedit_cursor
            .map(|(_, end)| clamp_grapheme_index(&self.edit.preedit, end))
            .unwrap_or(self.edit.preedit.len());
        let caret_byte = self.display_byte(source_text, caret_byte);
        let clip = content;
        let mut scroll = self.geometry.text_scroll.get();
        if self.edit.focused {
            let caret = base_layout.geometry.caret(caret_byte);
            let min = caret.min + base_origin - scroll;
            let max = caret.max + base_origin - scroll;
            for (offset, lo, hi, clip_lo, clip_hi) in [
                (
                    &mut scroll.x,
                    min.x,
                    max.x + self.style.caret_width,
                    clip.min.x,
                    clip.max.x,
                ),
                (&mut scroll.y, min.y, max.y, clip.min.y, clip.max.y),
            ] {
                if lo < clip_lo {
                    *offset -= clip_lo - lo;
                } else if hi > clip_hi {
                    *offset += hi - clip_hi;
                }
                *offset = offset.max(0.0);
            }
        }
        scroll.x = scroll
            .x
            .min((base_layout.bounds.width() + self.style.caret_width - clip.width()).max(0.0));
        scroll.y = if self.model.multiline {
            scroll
                .y
                .min((base_layout.bounds.height() - clip.height()).max(0.0))
        } else {
            0.0
        };
        self.geometry.text_scroll.set(scroll);
        let layout = &base_layout;
        let origin = base_origin - scroll;
        if composition.is_none() {
            self.cache_geometry(&base_layout, base_origin);
        }
        let translate = |rect: Rect| Rect::from_min_max(rect.min + origin, rect.max + origin);
        let content_clip = super::super::text_helpers::snap_text_clip_x(
            content,
            self.geometry.field_bounds,
            renderer.paint_device_scale(),
        );
        renderer.push_clip(content_clip);
        if visual_text.is_empty() {
            if let Some(placeholder) = self.model.placeholder.as_deref() {
                let result = self.layout_text_at_field(renderer, placeholder, available_width);
                let painted = match result {
                    Ok((placeholder, placeholder_origin)) => renderer
                        .draw_measured_text(&placeholder, placeholder_origin, placeholder_color)
                        .is_ok(),
                    Err(_) => false,
                };
                if !painted {
                    self.geometry.editing_geometry.borrow_mut().take();
                    self.geometry.caret_rect.set(None);
                    renderer.pop_clip();
                    return;
                }
            }
        } else {
            if self.edit.focused
                && composition.is_none()
                && let Some(selection) = self.selection_range()
            {
                let visual_byte = |byte| {
                    self.display_byte(
                        source_text,
                        if byte > self.edit.cursor {
                            byte + self.edit.preedit.len()
                        } else {
                            byte
                        },
                    )
                };
                for rect in layout
                    .geometry
                    .selection(visual_byte(selection.start), visual_byte(selection.end))
                {
                    renderer.draw_rounded_rect_aa(
                        translate(rect),
                        CornerRadii::same(2.0),
                        Some(self.style.selection_color),
                        None,
                    );
                }
            }
            if renderer
                .draw_measured_text(layout, origin, text_color)
                .is_err()
            {
                self.geometry.editing_geometry.borrow_mut().take();
                self.geometry.caret_rect.set(None);
                renderer.pop_clip();
                return;
            }
            if !self.edit.preedit.is_empty() {
                for rect in layout.geometry.selection(
                    self.display_byte(source_text, self.composition_range().start),
                    self.display_byte(
                        source_text,
                        self.composition_range().start + self.edit.preedit.len(),
                    ),
                ) {
                    let rect = translate(rect);
                    renderer.draw_rect(
                        Rect::from_min_max(Vec2::new(rect.min.x, rect.max.y - 1.0), rect.max),
                        Some(self.style.caret_color),
                        None,
                    );
                }
            }
        }
        if self.model.enabled && self.edit.focused && content.width() > 0.0 {
            let mut caret = translate(layout.geometry.caret(caret_byte));
            if layout.geometry.lines.is_empty() {
                caret = Rect::from_min_max(
                    origin,
                    origin + Vec2::new(0.0, self.style.font_size * 1.15),
                );
            }
            caret.max.x = caret.min.x + self.style.caret_width;
            caret.max.y = caret.max.y.min(self.geometry.field_bounds.max.y - padding.y);
            renderer.draw_rect(caret, Some(self.style.caret_color), None);
            if !self.model.read_only {
                self.geometry.caret_rect.set(Some(caret));
                self.geometry.caret_stamp.set(Some(layout.stamp));
            }
        }
        renderer.pop_clip();

        if self.model.password
            && self.model.password_reveal
            && let Some(button) = &self.reveal_button
        {
            renderer.render_widget(button.as_ref());
        }

        if let Some(error) = self.model.error.as_deref()
            && self.geometry.bounds.max.y - self.geometry.field_bounds.max.y >= self.error_height()
        {
            renderer.draw_text(
                Vec2::new(
                    self.geometry.field_bounds.min.x,
                    self.geometry.field_bounds.max.y + self.style.error_gap,
                ),
                error,
                self.style.error_color,
                self.style.error_font_size,
                Some(self.geometry.field_bounds.width()),
            );
        }
        if renderer.formula_font_atlas().last_error().is_none() {
            self.cache_painted_geometry(&base_layout, origin, source_text);
        } else {
            self.geometry.caret_rect.set(None);
        }
    }

    fn draw_decoration_text(&self, renderer: &mut Renderer, text: &str, x: f32, color: Color32) {
        let request = crate::FontRequest::default().with_weight(self.style.font_weight);
        if let Ok(layout) = renderer.measure_text_with_request(
            text,
            self.style.font_size,
            crate::font::TextLayoutOptions::default(),
            &request,
        ) {
            let height = layout.bounds.height().max(self.style.font_size * 1.15);
            let y = self.geometry.field_bounds.min.y
                + (self.geometry.field_bounds.height() - height).max(0.0) * 0.5;
            let _ = renderer.draw_measured_text(&layout, Vec2::new(x, y), color);
        }
    }

    pub(super) fn render_decorations(
        &self,
        renderer: &mut Renderer,
        text_color: Color32,
        placeholder_color: Color32,
    ) {
        let content = self.content_rect();
        let icon = self.icon_width();
        let icon_y =
            self.geometry.field_bounds.min.y + (self.geometry.field_bounds.height() - icon) * 0.5;
        renderer.push_clip(self.geometry.field_bounds);
        let icon_color = self.model.decoration_icon_color.unwrap_or(text_color);
        let clear_color = self
            .model
            .decoration_clear_color
            .unwrap_or(placeholder_color);
        let mut x = self.geometry.field_bounds.min.x + self.style.padding.x;
        if let Some(reference) = &self.model.prefix_icon {
            renderer.draw_icon(
                reference,
                Rect::from_min_max(Vec2::new(x, icon_y), Vec2::new(x + icon, icon_y + icon)),
                icon_color,
            );
            x += icon + 4.0;
        }
        if let Some(text) = &self.model.prefix {
            self.draw_decoration_text(renderer, text, x, text_color);
        }
        x = content.max.x + 4.0;
        if let Some(text) = &self.model.suffix {
            self.draw_decoration_text(renderer, text, x, text_color);
            x += self.decoration_text_width(text) + 4.0;
        }
        if let Some(reference) = &self.model.suffix_icon {
            renderer.draw_icon(
                reference,
                Rect::from_min_max(Vec2::new(x, icon_y), Vec2::new(x + icon, icon_y + icon)),
                icon_color,
            );
            x += icon + 4.0;
        }
        if self.model.show_count {
            self.draw_decoration_text(
                renderer,
                &self.count_label(),
                x + 4.0,
                if self.count_exceeded() {
                    self.style.border_error
                } else {
                    placeholder_color
                },
            );
        }
        {
            let action = DecorationAction::Clear;
            if let Some(rect) = self.decoration_rect(action) {
                let center = Vec2::new(
                    (rect.min.x + rect.max.x) * 0.5,
                    (rect.min.y + rect.max.y) * 0.5,
                );
                let radius = self.style.font_size * 0.4;
                renderer.draw_circle(center, radius, Some(clear_color), None);
                let d = radius * 0.42;
                let ink = self.style.background;
                renderer.draw_polyline(
                    &[center - Vec2::splat(d), center + Vec2::splat(d)],
                    StrokeStyle::new(ink, 1.0),
                    false,
                );
                renderer.draw_polyline(
                    &[center + Vec2::new(-d, d), center + Vec2::new(d, -d)],
                    StrokeStyle::new(ink, 1.0),
                    false,
                );
            }
        }
        renderer.pop_clip();
    }
}
