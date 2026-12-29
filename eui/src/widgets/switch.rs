//! 即时布尔开关；所有用户输入共用同一个带门禁的值转换入口。

use crate::widgets::widget::WidgetSurface;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue,
    pressable::{PressableResponse, PressableState},
    visual::{draw_focus_ring, lerp_color, multiply_alpha},
    widget::{
        CheckedState, EventContext, EventState, LayoutConstraints, PointerEventKind, SemanticsRole,
        UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey, Widget, WidgetId,
        WidgetInvalidation, WidgetSemantics, WidgetUpdate, estimate_text_size_with_options,
    },
};
use crate::{
    IconRef,
    font::{FontRequest, FontRole, TextLayoutOptions},
    frame::Shadow,
    motion::{InteractionMotion, MotionTheme, SelectionPositionMotion},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 视觉预设；仍支持自定义 Rust 样式与显式宽高。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwitchSize {
    #[default]
    Medium,
    Small,
}

impl SwitchSize {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "medium" | "default" => Some(Self::Medium),
            "small" => Some(Self::Small),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Medium => "medium",
            Self::Small => "small",
        }
    }

    fn apply(self, style: &mut SwitchStyle) {
        let (width, height, knob, margin, font_size, icon_size) = match self {
            Self::Medium => (44., 22., 18., 9., 12., 12.),
            Self::Small => (28., 16., 12., 6., 10., 10.),
        };
        style.size = Vec2::new(width, height);
        style.corner_radii = CornerRadii::same(height * 0.5);
        style.knob_size = knob;
        style.knob_margin = 2.;
        style.content_margin = margin;
        style.content_font_size = font_size;
        style.icon_size = icon_size;
    }
}

/// 开关一次交互的布尔切换结果；程序化投影不产生此用户结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SwitchEvent {
    #[default]
    None,
    Toggled(bool),
}

/// 双态布尔控件，持有当前值及交互状态；加载和只读状态不改变所存值。
#[derive(Clone, Debug)]
pub struct Switch {
    id: WidgetId,
    bounds: Rect,
    control_bounds: Rect,
    knob_bounds: Rect,
    style: SwitchStyle,
    size: SwitchSize,
    checked: bool,
    enabled: bool,
    loading: bool,
    read_only: bool,
    checked_text: String,
    unchecked_text: String,
    checked_icon: Option<IconRef>,
    unchecked_icon: Option<IconRef>,
    semantics_label: Option<String>,
    interaction: PressableState,
    space_pressed: bool,
    enter_pressed: bool,
    key_repeat: bool,
    interaction_motion: InteractionMotion,
    selection_motion: SelectionPositionMotion,
    spinner_phase: f32,
    reduced_motion: bool,
    theme_style: Option<fn(&crate::Theme, &mut SwitchStyle)>,
    theme_managed: bool,
    declarative_managed: bool,
    text_cache: super::visual::CachedMeasuredText,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for Switch {
    fn default() -> Self {
        Self::new()
    }
}

impl Switch {
    /// 创建主题管理、初始关闭且启用的布尔开关。
    pub fn new() -> Self {
        Self::themed(SwitchStyle::from_theme(&Theme::default()), true)
    }

