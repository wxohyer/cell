use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction};
use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
};

/// 颜色选择器的交互事件，记录颜色变化与来源区域。
#[derive(Clone, Copy, Debug)]
pub struct ColorPickerEvent {
    pub changed: bool,
    pub color: Color32,
    pub part: Option<ColorPickerPart>,
    pub preset: Option<usize>,
}

impl Default for ColorPickerEvent {
    fn default() -> Self {
        Self {
            changed: false,
            color: Color32::transparent(),
            part: None,
            preset: None,
        }
    }
}

/// 颜色选择器中可交互的区域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPickerPart {
    Palette,
    Hue,
    Alpha,
    Preset(usize),
}

/// 具有圆角、阴影与多区域的颜色选择器控件。
#[derive(Clone, Debug)]
pub struct ColorPicker {
    id: WidgetId,
    style: ColorPickerStyle,
    trigger_rect: Rect,
    popup_rect: Rect,
    palette_rect: Rect,
    hue_rect: Rect,
    alpha_rect: Option<Rect>,
    preview_rect: Option<Rect>,
    preset_area_rect: Option<Rect>,
    preset_rects: Vec<Rect>,
    preset_colors: Vec<Color32>,
    selected_preset: Option<usize>,
    hue: f32,
    saturation: f32,
    value: f32,
    alpha: f32,
    dragging: Option<ColorPickerPart>,
    hovered: Option<ColorPickerPart>,
    popup_visible: bool,
    trigger_hovered: bool,
    trigger_pressed: bool,
    dirty: bool,
}

impl ColorPicker {
    pub fn new() -> Self {
        Self::with_style(ColorPickerStyle::default())
    }

