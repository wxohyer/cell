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
}

impl Default for ColorPickerEvent {
    fn default() -> Self {
        Self {
            changed: false,
            color: Color32::transparent(),
            part: None,
        }
    }
}

/// 颜色选择器中可交互的区域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPickerPart {
    Palette,
    Hue,
    Alpha,
}

/// 具有圆角、阴影与多区域的颜色选择器控件。
#[derive(Clone, Debug)]
pub struct ColorPicker {
    id: WidgetId,
    style: ColorPickerStyle,
    bounds: Rect,
    palette_rect: Rect,
    hue_rect: Rect,
    alpha_rect: Option<Rect>,
    hue: f32,
    saturation: f32,
    value: f32,
    alpha: f32,
    dragging: Option<ColorPickerPart>,
    hovered: Option<ColorPickerPart>,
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
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            palette_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            hue_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            alpha_rect: None,
            hue: 0.0,
            saturation: 0.0,
            value: 1.0,
            alpha: 1.0,
            dragging: None,
            hovered: None,
            dirty: true,
        }
    }

    pub fn style(&self) -> &ColorPickerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ColorPickerStyle {
        &mut self.style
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
        if changed {
            self.dirty = true;
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> ColorPickerEvent {
        let mut event = ColorPickerEvent::default();
        let mut changed_part: Option<ColorPickerPart> = None;

        if let Some(pointer) = interaction.pointer {
            let hit = self.hit_test(pointer.position);
            if self.hovered != hit {
                self.hovered = hit;
                self.dirty = true;
            }

            if pointer.pressed {
                if let Some(part) = hit {
                    if self.dragging != Some(part) {
                        self.dragging = Some(part);
                        self.dirty = true;
                    }
                    if self.apply_pointer(part, pointer.position) {
                        changed_part = Some(part);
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

        if let Some(part) = changed_part {
            event.changed = true;
            event.color = self.color();
            event.part = Some(part);
        }

        event
    }

    fn hit_test(&self, position: Vec2) -> Option<ColorPickerPart> {
        if rect_contains(self.palette_rect, position) {
            Some(ColorPickerPart::Palette)
        } else if rect_contains(self.hue_rect, position) {
            Some(ColorPickerPart::Hue)
        } else if let Some(alpha_rect) = self.alpha_rect {
            if rect_contains(alpha_rect, position) {
                return Some(ColorPickerPart::Alpha);
            }
            None
        } else {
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
                    self.dirty = true;
                }
                changed
            }
        }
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
        let available_width = (self.bounds.width() - padding.x * 2.0).max(1.0);
        let slider_space = self.style.hue_height
            + if self.style.show_alpha {
                self.style.spacing + self.style.alpha_height
            } else {
                0.0
            };
        let available_height =
            (self.bounds.height() - padding.y * 2.0 - slider_space - self.style.spacing).max(1.0);
        let palette_size = available_width.min(available_height).max(1.0);
        let palette_x_offset = (available_width - palette_size) * 0.5;
        let palette_min = Vec2::new(
            self.bounds.min.x + padding.x + palette_x_offset,
            self.bounds.min.y + padding.y,
        );
        let palette_max = Vec2::new(palette_min.x + palette_size, palette_min.y + palette_size);
        let palette_rect = Rect::from_min_max(palette_min, palette_max);

        if rect_changed(&self.palette_rect, &palette_rect) {
            self.palette_rect = palette_rect;
            self.dirty = true;
        }

        let hue_min = Vec2::new(
            self.bounds.min.x + padding.x,
            palette_max.y + self.style.spacing,
        );
        let hue_max = Vec2::new(
            hue_min.x + available_width,
            hue_min.y + self.style.hue_height,
        );
        let hue_rect = Rect::from_min_max(hue_min, hue_max);
        if rect_changed(&self.hue_rect, &hue_rect) {
            self.hue_rect = hue_rect;
            self.dirty = true;
        }

        if self.style.show_alpha {
            let alpha_min = Vec2::new(
                self.bounds.min.x + padding.x,
                hue_max.y + self.style.spacing,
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
        } else if self.alpha_rect.take().is_some() {
            self.dirty = true;
        }
    }

    fn is_active(&self, part: ColorPickerPart) -> bool {
        self.dragging == Some(part) || (self.dragging.is_none() && self.hovered == Some(part))
    }
}

impl Widget for ColorPicker {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.preferred_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.preferred_size.x.min(max_size.x),
            self.style.preferred_size.y.min(max_size.y),
        );
        let new_bounds =
            Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        if rect_changed(&self.bounds, &new_bounds) {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.update_sub_rects();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let border = self
            .style
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.border_width));
        renderer.draw_rounded_rect_with_shadow(
            self.bounds,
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
        draw_palette_cells(
            renderer,
            palette_inner,
            self.style.palette_steps,
            self.hue,
            self.alpha,
        );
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
        draw_hue_segments(renderer, hue_inner, self.style.hue_segments, self.alpha);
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
            draw_alpha_segments(
                renderer,
                alpha_inner,
                self.style.alpha_segments,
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
}

impl Default for ColorPickerStyle {
    fn default() -> Self {
        Self {
            preferred_size: Vec2::new(280.0, 320.0),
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

fn draw_palette_cells(renderer: &mut Renderer, rect: Rect, steps: u32, hue: f32, alpha: f32) {
    if rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON {
        return;
    }
    let steps = steps.max(2) as usize;
    let cell_width = rect.width() / steps as f32;
    let cell_height = rect.height() / steps as f32;
    for y in 0..steps {
        for x in 0..steps {
            let saturation = (x as f32 / (steps as f32 - 1.0)).clamp(0.0, 1.0);
            let value = (1.0 - y as f32 / (steps as f32 - 1.0)).clamp(0.0, 1.0);
            let color = hsva_to_color32(hue, saturation, value, alpha);
            let min = Vec2::new(
                rect.min.x + cell_width * x as f32,
                rect.min.y + cell_height * y as f32,
            );
            let max_x = if x == steps - 1 {
                rect.max.x
            } else {
                min.x + cell_width
            };
            let max_y = if y == steps - 1 {
                rect.max.y
            } else {
                min.y + cell_height
            };
            let cell = Rect::from_min_max(min, Vec2::new(max_x, max_y));
            renderer.draw_rect(cell, Some(color), None);
        }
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

fn draw_hue_segments(renderer: &mut Renderer, rect: Rect, segments: u32, alpha: f32) {
    if rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON {
        return;
    }
    let segments = segments.max(6) as usize;
    let segment_width = rect.width() / segments as f32;
    for i in 0..segments {
        let hue = (i as f32 / segments as f32).clamp(0.0, 1.0);
        let color = hsva_to_color32(hue, 1.0, 1.0, alpha);
        let min = Vec2::new(rect.min.x + segment_width * i as f32, rect.min.y);
        let max_x = if i == segments - 1 {
            rect.max.x
        } else {
            min.x + segment_width
        };
        let segment_rect = Rect::from_min_max(min, Vec2::new(max_x, rect.max.y));
        renderer.draw_rect(segment_rect, Some(color), None);
    }
}

fn draw_alpha_segments(
    renderer: &mut Renderer,
    rect: Rect,
    segments: u32,
    hue: f32,
    saturation: f32,
    value: f32,
) {
    if rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON {
        return;
    }
    let segments = segments.max(6) as usize;
    let segment_width = rect.width() / segments as f32;
    for i in 0..segments {
        let alpha = ((i as f32 + 0.5) / segments as f32).clamp(0.0, 1.0);
        let color = hsva_to_color32(hue, saturation, value, alpha);
        let min = Vec2::new(rect.min.x + segment_width * i as f32, rect.min.y);
        let max_x = if i == segments - 1 {
            rect.max.x
        } else {
            min.x + segment_width
        };
        let segment_rect = Rect::from_min_max(min, Vec2::new(max_x, rect.max.y));
        renderer.draw_rect(segment_rect, Some(color), None);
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
