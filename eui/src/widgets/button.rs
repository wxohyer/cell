//! 按钮控件：维护 hover、focus、pressed 状态并产生点击事件。

use crate::IconRequestCollector;
use cell_icons::IconRef;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiActionKind,
    pressable::{PressableResponse, PressableState},
    visual::lerp_color,
    widget::{
        EventContext, EventState, SemanticsRole, UiEvent, Widget, WidgetId, WidgetInvalidation,
        WidgetSemantics, WidgetUpdate, estimate_text_size_with_options,
    },
};
use crate::{
    frame::Shadow,
    motion::{InteractionMotion, MotionTheme},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 按钮事件，用于反馈不同的交互阶段
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ButtonEvent {
    #[default]
    None,
    Pressed,
    Released,
    Clicked,
}

/// 保留式的按钮控件，会累计 hover / focus / press 状态
#[derive(Clone, Debug)]
/// 可点击按钮，内部保留交互状态并通过 `ButtonEvent` 输出结果。
pub struct Button {
    id: WidgetId,
    label: String,
    semantics_label: Option<String>,
    icon: Option<IconRef>,
    icon_bounds: Rect,
    style: ButtonStyle,
    bounds: Rect,
    text_origin: Vec2,
    interaction: PressableState,
    enabled: bool,
    activation_focus_policy: crate::ActivationFocusPolicy,
    motion: InteractionMotion,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Button {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            label: label.into(),
            semantics_label: None,
            icon: None,
            icon_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style: ButtonStyle::from_theme(&Theme::default()),
            bounds: Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)),
            text_origin: Vec2::new(0.0, 0.0),
            interaction: PressableState::default(),
            enabled: true,
            activation_focus_policy: crate::ActivationFocusPolicy::Default,
            motion: InteractionMotion::default(),
            theme_managed: true,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn with_style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self.theme_managed = false;
        self.declarative_managed = false;
        self
    }

    /// Add an optional leading symbolic icon from the scene icon registry.
    pub fn with_icon_ref(mut self, icon: IconRef) -> Self {
        self.set_icon_ref(Some(icon));
        self
    }

    pub fn icon_ref(&self) -> Option<&IconRef> {
        self.icon.as_ref()
    }

    pub fn set_icon_ref(&mut self, icon: Option<IconRef>) {
        if self.icon != icon {
            self.icon = icon;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn icon_width(&self) -> f32 {
        if self.icon.is_some() {
            16. + if self.label.is_empty() { 0. } else { 6. }
        } else {
            0.
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    /// Describes an icon-only action without adding visible text.
    pub fn set_semantics_label(&mut self, label: Option<String>) {
        if self.semantics_label != label {
            self.semantics_label = label;
            self.dirty = true;
        }
    }

    pub fn set_label(&mut self, label: impl Into<String>) {
        let new_label = label.into();
        if self.label != new_label {
            self.label = new_label;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_activation_focus_policy(&mut self, policy: crate::ActivationFocusPolicy) {
        if self.activation_focus_policy != policy {
            self.activation_focus_policy = policy;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn style(&self) -> &ButtonStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ButtonStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    pub fn is_hovered(&self) -> bool {
        self.interaction.hovered()
    }

    pub fn set_hovered(&mut self, hovered: bool) {
        let hovered = self.enabled && hovered;
        if self.interaction.set_hovered_value(hovered) {
            self.dirty = true;
        }
    }

    pub fn is_focused(&self) -> bool {
        self.interaction.focused()
    }

    pub fn set_focused(&mut self, focused: bool) {
        let focused = self.enabled && focused;
        if self.interaction.set_focused(focused, focused) {
            self.dirty = true;
        }
    }

    pub fn is_focus_visible(&self) -> bool {
        self.interaction.focus_visible()
    }

    pub fn is_pressed(&self) -> bool {
        self.interaction.pressed()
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
            self.motion.snap_to(false, false, false);
        }
    }

    /// 根据输入状态更新按钮，并返回一次性事件
    pub fn update_interaction(&mut self, interaction: EventState) -> ButtonEvent {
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
        match response {
            PressableResponse::None => ButtonEvent::None,
            PressableResponse::Pressed => ButtonEvent::Pressed,
            PressableResponse::Released => ButtonEvent::Released,
            PressableResponse::Activated => ButtonEvent::Clicked,
        }
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        if self.motion.update(
            self.enabled && self.interaction.hovered(),
            self.enabled && self.interaction.pressed(),
            self.enabled && self.interaction.focus_visible(),
            delta_seconds,
            theme,
        ) {
            self.dirty = true;
        }
    }

    fn measure_label(&self) -> Vec2 {
        estimate_text_size_with_options(
            &self.label,
            self.style.font_size,
            &crate::FontRequest::default().with_weight(self.style.font_weight),
            crate::TextLayoutOptions::default(),
        )
    }

    fn set_layout_rect(&mut self, rect: Rect, text_area_size: Vec2) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        let text_size = self.measure_label();
        let icon_width = self.icon_width();
        let content_width = text_size.x + icon_width;
        let start_x = rect.min.x + (text_area_size.x - content_width) * 0.5;
        let new_origin = Vec2::new(
            start_x + icon_width,
            rect.min.y + (text_area_size.y - text_size.y) * 0.5,
        );
        let icon_origin = Vec2::new(start_x, rect.min.y + (text_area_size.y - 16.) * 0.5);
        self.icon_bounds = Rect::from_min_max(icon_origin, icon_origin + Vec2::splat(16.));
        if self.text_origin != new_origin {
            self.text_origin = new_origin;
            self.dirty = true;
        }
        self.layout_dirty = false;
    }
}

impl Widget for Button {
    fn activation_focus_policy(&self) -> crate::ActivationFocusPolicy {
        self.activation_focus_policy
    }
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        if let Some(icon) = &self.icon {
            collector.request(icon, self.icon_bounds);
        }
    }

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
            role: SemanticsRole::Button,
            label: Some(budget.copy_text(self.semantics_label.as_deref().unwrap_or(&self.label))?),
            actions: vec![crate::SemanticsActionKind::Activate],
            ..Default::default()
        })
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        match self
            .interaction
            .handle_event(self.bounds, self.enabled, ctx, event)
        {
            PressableResponse::None => {}
            PressableResponse::Pressed => ctx.emit_action(UiActionKind::Pressed),
            PressableResponse::Released => ctx.emit_action(UiActionKind::Released),
            PressableResponse::Activated => ctx.emit_action(UiActionKind::Activated),
        }
    }

    fn update_frame(&mut self, delta_seconds: f32, motion_theme: MotionTheme) -> WidgetUpdate {
        self.advance_motion(delta_seconds, motion_theme);
        WidgetUpdate::default()
    }

    fn preferred_size(&self) -> Vec2 {
        let text_size = self.measure_label();
        Vec2::new(
            (text_size.x + self.icon_width() + self.style.padding.x * 2.0)
                .max(self.style.min_size.x),
            (text_size.y.max(if self.icon.is_some() { 16. } else { 0. })
                + self.style.padding.y * 2.0)
                .max(self.style.min_size.y),
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let width = preferred.x.min(max_size.x.max(preferred.x));
        let height = preferred.y;
        let size = Vec2::new(width, height);
        self.set_layout_rect(Rect::from_min_max(origin, origin + size), size);
    }

    fn layout_support(&self) -> crate::layout::LayoutSupport {
        crate::layout::LayoutSupport::Slot
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.set_layout_rect(rect, rect.size());
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let visual = if !self.enabled {
            self.style.disabled
        } else {
            let pointer_visual = ButtonVisual::lerp(
                ButtonVisual::lerp(self.style.normal, self.style.hover, self.motion.hover()),
                self.style.pressed,
                self.motion.press(),
            );
            ButtonVisual::lerp(pointer_visual, self.style.focus, self.motion.focus())
        };

        renderer.draw_rounded_rect_with_shadow(
            self.bounds,
            self.style.corner_radii,
            Some(visual.background),
            visual
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
            self.style.shadow,
        );
        if let Some(icon) = &self.icon {
            renderer.draw_icon(icon, self.icon_bounds, visual.text_color);
        }
        renderer.draw_text_with_request_and_options(
            self.text_origin,
            &self.label,
            visual.text_color,
            self.style.font_size,
            crate::TextLayoutOptions::default(),
            &crate::FontRequest::default().with_weight(self.style.font_weight),
        );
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
        self.motion.is_active()
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(ButtonStyle::from_theme_kind(theme, self.style.kind));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// 按钮在不同状态下的视觉配置
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonVisual {
    pub background: Color32,
    pub text_color: Color32,
    pub border_color: Option<Color32>,
}

impl ButtonVisual {
    pub fn new(background: Color32, text_color: Color32, border_color: Option<Color32>) -> Self {
        Self {
            background,
            text_color,
            border_color,
        }
    }

    fn lerp(from: Self, to: Self, amount: f32) -> Self {
        Self {
            background: lerp_color(from.background, to.background, amount),
            text_color: lerp_color(from.text_color, to.text_color, amount),
            border_color: match (from.border_color, to.border_color) {
                (Some(from), Some(to)) => Some(lerp_color(from, to, amount)),
                (from, to) => {
                    if amount < 0.5 {
                        from
                    } else {
                        to
                    }
                }
            },
        }
    }
}

/// Semantic button treatment; explicit color declarations can override its theme baseline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    #[default]
    Secondary,
    Text,
}

/// 按钮整体样式，包括不同状态的视觉参数
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonStyle {
    pub normal: ButtonVisual,
    pub hover: ButtonVisual,
    pub focus: ButtonVisual,
    pub pressed: ButtonVisual,
    pub disabled: ButtonVisual,
    pub border_width: f32,
    pub padding: Vec2,
    pub font_size: f32,
    pub font_weight: crate::FontWeight,
    pub kind: ButtonKind,
    pub min_size: Vec2,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
}

impl ButtonStyle {
    pub fn from_theme_kind(theme: &Theme, kind: ButtonKind) -> Self {
        let mut style = Self::from_theme(theme);
        style.kind = kind;
        match kind {
            ButtonKind::Secondary => {}
            ButtonKind::Primary => {
                for state in [
                    &mut style.normal,
                    &mut style.hover,
                    &mut style.focus,
                    &mut style.pressed,
                ] {
                    state.background = theme.palette.accent;
                    state.text_color = Color32::white();
                    state.border_color = Some(theme.palette.accent);
                }
                style.hover.background = lerp_color(theme.palette.accent, Color32::white(), 0.12);
                style.focus.background = style.hover.background;
                style.pressed.background = lerp_color(theme.palette.accent, Color32::black(), 0.14);
            }
            ButtonKind::Text => {
                for state in [
                    &mut style.normal,
                    &mut style.hover,
                    &mut style.focus,
                    &mut style.pressed,
                    &mut style.disabled,
                ] {
                    state.border_color = None;
                }
                style.normal.background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
                style.disabled.background = style.normal.background;
                style.normal.text_color = theme.palette.accent;
            }
        }
        style
    }

    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            normal: ButtonVisual::new(palette.surface, palette.text, Some(palette.border)),
            hover: ButtonVisual::new(palette.elevated, palette.text, Some(palette.accent)),
            focus: ButtonVisual::new(palette.elevated, palette.text, Some(palette.accent)),
            pressed: ButtonVisual::new(palette.field, palette.text, Some(palette.accent)),
            disabled: ButtonVisual::new(palette.surface, palette.muted, Some(palette.border)),
            border_width: 1.0,
            padding: Vec2::new(12.0, 6.0),
            font_size: 15.0,
            font_weight: crate::FontWeight::REGULAR,
            kind: ButtonKind::Secondary,
            min_size: Vec2::new(72.0, metrics.control_height),
            corner_radii: CornerRadii::same(metrics.corner_radius),
            shadow: None,
        }
    }

    pub fn with_padding(mut self, padding: Vec2) -> Self {
        self.padding = padding;
        self
    }

    pub fn with_font_size(mut self, size: f32) -> Self {
        self.font_size = size;
        self
    }

    pub fn with_min_size(mut self, min_size: Vec2) -> Self {
        self.min_size = min_size;
        self
    }

    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radii = CornerRadii::same(radius.max(0.0));
        self
    }

    pub fn with_corner_radii(mut self, radii: impl Into<CornerRadii>) -> Self {
        self.corner_radii = radii.into();
        self
    }

    pub fn with_shadow(mut self, shadow: Option<Shadow>) -> Self {
        self.shadow = shadow;
        self
    }

    pub fn with_border_width(mut self, width: f32) -> Self {
        self.border_width = width.max(0.0);
        self
    }
}

