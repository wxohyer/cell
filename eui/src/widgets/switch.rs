//! 二态开关控件，负责显示开关状态并产生切换事件。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiActionKind, UiActionValue,
    pressable::{PressableResponse, PressableState},
    visual::lerp_color,
    widget::{
        CheckedState, EventContext, EventState, SemanticsRole, UiEvent, Widget, WidgetId,
        WidgetInvalidation, WidgetSemantics, WidgetUpdate,
    },
};
use crate::{
    motion::{InteractionMotion, MotionTheme, SelectionMotion},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SwitchEvent {
    #[default]
    None,
    Toggled(bool),
}

#[derive(Clone, Debug)]
/// 表示开/关状态的二态控件。
pub struct Switch {
    id: WidgetId,
    bounds: Rect,
    control_bounds: Rect,
    knob_bounds: Rect,
    style: SwitchStyle,
    checked: bool,
    interaction: PressableState,
    enabled: bool,
    interaction_motion: InteractionMotion,
    selection_motion: SelectionMotion,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for Switch {
    fn default() -> Self {
        Self::new()
    }
}

impl Switch {
    pub fn new() -> Self {
        Self::themed(SwitchStyle::from_theme(&Theme::default()), true)
    }

    pub fn with_style(style: SwitchStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: SwitchStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            control_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            knob_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            checked: false,
            interaction: PressableState::default(),
            enabled: true,
            interaction_motion: InteractionMotion::default(),
            selection_motion: SelectionMotion::default(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn checked(&self) -> bool {
        self.checked
    }

    pub fn knob_bounds(&self) -> Rect {
        self.knob_bounds
    }

    pub fn set_checked(&mut self, checked: bool) {
        if self.checked != checked {
            self.checked = checked;
            self.selection_motion.snap_to(checked);
            self.update_knob_bounds();
            self.dirty = true;
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.interaction.reset();
                self.interaction_motion.snap_to(false, false, false);
            }
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &SwitchStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SwitchStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn update_control_bounds(&mut self) {
        let size = Vec2::new(
            self.style.size.x.min(self.bounds.width()).max(0.),
            self.style.size.y.min(self.bounds.height()).max(0.),
        );
        let origin = self.bounds.min + Vec2::new(0., (self.bounds.height() - size.y).max(0.) * 0.5);
        self.control_bounds = Rect::from_min_max(origin, origin + size);
        self.update_knob_bounds();
        self.layout_dirty = false;
    }

    fn update_knob_bounds(&mut self) {
        let padding = self.style.padding;
        let track = Rect::from_min_max(
            Vec2::new(
                self.control_bounds.min.x + padding.x,
                self.control_bounds.min.y + padding.y,
            ),
            Vec2::new(
                self.control_bounds.max.x - padding.x,
                self.control_bounds.max.y - padding.y,
            ),
        );
        let knob_diameter = self
            .style
            .knob_size
            .min((track.height() - self.style.knob_margin * 2.0).max(0.0))
            .min(track.width().max(0.0));
        let knob_size = Vec2::splat(knob_diameter);
        let off_x = track.min.x + self.style.knob_margin;
        let on_x = track.max.x - knob_diameter - self.style.knob_margin;
        let knob_min_x = off_x + (on_x - off_x) * self.selection_motion.value();
        let knob_min = Vec2::new(knob_min_x, track.min.y + self.style.knob_margin);
        let knob_max = knob_min + knob_size;
        let new_bounds = Rect::from_min_max(knob_min, knob_max);
        if self.knob_bounds != new_bounds {
            self.knob_bounds = new_bounds;
            self.dirty = true;
        }
    }

    fn track_color(&self) -> Color32 {
        if !self.enabled {
            return self.style.background_disabled;
        }
        let off = lerp_color(
            self.style.background_off,
            self.style.background_off_hover,
            self.interaction_motion.hover(),
        );
        let on = lerp_color(
            self.style.background_on,
            self.style.background_on_hover,
            self.interaction_motion.hover(),
        );
        lerp_color(off, on, self.selection_motion.value())
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> SwitchEvent {
        let before = (
            self.interaction.hovered(),
            self.interaction.focused(),
            self.interaction.focus_visible(),
            self.interaction.pressed(),
        );
        let response = self
            .interaction
            .update_legacy(self.bounds, self.enabled, interaction);
        let after = (
            self.interaction.hovered(),
            self.interaction.focused(),
            self.interaction.focus_visible(),
            self.interaction.pressed(),
        );
        self.dirty |= before != after;
        if response == PressableResponse::Activated {
            self.checked = !self.checked;
            self.dirty = true;
            SwitchEvent::Toggled(self.checked)
        } else {
            SwitchEvent::None
        }
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        let interaction_changed = self.interaction_motion.update(
            self.enabled && self.interaction.hovered(),
            self.enabled && self.interaction.pressed(),
            self.enabled && self.interaction.focus_visible(),
            delta_seconds,
            theme,
        );
        let selection_changed = self
            .selection_motion
            .update(self.checked, delta_seconds, theme);
        if interaction_changed || selection_changed {
            self.update_knob_bounds();
            self.dirty = true;
        }
    }
}

impl Widget for Switch {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        self.enabled
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Switch,
            actions: vec![crate::SemanticsActionKind::Activate],
            checked: Some(if self.checked {
                CheckedState::True
            } else {
                CheckedState::False
            }),
            ..WidgetSemantics::default()
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if self
            .interaction
            .handle_event(self.bounds, self.enabled, ctx, event)
            == PressableResponse::Activated
        {
            self.checked = !self.checked;
            self.dirty = true;
            ctx.request_paint();
            ctx.emit_action_value(
                UiActionKind::ValueChanged,
                UiActionValue::Bool(self.checked),
            );
        }
    }

    fn update_frame(&mut self, delta_seconds: f32, motion_theme: MotionTheme) -> WidgetUpdate {
        self.advance_motion(delta_seconds, motion_theme);
        WidgetUpdate::default()
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.size
    }

    fn layout_support(&self) -> crate::layout::LayoutSupport {
        crate::layout::LayoutSupport::Slot
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.update_control_bounds();
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.size.x.min(max_size.x),
            self.style.size.y.min(max_size.y),
        );
        let new_bounds = Rect::from_min_max(origin, origin + size);
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.update_control_bounds();
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.interaction_motion.focus() > 0.0 {
            let outset = self.style.focus_ring_gap + self.style.focus_ring_width * 0.5;
            let focus_bounds = Rect::from_min_max(
                self.control_bounds.min - Vec2::splat(outset),
                self.control_bounds.max + Vec2::splat(outset),
            );
            let focus_alpha =
                (self.style.focus_ring_color.a() as f32 * self.interaction_motion.focus()) as u8;
            renderer.draw_rounded_rect_aa(
                focus_bounds,
                CornerRadii::same(focus_bounds.height() * 0.5),
                None,
                Some(StrokeStyle::new(
                    self.style.focus_ring_color.with_alpha(focus_alpha),
                    self.style.focus_ring_width,
                )),
            );
        }
        let track_color = self.track_color();
        renderer.draw_rounded_rect_aa(
            self.control_bounds,
            self.style.corner_radii,
            Some(track_color),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
        );

        let knob_color = lerp_color(
            self.style.knob_color,
            self.style.knob_color_on,
            self.selection_motion.value(),
        );
        let press_inset = self.interaction_motion.press() * 0.75;
        let knob_bounds = Rect::from_min_max(
            self.knob_bounds.min + Vec2::splat(press_inset),
            self.knob_bounds.max - Vec2::splat(press_inset),
        );
        renderer.draw_rounded_rect_aa(
            knob_bounds,
            CornerRadii::same(knob_bounds.height() * 0.5),
            Some(knob_color),
            None,
        );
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

    fn needs_frame(&self) -> bool {
        self.interaction_motion.is_active() || self.selection_motion.is_active()
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(SwitchStyle::from_theme(theme));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwitchStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub corner_radii: CornerRadii,
    pub background_on: Color32,
    pub background_on_hover: Color32,
    pub background_off: Color32,
    pub background_off_hover: Color32,
    pub background_disabled: Color32,
    pub knob_color: Color32,
    pub knob_color_on: Color32,
    pub knob_size: f32,
    pub knob_margin: f32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
}

impl SwitchStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            size: Vec2::new(38.0, 22.0),
            padding: Vec2::ZERO,
            corner_radii: CornerRadii::same(11.0),
            background_on: palette.accent,
            background_on_hover: lerp_color(palette.accent, palette.text, 0.12),
            background_off: palette.field,
            background_off_hover: palette.elevated,
            background_disabled: palette.surface,
            knob_color: palette.muted,
            knob_color_on: palette.text,
            knob_size: 16.0,
            knob_margin: 3.0,
            border_color: Some(palette.border),
            border_width: 1.0,
            focus_ring_color: palette.accent,
            focus_ring_width: metrics.focus_ring_width,
            focus_ring_gap: metrics.focus_ring_gap,
        }
    }
}

impl Default for SwitchStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl Switch {
    fn apply_resolved_style(&mut self, style: SwitchStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: SwitchStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl SwitchStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.size == other.size
            && self.padding == other.padding
            && self.corner_radii == other.corner_radii
            && self.knob_size == other.knob_size
            && self.knob_margin == other.knob_margin
            && self.border_width == other.border_width
            && self.focus_ring_width == other.focus_ring_width
            && self.focus_ring_gap == other.focus_ring_gap
    }
}

impl Switch {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::PointerState;

    #[test]
    fn switch_uses_design_metrics_and_animates_toggle_position() {
        let mut switch = Switch::new();
        assert_eq!(switch.preferred_size(), Vec2::new(38.0, 22.0));
        switch.layout(Vec2::ZERO, switch.preferred_size());
        let off_x = switch.knob_bounds().min.x;
        let center = Vec2::new(19.0, 11.0);

        switch.update_interaction(EventState {
            pointer: Some(PointerState {
                position: center,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        assert_eq!(
            switch.update_interaction(EventState {
                pointer: Some(PointerState {
                    position: center,
                    pressed: false,
                    released: true,
                }),
                ..EventState::default()
            }),
            SwitchEvent::Toggled(true)
        );

        switch.advance_motion(0.08, MotionTheme::default());
        let moving_x = switch.knob_bounds().min.x;
        assert!(moving_x > off_x);
        assert!(moving_x < 19.0);
        assert!(switch.needs_frame());

        switch.advance_motion(0.08, MotionTheme::default());
        assert!((switch.knob_bounds().min.x - 19.0).abs() < 1.0e-4);
        assert!(!switch.needs_frame());
        assert_eq!(switch.invalidation(), WidgetInvalidation::Paint);
    }

    #[test]
    fn managed_switch_follows_runtime_theme() {
        let mut switch = Switch::new();
        switch.apply_theme(&Theme::light());
        assert_eq!(switch.style().background_on, Theme::light().palette.accent);
        assert_eq!(switch.style().size, Vec2::new(38.0, 22.0));
        assert_eq!(switch.style().knob_size, 16.0);
    }
    #[test]
    fn switch_slot_keeps_exact_bounds_and_natural_track_knob_geometry() {
        let mut w = Switch::new();
        let size = w.style.size;
        w.layout(Vec2::ZERO, Vec2::new(600., 200.));
        assert_eq!(w.bounds().size(), size);
        assert_eq!(w.control_bounds, w.bounds);
        let rect = Rect::from_min_max(Vec2::new(100., 200.), Vec2::new(320., 256.));
        w.arrange_in_slot(rect);
        assert_eq!(w.bounds(), rect);
        assert_eq!(w.control_bounds.size(), size);
        assert_eq!(w.control_bounds.min.x, rect.min.x);
        assert!(w.knob_bounds.min.x >= w.control_bounds.min.x);
        assert!(w.knob_bounds.max.x <= w.control_bounds.max.x);
        assert_eq!(w.layout_support(), crate::layout::LayoutSupport::Slot);
    }
}