    pub fn with_style(style: ColorPickerStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            style,
            trigger_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            popup_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            palette_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            hue_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            alpha_rect: None,
            preview_rect: None,
            preset_area_rect: None,
            preset_rects: Vec::new(),
            preset_colors: Vec::new(),
            selected_preset: None,
            hue: 0.0,
            saturation: 0.0,
            value: 1.0,
            alpha: 1.0,
            dragging: None,
            hovered: None,
            popup_visible: false,
            trigger_hovered: false,
            trigger_pressed: false,
            dirty: true,
        }
    }

    pub fn style(&self) -> &ColorPickerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ColorPickerStyle {
        &mut self.style
    }

    pub fn is_popup_visible(&self) -> bool {
        self.popup_visible
    }

    pub fn presets(&self) -> &[Color32] {
        &self.preset_colors
    }

    pub fn set_presets(&mut self, presets: Vec<Color32>) {
        self.preset_colors = presets;
        self.preset_rects.resize(
            self.preset_colors.len(),
            Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        );
        self.selected_preset = self.find_matching_preset(self.color());
        self.dirty = true;
    }

    pub fn selected_preset(&self) -> Option<usize> {
        self.selected_preset
    }

    pub fn color(&self) -> Color32 {
        hsva_to_color32(self.hue, self.saturation, self.value, self.alpha)
    }

    pub fn set_color(&mut self, color: Color32) {
        let (h, s, v, a) = color32_to_hsva(color);
        let mut changed = false;
        changed |= set_if_changed(&mut self.hue, h);
        changed |= set_if_changed(&mut self.saturation, s);
        changed |= set_if_changed(&mut self.value, v);
        changed |= set_if_changed(&mut self.alpha, a);
        self.selected_preset = self.find_matching_preset(color);
        if changed {
            self.dirty = true;
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> ColorPickerEvent {
        let mut event = ColorPickerEvent::default();
        let mut changed_part: Option<ColorPickerPart> = None;

        if let Some(pointer) = interaction.pointer {
            let over_trigger = rect_contains(self.trigger_rect, pointer.position);
            if self.trigger_hovered != over_trigger {
                self.trigger_hovered = over_trigger;
                self.dirty = true;
            }

            let over_popup = self.popup_visible && rect_contains(self.popup_rect, pointer.position);

            if pointer.pressed {
                if over_trigger {
                    if !self.trigger_pressed {
                        self.trigger_pressed = true;
                        self.dirty = true;
                    }
                } else {
                    if self.trigger_pressed {
                        self.trigger_pressed = false;
                        self.dirty = true;
                    }
                    if self.popup_visible && !over_popup {
                        self.popup_visible = false;
                        self.hovered = None;
                        self.dragging = None;
                        self.dirty = true;
                    }
                }
            }

            if pointer.released {
                let trigger_click = self.trigger_pressed && over_trigger;
                if self.trigger_pressed {
                    self.trigger_pressed = false;
                    self.dirty = true;
                }
                if trigger_click {
                    let new_visible = !self.popup_visible;
                    if self.popup_visible != new_visible {
                        self.popup_visible = new_visible;
                        self.hovered = None;
                        self.dragging = None;
                        self.dirty = true;
                    }
                } else if self.popup_visible && !over_popup && !over_trigger {
                    self.popup_visible = false;
                    self.hovered = None;
                    self.dragging = None;
                    self.dirty = true;
                }
            }

            let allow_popup_interaction = self.popup_visible && !(pointer.pressed && over_trigger);

            if allow_popup_interaction {
                let hit = self.hit_test(pointer.position);
                if self.hovered != hit {
                    self.hovered = hit;
                    self.dirty = true;
                }

                if pointer.pressed {
                    if let Some(part) = hit {
                        match part {
                            ColorPickerPart::Preset(_) => {
                                if self.apply_pointer(part, pointer.position) {
                                    changed_part = Some(part);
                                }
                            }
                            _ => {
                                if self.dragging != Some(part) {
                                    self.dragging = Some(part);
                                    self.dirty = true;
                                }
                                if self.apply_pointer(part, pointer.position) {
                                    changed_part = Some(part);
                                }
                            }
                        }
                    }
                } else if let Some(part) = self.dragging {
                    if self.apply_pointer(part, pointer.position) {
                        changed_part = Some(part);
                    }
                    if pointer.released {
                        self.dragging = None;
                        self.dirty = true;
                    }
                } else if pointer.released {
                    if let Some(part) = hit {
                        if self.apply_pointer(part, pointer.position) {
                            changed_part = Some(part);
                        }
                    }
                }

                if pointer.released && self.dragging.is_some() {
                    self.dragging = None;
                    self.dirty = true;
                }
            } else {
                if self.hovered.take().is_some() {
                    self.dirty = true;
                }
                if self.dragging.take().is_some() {
                    self.dirty = true;
                }
            }
        } else {
            if self.trigger_hovered {
                self.trigger_hovered = false;
                self.dirty = true;
            }
            if self.trigger_pressed {
                self.trigger_pressed = false;
                self.dirty = true;
            }
            if self.hovered.take().is_some() {
                self.dirty = true;
            }
            if self.dragging.take().is_some() {
                self.dirty = true;
            }
        }

        if let Some(part) = changed_part {
            event.changed = true;
            event.color = self.color();
            event.part = Some(part);
            if let ColorPickerPart::Preset(index) = part {
                event.preset = Some(index);
            }
        }

        event
    }

    fn hit_test(&self, position: Vec2) -> Option<ColorPickerPart> {
        if !self.popup_visible {
            return None;
        }
        if rect_contains(self.palette_rect, position) {
            Some(ColorPickerPart::Palette)
        } else if rect_contains(self.hue_rect, position) {
            Some(ColorPickerPart::Hue)
        } else {
            if let Some(alpha_rect) = self.alpha_rect {
                if rect_contains(alpha_rect, position) {
                    return Some(ColorPickerPart::Alpha);
                }
            }
            if let Some(area) = self.preset_area_rect {
                if rect_contains(area, position) {
                    if let Some((index, _)) = self
                        .preset_rects
                        .iter()
                        .enumerate()
                        .find(|(_, rect)| rect_contains(**rect, position))
                    {
                        return Some(ColorPickerPart::Preset(index));
                    }
                }
            }
            None
        }
    }

    fn apply_pointer(&mut self, part: ColorPickerPart, position: Vec2) -> bool {
        match part {
            ColorPickerPart::Palette => {
                let rect = self.palette_inner_rect();
                if rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON {
                    return false;
                }
                let s = ((position.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                let v = (1.0 - (position.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
                let mut changed = false;
                changed |= set_if_changed(&mut self.saturation, s);
                changed |= set_if_changed(&mut self.value, v);
                if changed {
                    self.selected_preset = None;
                }
                if changed {
                    self.dirty = true;
                }
                changed
            }
            ColorPickerPart::Hue => {
                let rect = self.hue_inner_rect();
                if rect.width() <= f32::EPSILON {
                    return false;
                }
                let h = ((position.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                let changed = set_if_changed(&mut self.hue, h);
                if changed {
                    self.selected_preset = None;
                }
                if changed {
                    self.dirty = true;
                }
                changed
            }
            ColorPickerPart::Alpha => {
                let Some(alpha_rect) = self.alpha_rect else {
                    return false;
                };
                let rect = inset_rect(alpha_rect, Vec2::splat(self.style.bar_inner_padding));
                if rect.width() <= f32::EPSILON {
                    return false;
                }
                let a = ((position.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                let changed = set_if_changed(&mut self.alpha, a);
                if changed {
                    self.selected_preset = None;
                }
                if changed {
                    self.dirty = true;
                }
                changed
            }
            ColorPickerPart::Preset(index) => {
                if let Some(color) = self.preset_colors.get(index).copied() {
                    self.set_color(color);
                    self.selected_preset = Some(index);
                    self.dirty = true;
                    true
                } else {
                    false
                }
            }
        }
    }

    fn find_matching_preset(&self, color: Color32) -> Option<usize> {
        let target = color.to_rgba();
        self.preset_colors
            .iter()
            .enumerate()
            .find_map(|(index, preset)| {
                let [r, g, b, a] = preset.to_rgba();
                let diff = (r as i32 - target[0] as i32).abs()
                    + (g as i32 - target[1] as i32).abs()
                    + (b as i32 - target[2] as i32).abs()
                    + (a as i32 - target[3] as i32).abs();
                if diff <= 4 { Some(index) } else { None }
            })
    }

    fn palette_inner_rect(&self) -> Rect {
        inset_rect(
            self.palette_rect,
            Vec2::splat(self.style.palette_inner_padding),
        )
    }

    fn hue_inner_rect(&self) -> Rect {
        inset_rect(self.hue_rect, Vec2::splat(self.style.bar_inner_padding))
    }

    fn update_sub_rects(&mut self) {
        let padding = self.style.padding;
        let available_width = (self.popup_rect.width() - padding.x * 2.0).max(1.0);
        let slider_space = self.style.hue_height
            + if self.style.show_alpha {
                self.style.spacing + self.style.alpha_height
            } else {
                0.0
            };
        let mut extra_space = 0.0;
        if self.style.show_preview {
            extra_space += self.style.preview_spacing + self.style.preview_height;
        }
        if self.style.show_presets && !self.preset_colors.is_empty() {
            let columns = self.style.preset_columns.max(1) as usize;
            let rows = (self.preset_colors.len() + columns - 1) / columns;
            let presets_height = rows as f32 * self.style.preset_item_size.y
                + (rows.saturating_sub(1)) as f32 * self.style.preset_spacing.y
                + self.style.preset_section_spacing;
            extra_space += presets_height;
        }

        let available_height = (self.popup_rect.height()
            - padding.y * 2.0
            - slider_space
            - extra_space
            - self.style.spacing)
            .max(1.0);
        let palette_height = available_height
            .min(self.style.palette_height)
            .max(self.style.palette_min_height.min(available_height));
        let palette_width = available_width;
        let mut current_y = self.popup_rect.min.y + padding.y;
        let palette_min = Vec2::new(self.popup_rect.min.x + padding.x, current_y);
        let palette_max = Vec2::new(
            palette_min.x + palette_width,
            palette_min.y + palette_height,
        );
        let palette_rect = Rect::from_min_max(palette_min, palette_max);

        if rect_changed(&self.palette_rect, &palette_rect) {
            self.palette_rect = palette_rect;
            self.dirty = true;
        }

        current_y = palette_rect.max.y + self.style.spacing;
        let hue_min = Vec2::new(self.popup_rect.min.x + padding.x, current_y);
        let hue_max = Vec2::new(
            hue_min.x + available_width,
            hue_min.y + self.style.hue_height,
        );
        let hue_rect = Rect::from_min_max(hue_min, hue_max);
        if rect_changed(&self.hue_rect, &hue_rect) {
            self.hue_rect = hue_rect;
            self.dirty = true;
        }

        current_y = hue_rect.max.y;
        if self.style.show_alpha {
            let alpha_min = Vec2::new(
                self.popup_rect.min.x + padding.x,
                current_y + self.style.spacing,
            );
            let alpha_max = Vec2::new(
                alpha_min.x + available_width,
                alpha_min.y + self.style.alpha_height,
            );
            let alpha_rect = Rect::from_min_max(alpha_min, alpha_max);
            match (&self.alpha_rect, &alpha_rect) {
                (Some(current), new) if !rect_changed(current, new) => {}
                _ => {
                    self.alpha_rect = Some(alpha_rect);
                    self.dirty = true;
                }
            }
            current_y = alpha_rect.max.y;
        } else {
            if self.alpha_rect.take().is_some() {
                self.dirty = true;
            }
            current_y = hue_rect.max.y;
        }

        if self.style.show_preview {
            current_y += self.style.preview_spacing;
            let preview_min = Vec2::new(self.popup_rect.min.x + padding.x, current_y);
            let preview_max = Vec2::new(
                preview_min.x + available_width,
                preview_min.y + self.style.preview_height,
            );
            let preview_rect = Rect::from_min_max(preview_min, preview_max);
            match (&self.preview_rect, &preview_rect) {
                (Some(current), new) if !rect_changed(current, new) => {}
                _ => {
                    self.preview_rect = Some(preview_rect);
                    self.dirty = true;
                }
            }
            current_y = preview_rect.max.y;
        } else if self.preview_rect.take().is_some() {
            self.dirty = true;
        }

        if self.style.show_presets && !self.preset_colors.is_empty() {
            current_y += self.style.preset_section_spacing;
            let columns = self.style.preset_columns.max(1) as usize;
            let rows = (self.preset_colors.len() + columns - 1) / columns;
            let preset_min = Vec2::new(self.popup_rect.min.x + padding.x, current_y);
            let total_height = rows as f32 * self.style.preset_item_size.y
                + (rows.saturating_sub(1)) as f32 * self.style.preset_spacing.y;
            let preset_max = Vec2::new(preset_min.x + available_width, preset_min.y + total_height);
            let preset_area = Rect::from_min_max(preset_min, preset_max);
            match (&self.preset_area_rect, &preset_area) {
                (Some(current), new) if !rect_changed(current, new) => {}
                _ => {
                    self.preset_area_rect = Some(preset_area);
                    self.dirty = true;
                }
            }

            self.preset_rects.resize(
                self.preset_colors.len(),
                Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            );
            let mut index = 0;
            let mut y = preset_area.min.y;
            for _ in 0..rows {
                let mut x = preset_area.min.x;
                for _ in 0..columns {
                    if index >= self.preset_colors.len() {
                        break;
                    }
                    let cell = Rect::from_min_max(
                        Vec2::new(x, y),
                        Vec2::new(
                            x + self.style.preset_item_size.x,
                            y + self.style.preset_item_size.y,
                        ),
                    );
                    if self.preset_rects[index] != cell {
                        self.preset_rects[index] = cell;
                        self.dirty = true;
                    }
                    index += 1;
                    x += self.style.preset_item_size.x + self.style.preset_spacing.x;
                }
                y += self.style.preset_item_size.y + self.style.preset_spacing.y;
            }
        } else {
            if self.preset_area_rect.take().is_some() {
                self.dirty = true;
            }
            if !self.preset_rects.is_empty() {
                self.preset_rects.clear();
                self.dirty = true;
            }
        }
    }

    fn is_active(&self, part: ColorPickerPart) -> bool {
        self.dragging == Some(part) || (self.dragging.is_none() && self.hovered == Some(part))
    }

    fn render_trigger(&self, renderer: &mut Renderer) {
        let mut background = self.style.trigger_background_color;
        if self.trigger_hovered || self.trigger_pressed {
            background = adjust_luminance(background, 8);
        }
        if self.popup_visible {
            background = adjust_luminance(background, 12);
        }

        let border = self.style.trigger_border_color.map(|color| {
            let mut color = color;
            if self.popup_visible {
                color = adjust_luminance(color, 24);
            } else if self.trigger_hovered || self.trigger_pressed {
                color = adjust_luminance(color, 16);
            }
            StrokeStyle::new(color, self.style.trigger_border_width)
        });

        renderer.draw_rounded_rect(
            self.trigger_rect,
            self.style.trigger_corner_radii,
            Some(background),
            border,
        );

        let inner = inset_rect(self.trigger_rect, self.style.trigger_padding);
        if inner.width() <= f32::EPSILON || inner.height() <= f32::EPSILON {
            return;
        }

        let current_color = self.color();
        let swatch_size = Vec2::new(
            self.style.trigger_swatch_size.x.min(inner.width()),
            self.style.trigger_swatch_size.y.min(inner.height()),
        );
        let swatch_min = Vec2::new(
            inner.min.x,
            inner.min.y + (inner.height() - swatch_size.y).max(0.0) * 0.5,
        );
        let swatch_rect = Rect::from_min_max(
            swatch_min,
            Vec2::new(swatch_min.x + swatch_size.x, swatch_min.y + swatch_size.y),
        );
        renderer.draw_rounded_rect(
            swatch_rect,
            self.style.trigger_swatch_corner_radii,
            Some(current_color),
            self.style
                .trigger_swatch_border_color
                .map(|color| StrokeStyle::new(color, self.style.trigger_swatch_border_width)),
        );

        if self.style.trigger_show_value {
            let mut text = color_to_hex_string(current_color);
            if self.style.trigger_show_alpha {
                let alpha_percent = (self.alpha * 100.0).round().clamp(0.0, 100.0) as i32;
                text = format!("{}  {:>3}%", text, alpha_percent);
            }
            let text_x = swatch_rect.max.x + self.style.trigger_value_spacing;
            if text_x < inner.max.x {
                let text_origin = Vec2::new(text_x, inner.min.y);
                renderer.draw_text(
                    text_origin,
                    &text,
                    self.style.trigger_text_color,
                    self.style.trigger_font_size,
                    None,
                );
            }
        }
    }
}

impl Widget for ColorPicker {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.trigger_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let trigger_size = Vec2::new(
            self.style.trigger_size.x.min(max_size.x),
            self.style.trigger_size.y.min(max_size.y),
        );
        let trigger_rect = Rect::from_min_max(origin, origin + trigger_size);
        if rect_changed(&self.trigger_rect, &trigger_rect) {
            self.trigger_rect = trigger_rect;
            self.dirty = true;
        }

        let popup_origin = Vec2::new(
            self.trigger_rect.min.x + self.style.popup_offset.x,
            self.trigger_rect.max.y + self.style.popup_offset.y,
        );
        let popup_size = Vec2::new(self.style.preferred_size.x, self.style.preferred_size.y);
        let popup_rect = Rect::from_min_max(popup_origin, popup_origin + popup_size);
        if rect_changed(&self.popup_rect, &popup_rect) {
            self.popup_rect = popup_rect;
            self.dirty = true;
        }
        self.update_sub_rects();
    }

    fn bounds(&self) -> Rect {
        self.trigger_rect
    }

    fn render(&self, renderer: &mut Renderer) {
        self.render_trigger(renderer);

        if !self.popup_visible {
            return;
        }

        let border = self
            .style
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.border_width));
        renderer.draw_rounded_rect_with_shadow(
            self.popup_rect,
            self.style.corner_radii,
            Some(self.style.background_color),
            border,
            self.style.shadow,
        );

        let palette_border = self.style.palette_border_color.map(|color| {
            let color = if self.is_active(ColorPickerPart::Palette) {
                adjust_luminance(color, 20)
            } else {
                color
            };
            StrokeStyle::new(color, self.style.palette_border_width)
        });
        renderer.draw_rounded_rect_with_shadow(
            self.palette_rect,
            self.style.palette_corner_radii,
            Some(self.style.palette_background_color),
            palette_border,
            self.style.palette_shadow,
        );
        let palette_inner = self.palette_inner_rect();
        renderer.draw_color_picker_palette(palette_inner, self.hue, self.alpha);
        let selector_center = Vec2::new(
            palette_inner.min.x + palette_inner.width() * self.saturation,
            palette_inner.max.y - palette_inner.height() * self.value,
        );
        draw_selector(renderer, selector_center, &self.style);

        let hue_border = self.style.hue_border_color.map(|color| {
            let color = if self.is_active(ColorPickerPart::Hue) {
                adjust_luminance(color, 20)
            } else {
                color
            };
            StrokeStyle::new(color, self.style.hue_border_width)
        });
        renderer.draw_rounded_rect(
            self.hue_rect,
            self.style.hue_corner_radii,
            Some(self.style.hue_background_color),
            hue_border,
        );
        let hue_inner = self.hue_inner_rect();
        renderer.draw_color_picker_hue_bar(hue_inner, self.alpha);
        let hue_indicator_x = hue_inner.min.x + hue_inner.width() * self.hue;
        draw_bar_indicator(
            renderer,
            hue_indicator_x,
            self.hue_rect,
            self.style.hue_indicator_width,
            self.style.hue_indicator_color,
        );

        if let Some(alpha_rect) = self.alpha_rect {
            let alpha_border = self.style.alpha_border_color.map(|color| {
                let color = if self.is_active(ColorPickerPart::Alpha) {
                    adjust_luminance(color, 20)
                } else {
                    color
                };
                StrokeStyle::new(color, self.style.alpha_border_width)
            });
            renderer.draw_rounded_rect(
                alpha_rect,
                self.style.alpha_corner_radii,
                Some(self.style.alpha_background_color),
                alpha_border,
            );
            let alpha_inner = inset_rect(alpha_rect, Vec2::splat(self.style.bar_inner_padding));
            draw_checkerboard(
                renderer,
                alpha_inner,
                self.style.alpha_checker_size,
                self.style.alpha_checker_light,
                self.style.alpha_checker_dark,
            );
            renderer.draw_color_picker_alpha_bar(
                alpha_inner,
                self.hue,
                self.saturation,
                self.value,
            );
            let alpha_indicator_x = alpha_inner.min.x + alpha_inner.width() * self.alpha;
            draw_bar_indicator(
                renderer,
                alpha_indicator_x,
                alpha_rect,
                self.style.alpha_indicator_width,
                self.style.alpha_indicator_color,
            );
        }

        if let Some(preview_rect) = self.preview_rect {
            renderer.draw_rounded_rect(
                preview_rect,
                self.style.preview_corner_radii,
                Some(self.style.preview_background_color),
                self.style
                    .preview_border_color
                    .map(|color| StrokeStyle::new(color, self.style.preview_border_width)),
            );

            let inner = inset_rect(preview_rect, self.style.preview_padding);
            let current_color = self.color();
            let swatch_size = inner.height();
            let swatch_rect =
                Rect::from_min_max(inner.min, Vec2::new(inner.min.x + swatch_size, inner.max.y));
            renderer.draw_rounded_rect(
                swatch_rect,
                CornerRadii::same(swatch_size * 0.25),
                Some(current_color),
                None,
            );

            let hex_text = color_to_hex_string(current_color);
            let alpha_percent = (self.alpha * 100.0).round().clamp(0.0, 100.0) as i32;
            let text = format!("{}  α{:>3}%", hex_text, alpha_percent);
            let text_origin = Vec2::new(
                swatch_rect.max.x + self.style.preview_value_spacing,
                inner.min.y,
            );
            renderer.draw_text(
                text_origin,
                &text,
                self.style.preview_text_color,
                self.style.preview_font_size,
                None,
            );
        }

        if self.style.show_presets && !self.preset_colors.is_empty() {
            if let Some(area) = self.preset_area_rect {
                renderer.draw_rounded_rect(
                    area,
                    self.style.preset_corner_radii,
                    Some(self.style.preset_background_color),
                    self.style
                        .preset_border_color
                        .map(|color| StrokeStyle::new(color, self.style.preset_border_width)),
                );
                for (index, rect) in self.preset_rects.iter().enumerate() {
                    if let Some(color) = self.preset_colors.get(index) {
                        let inset = Vec2::splat(self.style.preset_item_padding);
                        let swatch_rect = inset_rect(*rect, inset);
                        let hovered = matches!(
                            self.hovered,
                            Some(ColorPickerPart::Preset(i)) if i == index
                        );
                        let selected = self.selected_preset == Some(index);
                        let mut border_color = self.style.preset_item_border_color;
                        let mut border_width = self.style.preset_item_border_width;
                        let mut fill = *color;
                        if hovered {
                            fill = adjust_luminance(fill, 18);
                            border_color = Some(self.style.preset_item_hover_border);
                        }
                        if selected {
                            border_color = Some(self.style.preset_item_selected_border);
                            border_width = self.style.preset_item_border_width.max(2.0);
                        }
                        renderer.draw_rounded_rect(
                            swatch_rect,
                            self.style.preset_item_corner_radii,
                            Some(fill),
                            border_color.map(|color| StrokeStyle::new(color, border_width)),
                        );
                    }
                }
            }
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ColorPickerStyle {
    pub trigger_size: Vec2,
    pub popup_offset: Vec2,
    pub trigger_background_color: Color32,
    pub trigger_border_color: Option<Color32>,
    pub trigger_border_width: f32,
    pub trigger_corner_radii: CornerRadii,
    pub trigger_padding: Vec2,
    pub trigger_swatch_size: Vec2,
    pub trigger_swatch_corner_radii: CornerRadii,
    pub trigger_swatch_border_color: Option<Color32>,
    pub trigger_swatch_border_width: f32,
    pub trigger_value_spacing: f32,
    pub trigger_text_color: Color32,
    pub trigger_font_size: f32,
    pub trigger_show_value: bool,
    pub trigger_show_alpha: bool,
    pub preferred_size: Vec2,
    pub padding: Vec2,
    pub spacing: f32,
    pub background_color: Color32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub palette_background_color: Color32,
    pub palette_corner_radii: CornerRadii,
    pub palette_min_height: f32,
    pub palette_height: f32,
    pub palette_border_color: Option<Color32>,
    pub palette_border_width: f32,
    pub palette_shadow: Option<Shadow>,
    pub palette_inner_padding: f32,
    pub palette_steps: u32,
    pub selector_radius: f32,
    pub selector_fill: Option<Color32>,
    pub selector_outer_color: Color32,
    pub selector_outer_width: f32,
    pub selector_inner_color: Color32,
    pub selector_inner_width: f32,
    pub hue_height: f32,
    pub hue_background_color: Color32,
    pub hue_corner_radii: CornerRadii,
    pub hue_border_color: Option<Color32>,
    pub hue_border_width: f32,
    pub hue_segments: u32,
    pub hue_indicator_color: Color32,
    pub hue_indicator_width: f32,
    pub bar_inner_padding: f32,
    pub show_alpha: bool,
    pub alpha_height: f32,
    pub alpha_background_color: Color32,
    pub alpha_corner_radii: CornerRadii,
    pub alpha_border_color: Option<Color32>,
    pub alpha_border_width: f32,
    pub alpha_segments: u32,
    pub alpha_indicator_color: Color32,
    pub alpha_indicator_width: f32,
    pub alpha_checker_light: Color32,
    pub alpha_checker_dark: Color32,
    pub alpha_checker_size: f32,
    pub show_preview: bool,
    pub preview_height: f32,
    pub preview_background_color: Color32,
    pub preview_border_color: Option<Color32>,
    pub preview_border_width: f32,
    pub preview_corner_radii: CornerRadii,
    pub preview_padding: Vec2,
    pub preview_text_color: Color32,
    pub preview_font_size: f32,
    pub preview_value_spacing: f32,
    pub preview_spacing: f32,
    pub show_presets: bool,
    pub preset_section_spacing: f32,
    pub preset_columns: usize,
    pub preset_item_size: Vec2,
    pub preset_spacing: Vec2,
    pub preset_corner_radii: CornerRadii,
    pub preset_background_color: Color32,
    pub preset_border_color: Option<Color32>,
    pub preset_border_width: f32,
    pub preset_item_padding: f32,
    pub preset_item_corner_radii: CornerRadii,
    pub preset_item_border_color: Option<Color32>,
    pub preset_item_border_width: f32,
    pub preset_item_hover_border: Color32,
    pub preset_item_selected_border: Color32,
}

impl Default for ColorPickerStyle {
    fn default() -> Self {
        Self {
            trigger_size: Vec2::new(132.0, 36.0),
            popup_offset: Vec2::new(0.0, 8.0),
            trigger_background_color: Color32::from_rgb(40, 44, 56),
            trigger_border_color: Some(Color32::from_rgb(70, 74, 88)),
            trigger_border_width: 1.0,
            trigger_corner_radii: CornerRadii::same(8.0),
            trigger_padding: Vec2::new(10.0, 6.0),
            trigger_swatch_size: Vec2::new(22.0, 22.0),
            trigger_swatch_corner_radii: CornerRadii::same(6.0),
            trigger_swatch_border_color: Some(Color32::from_rgb(28, 30, 38)),
            trigger_swatch_border_width: 1.0,
            trigger_value_spacing: 8.0,
            trigger_text_color: Color32::from_rgb(220, 224, 235),
            trigger_font_size: 16.0,
            trigger_show_value: true,
            trigger_show_alpha: true,
            preferred_size: Vec2::new(360.0, 480.0),
            padding: Vec2::new(16.0, 16.0),
            spacing: 14.0,
            background_color: Color32::from_rgb(34, 36, 44),
            corner_radii: CornerRadii::same(14.0),
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 6.0),
                spread: 0.0,
                blur: 24.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 110),
            }),
            border_color: Some(Color32::from_rgb(70, 74, 88)),
            border_width: 1.0,
            palette_background_color: Color32::from_rgb(40, 44, 56),
            palette_corner_radii: CornerRadii::same(12.0),
            palette_min_height: 160.0,
            palette_height: 260.0,
            palette_border_color: Some(Color32::from_rgb(72, 80, 96)),
            palette_border_width: 1.0,
            palette_shadow: Some(Shadow {
                offset: Vec2::new(0.0, 3.0),
                spread: 0.0,
                blur: 12.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 80),
            }),
            palette_inner_padding: 6.0,
            palette_steps: 16,
            selector_radius: 8.0,
            selector_fill: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 30)),
            selector_outer_color: Color32::from_rgba_unmultiplied(0, 0, 0, 180),
            selector_outer_width: 4.0,
            selector_inner_color: Color32::from_rgb(255, 255, 255),
            selector_inner_width: 2.0,
            hue_height: 18.0,
            hue_background_color: Color32::from_rgb(38, 40, 50),
            hue_corner_radii: CornerRadii::same(9.0),
            hue_border_color: Some(Color32::from_rgb(68, 72, 86)),
            hue_border_width: 1.0,
            hue_segments: 36,
            hue_indicator_color: Color32::from_rgb(255, 255, 255),
            hue_indicator_width: 3.0,
            bar_inner_padding: 4.0,
            show_alpha: true,
            alpha_height: 18.0,
            alpha_background_color: Color32::from_rgb(38, 40, 50),
            alpha_corner_radii: CornerRadii::same(9.0),
            alpha_border_color: Some(Color32::from_rgb(68, 72, 86)),
            alpha_border_width: 1.0,
            alpha_segments: 36,
            alpha_indicator_color: Color32::from_rgb(255, 255, 255),
            alpha_indicator_width: 3.0,
            alpha_checker_light: Color32::from_rgb(210, 210, 220),
            alpha_checker_dark: Color32::from_rgb(150, 150, 160),
            alpha_checker_size: 10.0,
            show_preview: true,
            preview_height: 56.0,
            preview_background_color: Color32::from_rgb(40, 42, 52),
            preview_border_color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
            preview_border_width: 1.0,
            preview_corner_radii: CornerRadii::same(10.0),
            preview_padding: Vec2::new(14.0, 12.0),
            preview_text_color: Color32::from_rgb(220, 224, 235),
            preview_font_size: 15.0,
            preview_value_spacing: 16.0,
            preview_spacing: 18.0,
            show_presets: true,
            preset_section_spacing: 16.0,
            preset_columns: 6,
            preset_item_size: Vec2::new(32.0, 32.0),
            preset_spacing: Vec2::new(10.0, 10.0),
            preset_corner_radii: CornerRadii::same(10.0),
            preset_background_color: Color32::from_rgb(36, 38, 48),
            preset_border_color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 18)),
            preset_border_width: 1.0,
            preset_item_padding: 4.0,
            preset_item_corner_radii: CornerRadii::same(6.0),
            preset_item_border_color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 30)),
            preset_item_border_width: 1.0,
            preset_item_hover_border: Color32::from_rgb(160, 180, 255),
            preset_item_selected_border: Color32::from_rgb(88, 140, 255),
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn rect_changed(a: &Rect, b: &Rect) -> bool {
    (a.min.x - b.min.x).abs() > f32::EPSILON
        || (a.min.y - b.min.y).abs() > f32::EPSILON
        || (a.max.x - b.max.x).abs() > f32::EPSILON
        || (a.max.y - b.max.y).abs() > f32::EPSILON
}

fn inset_rect(rect: Rect, inset: Vec2) -> Rect {
    Rect::from_min_max(
        Vec2::new(rect.min.x + inset.x, rect.min.y + inset.y),
        Vec2::new(rect.max.x - inset.x, rect.max.y - inset.y),
    )
}

fn set_if_changed(value: &mut f32, new_value: f32) -> bool {
    if (new_value - *value).abs() > f32::EPSILON {
        *value = new_value;
        true
    } else {
        false
    }
}

fn draw_selector(renderer: &mut Renderer, center: Vec2, style: &ColorPickerStyle) {
    if let Some(fill) = style.selector_fill {
        renderer.draw_circle(center, style.selector_radius, Some(fill), None);
    }
    if style.selector_outer_width > f32::EPSILON {
        renderer.draw_circle(
            center,
            style.selector_radius + style.selector_outer_width * 0.5,
            None,
            Some(StrokeStyle::new(
                style.selector_outer_color,
                style.selector_outer_width,
            )),
        );
    }
    if style.selector_inner_width > f32::EPSILON {
        renderer.draw_circle(
            center,
            style.selector_radius,
            None,
            Some(StrokeStyle::new(
                style.selector_inner_color,
                style.selector_inner_width,
            )),
        );
    }
}

fn draw_bar_indicator(renderer: &mut Renderer, x: f32, rect: Rect, width: f32, color: Color32) {
    if width <= f32::EPSILON {
        return;
    }
    let half = width * 0.5;
    let min_x = (x - half).max(rect.min.x);
    let max_x = (x + half).min(rect.max.x);
    let indicator = Rect::from_min_max(Vec2::new(min_x, rect.min.y), Vec2::new(max_x, rect.max.y));
    renderer.draw_rect(indicator, Some(color), None);
}

fn color_to_hex_string(color: Color32) -> String {
    let [r, g, b, _] = color.to_rgba();
    format!("#{:02X}{:02X}{:02X}", r, g, b)
}

fn draw_checkerboard(
    renderer: &mut Renderer,
    rect: Rect,
    tile_size: f32,
    light: Color32,
    dark: Color32,
) {
    if rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON {
        return;
    }
    let tile_size = tile_size.max(2.0);
    let mut y = rect.min.y;
    let mut row = 0;
    while y < rect.max.y - f32::EPSILON {
        let mut x = rect.min.x;
        let height = tile_size.min(rect.max.y - y);
        let mut column = row;
        while x < rect.max.x - f32::EPSILON {
            let width = tile_size.min(rect.max.x - x);
            let color = if column % 2 == 0 { light } else { dark };
            let cell = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + height));
            renderer.draw_rect(cell, Some(color), None);
            x += tile_size;
            column += 1;
        }
        y += tile_size;
        row += 1;
    }
}

