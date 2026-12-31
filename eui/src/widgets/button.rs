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
        WidgetSemantics, estimate_text_size_with_options,
    },
    widget::{PointerEventKind, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey},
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

/// 保留悬停、焦点与按压状态，通过 `ButtonEvent` 报告交互结果的按钮。
#[derive(Clone, Debug)]
pub struct Button {
    id: WidgetId,
    label: String,
    semantics_label: Option<String>,
    icon: Option<IconRef>,
    icon_size: f32,
    icon_bounds: Rect,
    style: ButtonStyle,
    bounds: Rect,
    text_origin: Vec2,
    label_cache: super::visual::CachedMeasuredText,
    interaction: PressableState,
    enabled: bool,
    loading: bool,
    danger: bool,
    ghost: bool,
    block: bool,
    size: ButtonSize,
    shape: ButtonShape,
    icon_placement: ButtonIconPlacement,
    text_align: super::HorizontalAlignment,
    keyboard_pressed: bool,
    enter_pressed: bool,
    spinner_phase: f32,
    reduced_motion: bool,
    theme: Theme,
    activation_focus_policy: crate::ActivationFocusPolicy,
    motion: InteractionMotion,
    theme_style: Option<fn(&crate::Theme, &mut ButtonStyle)>,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Button {
    /// 创建默认主题、Medium 尺寸的可用按钮，交互状态初始为空。
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            label: label.into(),
            semantics_label: None,
            icon: None,
            icon_size: 16.,
            icon_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style: ButtonStyle::from_theme(&Theme::default()),
            bounds: Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)),
            text_origin: Vec2::new(0.0, 0.0),
            label_cache: super::visual::CachedMeasuredText::default(),
            interaction: PressableState::default(),
            enabled: true,
            loading: false,
            danger: false,
            ghost: false,
            block: false,
            size: ButtonSize::Medium,
            shape: ButtonShape::Default,
            icon_placement: ButtonIconPlacement::Start,
            text_align: super::HorizontalAlignment::Center,
            keyboard_pressed: false,
            enter_pressed: false,
            spinner_phase: 0.,
            reduced_motion: false,
            theme: Theme::default(),
            activation_focus_policy: crate::ActivationFocusPolicy::Default,
            motion: InteractionMotion::default(),
            theme_managed: true,
            theme_style: None,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 采用完整显式样式并退出主题及声明式样式管理。
    pub fn with_style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self.theme_managed = false;
        self.declarative_managed = false;
        self
    }

    /// 添加来自场景图标注册表的可选前置符号图标。
    pub fn with_icon_ref(mut self, icon: IconRef) -> Self {
        self.set_icon_ref(Some(icon));
        self
    }

    pub fn icon_ref(&self) -> Option<&IconRef> {
        self.icon.as_ref()
    }

    /// 静默替换可选图标，变化时重新布局图标与标签。
    pub fn set_icon_ref(&mut self, icon: Option<IconRef>) {
        if self.icon != icon {
            self.icon = icon;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 图标边长（逻辑像素）。与按钮的槽位和点击范围独立。
    pub fn icon_size(&self) -> f32 {
        self.icon_size
    }

    pub fn set_icon_size(&mut self, size: f32) {
        if size.is_finite() && size > 0. && self.icon_size != size {
            self.icon_size = size;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    fn symbol_size(&self) -> f32 {
        if self.loading { 16. } else { self.icon_size }
    }

    fn icon_width(&self) -> f32 {
        if self.icon.is_some() || self.loading {
            self.symbol_size() + if self.label.is_empty() { 0. } else { 8. }
        } else {
            0.
        }
    }

    pub fn kind(&self) -> ButtonKind {
        self.style.kind
    }
    /// 按当前主题重新解析语义外观并保留尺寸等级，不产生用户动作。
    pub fn set_kind(&mut self, kind: ButtonKind) {
        if self.style.kind != kind {
            self.refresh_kind_style(kind);
        }
    }
    fn refresh_kind_style(&mut self, kind: ButtonKind) {
        let mut style = ButtonStyle::from_theme_kind(&self.theme, kind);
        self.size.apply(&mut style);
        if self.theme_managed
            && let Some(customize) = self.theme_style
        {
            customize(&self.theme, &mut style);
        }
        self.apply_resolved_style(style);
    }
    /// 返回当前尺寸等级。
    pub fn size(&self) -> ButtonSize {
        self.size
    }
    /// 应用预设高度、字号、内边距与圆角，再按几何差异更新失效。
    pub fn set_size(&mut self, size: ButtonSize) {
        self.size = size;
        if self.theme_managed && self.theme_style.is_some() {
            self.refresh_kind_style(self.style.kind);
            return;
        }
        let mut style = self.style;
        size.apply(&mut style);
        self.apply_resolved_style(style);
    }
    pub fn shape(&self) -> ButtonShape {
        self.shape
    }
    /// 静默切换轮廓形状，变化时请求布局与绘制。
    pub fn set_shape(&mut self, shape: ButtonShape) {
        if self.shape != shape {
            self.shape = shape;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }
    pub fn icon_placement(&self) -> ButtonIconPlacement {
        self.icon_placement
    }
    /// 静默切换图标前后位置，变化时请求布局与绘制。
    pub fn set_icon_placement(&mut self, placement: ButtonIconPlacement) {
        if self.icon_placement != placement {
            self.icon_placement = placement;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }
    /// 返回按钮内容（图标与文字）的水平对齐方式。
    pub fn text_align(&self) -> super::HorizontalAlignment {
        self.text_align
    }
    /// 静默设置按钮内容（图标与文字）的水平对齐方式，变化时请求布局与绘制。
    pub fn set_text_align(&mut self, align: super::HorizontalAlignment) {
        if self.text_align != align {
            self.text_align = align;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }
    /// 返回当前加载标记。
    pub fn is_loading(&self) -> bool {
        self.loading
    }
    /// 更新加载状态并清理持键暂态；进入加载时取消按压但保留焦点，随后重新布局。
    pub fn set_loading(&mut self, loading: bool) {
        if self.loading != loading {
            self.loading = loading;
            self.dirty = true;
            self.layout_dirty = true;
            self.keyboard_pressed = false;
            self.enter_pressed = false;
            if loading {
                self.cancel_interaction_preserving_focus();
            }
        }
    }
    pub fn is_danger(&self) -> bool {
        self.danger
    }
    /// 静默切换危险态配色，仅请求绘制。
    pub fn set_danger(&mut self, danger: bool) {
        if self.danger != danger {
            self.danger = danger;
            self.dirty = true;
        }
    }
    pub fn is_ghost(&self) -> bool {
        self.ghost
    }
    /// 静默切换幽灵态配色，仅请求绘制。
    pub fn set_ghost(&mut self, ghost: bool) {
        if self.ghost != ghost {
            self.ghost = ghost;
            self.dirty = true;
        }
    }
    pub fn is_block(&self) -> bool {
        self.block
    }
    /// 设置按钮是否占满可用行宽，变化时请求布局与绘制。
    pub fn set_block(&mut self, block: bool) {
        if self.block != block {
            self.block = block;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }
    /// 清除悬停与按压等交互暂态，恢复原逻辑焦点及焦点环可见性。
    fn cancel_interaction_preserving_focus(&mut self) {
        let focused = self.interaction.focused();
        let visible = self.interaction.focus_visible();
        self.interaction.reset();
        self.interaction.set_focused(focused, visible);
    }
    fn interactive(&self) -> bool {
        self.enabled && !self.loading
    }

    /// 返回当前显示标签。
    pub fn label(&self) -> &str {
        &self.label
    }

    /// 为纯图标动作提供描述，不增加可见文字。
    pub fn set_semantics_label(&mut self, label: Option<String>) {
        if self.semantics_label != label {
            self.semantics_label = label;
            self.dirty = true;
        }
    }

    /// 静默更新标签，变化时重新测量并排列按钮。
    pub fn set_label(&mut self, label: impl Into<String>) {
        let new_label = label.into();
        if self.label != new_label {
            self.label = new_label;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 设置激活后的焦点策略，并使布局与绘制失效。
    pub fn set_activation_focus_policy(&mut self, policy: crate::ActivationFocusPolicy) {
        if self.activation_focus_policy != policy {
            self.activation_focus_policy = policy;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &ButtonStyle {
        &self.style
    }

    theme_style_setter!(ButtonStyle);

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut ButtonStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 返回当前悬停状态。
    pub fn is_hovered(&self) -> bool {
        self.interaction.hovered()
    }

    /// 静默设置可用按钮的悬停状态；禁用按钮不能进入悬停。
    pub fn set_hovered(&mut self, hovered: bool) {
        let hovered = self.enabled && hovered;
        if self.interaction.set_hovered_value(hovered) {
            self.dirty = true;
        }
    }

    /// 返回当前逻辑焦点状态。
    pub fn is_focused(&self) -> bool {
        self.interaction.focused()
    }

    /// 静默同步焦点；失焦清除持键暂态，禁用按钮不能取得焦点。
    pub fn set_focused(&mut self, focused: bool) {
        let focused = self.enabled && focused;
        if !focused {
            self.keyboard_pressed = false;
            self.enter_pressed = false;
        }
        if self.interaction.set_focused(focused, focused) {
            self.dirty = true;
        }
    }

    /// 返回当前是否需要绘制键盘焦点环。
    pub fn is_focus_visible(&self) -> bool {
        self.interaction.focus_visible()
    }

    /// 返回当前指针或键盘按压状态。
    pub fn is_pressed(&self) -> bool {
        self.interaction.pressed() || self.keyboard_pressed
    }

    /// 返回控件当前可用状态。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 静默切换可用性；禁用时清除持键、按压及悬停动画，不输出点击。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.dirty = true;
        }
        if !enabled {
            self.keyboard_pressed = false;
            self.enter_pressed = false;
            self.dirty |= self.interaction.reset();
            self.motion.snap_to(false, false, false);
        }
    }

    /// 根据输入状态更新按钮，并返回一次性事件
    pub fn update_interaction(&mut self, interaction: EventState) -> ButtonEvent {
        if self.loading && self.enabled {
            self.dirty |= self
                .interaction
                .set_focused(interaction.focus, interaction.focus_visible);
            return ButtonEvent::None;
        }
        let before = (
            self.interaction.hovered(),
            self.interaction.focused(),
            self.interaction.focus_visible(),
            self.interaction.pressed(),
        );
        let response = self
            .interaction
            .update_legacy(self.bounds, self.interactive(), interaction);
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
            self.enabled && self.is_pressed(),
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
        let start_x = match self.text_align {
            super::HorizontalAlignment::Left => rect.min.x + self.style.padding.x,
            super::HorizontalAlignment::Center => {
                rect.min.x + ((text_area_size.x - content_width) * 0.5).max(0.)
            }
            super::HorizontalAlignment::Right => {
                rect.min.x + (text_area_size.x - content_width - self.style.padding.x).max(0.)
            }
        };
        let leading = self.icon_placement == ButtonIconPlacement::Start;
        let new_origin = Vec2::new(
            start_x + if leading { icon_width } else { 0. },
            rect.min.y + (text_area_size.y - text_size.y) * 0.5,
        );
        let icon_size = self.symbol_size();
        let icon_origin = Vec2::new(
            start_x
                + if leading {
                    0.
                } else {
                    text_size.x + if self.label.is_empty() { 0. } else { 8. }
                },
            rect.min.y + (text_area_size.y - icon_size) * 0.5,
        );
        self.icon_bounds = Rect::from_min_max(icon_origin, icon_origin + Vec2::splat(icon_size));
        if self.text_origin != new_origin {
            self.text_origin = new_origin;
            self.dirty = true;
        }
        self.layout_dirty = false;
    }
}

impl Widget for Button {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            let delta_seconds = if delta_seconds.is_finite() {
                delta_seconds.max(0.)
            } else {
                0.
            };
            let motion_theme = ctx.motion_theme();
            self.reduced_motion = motion_theme.reduced_motion;
            self.advance_motion(delta_seconds, motion_theme);
            if self.loading && !self.reduced_motion && delta_seconds > 0. {
                self.spinner_phase = (self.spinner_phase + delta_seconds.clamp(0., 0.1) * 5.)
                    .rem_euclid(std::f32::consts::TAU);
                self.dirty = true;
            }
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            let active_pointer = pointer.kind != PointerEventKind::Leave
                && pointer.kind != PointerEventKind::Cancel;
            ctx.set_cursor_icon(if active_pointer && !self.enabled {
                crate::CursorIcon::NotAllowed
            } else if active_pointer && self.interactive() {
                crate::CursorIcon::Pointer
            } else {
                crate::CursorIcon::Default
            });
        }
        if !self.interactive() {
            self.keyboard_pressed = false;
            self.enter_pressed = false;
            if self.loading && self.enabled {
                self.cancel_interaction_preserving_focus();
                if matches!(event.kind, UiEventKind::Focus(_)) {
                    self.interaction.handle_event(self.bounds, true, ctx, event);
                }
            } else {
                self.interaction.reset();
            }
            ctx.release_pointer();
            return;
        }
        let key_repeat = self.interaction.activation_repeat(event);
        match &event.kind {
            UiEventKind::Key(key) if matches!(key.key, UiKey::Space | UiKey::Enter) => {
                if ctx.is_semantic_activation() {
                    ctx.emit_action(UiActionKind::Activated);
                } else if self.interaction.focused() || ctx.is_focused() {
                    if key_repeat {
                        ctx.stop_propagation();
                        return;
                    }
                    if key.key == UiKey::Space && !self.keyboard_pressed {
                        self.keyboard_pressed = true;
                        ctx.emit_action(UiActionKind::Pressed);
                    }
                    if key.key == UiKey::Enter && !self.enter_pressed {
                        self.enter_pressed = true;
                        ctx.emit_action(UiActionKind::Activated);
                    }
                } else {
                    return;
                }
                self.dirty = true;
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
            UiEventKind::KeyState {
                key: input::UiInputKey::Space,
                pressed: false,
                ..
            } => {
                if self.keyboard_pressed {
                    self.keyboard_pressed = false;
                    if self.interaction.focused() || ctx.is_focused() {
                        ctx.emit_action(UiActionKind::Activated);
                    } else {
                        ctx.emit_action(UiActionKind::Released);
                    }
                    self.dirty = true;
                    ctx.request_paint();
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
            UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out => {
                self.keyboard_pressed = false;
                self.enter_pressed = false;
                self.interaction.reset();
                ctx.release_pointer();
                self.dirty = true;
                ctx.request_paint();
            }
            UiEventKind::Key(key) if key.key == UiKey::Escape => {
                let focused = self.interaction.focused();
                let visible = self.interaction.focus_visible();
                self.keyboard_pressed = false;
                self.enter_pressed = false;
                self.interaction.reset();
                self.interaction.set_focused(focused, visible);
                ctx.release_pointer();
                self.dirty = true;
                ctx.request_paint();
                return;
            }
            UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Cancel => {
                self.keyboard_pressed = false;
                self.enter_pressed = false;
            }
            _ => {}
        }
        let before = (
            self.interaction.hovered(),
            self.interaction.focus_visible(),
            self.interaction.pressed(),
        );
        match self.interaction.handle_event(self.bounds, true, ctx, event) {
            PressableResponse::None => {}
            PressableResponse::Pressed => ctx.emit_action(UiActionKind::Pressed),
            PressableResponse::Released => ctx.emit_action(UiActionKind::Released),
            PressableResponse::Activated => ctx.emit_action(UiActionKind::Activated),
        }
        self.dirty |= before
            != (
                self.interaction.hovered(),
                self.interaction.focus_visible(),
                self.interaction.pressed(),
            );
    }

    fn preferred_size(&self) -> Vec2 {
        let text_size = self.measure_label();
        if self.shape == ButtonShape::Circle {
            return Vec2::splat(self.style.min_size.y);
        }
        if self.label.is_empty() && (self.icon.is_some() || self.loading) {
            if self.theme_managed {
                return Vec2::splat(self.style.min_size.y);
            }
            let width = if self.style.min_size.x > 0.0 {
                self.style.min_size.x
            } else {
                (self.icon_width() + self.style.padding.x * 2.0).max(self.style.min_size.y)
            };
            let height =
                (self.symbol_size() + self.style.padding.y * 2.0).max(self.style.min_size.y);
            return Vec2::new(width, height);
        }
        Vec2::new(
            (text_size.x + self.icon_width() + self.style.padding.x * 2.0)
                .max(self.style.min_size.x),
            if self.theme_managed {
                self.style.min_size.y
            } else {
                (text_size.y.max(if self.icon.is_some() {
                    self.symbol_size()
                } else {
                    0.
                }) + self.style.padding.y * 2.0)
                    .max(self.style.min_size.y)
            },
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let width = if self.block && max_size.x.is_finite() {
            max_size.x.max(0.)
        } else {
            preferred.x.min(max_size.x.max(0.))
        };
        let height = preferred.y.min(max_size.y.max(0.));
        let size = Vec2::new(width, height);
        self.set_layout_rect(Rect::from_min_max(origin, origin + size), size);
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let mut visual = if !self.enabled {
            self.style.disabled
        } else {
            let pointer_visual = ButtonVisual::lerp(
                ButtonVisual::lerp(self.style.normal, self.style.hover, self.motion.hover()),
                self.style.pressed,
                self.motion.press(),
            );
            ButtonVisual::lerp(pointer_visual, self.style.focus, self.motion.focus())
        };

        if self.enabled && self.danger {
            let color = lerp_color(
                lerp_color(
                    self.theme.palette.danger,
                    Color32::white(),
                    self.motion.hover() * 0.15,
                ),
                Color32::black(),
                self.motion.press() * 0.15,
            );
            visual.text_color = color;
            visual.border_color = visual.border_color.map(|_| color);
            if self.style.kind == ButtonKind::Primary && !self.ghost {
                visual.background = color;
                visual.text_color = Color32::white();
            }
        }
        if self.enabled && self.ghost {
            visual.background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
            if !self.danger {
                let accent_ink = self.theme.accent_ink();
                let color = if self.style.kind == ButtonKind::Primary {
                    lerp_color(
                        lerp_color(
                            accent_ink,
                            Color32::white(),
                            self.motion.hover() * 0.15,
                        ),
                        Color32::black(),
                        self.motion.press() * 0.15,
                    )
                } else {
                    let base = if self.theme.mode == crate::ThemeMode::Dark {
                        Color32::white()
                    } else {
                        self.theme.palette.text
                    };
                    lerp_color(
                        base,
                        accent_ink,
                        self.motion
                            .hover()
                            .max(self.motion.press())
                            .max(self.motion.focus()),
                    )
                };
                visual.text_color = color;
                visual.border_color = visual.border_color.map(|_| color);
            }
        }
        if self.loading {
            visual.text_color = lerp_color(visual.text_color, visual.background, 0.12);
            visual.background = lerp_color(visual.background, self.theme.palette.surface, 0.22);
        }
        let radii = if self.shape == ButtonShape::Default {
            self.style.corner_radii
        } else {
            CornerRadii::same(self.bounds.height() * 0.5)
        };
        let focus_amount = self
            .motion
            .focus()
            .max(if self.interaction.focus_visible() {
                1.0
            } else {
                0.0
            });
        if self.enabled && focus_amount > 0.0 {
            crate::widgets::visual::draw_focus_ring(
                renderer,
                self.bounds,
                radii,
                self.theme.palette.accent,
                self.theme.metrics.focus_ring_width,
                self.theme.metrics.focus_ring_gap,
                focus_amount,
            );
        }
        crate::widgets::visual::draw_rounded_frame_inset_stroke(
            renderer,
            self.bounds,
            radii,
            Some(visual.background),
            if self.style.kind == ButtonKind::Dashed {
                None
            } else {
                visual
                    .border_color
                    .map(|color| StrokeStyle::new(color, self.style.border_width))
            },
            self.style.shadow,
        );
        if self.style.kind == ButtonKind::Dashed
            && let Some(color) = visual.border_color
        {
            let inset = self.style.border_width * 0.5;
            let min = self.bounds.min + Vec2::splat(inset);
            let max = self.bounds.max - Vec2::splat(inset);
            let radius = if self.shape == ButtonShape::Default {
                self.style.corner_radii.top_left
            } else {
                self.bounds.height() * 0.5
            };
            let radius = radius
                .min((max.x - min.x).max(0.) * 0.5)
                .min((max.y - min.y).max(0.) * 0.5);
            let corners = [
                Vec2::new(max.x - radius, min.y + radius),
                Vec2::new(max.x - radius, max.y - radius),
                Vec2::new(min.x + radius, max.y - radius),
                Vec2::new(min.x + radius, min.y + radius),
            ];
            let mut outline = Vec::new();
            for (i, center) in corners.iter().enumerate() {
                for j in 0..=12 {
                    let a = -std::f32::consts::FRAC_PI_2
                        + i as f32 * std::f32::consts::FRAC_PI_2
                        + j as f32 / 12. * std::f32::consts::FRAC_PI_2;
                    outline.push(*center + Vec2::new(a.cos(), a.sin()) * radius);
                }
            }
            outline.push(outline[0]);
            let mut distance = 0.;
            for pair in outline.windows(2) {
                let delta = pair[1] - pair[0];
                let length = delta.length();
                let mut offset = 0.;
                while offset < length {
                    let phase = (distance + offset) % 7.;
                    let step = (if phase < 4. { 4. - phase } else { 7. - phase })
                        .min(length - offset)
                        .max(0.001);
                    if phase < 4. && length > 0. {
                        renderer.draw_polyline_aa(
                            &[
                                pair[0] + delta * (offset / length),
                                pair[0] + delta * ((offset + step) / length),
                            ],
                            StrokeStyle::new(color, self.style.border_width),
                        );
                    }
                    offset += step;
                }
                distance += length;
            }
        }
        renderer.push_clip(self.bounds);
        if self.loading {
            let center = (self.icon_bounds.min + self.icon_bounds.max) * 0.5;
            let points: Vec<_> = (0..24)
                .map(|i| {
                    let a = self.spinner_phase + i as f32 / 23. * 4.7;
                    center + Vec2::new(a.cos(), a.sin()) * 6.
                })
                .collect();
            renderer.draw_polyline_aa(&points, StrokeStyle::new(visual.text_color, 1.8));
        } else if let Some(icon) = &self.icon {
            renderer.draw_icon(icon, self.icon_bounds, visual.text_color);
        }
        if !self.label.is_empty() {
            let request = crate::FontRequest::default().with_weight(self.style.font_weight);
            let available_text_width =
                (self.bounds.width() - self.style.padding.x * 2.0 - self.icon_width()).max(0.0);
            let display_label = if self.bounds.width() > 0.0 && available_text_width > 0.0 {
                let full_w = estimate_text_size_with_options(
                    &self.label,
                    self.style.font_size,
                    &request,
                    crate::TextLayoutOptions::default(),
                )
                .x;
                if full_w > available_text_width + 0.5 {
                    super::widget::ellipsize_to_width(
                        &self.label,
                        "…",
                        available_text_width,
                        |s| {
                            estimate_text_size_with_options(
                                s,
                                self.style.font_size,
                                &request,
                                crate::TextLayoutOptions::default(),
                            )
                            .x
                        },
                    )
                } else {
                    self.label.clone()
                }
            } else {
                self.label.clone()
            };
            if !display_label.is_empty()
                && let Ok(measured) = self.label_cache.get_or_measure(
                    renderer,
                    &display_label,
                    self.style.font_size,
                    crate::font::TextLayoutOptions::default(),
                    &request,
                )
            {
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
                        self.text_origin.x,
                        (self.bounds.min.y + self.bounds.max.y - min_y - max_y) * 0.5,
                    )
                } else {
                    self.text_origin
                };
                let _ = renderer.draw_measured_text(&measured, origin, visual.text_color);
            }
        }
        renderer.pop_clip();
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
        self.theme = *theme;
        self.reduced_motion = theme.motion.reduced_motion;
        if self.theme_managed {
            self.refresh_kind_style(self.style.kind);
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
            focus_policy: if self.enabled {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            activation_focus_policy: self.activation_focus_policy,
            enabled: self.enabled,
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: (self.loading && !self.reduced_motion) || self.motion.is_active(),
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

impl crate::widgets::widget::BoundedSemanticsWidget for Button {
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
            actions: if self.interactive() {
                vec![crate::SemanticsActionKind::Activate]
            } else {
                vec![]
            },
            description: if self.loading {
                Some(budget.copy_text("加载中")?)
            } else {
                None
            },
            ..Default::default()
        })
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }
}

impl crate::widgets::widget::WidgetSurface for Button {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        if let Some(icon) = &self.icon {
            collector.request(icon, self.icon_bounds);
        }
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.set_layout_rect(rect, rect.size());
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

/// 按钮的语义外观；显式颜色声明可覆盖对应的主题基线。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    #[default]
    Secondary,
    Dashed,
    Text,
    Link,
}

/// 选择按钮预设的高度、字号和水平内边距。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonSize {
    Small,
    #[default]
    Medium,
    Large,
}
impl ButtonSize {
    pub(crate) fn apply(self, style: &mut ButtonStyle) {
        let (height, padding, font, radius) = match self {
            Self::Small => (24., 7., 14., 4.),
            Self::Medium => (32., 15., 14., 6.),
            Self::Large => (40., 15., 16., 8.),
        };
        style.min_size = Vec2::splat(height);
        style.padding = Vec2::new(padding, 0.);
        style.font_size = font;
        style.corner_radii = CornerRadii::same(radius);
    }
}
/// 选择按钮使用常规圆角、圆形或胶囊轮廓。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonShape {
    #[default]
    Default,
    Circle,
    Round,
}
/// 指定按钮图标相对标签的前置或后置位置。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonIconPlacement {
    #[default]
    Start,
    End,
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
            ButtonKind::Secondary | ButtonKind::Dashed => {}
            ButtonKind::Primary => {
                for state in [
                    &mut style.normal,
                    &mut style.hover,
                    &mut style.focus,
                    &mut style.pressed,
                ] {
                    state.background = theme.palette.accent;
                    state.text_color = {
                        let a = theme.palette.accent;
                        let lin = |c: u8| {
                            let s = c as f32 / 255.0;
                            if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
                        };
                        let lum = 0.2126 * lin(a.r()) + 0.7152 * lin(a.g()) + 0.0722 * lin(a.b());
                        if lum > 0.35 {
                            Color32::from_rgb(17, 24, 39)
                        } else {
                            theme.palette.on_accent
                        }
                    };
                    state.border_color = Some(theme.palette.accent);
                }
                style.hover.background = lerp_color(theme.palette.accent, Color32::white(), 0.12);
                style.focus.background = style.hover.background;
                style.pressed.background = lerp_color(theme.palette.accent, Color32::black(), 0.14);
            }
            ButtonKind::Text | ButtonKind::Link => {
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
                style.normal.text_color = theme.palette.text;
                if kind == ButtonKind::Link {
                    let accent_ink = theme.accent_ink();
                    for state in [
                        &mut style.normal,
                        &mut style.hover,
                        &mut style.focus,
                        &mut style.pressed,
                    ] {
                        state.background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
                        state.text_color = accent_ink;
                    }
                    style.hover.text_color =
                        lerp_color(accent_ink, Color32::white(), 0.15);
                    style.pressed.text_color =
                        lerp_color(accent_ink, Color32::black(), 0.15);
                }
            }
        }
        style
    }

    /// 从主题解析按钮的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let accent_ink = theme.accent_ink();

        Self {
            normal: ButtonVisual::new(palette.surface, palette.text, Some(palette.border)),
            hover: ButtonVisual::new(
                if theme.mode == crate::ThemeMode::Dark {
                    palette.elevated
                } else {
                    palette.surface
                },
                accent_ink,
                Some(accent_ink),
            ),
            focus: ButtonVisual::new(palette.surface, accent_ink, Some(accent_ink)),
            pressed: ButtonVisual::new(palette.field, accent_ink, Some(accent_ink)),
            disabled: ButtonVisual::new(palette.surface, palette.muted, Some(palette.border)),
            border_width: 1.0,
            padding: Vec2::new(15.0, 4.0),
            font_size: 14.0,
            font_weight: crate::FontWeight::REGULAR,
            kind: ButtonKind::Secondary,
            min_size: Vec2::new(32.0, 32.0),
            corner_radii: CornerRadii::same(6.),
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
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: ButtonStyle, size: ButtonSize) {
        self.theme_managed = false;
        self.declarative_managed = true;
        // Adapter 已解析预设及作者／运行时覆盖；这里只保存元数据，
        // 不向当前样式临时重新应用预设。
        self.size = size;
        self.apply_resolved_style(style);
    }
}

impl ButtonStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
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
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::{WidgetExt, WidgetSurface};
    use math::Vec2;

    #[test]
    fn compact_icon_keeps_its_full_button_slot_across_themes() {
        let mut button = Button::new("").with_icon_ref(IconRef::from_static("cell/actions/reset"));
        let slot = Rect::from_min_max(Vec2::ZERO, Vec2::new(28., 24.));
        button.set_icon_size(13.);
        for theme in [Theme::dark(), Theme::light()] {
            button.apply_theme(&theme);
            button.arrange_in_slot(slot);
            assert_eq!(button.bounds(), slot);
            assert_eq!(button.icon_bounds.size(), Vec2::splat(13.));
            assert_eq!(button.icon_bounds.min, Vec2::new(7.5, 5.5));
        }
    }

    #[test]
    fn leading_icon_reserves_space_and_collects_only_when_present() {
        let mut plain = Button::new("A sufficiently long label");
        let mut button = plain
            .clone()
            .with_icon_ref(IconRef::from_static("cell/actions/save"));
        assert_eq!(button.preferred_size().x, plain.preferred_size().x + 24.);
        let slot = Rect::from_min_max(Vec2::ZERO, Vec2::new(400., 40.));
        button.arrange_in_slot(slot);
        plain.arrange_in_slot(slot);
        assert_eq!(button.text_origin.x, plain.text_origin.x + 12.);
        assert_eq!(button.icon_bounds.max.x + 8., button.text_origin.x);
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
        assert_eq!(button.bounds().size(), Vec2::splat(1.));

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
        // 期望尺寸不得小于 min_size。
        let pref = btn.preferred_size();
        assert!(pref.x >= btn.style.min_size.x && pref.y >= btn.style.min_size.y);

        // 布局应设置 bounds，并将 text_origin 放在其内部。
        btn.layout(Vec2::new(10.0, 20.0), Vec2::new(200.0, 40.0));
        let b = btn.bounds();
        assert!(b.min.x >= 10.0 && b.min.y >= 20.0);

        // 模拟内部按下产生 Pressed，释放后产生 Clicked。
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

        // 禁用时不应产生交互事件。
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
    use crate::widgets::widget::BoundedSemanticsWidget;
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
