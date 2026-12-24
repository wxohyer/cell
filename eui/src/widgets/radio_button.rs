//! 单选按钮控件，通常与同组按钮共享一个选中值。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiActionKind, UiActionValue,
    pressable::{PressableResponse, PressableState},
    visual::{draw_focus_ring, lerp_color, multiply_alpha},
    widget::{
        CheckedState, EventContext, EventState, SemanticsRole, UiEvent, Widget, WidgetId,
        WidgetInvalidation, WidgetSemantics, estimate_text_size,
    },
};
use crate::{
    motion::{InteractionMotion, MotionTheme, SelectionMotion},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 单选按钮事件：仅当进入选中状态时触发
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RadioButtonEvent {
    #[default]
    None,
    Selected,
}

/// 持有单个选中值和按钮交互状态的单选控件；同组互斥由外部所有者协调。
#[derive(Clone, Debug)]
pub struct RadioButton {
    id: WidgetId,
    label: String,
    selected: bool,
    enabled: bool,
    interaction: PressableState,
    bounds: Rect,
    circle_center: Vec2,
    text_origin: Vec2,
    text_cache: super::visual::CachedMeasuredText,
    style: RadioButtonStyle,
    interaction_motion: InteractionMotion,
    selection_motion: SelectionMotion,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl RadioButton {
    /// 创建接受默认主题传播、初始未选中的启用单选按钮。
    pub fn new(label: impl Into<String>) -> Self {
        Self::themed(
            label.into(),
            RadioButtonStyle::from_theme(&Theme::default()),
            true,
        )
    }

    /// 使用调用方完整拥有的显式样式构造控件，后续默认主题切换不覆盖该样式。
    pub fn with_style(label: impl Into<String>, style: RadioButtonStyle) -> Self {
        Self::themed(label.into(), style, false)
    }

    fn themed(label: String, style: RadioButtonStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            label,
            selected: false,
            enabled: true,
            interaction: PressableState::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            circle_center: Vec2::ZERO,
            text_origin: Vec2::ZERO,
            text_cache: super::visual::CachedMeasuredText::default(),
            style,
            interaction_motion: InteractionMotion::default(),
            selection_motion: SelectionMotion::default(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 返回原始显示标签。
    pub fn label(&self) -> &str {
        &self.label
    }

    /// 静默替换标签；内容变化请求 Layout 与重绘。
    pub fn set_label(&mut self, label: impl Into<String>) {
        let new_label = label.into();
        if self.label != new_label {
            self.label = new_label;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 查询当前是否选中。
    pub fn is_selected(&self) -> bool {
        self.selected
    }

    /// 静默投影选中值并将选中动画吸附到目标；仅请求 Paint，不发出 Selected。
    pub fn set_selected(&mut self, selected: bool) {
        if self.selected != selected {
            self.selected = selected;
            self.selection_motion.snap_to(selected);
            self.dirty = true;
        }
    }

    /// 查询当前启用门禁。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 静默切换启用状态；禁用时清除按钮交互并复位交互动画，不改变选中值。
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

    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &RadioButtonStyle {
        &self.style
    }

    /// 取得样式的可变引用，转为调用方完整拥有，退出默认主题及声明式管理；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut RadioButtonStyle {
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

    /// 应用聚合事件状态；有效激活仅将未选按钮设为选中并返回 Selected，同组互斥由宿主处理。
    pub fn update_interaction(&mut self, interaction: EventState) -> RadioButtonEvent {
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
        if response == PressableResponse::Activated && !self.selected {
            self.selected = true;
            self.dirty = true;
            RadioButtonEvent::Selected
        } else {
            RadioButtonEvent::None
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
            .update(self.selected, delta_seconds, theme);
        if interaction_changed || selection_changed {
            self.dirty = true;
        }
    }
}

impl Widget for RadioButton {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != crate::UiEventPhase::Target {
            return;
        }
        if let crate::UiEventKind::Frame { delta_seconds } = &event.kind {
            self.advance_motion(*delta_seconds, ctx.motion_theme());
            return;
        }
        let escape =
            matches!(&event.kind, crate::UiEventKind::Key(key) if key.key == crate::UiKey::Escape);
        let blurred = matches!(&event.kind, crate::UiEventKind::Focus(focus) if focus.kind == crate::UiFocusEventKind::Out);
        if escape && !self.interaction.pressed() {
            return;
        }
        if escape || blurred {
            let focused = !blurred && self.interaction.focused();
            let focus_visible = focused && self.interaction.focus_visible();
            let pressed = self.interaction.pressed();
            let changed = self.interaction.reset();
            self.interaction.set_focused(focused, focus_visible);
            self.dirty |= changed;
            if pressed {
                ctx.release_pointer();
            }
            if changed {
                ctx.request_paint();
            }
            if escape && pressed {
                ctx.stop_propagation();
            }
            return;
        }
        if self
            .interaction
            .handle_event(self.bounds, self.enabled, ctx, event)
            == PressableResponse::Activated
            && !self.selected
        {
            self.selected = true;
            self.dirty = true;
            ctx.request_paint();
            ctx.emit_action_value(UiActionKind::SelectionChanged, UiActionValue::Bool(true));
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let label_size = self.measure_label();
        let diameter = self.style.circle_radius * 2.0;
        let mut width = self.style.padding.x * 2.0 + diameter;
        if label_size.x > 0.0 {
            width += self.style.spacing + label_size.x;
        }
        width = width.max(self.style.min_size.x);

        let content_height = diameter.max(label_size.y);
        let height = (content_height + self.style.padding.y * 2.0).max(self.style.min_size.y);
        Vec2::new(width, height)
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

        let center = Vec2::new(
            self.bounds.min.x + self.style.padding.x + self.style.circle_radius,
            self.bounds.min.y + self.bounds.height() * 0.5,
        );
        if self.circle_center != center {
            self.circle_center = center;
            self.dirty = true;
        }

        let label_size = self.measure_label();
        let text_x = center.x
            + self.style.circle_radius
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

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let mut visual = if !self.enabled {
            self.style.disabled
        } else {
            let pointer = RadioVisual::lerp(
                RadioVisual::lerp(
                    self.style.normal,
                    self.style.hover,
                    self.interaction_motion.hover(),
                ),
                self.style.pressed,
                self.interaction_motion.press(),
            );
            RadioVisual::lerp(pointer, self.style.focus, self.interaction_motion.focus())
        };

        let selection = self.selection_motion.value();
        if self.enabled {
            let selected = RadioVisual::lerp(
                self.style.selected,
                self.style.selected_hover,
                self.interaction_motion.hover(),
            );
            visual = RadioVisual::lerp(visual, selected, selection);
        }
        let circle_bounds = Rect::from_center_size(
            self.circle_center,
            Vec2::splat(self.style.circle_radius * 2.0),
        );
        let focus = self.interaction_motion.focus();
        if self.enabled && focus > 0.0 && self.style.focus_ring_width > 0.0 {
            draw_focus_ring(
                renderer,
                circle_bounds,
                CornerRadii::same(self.style.circle_radius),
                self.style.focus_ring_color,
                self.style.focus_ring_width,
                self.style.focus_ring_offset,
                focus,
            );
        }
        renderer.draw_rounded_rect_aa(
            circle_bounds,
            CornerRadii::same(self.style.circle_radius),
            Some(visual.background),
            Some(StrokeStyle::new(
                visual.border_color,
                self.style.border_width,
            )),
        );

        if selection > 0.0 {
            let inner_radius = (self.style.circle_radius - self.style.dot_inset)
                .clamp(0.0, self.style.circle_radius);
            if inner_radius > 0.0 {
                let dot_bounds = Rect::from_center_size(
                    self.circle_center,
                    Vec2::splat(inner_radius * 2.0 * selection),
                );
                renderer.draw_rounded_rect_aa(
                    dot_bounds,
                    CornerRadii::same(inner_radius * selection),
                    Some(multiply_alpha(visual.dot_color, selection)),
                    None,
                );
            }
        }

        if !self.label.is_empty()
            && let Ok(measured) = self.text_cache.get_or_measure(
                renderer,
                &self.label,
                self.style.font_size,
                crate::font::TextLayoutOptions::default(),
                &crate::FontRequest::default(),
            )
        {
            let _ = renderer.draw_measured_text(&measured, self.text_origin, visual.label_color);
        }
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
            self.apply_resolved_style(RadioButtonStyle::from_theme(theme));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            focus_policy: if self.enabled {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            enabled: self.enabled,
            needs_frame: self.interaction_motion.is_active() || self.selection_motion.is_active(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for RadioButton {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        let center = Vec2::new(
            self.bounds.min.x + self.style.padding.x + self.style.circle_radius,
            self.bounds.min.y + self.bounds.height() * 0.5,
        );
        if self.circle_center != center {
            self.circle_center = center;
            self.dirty = true;
        }
        let label_size = self.measure_label();
        let text_x = center.x
            + self.style.circle_radius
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
}

impl crate::widgets::widget::BoundedSemanticsWidget for RadioButton {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::RadioButton,
            label: Some(self.label.clone()),
            checked: Some(if self.selected {
                CheckedState::True
            } else {
                CheckedState::False
            }),
            selected: Some(self.selected),
            actions: if self.enabled {
                vec![
                    crate::SemanticsActionKind::Activate,
                    crate::SemanticsActionKind::SetValue,
                ]
            } else {
                Vec::new()
            },
            ..WidgetSemantics::default()
        }
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<crate::WidgetUpdate> {
        if target != self.id || !self.enabled {
            return None;
        }
        let should_select = match action {
            crate::SemanticsAction::Activate => true,
            crate::SemanticsAction::SetValue(val) if val.eq_ignore_ascii_case("true") => true,
            _ => return None,
        };
        if !should_select {
            return None;
        }
        let mut update = crate::WidgetUpdate::default();
        if !self.selected {
            self.selected = true;
            self.dirty = true;
            update.actions.push(
                crate::UiAction::new(self.id, crate::UiActionKind::SelectionChanged)
                    .with_value(crate::UiActionValue::Bool(true)),
            );
        }
        Some(update)
    }
}

/// 单选按钮在一种交互状态下的背景、边框、圆点和标签颜色。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadioVisual {
    pub background: Color32,
    pub border_color: Color32,
    pub dot_color: Color32,
    pub label_color: Color32,
}

impl RadioVisual {
    pub fn new(
        background: Color32,
        border_color: Color32,
        dot_color: Color32,
        label_color: Color32,
    ) -> Self {
        Self {
            background,
            border_color,
            dot_color,
            label_color,
        }
    }

    fn lerp(from: Self, to: Self, amount: f32) -> Self {
        Self {
            background: lerp_color(from.background, to.background, amount),
            border_color: lerp_color(from.border_color, to.border_color, amount),
            dot_color: lerp_color(from.dot_color, to.dot_color, amount),
            label_color: lerp_color(from.label_color, to.label_color, amount),
        }
    }
}

/// 单选按钮各状态视觉参数与尺寸配置，不持有选中状态。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadioButtonStyle {
    pub normal: RadioVisual,
    pub hover: RadioVisual,
    pub focus: RadioVisual,
    pub pressed: RadioVisual,
    pub disabled: RadioVisual,
    /// 已选中项及其悬停状态；标签颜色独立于圆点。
    pub selected: RadioVisual,
    pub selected_hover: RadioVisual,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_offset: f32,
    pub border_width: f32,
    pub padding: Vec2,
    pub spacing: f32,
    pub font_size: f32,
    pub circle_radius: f32,
    pub dot_inset: f32,
    pub min_size: Vec2,
}

impl RadioButtonStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            normal: RadioVisual::new(palette.field, palette.border, palette.accent, palette.text),
            hover: RadioVisual::new(
                palette.elevated,
                palette.accent,
                palette.accent,
                palette.text,
            ),
            focus: RadioVisual::new(palette.field, palette.accent, palette.accent, palette.text),
            pressed: RadioVisual::new(
                palette.surface,
                palette.accent,
                palette.accent,
                palette.text,
            ),
            disabled: RadioVisual::new(
                palette.surface,
                palette.border,
                palette.muted,
                palette.muted,
            ),
            selected: RadioVisual::new(
                palette.accent,
                palette.accent,
                palette.on_accent,
                palette.text,
            ),
            selected_hover: RadioVisual::new(
                palette.accent,
                palette.accent,
                palette.on_accent,
                palette.text,
            ),
            focus_ring_color: multiply_alpha(palette.accent, 0.35),
            focus_ring_width: 2.0,
            focus_ring_offset: 2.0,
            border_width: 1.0,
            padding: Vec2::new(4.0, 4.0),
            spacing: metrics.spacing,
            font_size: 14.0,
            circle_radius: 8.0,
            dot_inset: 4.0,
            min_size: Vec2::new(72.0, metrics.control_height_compact),
        }
    }
}

impl Default for RadioButtonStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl RadioButton {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    fn apply_resolved_style(&mut self, style: RadioButtonStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: RadioButtonStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl RadioButtonStyle {
    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.padding == other.padding
            && self.spacing == other.spacing
            && self.font_size == other.font_size
            && self.circle_radius == other.circle_radius
            && self.dot_inset == other.dot_inset
            && self.min_size == other.min_size
    }
}

impl RadioButton {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::PointerState;
    use crate::widgets::widget::WidgetExt;

    #[test]
    fn radio_button_selects_once() {
        let mut radio = RadioButton::new("Option");
        radio.layout(Vec2::ZERO, Vec2::new(200.0, 40.0));
        let bounds = radio.bounds();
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
        assert_eq!(radio.update_interaction(press), RadioButtonEvent::None);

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
        let event = radio.update_interaction(release);
        assert_eq!(event, RadioButtonEvent::Selected);
        assert!(radio.is_selected());

        // 再次点击不会取消选择
        let press_again = EventState {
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
        assert_eq!(
            radio.update_interaction(press_again),
            RadioButtonEvent::None
        );

        let release_again = EventState {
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
        assert_eq!(
            radio.update_interaction(release_again),
            RadioButtonEvent::None
        );
        assert!(radio.is_selected());
    }

    #[test]
    fn radio_theme_and_selection_motion_are_paint_only() {
        let mut radio = RadioButton::new("Animated");
        assert_eq!(radio.style().circle_radius, 8.0);
        assert_eq!(radio.style().circle_radius - radio.style().dot_inset, 4.0);
        radio.layout(Vec2::ZERO, Vec2::new(200.0, 40.0));
        radio.mark_clean();
        radio.selected = true;
        radio.advance_motion(0.08, MotionTheme::default());
        assert!(radio.selection_motion.value() > 0.0);
        assert!(radio.needs_frame());
        assert_eq!(radio.invalidation(), WidgetInvalidation::Paint);

        radio.apply_theme(&Theme::light());
        assert_eq!(
            radio.style().normal.background,
            Theme::light().palette.field
        );
    }
}