fn adjust_luminance(color: Color32, delta: i32) -> Color32 {
    let [r, g, b, a] = color.to_rgba();
    let adjust = |component: u8| -> u8 { (component as i32 + delta).clamp(0, 255) as u8 };
    Color32::from_rgba_unmultiplied(adjust(r), adjust(g), adjust(b), a)
}

fn hsva_to_color32(h: f32, s: f32, v: f32, a: f32) -> Color32 {
    let h = if h.is_nan() { 0.0 } else { h.rem_euclid(1.0) };
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let a = a.clamp(0.0, 1.0);

    if s <= f32::EPSILON {
        let c = (v * 255.0).round().clamp(0.0, 255.0) as u8;
        return Color32::from_rgba_unmultiplied(c, c, c, (a * 255.0).round() as u8);
    }

    let h6 = h * 6.0;
    let sector = h6.floor() as i32;
    let fraction = h6 - sector as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * fraction);
    let t = v * (1.0 - s * (1.0 - fraction));

    let (r, g, b) = match sector.rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };

    let to_byte = |component: f32| -> u8 {
        (component.clamp(0.0, 1.0) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8
    };

    Color32::from_rgba_unmultiplied(to_byte(r), to_byte(g), to_byte(b), to_byte(a))
}

fn color32_to_hsva(color: Color32) -> (f32, f32, f32, f32) {
    let [r_u8, g_u8, b_u8, a_u8] = color.to_rgba();
    let r = r_u8 as f32 / 255.0;
    let g = g_u8 as f32 / 255.0;
    let b = b_u8 as f32 / 255.0;

    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;

    let hue = if delta <= f32::EPSILON {
        0.0
    } else if (max - r).abs() <= f32::EPSILON {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() <= f32::EPSILON {
        ((b - r) / delta + 2.0) / 6.0
    } else {
        ((r - g) / delta + 4.0) / 6.0
    };

    let saturation = if max <= f32::EPSILON {
        0.0
    } else {
        delta / max
    };
    let value = max;
    let alpha = a_u8 as f32 / 255.0;

    (hue, saturation, value, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsva_round_trip_preserves_color() {
        let original = Color32::from_rgba_unmultiplied(120, 210, 64, 180);
        let (h, s, v, a) = color32_to_hsva(original);
        let reconstructed = hsva_to_color32(h, s, v, a);
        let [r1, g1, b1, a1] = original.to_rgba();
        let [r2, g2, b2, a2] = reconstructed.to_rgba();
        assert!((r1 as i32 - r2 as i32).abs() <= 1);
        assert!((g1 as i32 - g2 as i32).abs() <= 1);
        assert!((b1 as i32 - b2 as i32).abs() <= 1);
        assert_eq!(a1, a2);
    }

    #[test]
    fn set_color_updates_internal_state() {
        let mut picker = ColorPicker::new();
        let color = Color32::from_rgba_unmultiplied(20, 100, 220, 200);
        picker.set_color(color);
        let result = picker.color();
        let [r, g, b, a] = result.to_rgba();
        let [er, eg, eb, ea] = color.to_rgba();
        assert!((r as i32 - er as i32).abs() <= 1);
        assert!((g as i32 - eg as i32).abs() <= 1);
        assert!((b as i32 - eb as i32).abs() <= 1);
        assert_eq!(a, ea);
    }
}