    /// 使用调用方完整拥有的显式样式构造控件，后续默认主题切换不覆盖该样式。
    pub fn with_style(style: SwitchStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: SwitchStyle, theme_managed: bool) -> Self {
        let empty = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Self {
            id: Uuid::new_v4(),
            bounds: empty,
            control_bounds: empty,
            knob_bounds: empty,
            style,
            size: SwitchSize::Medium,
            checked: false,
            enabled: true,
            loading: false,
            read_only: false,
            checked_text: String::new(),
            unchecked_text: String::new(),
            checked_icon: None,
            unchecked_icon: None,
            semantics_label: None,
            interaction: PressableState::default(),
            space_pressed: false,
            enter_pressed: false,
            key_repeat: false,
            interaction_motion: InteractionMotion::default(),
            selection_motion: SelectionPositionMotion::default(),
            spinner_phase: 0.,
            reduced_motion: false,
            theme_managed,
            theme_style: None,
            declarative_managed: false,
            text_cache: super::visual::CachedMeasuredText::default(),
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 返回当前布尔选中值。
    pub fn checked(&self) -> bool {
        self.checked
    }
    pub fn size(&self) -> SwitchSize {
        self.size
    }
    /// 查询当前启用门禁。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    /// 查询当前是否处于加载状态。
    pub fn is_loading(&self) -> bool {
        self.loading
    }
    /// 查询当前是否只读。
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }
    /// 返回开启状态的展示文案。
    pub fn checked_text(&self) -> &str {
        &self.checked_text
    }
    /// 返回关闭状态的展示文案。
    pub fn unchecked_text(&self) -> &str {
        &self.unchecked_text
    }
    /// 返回开启状态的图标引用。
    pub fn checked_icon(&self) -> Option<&IconRef> {
        self.checked_icon.as_ref()
    }
    /// 返回关闭状态的图标引用。
    pub fn unchecked_icon(&self) -> Option<&IconRef> {
        self.unchecked_icon.as_ref()
    }
    /// 返回独立辅助功能名称。
    pub fn semantics_label(&self) -> Option<&str> {
        self.semantics_label.as_deref()
    }
    /// 返回实际可交互的控件表面边界。
    pub fn control_bounds(&self) -> Rect {
        self.control_bounds
    }
    /// 返回当前动画进度对应的滑钮边界。
    pub fn knob_bounds(&self) -> Rect {
        self.knob_bounds
    }
    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &SwitchStyle {
        &self.style
    }

    /// 静默宿主更新在值变化时取消进行中的按压；
    /// 重复投影同一绑定值不会退役有效的用户按压。
    pub fn set_checked(&mut self, checked: bool) {
        if self.checked != checked {
            self.cancel_press_preserving_focus();
            self.checked = checked;
            self.selection_motion.snap_to(if checked { 1.0 } else { 0.0 });
            self.update_knob_bounds();
            self.dirty = true;
        }
    }

    /// 应用尺寸预设；变化请求 Layout 与重绘，不改变布尔值。
    pub fn set_size(&mut self, size: SwitchSize) {
        if self.size != size {
            self.size = size;
            size.apply(&mut self.style);
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 静默切换启用状态；禁用时清除键盘按压、按钮交互和动画，不改变选中值。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.dirty = true;
        }
        if !enabled {
            self.space_pressed = false;
            self.enter_pressed = false;
            self.dirty |= self.interaction.reset();
            self.interaction_motion.snap_to(false, false, false);
        }
    }

    /// 静默切换加载状态；变化取消按压但保留焦点，复位旋转相位并请求 Paint。
    pub fn set_loading(&mut self, loading: bool) {
        if self.loading != loading {
            self.loading = loading;
            self.cancel_press_preserving_focus();
            self.spinner_phase = 0.;
            self.dirty = true;
        }
    }

    /// 静默切换只读状态；变化取消按压但保留焦点与值，并请求 Paint。
    pub fn set_read_only(&mut self, read_only: bool) {
        if self.read_only != read_only {
            self.read_only = read_only;
            self.cancel_press_preserving_focus();
            self.dirty = true;
        }
    }

    /// 静默设置开启时文案；变化请求 Layout 与重绘。
    pub fn set_checked_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.checked_text != text {
            self.checked_text = text;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    /// 静默设置关闭时文案；变化请求 Layout 与重绘。
    pub fn set_unchecked_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.unchecked_text != text {
            self.unchecked_text = text;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    /// 静默设置开启时图标；变化请求 Layout 与重绘。
    pub fn set_checked_icon(&mut self, icon: Option<IconRef>) {
        if self.checked_icon != icon {
            self.checked_icon = icon;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    /// 静默设置关闭时图标；变化请求 Layout 与重绘。
    pub fn set_unchecked_icon(&mut self, icon: Option<IconRef>) {
        if self.unchecked_icon != icon {
            self.unchecked_icon = icon;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    /// 独立的辅助功能名称；可见的开／关内容表示状态值。
    pub fn set_semantics_label(&mut self, label: Option<String>) {
        if self.semantics_label != label {
            self.semantics_label = label;
            self.dirty = true;
        }
    }

    theme_style_setter!(SwitchStyle);

    /// 取得样式的可变引用，转为调用方完整拥有，退出默认主题及声明式管理；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut SwitchStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn interactive(&self) -> bool {
        self.enabled && !self.loading && !self.read_only
    }

    /// 清除键盘与指针按压并吸附交互动画，保留原焦点及悬停，不发出用户切换。
    fn cancel_press_preserving_focus(&mut self) {
        let focused = self.interaction.focused();
        let visible = self.interaction.focus_visible();
        let hovered = self.interaction.hovered();
        self.dirty |= self.space_pressed || self.enter_pressed || self.interaction.pressed();
        self.space_pressed = false;
        self.enter_pressed = false;
        self.interaction.reset();
        self.interaction.set_focused(focused, visible);
        self.interaction.set_hovered_value(hovered);
        self.interaction_motion.snap_to(
            self.interactive() && hovered,
            false,
            self.enabled && visible,
        );
    }

    /// 唯一用户值转换入口；方向命令具有幂等性。
    fn user_set_checked(&mut self, checked: bool) -> SwitchEvent {
        if !self.interactive() || self.checked == checked {
            return SwitchEvent::None;
        }
        self.checked = checked;
        self.dirty = true;
        SwitchEvent::Toggled(checked)
    }

    /// 通过统一门禁执行用户转换，仅在值实际变化时发出布尔 ValueChanged 并请求 Paint。
    fn emit_user_change(&mut self, ctx: &mut EventContext<'_>, checked: bool) {
        if let SwitchEvent::Toggled(value) = self.user_set_checked(checked) {
            ctx.emit_action_value(UiActionKind::ValueChanged, UiActionValue::Bool(value));
            ctx.request_paint();
        }
    }

    fn content(&self, checked: bool) -> (&str, Option<&IconRef>) {
        if checked {
            (&self.checked_text, self.checked_icon.as_ref())
        } else {
            (&self.unchecked_text, self.unchecked_icon.as_ref())
        }
    }

    fn content_size(&self, checked: bool) -> Vec2 {
        let (text, icon) = self.content(checked);
        let text_size = estimate_text_size_with_options(
            text,
            nonnegative(self.style.content_font_size),
            &FontRequest::role(FontRole::Ui),
            TextLayoutOptions::default(),
        );
        let icon_size = if icon.is_some() {
            nonnegative(self.style.icon_size)
        } else {
            0.
        };
        let gap = if icon.is_some() && !text.is_empty() {
            nonnegative(self.style.content_gap)
        } else {
            0.
        };
        Vec2::new(text_size.x + icon_size + gap, text_size.y.max(icon_size))
    }

    fn natural_size(&self) -> Vec2 {
        let content_width = self.content_size(true).x.max(self.content_size(false).x);
        let extra = if content_width > 0. {
            content_width
                + nonnegative(self.style.content_margin)
                + nonnegative(self.style.knob_size)
                + nonnegative(self.style.knob_margin) * 3.
                + nonnegative(self.style.padding.x) * 2.
        } else {
            0.
        };
        Vec2::new(
            nonnegative(self.style.size.x).max(extra),
            nonnegative(self.style.size.y),
        )
    }

    fn update_control_bounds(&mut self) {
        let natural = self.natural_size();
        let size = Vec2::new(
            natural.x.min(self.bounds.width().max(0.)),
            natural.y.min(self.bounds.height().max(0.)),
        );
        let origin = self.bounds.min + Vec2::new(0., (self.bounds.height() - size.y).max(0.) * 0.5);
        self.control_bounds = Rect::from_min_max(origin, origin + size);
        if size.x <= 0. || size.y <= 0. {
            self.cancel_press_preserving_focus();
        }
        self.update_knob_bounds();
        self.layout_dirty = false;
    }

    fn inner_track(&self) -> Rect {
        let padding = Vec2::new(
            nonnegative(self.style.padding.x).min(self.control_bounds.width() * 0.5),
            nonnegative(self.style.padding.y).min(self.control_bounds.height() * 0.5),
        );
        Rect::from_min_max(
            self.control_bounds.min + padding,
            self.control_bounds.max - padding,
        )
    }

    fn update_knob_bounds(&mut self) {
        let track = self.inner_track();
        let mx = nonnegative(self.style.knob_margin).min(track.width() * 0.5);
        let my = nonnegative(self.style.knob_margin).min(track.height() * 0.5);
        let diameter = nonnegative(self.style.knob_size)
            .min((track.height() - 2. * my).max(0.))
            .min((track.width() - 2. * mx).max(0.));
        let off_x = track.min.x + mx;
        let on_x = (track.max.x - diameter - mx).max(off_x);
        let raw_x = off_x + (on_x - off_x) * self.selection_motion.value();
        let origin = Vec2::new(
            raw_x.clamp(track.min.x, (track.max.x - diameter).max(track.min.x)),
            track.min.y + (track.height() - diameter) * 0.5,
        );
        let next = Rect::from_min_max(origin, origin + Vec2::splat(diameter));
        if self.knob_bounds != next {
            self.knob_bounds = next;
            self.dirty = true;
        }
    }

    fn content_bounds(&self, checked: bool) -> Rect {
        let track = self.inner_track();
        let end_margin = nonnegative(self.style.content_margin).min(track.width());
        let knob_side = self.knob_bounds.width() + nonnegative(self.style.knob_margin) * 3.;
        let (left, right) = if checked {
            (
                track.min.x + end_margin,
                (track.max.x - knob_side).max(track.min.x + end_margin),
            )
        } else {
            (
                (track.min.x + knob_side).min(track.max.x - end_margin),
                track.max.x - end_margin,
            )
        };
        Rect::from_min_max(
            Vec2::new(left, track.min.y),
            Vec2::new(right.max(left), track.max.y),
        )
    }

    fn icon_bounds(&self, checked: bool) -> Rect {
        let area = self.content_bounds(checked);
        let width = self.content_size(checked).x;
        let diameter = nonnegative(self.style.icon_size).min(area.height());
        let origin = Vec2::new(
            area.min.x + (area.width() - width) * 0.5,
            area.min.y + (area.height() - diameter) * 0.5,
        );
        Rect::from_min_max(origin, origin + Vec2::splat(diameter))
    }

    fn track_color(&self) -> Color32 {
        let off = if !self.enabled {
            self.style.background_disabled
        } else {
            lerp_color(
                self.style.background_off,
                self.style.background_off_hover,
                self.interaction_motion.hover(),
            )
        };
        let on = lerp_color(
            self.style.background_on,
            self.style.background_on_hover,
            self.interaction_motion.hover(),
        );
        lerp_color(off, on, self.selection_motion.value().clamp(0.0, 1.0))
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> SwitchEvent {
        if interaction.pointer.is_some()
            && (self.control_bounds.width() <= 0. || self.control_bounds.height() <= 0.)
        {
            self.cancel_press_preserving_focus();
            return SwitchEvent::None;
        }
        let before = (
            self.interaction.hovered(),
            self.interaction.focused(),
            self.interaction.focus_visible(),
            self.interaction.pressed(),
        );
        let response =
            self.interaction
                .update_legacy(self.control_bounds, self.interactive(), interaction);
        self.dirty |= before
            != (
                self.interaction.hovered(),
                self.interaction.focused(),
                self.interaction.focus_visible(),
                self.interaction.pressed(),
            );
        if response == PressableResponse::Activated {
            self.user_set_checked(!self.checked)
        } else {
            SwitchEvent::None
        }
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        let changed = self.interaction_motion.update(
            self.interactive() && self.interaction.hovered(),
            self.interactive() && (self.interaction.pressed() || self.space_pressed),
            self.enabled && !self.loading && self.interaction.focus_visible(),
            delta_seconds,
            theme,
        );
        let selected = self.selection_motion.update(
            if self.checked { 1.0 } else { 0.0 },
            delta_seconds,
            theme,
        );
        if changed || selected {
            self.update_knob_bounds();
            self.dirty = true;
        }
    }
}

impl Widget for Switch {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            let motion_theme = ctx.motion_theme();
            let dt = if delta_seconds.is_finite() {
                delta_seconds.max(0.)
            } else {
                0.
            };
            self.reduced_motion = !motion_theme.enabled || motion_theme.reduced_motion;
            self.advance_motion(dt, motion_theme);
            if self.loading && !self.reduced_motion && dt > 0. {
                self.spinner_phase =
                    (self.spinner_phase + dt.min(0.1) * 5.).rem_euclid(std::f32::consts::TAU);
                self.dirty = true;
            }
            return;
        }
        if let UiEventKind::KeyState {
            key,
            pressed: true,
            repeat,
            ..
        } = &event.kind
            && matches!(key, input::UiInputKey::Enter | input::UiInputKey::Space)
        {
            self.key_repeat = *repeat;
            return;
        }
        let key_repeat = if matches!(event.kind, UiEventKind::Key(_)) {
            std::mem::take(&mut self.key_repeat)
        } else {
            false
        };
        if let UiEventKind::Pointer(pointer) = &event.kind {
            if pointer.button != super::PointerButton::Primary {
                return;
            }
            if self.control_bounds.width() <= 0. || self.control_bounds.height() <= 0. {
                self.cancel_press_preserving_focus();
                ctx.release_pointer();
                ctx.request_paint();
                return;
            }
            let active_pointer = contains(self.control_bounds, pointer.position)
                && !matches!(
                    pointer.kind,
                    PointerEventKind::Leave | PointerEventKind::Cancel
                );
            ctx.set_cursor_icon(if active_pointer && !self.enabled {
                crate::CursorIcon::NotAllowed
            } else if active_pointer && self.interactive() {
                crate::CursorIcon::Pointer
            } else {
                crate::CursorIcon::Default
            });
        }
        if let UiEventKind::Focus(focus) = &event.kind {
            if focus.kind == UiFocusEventKind::Out {
                self.cancel_press_preserving_focus();
                ctx.release_pointer();
            }
            // 只读状态仍允许焦点导航。
            self.interaction
                .handle_event(self.control_bounds, self.enabled, ctx, event);
            self.dirty = true;
            return;
        }
        if !self.interactive() {
            self.space_pressed = false;
            self.enter_pressed = false;
            if self.enabled
                && !self.loading
                && self.read_only
                && let UiEventKind::Pointer(pointer) = &event.kind
                && pointer.kind == PointerEventKind::Down
                && contains(self.control_bounds, pointer.position)
            {
                ctx.request_focus();
            }
            ctx.release_pointer();
            return;
        }
        let focused = self.interaction.focused() || ctx.is_focused();
        match &event.kind {
            UiEventKind::Key(key) if key.key == UiKey::Escape => {
                if self.space_pressed || self.enter_pressed || self.interaction.pressed() {
                    self.cancel_press_preserving_focus();
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                return;
            }
            UiEventKind::Key(key) if key.key == UiKey::Space => {
                if ctx.is_semantic_activation() {
                    self.cancel_press_preserving_focus();
                    self.emit_user_change(ctx, !self.checked);
                } else if focused && !self.space_pressed && !key_repeat {
                    self.space_pressed = true;
                    self.dirty = true;
                    ctx.request_paint();
                }
                if focused || ctx.is_semantic_activation() {
                    ctx.stop_propagation();
                }
                return;
            }
            UiEventKind::KeyState {
                key: input::UiInputKey::Space,
                pressed: false,
                ..
            } => {
                if self.space_pressed {
                    self.space_pressed = false;
                    self.dirty = true;
                    if focused {
                        self.emit_user_change(ctx, !self.checked);
                    }
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                return;
            }
            UiEventKind::Key(key) if key.key == UiKey::Enter => {
                if ctx.is_semantic_activation() || (focused && !self.enter_pressed && !key_repeat) {
                    self.enter_pressed = !ctx.is_semantic_activation();
                    self.emit_user_change(ctx, !self.checked);
                }
                if focused || ctx.is_semantic_activation() {
                    ctx.stop_propagation();
                }
                return;
            }
            UiEventKind::KeyState {
                key: input::UiInputKey::Enter,
                pressed: false,
                ..
            } => {
                self.enter_pressed = false;
                return;
            }
            UiEventKind::Key(key)
                if focused && matches!(key.key, UiKey::ArrowLeft | UiKey::ArrowRight) =>
            {
                self.cancel_press_preserving_focus();
                ctx.release_pointer();
                self.emit_user_change(ctx, key.key == UiKey::ArrowRight);
                ctx.stop_propagation();
                return;
            }
            UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Down => {
                self.space_pressed = false;
                self.enter_pressed = false;
            }
            UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Cancel => {
                self.space_pressed = false;
                self.enter_pressed = false;
            }
            _ => {}
        }
        let before = (
            self.interaction.hovered(),
            self.interaction.focus_visible(),
            self.interaction.pressed(),
        );
        let response = self
            .interaction
            .handle_event(self.control_bounds, true, ctx, event);
        self.dirty |= before
            != (
                self.interaction.hovered(),
                self.interaction.focus_visible(),
                self.interaction.pressed(),
            );
        if response == PressableResponse::Activated {
            self.emit_user_change(ctx, !self.checked);
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.natural_size()
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.natural_size())
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = self.measure(LayoutConstraints::loose(max_size));
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.control_bounds.width() <= 0. || self.control_bounds.height() <= 0. {
            return;
        }
        let alpha = if !self.enabled || self.loading {
            self.style.disabled_opacity.clamp(0., 1.)
        } else {
            1.
        };
        if self.enabled
            && !self.loading
            && self.interaction_motion.focus() > 0.
            && self.style.focus_ring_width > 0.
        {
            draw_focus_ring(
                renderer,
                self.control_bounds,
                CornerRadii::same(self.control_bounds.height() * 0.5),
                self.style.focus_ring_color,
                self.style.focus_ring_width,
                nonnegative(self.style.focus_ring_gap),
                self.interaction_motion.focus(),
            );
        }
        renderer.push_clip(self.bounds);
        renderer.draw_rounded_rect_aa(
            self.control_bounds,
            self.style.corner_radii,
            Some(multiply_alpha(self.track_color(), alpha)),
            self.style.border_color.map(|color| {
                StrokeStyle::new(multiply_alpha(color, alpha), self.style.border_width)
            }),
        );
        let area = self.content_bounds(self.checked);
        let (text, icon) = self.content(self.checked);
        let clip = if self.checked {
            Rect::from_min_max(
                area.min,
                Vec2::new(
                    area.max
                        .x
                        .min(self.knob_bounds.min.x - self.style.knob_margin)
                        .max(area.min.x),
                    area.max.y,
                ),
            )
        } else {
            Rect::from_min_max(
                Vec2::new(
                    area.min
                        .x
                        .max(self.knob_bounds.max.x + self.style.knob_margin)
                        .min(area.max.x),
                    area.min.y,
                ),
                area.max,
            )
        };
        if clip.width() > 0. {
            renderer.push_clip(clip);
            let content_width = self.content_size(self.checked).x;
            let start = area.min.x + (area.width() - content_width) * 0.5;
            let icon_width = if icon.is_some() {
                nonnegative(self.style.icon_size).min(area.height())
            } else {
                0.
            };
            let gap = if icon.is_some() && !text.is_empty() {
                nonnegative(self.style.content_gap)
            } else {
                0.
            };
            let color = multiply_alpha(self.style.content_color, alpha);
            if let Some(icon) = icon {
                renderer.draw_icon(icon, self.icon_bounds(self.checked), color);
            }
            if !text.is_empty() {
                let request = FontRequest::role(FontRole::Ui);
                if let Ok(measured) = self.text_cache.get_or_measure(
                    renderer,
                    text,
                    self.style.content_font_size,
                    crate::font::TextLayoutOptions::default(),
                    &request,
                ) {
                    let mut min_y = f32::INFINITY;
                    let mut max_y = f32::NEG_INFINITY;
                    for glyph in &measured.glyphs {
                        if let Some(rect) = glyph.paint_rect {
                            min_y = min_y.min(rect.min.y);
                            max_y = max_y.max(rect.max.y);
                        }
                    }
                    let origin = if min_y.is_finite() {
                        Vec2::new(
                            start + icon_width + gap,
                            (area.min.y + area.max.y - min_y - max_y) * 0.5,
                        )
                    } else {
                        Vec2::new(start + icon_width + gap, area.min.y)
                    };
                    let _ = renderer.draw_measured_text(&measured, origin, color);
                }
            }
            renderer.pop_clip();
        }
        let knob_color = multiply_alpha(
            lerp_color(
                self.style.knob_color,
                self.style.knob_color_on,
                self.selection_motion.value().clamp(0.0, 1.0),
            ),
            alpha,
        );
        // 按压时向目标方向拉伸，但保持在轨道内部。
        let stretch = self.interaction_motion.press() * self.knob_bounds.width() * 0.15;
        let track = self.inner_track();
        let pressed = if self.checked {
            Rect::from_min_max(
                Vec2::new(
                    (self.knob_bounds.min.x - stretch).max(track.min.x),
                    self.knob_bounds.min.y,
                ),
                self.knob_bounds.max,
            )
        } else {
            Rect::from_min_max(
                self.knob_bounds.min,
                Vec2::new(
                    (self.knob_bounds.max.x + stretch).min(track.max.x),
                    self.knob_bounds.max.y,
                ),
            )
        };
        if pressed.width() > 0. && pressed.height() > 0. {
            let shadow = Shadow {
                color: multiply_alpha(self.style.knob_shadow.color, alpha),
                ..self.style.knob_shadow
            };
            renderer.draw_rounded_rect_with_shadow(
                pressed,
                CornerRadii::same(pressed.height() * 0.5),
                Some(knob_color),
                None,
                Some(shadow),
            );
            if self.loading {
                let center = (pressed.min + pressed.max) * 0.5;
                let radius = (pressed.height() * 0.27).max(0.);
                let points: Vec<_> = (0..20)
                    .map(|i| {
                        let angle = self.spinner_phase + i as f32 / 19. * 4.7;
                        center + Vec2::new(angle.cos(), angle.sin()) * radius
                    })
                    .collect();
                renderer.draw_polyline_aa(
                    &points,
                    StrokeStyle::new(
                        multiply_alpha(self.style.background_on, alpha),
                        (pressed.height() * 0.1).max(1.),
                    ),
                );
            }
        }
        renderer.pop_clip();
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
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
        self.reduced_motion = !theme.motion.enabled || theme.motion.reduced_motion;
        if self.theme_managed {
            let mut style = SwitchStyle::from_theme_size(theme, self.size);
            if let Some(customize) = self.theme_style {
                customize(theme, &mut style);
            }
            self.apply_resolved_style(style);
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if self.enabled && !self.loading {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            enabled: self.enabled,
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: {
                self.interaction_motion.is_active()
                    || self.selection_motion.needs_update(if self.checked { 1.0 } else { 0.0 })
                    || (self.loading && !self.reduced_motion)
            },
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Switch {
    fn semantics(&self) -> WidgetSemantics {
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("unlimited built-in semantics")
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        let text = self.content(self.checked).0;
        Ok(WidgetSemantics {
            role: SemanticsRole::Switch,
            label: self
                .semantics_label
                .as_deref()
                .map(|s| budget.copy_text(s))
                .transpose()?,
            value: (!text.is_empty())
                .then(|| budget.copy_text(text))
                .transpose()?,
            description: self
                .loading
                .then(|| budget.copy_text("加载中"))
                .transpose()?,
            read_only: self.read_only,
            checked: Some(if self.checked {
                CheckedState::True
            } else {
                CheckedState::False
            }),
            actions: if self.interactive() {
                vec![crate::SemanticsActionKind::Activate]
            } else {
                Vec::new()
            },
            ..WidgetSemantics::default()
        })
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target != self.id || !matches!(action, crate::SemanticsAction::Activate) {
            return None;
        }
        self.cancel_press_preserving_focus();
        let update = match self.user_set_checked(!self.checked) {
            SwitchEvent::Toggled(value) => WidgetUpdate::default().with_action(
                UiAction::new(self.id, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(value)),
            ),
            SwitchEvent::None => WidgetUpdate::default(),
        };
        Some(update)
    }
}

impl crate::widgets::widget::WidgetSurface for Switch {
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.update_control_bounds();
    }

    fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        if let Some(icon) = self.content(self.checked).1 {
            collector.request(icon, self.icon_bounds(self.checked));
        }
    }
}

/// 开关轨道、滑钮、文字及各交互状态的视觉配置，不持有布尔值。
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
    pub knob_shadow: Shadow,
    pub content_font_size: f32,
    pub content_color: Color32,
    pub content_margin: f32,
    pub icon_size: f32,
    pub content_gap: f32,
    pub disabled_opacity: f32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
}

impl SwitchStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        Self::from_theme_size(theme, SwitchSize::Medium)
    }
    pub fn from_theme_size(theme: &Theme, size: SwitchSize) -> Self {
        let palette = theme.palette;
        let mut style = Self {
            size: Vec2::ZERO,
            padding: Vec2::ZERO,
            corner_radii: CornerRadii::same(11.),
            background_on: palette.accent,
            background_on_hover: lerp_color(palette.accent, Color32::white(), 0.15),
            background_off: multiply_alpha(palette.text, 0.25),
            background_off_hover: multiply_alpha(palette.text, 0.45),
            background_disabled: multiply_alpha(palette.text, 0.25),
            knob_color: Color32::white(),
            knob_color_on: palette.on_accent,
            knob_size: 18.,
            knob_margin: 2.,
            knob_shadow: Shadow {
                offset: Vec2::new(0., 2.),
                spread: 0.,
                blur: 4.,
                color: Color32::from_rgba_unmultiplied(0, 35, 11, 51),
            },
            content_font_size: 12.,
            content_color: {
                let a = palette.accent;
                let lin = |c: u8| {
                    let s = c as f32 / 255.0;
                    if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
                };
                let lum = 0.2126 * lin(a.r()) + 0.7152 * lin(a.g()) + 0.0722 * lin(a.b());
                if lum > 0.35 {
                    Color32::from_rgb(17, 24, 39)
                } else {
                    palette.on_accent
                }
            },
            content_margin: 9.,
            icon_size: 12.,
            content_gap: 3.,
            disabled_opacity: 0.65,
            border_color: None,
            border_width: 0.,
            focus_ring_color: palette.accent,
            focus_ring_width: theme.metrics.focus_ring_width,
            focus_ring_gap: theme.metrics.focus_ring_gap,
        };
        size.apply(&mut style);
        style
    }

    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.size == other.size
            && self.padding == other.padding
            && self.corner_radii == other.corner_radii
            && self.knob_size == other.knob_size
            && self.knob_margin == other.knob_margin
            && self.content_font_size == other.content_font_size
            && self.content_margin == other.content_margin
            && self.icon_size == other.icon_size
            && self.content_gap == other.content_gap
            && self.border_width == other.border_width
            && self.focus_ring_width == other.focus_ring_width
            && self.focus_ring_gap == other.focus_ring_gap
    }
}

impl Default for SwitchStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl Switch {
    declarative_style_methods!(SwitchStyle, owned);
}

fn nonnegative(value: f32) -> f32 {
    if value.is_finite() { value.max(0.) } else { 0. }
}
fn contains(rect: Rect, point: Vec2) -> bool {
    rect.width() > 0.
        && rect.height() > 0.
        && point.x >= rect.min.x
        && point.x <= rect.max.x
        && point.y >= rect.min.y
        && point.y <= rect.max.y
}

#[cfg(test)]
mod tests;