impl Default for ButtonStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl Button {
    fn apply_resolved_style(&mut self, style: ButtonStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: ButtonStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl ButtonStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.padding == other.padding
            && self.font_size == other.font_size
            && self.font_weight == other.font_weight
            && self.min_size == other.min_size
            && self.corner_radii == other.corner_radii
    }
}

impl Button {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use math::Vec2;

    #[test]
    fn leading_icon_reserves_space_and_collects_only_when_present() {
        let mut plain = Button::new("A sufficiently long label");
        let mut button = plain
            .clone()
            .with_icon_ref(IconRef::from_static("cell/actions/save"));
        assert_eq!(button.preferred_size().x, plain.preferred_size().x + 22.);
        let slot = Rect::from_min_max(Vec2::ZERO, Vec2::new(400., 40.));
        button.arrange_in_slot(slot);
        plain.arrange_in_slot(slot);
        assert_eq!(button.text_origin.x, plain.text_origin.x + 11.);
        assert_eq!(button.icon_bounds.max.x + 6., button.text_origin.x);
        let mut collector = IconRequestCollector::new(slot, 2.);
        button.collect_icon_requests(&mut collector);
        assert_eq!(collector.len(), 1);
        button.mark_clean();
        button.set_icon_ref(None);
        assert_eq!(button.invalidation(), WidgetInvalidation::Layout);
        button.arrange_in_slot(slot);
        assert_eq!(button.text_origin, plain.text_origin);
        let mut collector = IconRequestCollector::new(slot, 1.);
        button.collect_icon_requests(&mut collector);
        assert!(collector.is_empty());
        let only_icon = Button::new("").with_icon_ref(IconRef::from_static("cell/actions/save"));
        assert_eq!(only_icon.icon_width(), 16.);
    }

