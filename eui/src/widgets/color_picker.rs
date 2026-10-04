//! 精简的单值颜色选择器。
//!
//! 控件保留 Ant Design ColorPicker 的核心闭环：触发器、二维色板、色相、透明度、
//! HEX/RGB/HSB 展示、清除与预设色。渐变和自定义面板不进入当前最小契约。
//! `set_inline_palette(true)` 将同一色板放入控件自身布局，不注册弹层。
//! 两种展示模式均只报告候选颜色；Completed 只表示一次拖动结束，确认/取消由宿主拥有。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue, UiColorSource,
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
        WidgetUpdate, estimate_text_size,
    },
};
use crate::{
    frame::Shadow,
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ColorFormat {
    #[default]
    Hex,
    Rgb,
    Hsb,
}

impl ColorFormat {
    fn next(self) -> Self {
        match self {
            Self::Hex => Self::Rgb,
            Self::Rgb => Self::Hsb,
            Self::Hsb => Self::Hex,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Hex => "HEX",
            Self::Rgb => "RGB",
            Self::Hsb => "HSB",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPickerPart {
    Palette,
    Hue,
    Alpha,
    Format,
    Preset(usize),
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ColorPickerEvent {
    #[default]
    None,
    Opened,
    Closed,
    Changed {
        color: Color32,
        part: ColorPickerPart,
    },
    Completed(Color32),
    Cleared,
}

#[derive(Clone, Debug)]
pub struct ColorPicker {
    id: WidgetId,
    trigger_bounds: Rect,
    trigger_clear_bounds: Rect,
    popup_bounds: Rect,
    palette_bounds: Rect,
    hue_bounds: Rect,
    alpha_bounds: Option<Rect>,
    format_bounds: Rect,
    clear_bounds: Rect,
    preset_bounds: Vec<Rect>,
    available_bounds: Option<Rect>,
    style: ColorPickerStyle,
    value: Option<Color32>,
    hue: f32,
    saturation: f32,
    brightness: f32,
    alpha: f32,
    presets: Vec<Color32>,
    format: ColorFormat,
    show_alpha: bool,
    show_text: bool,
    allow_clear: bool,
    enabled: bool,
    open: bool,
    inline_palette: bool,
    dragging: Option<ColorPickerPart>,
    hovered: Option<ColorPickerPart>,
    pointer_down: bool,
    focused: bool,
    focus_visible: bool,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for ColorPicker {
    fn default() -> Self {
        Self::new()
    }
}

impl ColorPicker {
    pub fn new() -> Self {
        Self::themed(ColorPickerStyle::default(), true)
    }

    pub fn with_style(style: ColorPickerStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: ColorPickerStyle, theme_managed: bool) -> Self {
        let initial = Color32::from_rgb(0x16, 0x77, 0xff);
        let (hue, saturation, brightness, alpha) = color32_to_hsva(initial);
        let zero = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Self {
            id: Uuid::new_v4(),
            trigger_bounds: zero,
            trigger_clear_bounds: zero,
            popup_bounds: zero,
            palette_bounds: zero,
            hue_bounds: zero,
            alpha_bounds: None,
            format_bounds: zero,
            clear_bounds: zero,
            preset_bounds: Vec::new(),
            available_bounds: None,
            style,
            value: Some(initial),
            hue,
            saturation,
            brightness,
            alpha,
            presets: Vec::new(),
            format: ColorFormat::Hex,
            show_alpha: true,
            show_text: true,
            allow_clear: false,
            enabled: true,
            open: false,
            inline_palette: false,
            dragging: None,
            hovered: None,
            pointer_down: false,
            focused: false,
            focus_visible: false,
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn value(&self) -> Option<Color32> {
        self.value
    }

    /// 保留原有便捷读取；清空状态返回透明色。
    pub fn color(&self) -> Color32 {
        self.value.unwrap_or_else(Color32::transparent)
    }

    pub fn set_value(&mut self, value: Option<Color32>) {
        if let Some(color) = value {
            let (h, s, b, a) = color32_to_hsva(color);
            self.hue = h;
            self.saturation = s;
            self.brightness = b;
            self.alpha = if self.show_alpha { a } else { 1.0 };
        }
        if self.value != value {
            self.value = value;
            self.dirty = true;
        }
    }

    pub fn set_color(&mut self, color: Color32) {
        self.set_value(Some(color));
    }

    pub fn presets(&self) -> &[Color32] {
        &self.presets
    }

    pub fn set_presets(&mut self, presets: Vec<Color32>) {
        if self.presets != presets {
            self.presets = presets;
            self.preset_bounds.resize(
                self.presets.len(),
                Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            );
            self.update_popup_bounds();
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn selected_preset(&self) -> Option<usize> {
        let color = self.value?;
        self.presets.iter().position(|preset| *preset == color)
    }

    pub fn format(&self) -> ColorFormat {
        self.format
    }

    pub fn set_format(&mut self, format: ColorFormat) {
        if self.format != format {
            self.format = format;
            self.dirty = true;
        }
    }

    pub fn set_show_alpha(&mut self, show_alpha: bool) {
        if self.show_alpha != show_alpha {
            self.show_alpha = show_alpha;
            if !show_alpha {
                self.alpha = 1.0;
                if let Some(color) = self.value {
                    let [r, g, b, _] = color.to_rgba();
                    self.value = Some(Color32::from_rgb(r, g, b));
                }
            }
            self.update_popup_bounds();
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn show_alpha(&self) -> bool {
        self.show_alpha
    }

    pub fn set_show_text(&mut self, show_text: bool) {
        if self.show_text != show_text {
            self.show_text = show_text;
            self.dirty = true;
        }
    }

    pub fn show_text(&self) -> bool {
        self.show_text
    }

    pub fn set_allow_clear(&mut self, allow_clear: bool) {
        if self.allow_clear != allow_clear {
            self.allow_clear = allow_clear;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    pub fn allow_clear(&self) -> bool {
        self.allow_clear
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.set_open(false);
            }
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn is_popup_visible(&self) -> bool {
        !self.inline_palette && self.open
    }

    /// Display the palette inside this widget's layout instead of a popup.
    /// Changed/Completed remain candidate events; the host owns confirmation.
    pub fn set_inline_palette(&mut self, inline: bool) {
        if self.inline_palette != inline {
            self.inline_palette = inline;
            self.open = false;
            self.dragging = None;
            self.hovered = None;
            self.pointer_down = false;
            self.update_popup_bounds();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn inline_palette(&self) -> bool {
        self.inline_palette
    }

    fn palette_visible(&self) -> bool {
        self.inline_palette || self.open
    }

    pub fn set_open(&mut self, open: bool) {
        let open = open && self.enabled && !self.inline_palette;
        if self.open != open {
            self.open = open;
            self.dragging = None;
            self.hovered = None;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    pub fn popup_bounds(&self) -> Option<Rect> {
        self.is_popup_visible().then_some(self.popup_bounds)
    }

    pub fn set_available_bounds(&mut self, bounds: Rect) {
        if self.available_bounds != Some(bounds) {
            self.available_bounds = Some(bounds);
            self.update_popup_bounds();
        }
    }

    pub fn style(&self) -> &ColorPickerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ColorPickerStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn popup_height(&self) -> f32 {
        let mut height = self.style.popup_padding.y * 2.0
            + self.style.palette_height
            + self.style.section_gap
            + self.style.bar_height
            + self.style.section_gap;
        if self.show_alpha {
            height += self.style.bar_height + self.style.bar_gap;
        }
        height += self.style.value_row_height;
        if !self.presets.is_empty() {
            let columns = self.style.preset_columns.max(1);
            let rows = self.presets.len().div_ceil(columns);
            height += self.style.section_gap
                + rows as f32 * self.style.preset_size
                + rows.saturating_sub(1) as f32 * self.style.preset_gap;
        }
        height
    }

    fn update_popup_bounds(&mut self) {
        if self.inline_palette {
            self.popup_bounds = self.trigger_bounds;
            self.update_sub_bounds();
            return;
        }
        if !self.open {
            self.popup_bounds =
                Rect::from_min_max(self.trigger_bounds.max, self.trigger_bounds.max);
            return;
        }
        let size = Vec2::new(self.style.popup_width, self.popup_height());
        let mut min = Vec2::new(
            self.trigger_bounds.min.x,
            self.trigger_bounds.max.y + self.style.popup_gap,
        );
        if let Some(viewport) = self.available_bounds {
            if min.y + size.y > viewport.max.y
                && self.trigger_bounds.min.y - self.style.popup_gap - size.y >= viewport.min.y
            {
                min.y = self.trigger_bounds.min.y - self.style.popup_gap - size.y;
            }
            min.x = min.x.clamp(
                viewport.min.x,
                (viewport.max.x - size.x).max(viewport.min.x),
            );
        }
        self.popup_bounds = Rect::from_min_max(min, min + size);
        self.update_sub_bounds();
    }

    fn update_sub_bounds(&mut self) {
        if !self.palette_visible() {
            return;
        }
        let panel_bounds = if self.inline_palette {
            Rect::from_min_max(
                self.popup_bounds.min,
                self.popup_bounds.min + Vec2::new(self.style.popup_width, self.popup_height()),
            )
        } else {
            self.popup_bounds
        };
        let content_min = panel_bounds.min + self.style.popup_padding;
        let content_max_x = panel_bounds.max.x - self.style.popup_padding.x;
        self.palette_bounds = Rect::from_min_max(
            content_min,
            Vec2::new(content_max_x, content_min.y + self.style.palette_height),
        );
        let mut y = self.palette_bounds.max.y + self.style.section_gap;
        self.hue_bounds = Rect::from_min_max(
            Vec2::new(content_min.x, y),
            Vec2::new(content_max_x, y + self.style.bar_height),
        );
        y = self.hue_bounds.max.y + self.style.bar_gap;
        self.alpha_bounds = self.show_alpha.then(|| {
            let rect = Rect::from_min_max(
                Vec2::new(content_min.x, y),
                Vec2::new(content_max_x, y + self.style.bar_height),
            );
            y = rect.max.y + self.style.section_gap;
            rect
        });
        if !self.show_alpha {
            y = self.hue_bounds.max.y + self.style.section_gap;
        }
        let clear_width = if self.allow_clear {
            self.style.clear_width
        } else {
            0.0
        };
        self.format_bounds = Rect::from_min_max(
            Vec2::new(content_min.x, y),
            Vec2::new(
                content_min.x + self.style.format_width,
                y + self.style.value_row_height,
            ),
        );
        self.clear_bounds = Rect::from_min_max(
            Vec2::new(content_max_x - clear_width, y),
            Vec2::new(content_max_x, y + self.style.value_row_height),
        );
        y += self.style.value_row_height + self.style.section_gap;
        let columns = self.style.preset_columns.max(1);
        for (index, bounds) in self.preset_bounds.iter_mut().enumerate() {
            let row = index / columns;
            let column = index % columns;
            let x =
                content_min.x + column as f32 * (self.style.preset_size + self.style.preset_gap);
            let top = y + row as f32 * (self.style.preset_size + self.style.preset_gap);
            *bounds = Rect::from_min_max(
                Vec2::new(x, top),
                Vec2::new(x + self.style.preset_size, top + self.style.preset_size),
            );
        }
        if self.inline_palette {
            // Inline parts follow the widget's allocated bounds, including when a
            // parent constrains its size. Popup placement is unchanged.
            let origin = panel_bounds.min;
            let scale = Vec2::new(
                self.popup_bounds.width() / panel_bounds.width().max(1.0),
                (self.popup_bounds.height() / panel_bounds.height().max(1.0)).min(1.0),
            );
            let transform = |bounds: &mut Rect| {
                let min = bounds.min - origin;
                let max = bounds.max - origin;
                bounds.min = origin + Vec2::new(min.x * scale.x, min.y * scale.y);
                bounds.max = origin + Vec2::new(max.x * scale.x, max.y * scale.y);
            };
            transform(&mut self.palette_bounds);
            transform(&mut self.hue_bounds);
            if let Some(bounds) = &mut self.alpha_bounds {
                transform(bounds);
            }
            transform(&mut self.format_bounds);
            transform(&mut self.clear_bounds);
            for bounds in &mut self.preset_bounds {
                transform(bounds);
            }
        }
    }

    fn hit_part(&self, position: Vec2) -> Option<ColorPickerPart> {
        if !self.palette_visible() {
            return None;
        }
        if rect_contains(self.palette_bounds, position) {
            return Some(ColorPickerPart::Palette);
        }
        if rect_contains(self.hue_bounds, position) {
            return Some(ColorPickerPart::Hue);
        }
        if self
            .alpha_bounds
            .is_some_and(|bounds| rect_contains(bounds, position))
        {
            return Some(ColorPickerPart::Alpha);
        }
        if rect_contains(self.format_bounds, position) {
            return Some(ColorPickerPart::Format);
        }
        if self.allow_clear && rect_contains(self.clear_bounds, position) {
            return Some(ColorPickerPart::Clear);
        }
        self.preset_bounds
            .iter()
            .enumerate()
            .find_map(|(index, bounds)| {
                rect_contains(*bounds, position).then_some(ColorPickerPart::Preset(index))
            })
    }

    fn sync_value_from_hsva(&mut self) -> Color32 {
        let color = hsva_to_color32(
            self.hue,
            self.saturation,
            self.brightness,
            if self.show_alpha { self.alpha } else { 1.0 },
        );
        self.value = Some(color);
        self.dirty = true;
        color
    }

    fn apply_pointer(&mut self, part: ColorPickerPart, position: Vec2) -> Option<Color32> {
        match part {
            ColorPickerPart::Palette => {
                self.saturation = normalized_x(self.palette_bounds, position.x);
                self.brightness = 1.0 - normalized_y(self.palette_bounds, position.y);
            }
            ColorPickerPart::Hue => {
                self.hue = normalized_x(self.hue_bounds, position.x);
            }
            ColorPickerPart::Alpha => {
                let bounds = self.alpha_bounds?;
                self.alpha = normalized_x(bounds, position.x);
            }
            _ => return None,
        }
        Some(self.sync_value_from_hsva())
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> ColorPickerEvent {
        if self.focused != interaction.focus || self.focus_visible != interaction.focus_visible {
            self.focused = interaction.focus;
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }
        if !self.enabled {
            self.pointer_down = interaction.pointer.is_some_and(|pointer| pointer.pressed);
            return ColorPickerEvent::None;
        }
        if interaction.activate && self.focused && !self.inline_palette {
            let open = !self.open;
            self.set_open(open);
            return if open {
                ColorPickerEvent::Opened
            } else {
                ColorPickerEvent::Closed
            };
        }
        let Some(pointer) = interaction.pointer else {
            self.pointer_down = false;
            self.dragging = None;
            if self.hovered.take().is_some() {
                self.dirty = true;
            }
            return ColorPickerEvent::None;
        };
        let just_pressed = pointer.pressed && !self.pointer_down;
        let just_released = pointer.released;
        self.pointer_down = pointer.pressed;
        let in_trigger =
            !self.inline_palette && rect_contains(self.trigger_bounds, pointer.position);
        let in_popup = self.palette_visible() && rect_contains(self.popup_bounds, pointer.position);
        let part = self.hit_part(pointer.position);
        if self.hovered != part {
            self.hovered = part;
            self.dirty = true;
        }

        if just_pressed {
            if self.allow_clear
                && !self.inline_palette
                && self.value.is_some()
                && rect_contains(self.trigger_clear_bounds, pointer.position)
            {
                self.value = None;
                self.dirty = true;
                return ColorPickerEvent::Cleared;
            }
            if in_trigger {
                let open = !self.open;
                self.set_open(open);
                return if open {
                    ColorPickerEvent::Opened
                } else {
                    ColorPickerEvent::Closed
                };
            }
            if self.palette_visible() {
                match part {
                    Some(
                        ColorPickerPart::Palette | ColorPickerPart::Hue | ColorPickerPart::Alpha,
                    ) => {
                        let part = part.expect("matched interactive color part");
                        self.dragging = Some(part);
                        if let Some(color) = self.apply_pointer(part, pointer.position) {
                            return ColorPickerEvent::Changed { color, part };
                        }
                    }
                    Some(ColorPickerPart::Format) => {
                        self.format = self.format.next();
                        self.dirty = true;
                    }
                    Some(ColorPickerPart::Preset(index)) => {
                        if let Some(color) = self.presets.get(index).copied() {
                            self.set_color(color);
                            return ColorPickerEvent::Changed {
                                color,
                                part: ColorPickerPart::Preset(index),
                            };
                        }
                    }
                    Some(ColorPickerPart::Clear) => {
                        self.value = None;
                        self.dirty = true;
                        return ColorPickerEvent::Cleared;
                    }
                    None if !in_popup && !self.inline_palette => {
                        self.set_open(false);
                        return ColorPickerEvent::Closed;
                    }
                    _ => {}
                }
            }
        }
        if pointer.pressed
            && let Some(part) = self.dragging
            && let Some(color) = self.apply_pointer(part, pointer.position)
        {
            return ColorPickerEvent::Changed { color, part };
        }
        if just_released && self.dragging.take().is_some() {
            self.dirty = true;
            return ColorPickerEvent::Completed(self.color());
        }
        ColorPickerEvent::None
    }

    fn formatted_value(&self) -> String {
        let Some(color) = self.value else {
            return "未选择".to_string();
        };
        match self.format {
            ColorFormat::Hex => color_to_hex(color, self.show_alpha),
            ColorFormat::Rgb => {
                let [r, g, b, a] = color.to_rgba();
                if self.show_alpha && a < 255 {
                    format!("rgba({r}, {g}, {b}, {:.2})", a as f32 / 255.0)
                } else {
                    format!("rgb({r}, {g}, {b})")
                }
            }
            ColorFormat::Hsb => format!(
                "hsb({:.0}, {:.0}%, {:.0}%)",
                self.hue * 360.0,
                self.saturation * 100.0,
                self.brightness * 100.0
            ),
        }
    }
}

impl Widget for ColorPicker {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let previous_drag = self.dragging;
        let event = ColorPicker::update_interaction(self, interaction);
        let started = previous_drag.is_none() && self.dragging.is_some();
        let completed = matches!(event, ColorPickerEvent::Completed(_));
        let cancelled = previous_drag.is_some() && self.dragging.is_none() && !completed;
        let action = match event {
            ColorPickerEvent::None => {
                return if cancelled {
                    WidgetUpdate::default()
                        .with_action(UiAction::new(self.id, UiActionKind::EditCancelled))
                } else {
                    WidgetUpdate::default()
                };
            }
            ColorPickerEvent::Opened => UiAction::new(self.id, UiActionKind::Opened),
            ColorPickerEvent::Closed => UiAction::new(self.id, UiActionKind::Closed),
            ColorPickerEvent::Cleared => UiAction::new(self.id, UiActionKind::Cleared),
            ColorPickerEvent::Changed { color, part } => {
                UiAction::new(self.id, UiActionKind::ValueChanged).with_value(
                    UiActionValue::Color {
                        rgba: color.to_rgba(),
                        source: Some(color_action_source(part)),
                    },
                )
            }
            ColorPickerEvent::Completed(color) => UiAction::new(self.id, UiActionKind::Completed)
                .with_value(UiActionValue::Color {
                    rgba: color.to_rgba(),
                    source: None,
                }),
        };
        let mut update = WidgetUpdate::default();
        if started {
            update
                .actions
                .push(UiAction::new(self.id, UiActionKind::EditStarted));
        }
        update.actions.push(action);
        if completed {
            update
                .actions
                .push(UiAction::new(self.id, UiActionKind::EditConfirmed));
        }
        if cancelled {
            update
                .actions
                .push(UiAction::new(self.id, UiActionKind::EditCancelled));
        }
        update
    }

    fn is_focusable(&self) -> bool {
        self.enabled
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::ComboBox,
            value: self.value.map(|color| color_to_hex(color, self.show_alpha)),
            expanded: (!self.inline_palette).then_some(self.open),
            ..WidgetSemantics::default()
        }
    }

    fn preferred_size(&self) -> Vec2 {
        if self.inline_palette {
            Vec2::new(
                self.style.popup_width.max(300.0),
                self.popup_height().max(300.0),
            )
        } else {
            self.style.trigger_size
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let size = Vec2::new(
            preferred.x.min(max_size.x.max(0.0)),
            preferred.y.min(max_size.y.max(0.0)),
        );
        let bounds = Rect::from_min_max(origin, origin + size);
        if self.trigger_bounds != bounds {
            self.trigger_bounds = bounds;
            self.layout_dirty = true;
            self.dirty = true;
        }
        self.trigger_clear_bounds = Rect::from_min_max(
            Vec2::new(
                self.trigger_bounds.max.x - self.style.action_width,
                self.trigger_bounds.min.y,
            ),
            self.trigger_bounds.max,
        );
        self.update_popup_bounds();
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.trigger_bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.inline_palette {
            render_color_picker_popup(self, renderer);
            return;
        }
        let background = if self.enabled {
            self.style.trigger_background
        } else {
            self.style.disabled_background
        };
        let border = if self.focus_visible && self.enabled {
            self.style.focus_border
        } else {
            self.style.border
        };
        renderer.draw_rounded_rect(
            self.trigger_bounds,
            self.style.trigger_corner_radii,
            Some(background),
            Some(StrokeStyle::new(border, self.style.border_width)),
        );
        let swatch = Rect::from_min_max(
            self.trigger_bounds.min + self.style.trigger_padding,
            Vec2::new(
                self.trigger_bounds.min.x + self.style.trigger_padding.x + self.style.swatch_size,
                self.trigger_bounds.max.y - self.style.trigger_padding.y,
            ),
        );
        draw_checkerboard(
            renderer,
            swatch,
            self.style.checker_size,
            self.style.checker_light,
            self.style.checker_dark,
        );
        renderer.draw_rounded_rect(
            swatch,
            self.style.swatch_corner_radii,
            self.value,
            Some(StrokeStyle::new(self.style.border, self.style.border_width)),
        );
        if self.show_text {
            let text = self.formatted_value();
            let origin = Vec2::new(
                swatch.max.x + self.style.trigger_gap,
                self.trigger_bounds.min.y
                    + (self.trigger_bounds.height() - self.style.font_size) * 0.5,
            );
            renderer.draw_text(
                origin,
                &text,
                if self.enabled {
                    self.style.text_color
                } else {
                    self.style.disabled_text_color
                },
                self.style.font_size,
                Some(
                    (self.trigger_bounds.max.x
                        - origin.x
                        - if self.allow_clear {
                            self.style.action_width
                        } else {
                            self.style.trigger_padding.x
                        })
                    .max(0.0),
                ),
            );
        }
        if self.allow_clear && self.value.is_some() && self.enabled {
            draw_centered(
                renderer,
                self.trigger_clear_bounds,
                "×",
                self.style.icon_color,
                self.style.font_size + 2.0,
            );
        }
    }

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.popup_bounds().map(|bounds| {
            super::overlay::OverlayDescriptor::popup(
                super::overlay::OverlayKind::ColorPicker,
                bounds,
            )
        })
    }

    fn dismiss_overlay(
        &mut self,
        _reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if self.inline_palette || !self.open {
            return None;
        }
        let cancelled = self.dragging.is_some();
        self.set_open(false);
        let mut update =
            WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Closed));
        if cancelled {
            update
                .actions
                .push(UiAction::new(self.id, UiActionKind::EditCancelled));
        }
        Some(update)
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        self.set_available_bounds(viewport);
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        if !self.inline_palette {
            render_color_picker_popup(self, renderer);
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = ColorPickerStyle::from_theme(theme);
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn color_action_source(part: ColorPickerPart) -> UiColorSource {
    match part {
        ColorPickerPart::Palette => UiColorSource::Palette,
        ColorPickerPart::Hue => UiColorSource::Hue,
        ColorPickerPart::Alpha => UiColorSource::Alpha,
        ColorPickerPart::Format => UiColorSource::Format,
        ColorPickerPart::Preset(index) => UiColorSource::Preset(index),
        ColorPickerPart::Clear => UiColorSource::Clear,
    }
}

/// 由 Scene 在普通内容之后绘制，避免颜色面板被父容器裁剪。
pub(crate) fn render_color_picker_popup(picker: &ColorPicker, renderer: &mut Renderer<'_>) {
    if !picker.palette_visible() {
        return;
    }
    renderer.draw_rounded_rect_with_shadow(
        picker.popup_bounds,
        picker.style.popup_corner_radii,
        Some(picker.style.popup_background),
        Some(StrokeStyle::new(
            picker.style.popup_border,
            picker.style.border_width,
        )),
        (!picker.inline_palette).then_some(picker.style.popup_shadow),
    );
    renderer.draw_color_picker_palette(picker.palette_bounds, picker.hue, 1.0);
    let palette_position = Vec2::new(
        picker.palette_bounds.min.x + picker.palette_bounds.width() * picker.saturation,
        picker.palette_bounds.min.y + picker.palette_bounds.height() * (1.0 - picker.brightness),
    );
    draw_selector(renderer, palette_position, picker);

    renderer.draw_color_picker_hue_bar(picker.hue_bounds, 1.0);
    draw_bar_handle(
        renderer,
        Vec2::new(
            picker.hue_bounds.min.x + picker.hue_bounds.width() * picker.hue,
            picker.hue_bounds.min.y + picker.hue_bounds.height() * 0.5,
        ),
        picker,
    );
    if let Some(alpha_bounds) = picker.alpha_bounds {
        draw_checkerboard(
            renderer,
            alpha_bounds,
            picker.style.checker_size,
            picker.style.checker_light,
            picker.style.checker_dark,
        );
        renderer.draw_color_picker_alpha_bar(
            alpha_bounds,
            picker.hue,
            picker.saturation,
            picker.brightness,
        );
        draw_bar_handle(
            renderer,
            Vec2::new(
                alpha_bounds.min.x + alpha_bounds.width() * picker.alpha,
                alpha_bounds.min.y + alpha_bounds.height() * 0.5,
            ),
            picker,
        );
    }

    renderer.draw_rounded_rect(
        picker.format_bounds,
        picker.style.value_corner_radii,
        Some(picker.style.value_background),
        Some(StrokeStyle::new(
            picker.style.border,
            picker.style.border_width,
        )),
    );
    let format_text = format!("{}  {}", picker.format.label(), picker.formatted_value());
    renderer.draw_text(
        picker.format_bounds.min + picker.style.value_padding,
        &format_text,
        picker.style.text_color,
        picker.style.font_size,
        Some((picker.format_bounds.width() - picker.style.value_padding.x * 2.0).max(0.0)),
    );
    if picker.allow_clear {
        draw_centered(
            renderer,
            picker.clear_bounds,
            "清除",
            picker.style.accent_color,
            picker.style.font_size,
        );
    }
    for (index, bounds) in picker.preset_bounds.iter().enumerate() {
        let Some(color) = picker.presets.get(index).copied() else {
            continue;
        };
        let selected = picker.value == Some(color);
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

#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerStyle {
    pub trigger_size: Vec2,
    pub trigger_padding: Vec2,
    pub trigger_gap: f32,
    pub action_width: f32,
    pub swatch_size: f32,
    pub swatch_corner_radii: CornerRadii,
    pub trigger_corner_radii: CornerRadii,
    pub trigger_background: Color32,
    pub disabled_background: Color32,
    pub border: Color32,
    pub focus_border: Color32,
    pub border_width: f32,
    pub text_color: Color32,
    pub disabled_text_color: Color32,
    pub icon_color: Color32,
    pub accent_color: Color32,
    pub font_size: f32,
    pub popup_width: f32,
    pub popup_gap: f32,
    pub popup_padding: Vec2,
    pub popup_background: Color32,
    pub popup_border: Color32,
    pub popup_corner_radii: CornerRadii,
    pub popup_shadow: Shadow,
    pub palette_height: f32,
    pub section_gap: f32,
    pub bar_gap: f32,
    pub bar_height: f32,
    pub value_row_height: f32,
    pub value_background: Color32,
    pub value_padding: Vec2,
    pub value_corner_radii: CornerRadii,
    pub format_width: f32,
    pub clear_width: f32,
    pub preset_columns: usize,
    pub preset_size: f32,
    pub preset_gap: f32,
    pub preset_corner_radii: CornerRadii,
    pub selector_radius: f32,
    pub handle_radius: f32,
    pub handle_fill: Color32,
    pub checker_size: f32,
    pub checker_light: Color32,
    pub checker_dark: Color32,
}

impl ColorPickerStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let [mr, mg, mb, _] = theme.palette.muted.to_rgba();
        Self {
            trigger_size: Vec2::new(188.0, theme.metrics.control_height),
            trigger_padding: Vec2::new(5.0, 5.0),
            trigger_gap: 8.0,
            action_width: 28.0,
            swatch_size: 22.0,
            swatch_corner_radii: CornerRadii::same(4.0),
            trigger_corner_radii: CornerRadii::same(theme.metrics.corner_radius),
            trigger_background: theme.palette.field,
            disabled_background: theme.palette.surface,
            border: theme.palette.border,
            focus_border: theme.palette.accent,
            border_width: 1.0,
            text_color: theme.palette.text,
            disabled_text_color: Color32::from_rgba_unmultiplied(mr, mg, mb, 120),
            icon_color: theme.palette.muted,
            accent_color: theme.palette.accent,
            font_size: 12.0,
            popup_width: 284.0,
            popup_gap: 6.0,
            popup_padding: Vec2::new(12.0, 12.0),
            popup_background: theme.palette.elevated,
            popup_border: theme.palette.border,
            popup_corner_radii: CornerRadii::same(theme.metrics.overlay_corner_radius),
            popup_shadow: theme.frame().visuals.window.shadow,
            palette_height: 156.0,
            section_gap: 12.0,
            bar_gap: 8.0,
            bar_height: 12.0,
            value_row_height: 30.0,
            value_background: theme.palette.field,
            value_padding: Vec2::new(8.0, 7.0),
            value_corner_radii: CornerRadii::same(5.0),
            format_width: 202.0,
            clear_width: 48.0,
            preset_columns: 8,
            preset_size: 22.0,
            preset_gap: 8.0,
            preset_corner_radii: CornerRadii::same(5.0),
            selector_radius: 6.0,
            handle_radius: 6.0,
            handle_fill: Color32::from_rgb(255, 255, 255),
            checker_size: 5.0,
            checker_light: Color32::from_rgb(235, 235, 235),
            checker_dark: Color32::from_rgb(190, 190, 190),
        }
    }
}

impl Default for ColorPickerStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn draw_selector(renderer: &mut Renderer<'_>, center: Vec2, picker: &ColorPicker) {
    renderer.draw_circle(
        center,
        picker.style.selector_radius + 1.5,
        Some(Color32::from_rgb(255, 255, 255)),
        Some(StrokeStyle::new(Color32::from_rgb(20, 24, 30), 1.0)),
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
    if size <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let columns = (rect.width() / size).ceil() as usize;
    let rows = (rect.height() / size).ceil() as usize;
    for row in 0..rows {
        for column in 0..columns {
            let min = Vec2::new(
                rect.min.x + column as f32 * size,
                rect.min.y + row as f32 * size,
            );
            let max = Vec2::new(
                (min.x + size).min(rect.max.x),
                (min.y + size).min(rect.max.y),
            );
            renderer.draw_rect(
                Rect::from_min_max(min, max),
                Some(if (row + column) % 2 == 0 { light } else { dark }),
                None,
            );
        }
    }
}

fn draw_centered(
    renderer: &mut Renderer<'_>,
    rect: Rect,
    text: &str,
    color: Color32,
    font_size: f32,
) {
    let measured = estimate_text_size(text, font_size);
    renderer.draw_text(
        Vec2::new(
            rect.min.x + (rect.width() - measured.x) * 0.5,
            rect.min.y + (rect.height() - measured.y) * 0.5,
        ),
        text,
        color,
        font_size,
        None,
    );
}

fn normalized_x(rect: Rect, x: f32) -> f32 {
    ((x - rect.min.x) / rect.width().max(f32::EPSILON)).clamp(0.0, 1.0)
}

fn normalized_y(rect: Rect, y: f32) -> f32 {
    ((y - rect.min.y) / rect.height().max(f32::EPSILON)).clamp(0.0, 1.0)
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn color_to_hex(color: Color32, include_alpha: bool) -> String {
    let [r, g, b, a] = color.to_rgba();
    if include_alpha && a < 255 {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}")
    }
}

fn hsva_to_color32(h: f32, s: f32, v: f32, a: f32) -> Color32 {
    let h = h.rem_euclid(1.0) * 6.0;
    let sector = h.floor() as i32;
    let fraction = h - sector as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * fraction);
    let t = v * (1.0 - s * (1.0 - fraction));
    let (r, g, b) = match sector {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    Color32::from_rgba_unmultiplied(
        (r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (b.clamp(0.0, 1.0) * 255.0).round() as u8,
        (a.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

fn color32_to_hsva(color: Color32) -> (f32, f32, f32, f32) {
    let [r, g, b, a] = color.to_rgba();
    let r = r as f32 / 255.0;
    let g = g as f32 / 255.0;
    let b = b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta <= f32::EPSILON {
        0.0
    } else if (max - r).abs() <= f32::EPSILON {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() <= f32::EPSILON {
        (((b - r) / delta) + 2.0) / 6.0
    } else {
        (((r - g) / delta) + 4.0) / 6.0
    };
    let saturation = if max <= f32::EPSILON {
        0.0
    } else {
        delta / max
    };
    (hue, saturation, max, a as f32 / 255.0)
}

impl ColorPicker {
    fn apply_resolved_style(&mut self, style: ColorPickerStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: ColorPickerStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl ColorPickerStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.trigger_size == other.trigger_size
            && self.trigger_padding == other.trigger_padding
            && self.trigger_gap == other.trigger_gap
            && self.action_width == other.action_width
            && self.swatch_size == other.swatch_size
            && self.swatch_corner_radii == other.swatch_corner_radii
            && self.trigger_corner_radii == other.trigger_corner_radii
            && self.border_width == other.border_width
            && self.font_size == other.font_size
            && self.popup_width == other.popup_width
            && self.popup_gap == other.popup_gap
            && self.popup_padding == other.popup_padding
            && self.popup_corner_radii == other.popup_corner_radii
            && self.palette_height == other.palette_height
            && self.section_gap == other.section_gap
            && self.bar_gap == other.bar_gap
            && self.bar_height == other.bar_height
            && self.value_row_height == other.value_row_height
            && self.value_padding == other.value_padding
            && self.value_corner_radii == other.value_corner_radii
            && self.format_width == other.format_width
            && self.clear_width == other.clear_width
            && self.preset_columns == other.preset_columns
            && self.preset_size == other.preset_size
            && self.preset_gap == other.preset_gap
            && self.preset_corner_radii == other.preset_corner_radii
            && self.selector_radius == other.selector_radius
            && self.handle_radius == other.handle_radius
            && self.checker_size == other.checker_size
    }
}

impl ColorPicker {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsva_round_trip_preserves_rgba() {
        let original = Color32::from_rgba_unmultiplied(120, 210, 64, 180);
        let (h, s, v, a) = color32_to_hsva(original);
        let reconstructed = hsva_to_color32(h, s, v, a);
        let lhs = original.to_rgba();
        let rhs = reconstructed.to_rgba();
        for (left, right) in lhs.into_iter().zip(rhs) {
            assert!((left as i16 - right as i16).abs() <= 1);
        }
    }

    #[test]
    fn disabling_alpha_makes_value_opaque() {
        let mut picker = ColorPicker::new();
        picker.set_color(Color32::from_rgba_unmultiplied(20, 100, 220, 80));
        picker.set_show_alpha(false);
        assert_eq!(picker.color().to_rgba()[3], 255);
    }

    #[test]
    fn clear_preserves_hsva_for_next_interaction() {
        let mut picker = ColorPicker::new();
        let color = Color32::from_rgb(20, 100, 220);
        picker.set_color(color);
        picker.set_value(None);
        assert_eq!(picker.value(), None);
        assert_eq!(picker.sync_value_from_hsva(), color);
    }

    #[test]
    fn format_cycle_is_small_and_closed() {
        assert_eq!(ColorFormat::Hex.next(), ColorFormat::Rgb);
        assert_eq!(ColorFormat::Rgb.next(), ColorFormat::Hsb);
        assert_eq!(ColorFormat::Hsb.next(), ColorFormat::Hex);
    }

    fn pointer(position: Vec2, pressed: bool, released: bool) -> EventState {
        EventState {
            pointer: Some(super::super::widget::PointerState {
                position,
                pressed,
                released,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn inline_palette_occupies_layout_and_never_registers_overlay() {
        let mut picker = ColorPicker::new();
        picker.set_presets(vec![Color32::from_rgb(10, 20, 30); 8]);
        picker.set_inline_palette(true);
        let origin = Vec2::new(40.0, 50.0);
        picker.layout(origin, Vec2::new(240.0, 260.0));
        assert_eq!(picker.bounds().min, origin);
        assert_eq!(picker.bounds().size(), Vec2::new(240.0, 260.0));
        assert!(picker.inline_palette());
        assert!(!picker.is_popup_visible());
        assert!(picker.popup_bounds().is_none());
        assert!(picker.overlay_descriptor().is_none());
        for bounds in std::iter::once(picker.palette_bounds)
            .chain(std::iter::once(picker.hue_bounds))
            .chain(picker.alpha_bounds)
            .chain(std::iter::once(picker.format_bounds))
            .chain(picker.preset_bounds.iter().copied())
        {
            assert!(bounds.min.x >= picker.bounds().min.x);
            assert!(bounds.min.y >= picker.bounds().min.y);
            assert!(bounds.max.x <= picker.bounds().max.x);
            assert!(bounds.max.y <= picker.bounds().max.y);
        }
        picker.set_open(true);
        assert!(!picker.is_popup_visible());
        assert!(
            picker
                .dismiss_overlay(super::super::overlay::OverlayDismissReason::Escape)
                .is_none()
        );
    }

    #[test]
    fn inline_alpha_reports_draft_changes_and_drag_completion_without_closing() {
        let mut picker = ColorPicker::new();
        picker.set_inline_palette(true);
        picker.layout(Vec2::ZERO, Vec2::new(300.0, 300.0));
        let bounds = picker.alpha_bounds.unwrap();
        let point = (bounds.min + bounds.max) * 0.5;
        assert!(matches!(
            picker.update_interaction(pointer(point, true, false)),
            ColorPickerEvent::Changed { part: ColorPickerPart::Alpha, color }
                if color.to_rgba()[3] == 128
        ));
        assert!(matches!(
            picker.update_interaction(pointer(point, false, true)),
            ColorPickerEvent::Completed(color) if color.to_rgba()[3] == 128
        ));
        assert_eq!(
            picker.update_interaction(pointer(Vec2::new(400.0, 400.0), true, false)),
            ColorPickerEvent::None
        );
        assert!(picker.palette_visible());
        assert!(picker.overlay_descriptor().is_none());
    }

    #[test]
    fn inline_presets_use_the_same_candidate_event_and_disabled_palette_is_inert() {
        let mut picker = ColorPicker::new();
        let preset = Color32::from_rgba_unmultiplied(20, 100, 220, 128);
        picker.set_presets(vec![preset]);
        picker.set_inline_palette(true);
        picker.layout(Vec2::ZERO, picker.preferred_size());
        let point = (picker.preset_bounds[0].min + picker.preset_bounds[0].max) * 0.5;
        assert_eq!(
            picker.update_interaction(pointer(point, true, false)),
            ColorPickerEvent::Changed {
                color: preset,
                part: ColorPickerPart::Preset(0)
            }
        );
        picker.update_interaction(pointer(point, false, true));
        picker.set_enabled(false);
        let alpha = picker.alpha_bounds.unwrap().min;
        assert_eq!(
            picker.update_interaction(pointer(alpha, true, false)),
            ColorPickerEvent::None
        );
        assert_eq!(picker.color(), preset);
    }

    #[test]
    fn inline_theme_change_preserves_color_and_switching_back_restores_trigger() {
        let mut picker = ColorPicker::new();
        let value = Color32::from_rgba_unmultiplied(17, 24, 39, 128);
        picker.set_color(value);
        picker.set_inline_palette(true);
        let theme = Theme::default();
        picker.apply_theme(&theme);
        assert_eq!(picker.style(), &ColorPickerStyle::from_theme(&theme));
        assert_eq!(picker.color(), value);
        assert!(picker.preferred_size().x >= 300.0);
        picker.set_inline_palette(false);
        assert_eq!(picker.preferred_size(), picker.style.trigger_size);
        picker.layout(Vec2::ZERO, picker.preferred_size());
        picker.set_open(true);
        assert!(picker.is_popup_visible());
        assert!(picker.overlay_descriptor().is_some());
        assert_eq!(picker.color(), value);
    }
    #[test]
    fn retained_color_drag_emits_one_ordered_edit_lifecycle() {
        let mut picker = ColorPicker::new();
        picker.set_inline_palette(true);
        let id = picker.id();
        let mut runtime = crate::UiRuntime::new(crate::UiScene::new(picker));
        let size = Vec2::new(300., 300.);
        runtime.update(size);
        let bounds = runtime
            .scene()
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<ColorPicker>()
                    .unwrap()
                    .palette_bounds
            })
            .unwrap();
        let mut input = input::UiInputCollector::default();
        input.pointer_moved(bounds.min + Vec2::new(10., 10.));
        input.primary_pressed();
        for i in 20..40 {
            input.pointer_moved(bounds.min + Vec2::new(i as f32, 20.));
        }
        input.primary_released();
        let actions = runtime
            .update_with_input(size, &input.next_frame_with_delta(None, 0.))
            .actions;
        assert_eq!(actions.first().unwrap().kind, UiActionKind::EditStarted);
        assert_eq!(actions.last().unwrap().kind, UiActionKind::EditConfirmed);
        assert_eq!(
            actions
                .iter()
                .filter(|a| a.kind == UiActionKind::EditStarted)
                .count(),
            1
        );
        assert_eq!(
            actions
                .iter()
                .filter(|a| a.kind == UiActionKind::EditConfirmed)
                .count(),
            1
        );
        assert!(actions.iter().any(|a| a.kind == UiActionKind::ValueChanged));
        assert!(actions.iter().any(|a| a.kind == UiActionKind::Completed));
        assert!(actions.iter().all(|a| a.source == id));
    }
}
