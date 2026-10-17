//! 复选框控件，表示可独立切换的布尔值。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiActionKind, UiActionValue,
    pressable::{PressableResponse, PressableState},
    visual::{lerp_color, multiply_alpha},
    widget::{
        CheckedState, EventContext, EventState, SemanticsRole, UiEvent, Widget, WidgetId,
        WidgetInvalidation, WidgetSemantics, WidgetUpdate, estimate_text_size,
    },
};
use crate::{
    frame::Shadow,
    motion::{InteractionMotion, MotionTheme, SelectionMotion},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 复选框事件：仅在状态改变时产生
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CheckboxEvent {
    #[default]
    None,
    Changed(bool),
}

/// 简单的复选框控件，带有文本标签
#[derive(Clone, Debug)]
/// 可切换的复选框控件。
pub struct Checkbox {
    id: WidgetId,
    label: String,
    checked: bool,
    enabled: bool,
    interaction: PressableState,
    bounds: Rect,
    box_rect: Rect,
    text_origin: Vec2,
    style: CheckboxStyle,
    interaction_motion: InteractionMotion,
    selection_motion: SelectionMotion,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Checkbox {
    pub fn new(label: impl Into<String>) -> Self {
        Self::themed(
            label.into(),
            CheckboxStyle::from_theme(&Theme::default()),
            true,
        )
    }

    pub fn with_style(label: impl Into<String>, style: CheckboxStyle) -> Self {
        Self::themed(label.into(), style, false)
    }

    fn themed(label: String, style: CheckboxStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            label,
            checked: false,
            enabled: true,
            interaction: PressableState::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            box_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            text_origin: Vec2::ZERO,
            style,
            interaction_motion: InteractionMotion::default(),
            selection_motion: SelectionMotion::default(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn set_label(&mut self, label: impl Into<String>) {
        let new_label = label.into();
        if self.label != new_label {
            self.label = new_label;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn is_checked(&self) -> bool {
        self.checked
    }

    pub fn set_checked(&mut self, checked: bool) {
        if self.checked != checked {
            self.checked = checked;
            self.selection_motion.snap_to(checked);
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.dirty = true;
        }
        if !enabled {
            self.dirty |= self.interaction.reset();
            self.interaction_motion.snap_to(false, false, false);
        }
    }

    pub fn style(&self) -> &CheckboxStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut CheckboxStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn measure_label(&self) -> Vec2 {
        if self.label.is_empty() {
            Vec2::ZERO
        } else {
            estimate_text_size(&self.label, self.style.font_size)
        }
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> CheckboxEvent {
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
            CheckboxEvent::Changed(self.checked)
        } else {
            CheckboxEvent::None
        }
    }

    fn update_control_geometry(&mut self) {
        let box_min = Vec2::new(
            self.bounds.min.x + self.style.padding.x,
            self.bounds.min.y + (self.bounds.height() - self.style.box_size.y).max(0.0) * 0.5,
        );
        let new_box = Rect::from_min_max(
            box_min,
            Vec2::new(
                box_min.x + self.style.box_size.x,
                box_min.y + self.style.box_size.y,
            ),
        );
        if self.box_rect.min != new_box.min || self.box_rect.max != new_box.max {
            self.box_rect = new_box;
            self.dirty = true;
        }

        let label_size = self.measure_label();
        let text_x = self.box_rect.max.x
            + if label_size.x > 0.0 {
                self.style.spacing
            } else {
                0.0
            };
        let text_y = self.bounds.min.y + (self.bounds.height() - label_size.y) * 0.5;
        let new_origin = Vec2::new(text_x, text_y);
        if self.text_origin != new_origin {
            self.text_origin = new_origin;
            self.dirty = true;
        }
        self.layout_dirty = false;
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
            self.dirty = true;
        }
    }
}

impl Widget for Checkbox {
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
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("unlimited built-in semantics")
    }
    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::CheckBox,
            label: Some(budget.copy_text(&self.label)?),
            actions: vec![crate::SemanticsActionKind::Activate],
            checked: Some(if self.checked {
                CheckedState::True
            } else {
                CheckedState::False
            }),
            ..WidgetSemantics::default()
        })
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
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
        let label_size = self.measure_label();
        let mut width = self.style.padding.x * 2.0 + self.style.box_size.x;
        if label_size.x > 0.0 {
            width += self.style.spacing + label_size.x;
        }
        width = width.max(self.style.min_size.x);

        let content_height = self.style.box_size.y.max(label_size.y);
        let height = (content_height + self.style.padding.y * 2.0).max(self.style.min_size.y);
        Vec2::new(width, height)
    }

    fn layout_support(&self) -> crate::layout::LayoutSupport {
        crate::layout::LayoutSupport::Slot
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.update_control_geometry();
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let width = preferred.x.min(max_size.x.max(preferred.x));
        let height = preferred.y.min(max_size.y.max(preferred.y));
        let min = origin;
        let max = Vec2::new(origin.x + width, origin.y + height);
        let new_bounds = Rect::from_min_max(min, max);
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        self.update_control_geometry();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let visual = if !self.enabled {
            self.style.disabled
        } else {
            let pointer = CheckboxVisual::lerp(
                CheckboxVisual::lerp(
                    self.style.normal,
                    self.style.hover,
                    self.interaction_motion.hover(),
                ),
                self.style.pressed,
                self.interaction_motion.press(),
            );
            CheckboxVisual::lerp(pointer, self.style.focus, self.interaction_motion.focus())
        };

        let stroke = StrokeStyle::new(visual.border_color, self.style.border_width);
        if self.style.shadow.is_some() {
            renderer.draw_rounded_rect_with_shadow(
                self.box_rect,
                self.style.corner_radii,
                Some(visual.background),
                Some(stroke),
                self.style.shadow,
            );
        } else {
            renderer.draw_rounded_rect_aa(
                self.box_rect,
                self.style.corner_radii,
                Some(visual.background),
                Some(stroke),
            );
        }

        let selection = self.selection_motion.value();
        if selection > 0.0 {
            let check_color = multiply_alpha(visual.check_color, selection);
            let inset = self
                .style
                .check_inset
                .min(self.style.box_size.x * 0.5)
                .min(self.style.box_size.y * 0.5);
            if self.style.draw_check_fill {
                let inner = Rect::from_min_max(
                    Vec2::new(self.box_rect.min.x + inset, self.box_rect.min.y + inset),
                    Vec2::new(self.box_rect.max.x - inset, self.box_rect.max.y - inset),
                );
                let inner_rounding = self.style.corner_radii.shrink(inset);
                renderer.draw_rounded_rect_aa(inner, inner_rounding, Some(check_color), None);
            }

            if self.style.draw_checkmark {
                let width = self.box_rect.width();
                let height = self.box_rect.height();
                let start = Vec2::new(
                    self.box_rect.min.x + width * 0.22,
                    self.box_rect.min.y + height * 0.55,
                );
                let mid = Vec2::new(
                    self.box_rect.min.x + width * 0.43,
                    self.box_rect.max.y - height * 0.24,
                );
                let end = Vec2::new(
                    self.box_rect.max.x - width * 0.18,
                    self.box_rect.min.y + height * 0.28,
                );
                renderer.draw_polyline(
                    &[start, mid, end],
                    StrokeStyle::new(check_color, self.style.check_stroke_width),
                    false,
                );
            }
        }

        if !self.label.is_empty() {
            renderer.draw_text(
                self.text_origin,
                &self.label,
                visual.label_color,
                self.style.font_size,
                None,
            );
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

    fn needs_frame(&self) -> bool {
        self.interaction_motion.is_active() || self.selection_motion.is_active()
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(CheckboxStyle::from_theme(theme));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// 不同状态下的复选框视觉样式
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CheckboxVisual {
    pub background: Color32,
    pub border_color: Color32,
    pub check_color: Color32,
    pub label_color: Color32,
}

impl CheckboxVisual {
    pub fn new(
        background: Color32,
        border_color: Color32,
        check_color: Color32,
        label_color: Color32,
    ) -> Self {
        Self {
            background,
            border_color,
            check_color,
            label_color,
        }
    }

    fn lerp(from: Self, to: Self, amount: f32) -> Self {
        Self {
            background: lerp_color(from.background, to.background, amount),
            border_color: lerp_color(from.border_color, to.border_color, amount),
            check_color: lerp_color(from.check_color, to.check_color, amount),
            label_color: lerp_color(from.label_color, to.label_color, amount),
        }
    }
}

/// 复选框样式配置
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CheckboxStyle {
    pub normal: CheckboxVisual,
    pub hover: CheckboxVisual,
    pub focus: CheckboxVisual,
    pub pressed: CheckboxVisual,
    pub disabled: CheckboxVisual,
    pub border_width: f32,
    pub padding: Vec2,
    pub spacing: f32,
    pub font_size: f32,
    pub box_size: Vec2,
    pub check_inset: f32,
    pub min_size: Vec2,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
    pub draw_check_fill: bool,
    pub draw_checkmark: bool,
    pub check_stroke_width: f32,
}

impl CheckboxStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            normal: CheckboxVisual::new(
                palette.field,
                palette.border,
                palette.accent,
                palette.text,
            ),
            hover: CheckboxVisual::new(
                palette.elevated,
                palette.accent,
                palette.accent,
                palette.text,
            ),
            focus: CheckboxVisual::new(palette.field, palette.accent, palette.accent, palette.text),
            pressed: CheckboxVisual::new(
                palette.surface,
                palette.accent,
                palette.accent,
                palette.text,
            ),
            disabled: CheckboxVisual::new(
                palette.surface,
                palette.border,
                palette.muted,
                palette.muted,
            ),
            border_width: 1.0,
            padding: Vec2::new(4.0, 4.0),
            spacing: metrics.spacing,
            font_size: 15.0,
            box_size: Vec2::splat(16.0),
            check_inset: 3.0,
            min_size: Vec2::new(72.0, metrics.control_height_compact),
            corner_radii: CornerRadii::same(4.0),
            shadow: None,
            draw_check_fill: true,
            draw_checkmark: true,
            check_stroke_width: 2.0,
        }
    }
}

impl Default for CheckboxStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl Checkbox {
    fn apply_resolved_style(&mut self, style: CheckboxStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: CheckboxStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl CheckboxStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.padding == other.padding
            && self.spacing == other.spacing
            && self.font_size == other.font_size
            && self.box_size == other.box_size
            && self.check_inset == other.check_inset
            && self.min_size == other.min_size
            && self.corner_radii == other.corner_radii
            && self.draw_check_fill == other.draw_check_fill
            && self.draw_checkmark == other.draw_checkmark
            && self.check_stroke_width == other.check_stroke_width
    }
}

impl Checkbox {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::PointerState;

    #[test]
    fn checkbox_toggle_with_pointer() {
        let mut checkbox = Checkbox::new("Agree");
        checkbox.layout(Vec2::ZERO, Vec2::new(200.0, 40.0));
        let bounds = checkbox.bounds();
        let pointer_pos = Vec2::new(bounds.min.x + 5.0, bounds.min.y + 5.0);

        let press = EventState {
            pointer: Some(PointerState {
                position: pointer_pos,
                pressed: true,
                released: false,
            }),
            focus: true,
            focus_visible: true,
            activate: false,
            text_edit: None,
        };
        assert_eq!(checkbox.update_interaction(press), CheckboxEvent::None);
        assert!(checkbox.is_dirty());

        let release = EventState {
            pointer: Some(PointerState {
                position: pointer_pos,
                pressed: false,
                released: true,
            }),
            focus: true,
            focus_visible: true,
            activate: false,
            text_edit: None,
        };
        let event = checkbox.update_interaction(release);
        assert_eq!(event, CheckboxEvent::Changed(true));
        assert!(checkbox.is_checked());
    }

    #[test]
    fn checkbox_theme_and_selection_motion_are_paint_only() {
        let mut checkbox = Checkbox::new("Animated");
        assert_eq!(checkbox.style().box_size, Vec2::splat(16.0));
        checkbox.layout(Vec2::ZERO, Vec2::new(200.0, 40.0));
        checkbox.mark_clean();
        checkbox.checked = true;
        checkbox.advance_motion(0.08, MotionTheme::default());
        assert!(checkbox.selection_motion.value() > 0.0);
        assert!(checkbox.needs_frame());
        assert_eq!(checkbox.invalidation(), WidgetInvalidation::Paint);

        checkbox.apply_theme(&Theme::light());
        assert_eq!(
            checkbox.style().normal.background,
            Theme::light().palette.field
        );
    }
    #[test]
    fn checkbox_slot_keeps_exact_bounds_and_refreshes_label_box_geometry() {
        let mut w = Checkbox::new("Layout label");
        let natural = w.preferred_size();
        w.layout(Vec2::ZERO, Vec2::new(600., 200.));
        assert_eq!(w.bounds().size(), natural);
        let rect = Rect::from_min_max(Vec2::new(100., 200.), Vec2::new(320., 256.));
        w.arrange_in_slot(rect);
        assert_eq!(w.bounds(), rect);
        assert_eq!(w.box_rect.min.x, rect.min.x + w.style.padding.x);
        assert_eq!(w.box_rect.size(), w.style.box_size);
        assert!(w.text_origin.x > w.box_rect.max.x);
        assert!(w.text_origin.y >= rect.min.y);
        assert_eq!(w.layout_support(), crate::layout::LayoutSupport::Slot);
    }
}