    #[test]
    fn slot_arrangement_expands_button_and_recenters_text_without_changing_legacy_size() {
        let mut button = Button::new("OK");
        let preferred = button.preferred_size();
        let style = button.style;
        let id = button.id();
        let origin = Vec2::new(12.0, 18.0);
        button.layout(origin, Vec2::new(400.0, 120.0));
        assert_eq!(button.bounds().size(), preferred);
        button.layout(origin, Vec2::new(1.0, 1.0));
        assert_eq!(button.bounds().size(), preferred);

        let slot = Rect::from_min_max(origin, origin + Vec2::new(400.0, 120.0));
        button.arrange_in_slot(slot);
        assert_eq!(button.bounds(), slot);
        assert_eq!(
            button.text_origin,
            slot.min + (slot.size() - button.measure_label()) * 0.5
        );
        assert_eq!(button.id(), id);
        assert_eq!(button.style, style);
        assert_eq!(button.layout_support(), crate::layout::LayoutSupport::Slot);
        button.mark_clean();
        button.arrange_in_slot(slot);
        assert_eq!(button.invalidation(), WidgetInvalidation::Clean);
    }

    #[test]
    fn button_preferred_and_layout_and_interaction() {
        let mut btn = Button::new("OK");
        // preferred size must be at least the min_size
        let pref = btn.preferred_size();
        assert!(pref.x >= btn.style.min_size.x && pref.y >= btn.style.min_size.y);

        // layout should set bounds and text_origin inside bounds
        btn.layout(Vec2::new(10.0, 20.0), Vec2::new(200.0, 40.0));
        let b = btn.bounds();
        assert!(b.min.x >= 10.0 && b.min.y >= 20.0);

        // simulate pointer press inside -> Pressed then Clicked on release
        let inside_pos = Vec2::new(b.min.x + 1.0, b.min.y + 1.0);
        let interact_press = EventState {
            focus: true,
            focus_visible: true,
            pointer: Some(crate::widgets::widget::PointerState {
                position: inside_pos,
                pressed: true,
                released: false,
            }),
            activate: false,
            text_edit: None,
        };
        let ev = btn.update_interaction(interact_press);
        assert_eq!(ev, ButtonEvent::Pressed);

        let interact_release = EventState {
            focus: true,
            focus_visible: true,
            pointer: Some(crate::widgets::widget::PointerState {
                position: inside_pos,
                pressed: false,
                released: true,
            }),
            activate: false,
            text_edit: None,
        };
        let ev2 = btn.update_interaction(interact_release);
        assert_eq!(ev2, ButtonEvent::Clicked);

        // when disabled no events should be produced
        btn.set_enabled(false);
        let interact = EventState {
            focus: false,
            focus_visible: false,
            pointer: None,
            activate: false,
            text_edit: None,
        };
        assert_eq!(btn.update_interaction(interact), ButtonEvent::None);
    }
}

#[cfg(test)]
mod icon_action_semantics_tests {
    use super::*;
    #[test]
    fn icon_action_has_an_independent_accessible_label() {
        let mut button = Button::new("");
        button.set_semantics_label(Some("添加点击事件".into()));
        assert_eq!(button.label(), "");
        assert_eq!(button.semantics().label.as_deref(), Some("添加点击事件"));
        button.set_semantics_label(None);
        button.set_label("保存");
        assert_eq!(button.semantics().label.as_deref(), Some("保存"));
    }
}
