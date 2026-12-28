//! 附着在触发区域附近的命令下拉菜单。
//!
//! `Dropdown` 与 `Select` 的语义不同：前者承载一组命令，后者用于选择一个值。
//! 弹出内容直接复用 [`super::Menu`]，因此支持多级菜单、分组、分隔线、禁用项和危险项。

use crate::geometry::rect_contains;
use crate::widgets::widget::WidgetSurface;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue, UiOpenSource,
    menu::{Menu, MenuEntry, MenuError, MenuEvent},
    widget::{EventState, SemanticsRole, Widget, WidgetId, WidgetSemantics, WidgetUpdate},
};
use crate::{
    frame::Shadow,
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 下拉菜单的打开方式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DropdownTrigger {
    #[default]
    Click,
    Hover,
    /// 仅通过 [`Dropdown::set_open`] 控制，不响应触发区域的指针操作。
    Manual,
}

/// 弹出菜单相对触发区域的位置。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DropdownPlacement {
    Top,
    TopLeft,
    TopRight,
    Bottom,
    #[default]
    BottomLeft,
    BottomRight,
    Left,
    LeftTop,
    LeftBottom,
    Right,
    RightTop,
    RightBottom,
}

impl DropdownPlacement {
    fn is_top(self) -> bool {
        matches!(self, Self::Top | Self::TopLeft | Self::TopRight)
    }

    fn is_bottom(self) -> bool {
        matches!(self, Self::Bottom | Self::BottomLeft | Self::BottomRight)
    }

    fn is_right(self) -> bool {
        matches!(self, Self::Right | Self::RightTop | Self::RightBottom)
    }
}

/// 引起打开状态变化的来源。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropdownOpenSource {
    Trigger,
    Menu,
    Outside,
    Programmatic,
}

/// 一帧内产生的下拉菜单事件。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DropdownEvent {
    pub open_changed: Option<(bool, DropdownOpenSource)>,
    pub menu: MenuEvent,
}

impl DropdownEvent {
    /// 返回本次是否没有打开状态变化或命令点击事件。
    pub fn is_empty(&self) -> bool {
        self.open_changed.is_none() && self.menu.is_empty()
    }
}

/// 命令下拉菜单控件。
#[derive(Clone, Debug)]
pub struct Dropdown {
    id: WidgetId,
    label: String,
    label_cache: super::visual::CachedMeasuredText,
    menu: Menu,
    style: DropdownStyle,
    trigger: DropdownTrigger,
    placement: DropdownPlacement,
    trigger_bounds: Rect,
    popup_bounds: Rect,
    available_bounds: Rect,
    open: bool,
    disabled: bool,
    hovered: bool,
    trigger_pressed: bool,
    close_on_select: bool,
    auto_adjust_overflow: bool,
    arrow: bool,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Dropdown {
    /// 按默认主题创建命令下拉菜单，初始使用点击触发并关闭。
    pub fn new(label: impl Into<String>) -> Self {
        Self::themed(
            label.into(),
            DropdownStyle::from_theme(&Theme::default()),
            true,
        )
    }

    /// 以显式触发器与弹层样式创建菜单，不自动跟随主题。
    pub fn with_style(label: impl Into<String>, style: DropdownStyle) -> Self {
        Self::themed(label.into(), style, false)
    }

    fn themed(label: String, style: DropdownStyle, theme_managed: bool) -> Self {
        let mut menu = Menu::new();
        menu.set_selectable(false);
        menu.apply_popup_chrome(&Theme::default());
        Self {
            id: Uuid::new_v4(),
            label,
            label_cache: super::visual::CachedMeasuredText::default(),
            menu,
            style,
            trigger: DropdownTrigger::Click,
            placement: DropdownPlacement::BottomLeft,
            trigger_bounds: zero_rect(),
            popup_bounds: zero_rect(),
            // 独立使用控件时默认不限制右侧和下侧；挂入 UiScene 后会由场景注入
            // 真实窗口边界，用于自动防溢出。
            available_bounds: Rect::from_min_max(
                Vec2::ZERO,
                Vec2::new(f32::INFINITY, f32::INFINITY),
            ),
            open: false,
            disabled: false,
            hovered: false,
            trigger_pressed: false,
            close_on_select: true,
            auto_adjust_overflow: true,
            arrow: false,
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 返回当前触发器标签。
    pub fn label(&self) -> &str {
        &self.label
    }

    /// 静默更新触发器标签，变化时请求布局与绘制。
    pub fn set_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        if self.label != label {
            self.label = label;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回承载命令树的内部 Menu。
    pub fn menu(&self) -> &Menu {
        &self.menu
    }

    /// 返回叶子命令 key 对应的显示标签。
    ///
    /// `Dropdown` 作为命令入口，不自动改变触发器标签。
    /// 需要展示选择器式示例的应用，可在处理 `UiActionKind::Activated` 时查询此标签。
    pub fn item_label(&self, key: &str) -> Option<&str> {
        self.menu.item_label(key)
    }

    /// 可变访问内部菜单，并预先请求宿主布局与绘制。
    pub fn menu_mut(&mut self) -> &mut Menu {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.menu
    }

    /// 沿 Menu 的唯一 key 校验入口追加命令节点，成功后请求布局。
    pub fn push(&mut self, entry: MenuEntry) -> Result<(), MenuError> {
        self.menu.push(entry)?;
        self.dirty = true;
        self.layout_dirty = true;
        Ok(())
    }

    pub fn trigger(&self) -> DropdownTrigger {
        self.trigger
    }

    /// 静默改变打开方式，变化时请求布局与绘制。
    pub fn set_trigger(&mut self, trigger: DropdownTrigger) {
        if self.trigger != trigger {
            self.trigger = trigger;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn placement(&self) -> DropdownPlacement {
        self.placement
    }

    /// 改变首选弹层方位并重新定位，变化时请求布局。
    pub fn set_placement(&mut self, placement: DropdownPlacement) {
        if self.placement != placement {
            self.placement = placement;
            self.update_popup_layout();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前目标打开状态。
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 程序化改变打开状态，返回标记 Programmatic 的事件，不直接输出用户 Action。
    pub fn set_open(&mut self, open: bool) -> DropdownEvent {
        if !self.set_open_internal(open) {
            return DropdownEvent::default();
        }
        DropdownEvent {
            open_changed: Some((open, DropdownOpenSource::Programmatic)),
            ..Default::default()
        }
    }

    /// 返回当前禁用标记。
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// 切换禁用状态；禁用时关闭弹层，并请求布局与绘制。
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            if disabled {
                self.set_open_internal(false);
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 设置用户选择命令后是否自动关闭弹层。
    pub fn set_close_on_select(&mut self, close: bool) {
        self.close_on_select = close;
    }

    /// 设置是否按可用视口自动防溢出，变化时重新定位弹层。
    pub fn set_auto_adjust_overflow(&mut self, adjust: bool) {
        if self.auto_adjust_overflow != adjust {
            self.auto_adjust_overflow = adjust;
            self.update_popup_layout();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 设置是否显示弹层箭头，变化时重新计算弹层几何。
    pub fn set_arrow(&mut self, arrow: bool) {
        if self.arrow != arrow {
            self.arrow = arrow;
            self.update_popup_layout();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 仅在打开时返回当前弹层矩形。
    pub fn popup_bounds(&self) -> Option<Rect> {
        self.open.then_some(self.popup_bounds)
    }

    /// 设置弹出层可使用的窗口区域。
    ///
    /// 普通布局控件只知道触发按钮自身获得的局部尺寸，无法据此判断浮层是否越过
    /// 窗口。`UiScene` 会在根布局完成后调用此方法注入真实视口。
    pub fn set_available_bounds(&mut self, bounds: Rect) {
        if self.available_bounds != bounds {
            self.available_bounds = bounds;
            self.update_popup_layout();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &DropdownStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut DropdownStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 更新触发器与菜单交互；悬停、按压只绘制，开关及弹层几何变化保留布局失效。
    pub fn update_interaction(&mut self, interaction: EventState) -> DropdownEvent {
        let mut event = DropdownEvent::default();
        if self.disabled {
            return event;
        }

        let was_open = self.open;
        let pointer = interaction.pointer;
        let in_trigger = pointer
            .map(|pointer| rect_contains(self.trigger_bounds, pointer.position))
            .unwrap_or(false);
        let in_popup = pointer
            .map(|pointer| self.open && rect_contains(self.popup_bounds, pointer.position))
            .unwrap_or(false);
        // Hover 浮层和触发器之间通常保留阴影/箭头间距。把两者之间的矩形视为
        // 安全通道，避免指针跨越几像素空隙时菜单立即消失。
        let in_hover_bridge = pointer
            .map(|pointer| {
                self.open
                    && rect_contains(
                        Rect::from_min_max(
                            Vec2::new(
                                self.trigger_bounds.min.x.min(self.popup_bounds.min.x),
                                self.trigger_bounds.min.y.min(self.popup_bounds.min.y),
                            ),
                            Vec2::new(
                                self.trigger_bounds.max.x.max(self.popup_bounds.max.x),
                                self.trigger_bounds.max.y.max(self.popup_bounds.max.y),
                            ),
                        ),
                        pointer.position,
                    )
            })
            .unwrap_or(false);

        if self.hovered != in_trigger {
            self.hovered = in_trigger;
            self.dirty = true;
        }

        match self.trigger {
            DropdownTrigger::Click => {
                if let Some(pointer) = pointer {
                    if pointer.pressed && in_trigger && !self.trigger_pressed {
                        self.trigger_pressed = true;
                        self.dirty = true;
                    }
                    if pointer.released {
                        if self.trigger_pressed && in_trigger {
                            let open = !self.open;
                            self.set_open_internal(open);
                            event.open_changed = Some((open, DropdownOpenSource::Trigger));
                        }
                        self.trigger_pressed = false;
                        self.dirty = true;
                    }
                    if self.open && pointer.pressed && !in_trigger && !in_popup {
                        self.set_open_internal(false);
                        event.open_changed = Some((false, DropdownOpenSource::Outside));
                    }
                } else {
                    self.trigger_pressed = false;
                }
            }
            DropdownTrigger::Hover => {
                let should_open = in_trigger || in_popup || in_hover_bridge;
                if self.open != should_open {
                    self.set_open_internal(should_open);
                    event.open_changed = Some((should_open, DropdownOpenSource::Trigger));
                }
            }
            DropdownTrigger::Manual => {}
        }

        if interaction.activate
            && interaction.focus
            && !self.open
            && self.trigger != DropdownTrigger::Manual
        {
            self.set_open_internal(true);
            event.open_changed = Some((true, DropdownOpenSource::Trigger));
        }

        // 打开触发器的同一次 release 不应立刻落到菜单项上。
        if was_open && self.open {
            let menu_event = self.menu.update_interaction(EventState {
                pointer,
                focus: interaction.focus,
                focus_visible: interaction.focus_visible,
                activate: interaction.activate,
                text_edit: None,
            });
            if !menu_event.is_empty() {
                let clicked = menu_event.clicked.is_some();
                let menu_layout_changed = menu_event.open_changed.is_some();
                event.menu = menu_event;
                if clicked && self.close_on_select {
                    self.set_open_internal(false);
                    event.open_changed = Some((false, DropdownOpenSource::Menu));
                } else if menu_layout_changed {
                    self.update_popup_layout();
                }
            }
        }
        event
    }

    /// 改变弹层可见性并刷新几何；布局失效同时更新浮层与焦点服务所见状态。
    fn set_open_internal(&mut self, open: bool) -> bool {
        if self.open == open || (open && self.disabled) {
            return false;
        }
        self.open = open;
        if !open {
            self.trigger_pressed = false;
        }
        self.update_popup_layout();
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    fn update_popup_layout(&mut self) {
        if !self.open || self.available_bounds.width() <= 0.0 {
            return;
        }
        let preferred = self.menu.preferred_size();
        let popup_size = Vec2::new(
            preferred
                .x
                .max(self.style.popup_min_width)
                .max(self.trigger_bounds.width()),
            preferred.y.max(self.style.popup_min_height),
        );
        let gap = self.style.popup_offset
            + if self.arrow {
                self.style.arrow_size
            } else {
                0.0
            };
        let mut origin = placement_origin(self.trigger_bounds, popup_size, self.placement, gap);
        if self.auto_adjust_overflow {
            origin.x = origin.x.clamp(
                self.available_bounds.min.x,
                (self.available_bounds.max.x - popup_size.x).max(self.available_bounds.min.x),
            );
            origin.y = origin.y.clamp(
                self.available_bounds.min.y,
                (self.available_bounds.max.y - popup_size.y).max(self.available_bounds.min.y),
            );
        }
        self.menu
            .arrange(Rect::from_min_max(origin, origin + popup_size));
        self.popup_bounds = self.menu.bounds();
    }

    /// 在普通控件树完成后绘制弹出层，避免被后续兄弟节点和滚动容器覆盖。
    pub(crate) fn render_popup(&self, renderer: &mut Renderer) {
        if !self.open {
            return;
        }
        renderer.draw_rounded_rect_with_shadow(
            self.popup_bounds,
            self.menu.style().corner_radii,
            Some(self.menu.style().background),
            self.menu
                .style()
                .border_color
                .map(|color| StrokeStyle::new(color, self.menu.style().border_width)),
            self.style.popup_shadow,
        );
        if self.arrow {
            draw_popup_arrow(
                renderer,
                self.trigger_bounds,
                self.popup_bounds,
                self.placement,
                self.menu.style().background,
                self.style.arrow_size,
            );
        }
        // Menu 自身会再次绘制背景和边框；这里先绘制不透明底板，是为了保证浮层
        // 在任何主题和后续扩展的自定义 Menu 渲染下都不会透出后方内容。
        renderer.render_widget(&self.menu);
    }
}

impl Widget for Dropdown {
    fn invalidation(&self) -> crate::WidgetInvalidation {
        let own = if self.layout_dirty {
            crate::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::WidgetInvalidation::Paint
        } else {
            crate::WidgetInvalidation::Clean
        };
        if self.open {
            own.max(self.menu.invalidation())
        } else {
            own
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(
        &mut self,
        ctx: &mut super::widget::EventContext<'_>,
        event: &super::widget::UiEvent,
    ) {
        if let super::widget::UiEventKind::Frame { delta_seconds } = event.kind {
            if self.open && self.menu.advance_motion(delta_seconds, ctx.motion_theme()) {
                self.dirty = true;
                ctx.request_paint();
            }
            return;
        }
        if ctx.phase() == super::widget::UiEventPhase::Target
            && let Some(interaction) =
                EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state_impl(interaction, 0., ctx.motion_theme());
            ctx.apply_widget_update(update);
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.effective_trigger_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let pref = self.effective_trigger_size();
        let size = Vec2::new(pref.x.min(max_size.x), pref.y.min(max_size.y));
        let bounds = Rect::from_min_max(origin, origin + size);
        if self.trigger_bounds != bounds {
            self.trigger_bounds = bounds;
            self.update_popup_layout();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        // 弹出菜单是独立的场景浮层；若将其计入控件 bounds，普通流容器
        // 会把菜单当作内容并挤动后续兄弟节点。弹层绘制和指针阻断
        // 由 OverlayManager 通过 `overlay_descriptor` 统一管理。
        self.trigger_bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let background = if self.disabled {
            self.style.disabled_background
        } else if self.open {
            self.style.open_background
        } else if self.hovered {
            self.style.hover_background
        } else {
            self.style.background
        };
        let text_color = if self.disabled {
            self.style.disabled_text_color
        } else {
            self.style.text_color
        };
        super::visual::draw_rounded_frame_inset_stroke(
            renderer,
            self.trigger_bounds,
            self.style.corner_radii,
            Some(background),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
            None,
        );
        if !self.label.is_empty()
            && let Ok(measured) = self.label_cache.get_or_measure(
                renderer,
                &self.label,
                self.style.font_size,
                crate::font::TextLayoutOptions::default(),
                &crate::FontRequest::default(),
            )
        {
            let origin = Vec2::new(
                self.trigger_bounds.min.x + self.style.padding.x,
                self.trigger_bounds.min.y
                    + (self.trigger_bounds.height() - measured.bounds.height()).max(0.0) * 0.5,
            );
            let _ = renderer.draw_measured_text(&measured, origin, text_color);
        }
        draw_trigger_chevron(renderer, self.trigger_bounds, text_color, &self.style);
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.menu.mark_clean();
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(DropdownStyle::from_theme(theme));
        }
        self.menu.apply_theme(theme);
        self.menu.apply_popup_chrome(theme);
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
            focus_policy: if !self.disabled {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            enabled: !self.disabled,
            needs_frame: self.open && self.menu.widget_policy().needs_frame,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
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

impl Dropdown {
    fn effective_trigger_size(&self) -> Vec2 {
        let label_width = if self.label.is_empty() {
            0.0
        } else {
            crate::widgets::widget::estimate_text_size(&self.label, self.style.font_size).x
        };
        let content_width =
            label_width + self.style.padding.x * 2.0 + self.style.chevron_size + 14.0;
        Vec2::new(self.style.size.x.max(content_width), self.style.size.y)
    }
}

impl crate::widgets::widget::WidgetSurface for Dropdown {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let pref = self.effective_trigger_size();
        Vec2::new(
            if input.constraints.max.x.is_finite() {
                pref.x.min(input.constraints.max.x.max(0.0))
            } else {
                pref.x
            },
            if input.constraints.max.y.is_finite() {
                pref.y.min(input.constraints.max.y.max(0.0))
            } else {
                pref.y
            },
        )
    }

    fn arrange(&mut self, rect: Rect) {
        let trigger_rect = Rect::from_min_max(
            rect.min,
            Vec2::new(
                rect.max.x,
                rect.min.y + self.style.size.y.min(rect.height().max(0.0)),
            ),
        );
        if self.trigger_bounds != trigger_rect {
            self.trigger_bounds = trigger_rect;
            self.update_popup_layout();
            self.dirty = true;
        }
        self.layout_dirty = false;
    }

    fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        if self.open {
            self.menu.collect_icon_requests(collector);
        }
    }
}

impl crate::widgets::widget::OverlayWidget for Dropdown {
    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.popup_bounds().map(|bounds| {
            super::overlay::OverlayDescriptor::popup(super::overlay::OverlayKind::Dropdown, bounds)
        })
    }

    fn dismiss_overlay(
        &mut self,
        reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if !self.set_open_internal(false) {
            return None;
        }
        let source = match reason {
            super::overlay::OverlayDismissReason::OutsidePointer => UiOpenSource::Outside,
            super::overlay::OverlayDismissReason::Escape => UiOpenSource::Escape,
            _ => UiOpenSource::Programmatic,
        };
        Some(
            WidgetUpdate::default().with_action(
                UiAction::new(self.id, UiActionKind::Closed)
                    .with_value(UiActionValue::OpenSource(source)),
            ),
        )
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        self.set_available_bounds(viewport);
    }

    fn overlay_escapes_parent_clip(&self) -> bool {
        // 即使触发器位于紧凑 Inspector 标题或滚动属性行内，
        // Dropdown 菜单仍作为独立弹层。
        true
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        self.render_popup(renderer);
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Dropdown {
    fn semantics(&self) -> WidgetSemantics {
        let mut actions = Vec::new();
        if !self.disabled {
            actions.push(crate::SemanticsActionKind::Activate);
            actions.push(if self.open {
                crate::SemanticsActionKind::Collapse
            } else {
                crate::SemanticsActionKind::Expand
            });
            if self.open {
                actions.push(crate::SemanticsActionKind::Dismiss);
            }
        }
        WidgetSemantics {
            role: SemanticsRole::Button,
            label: Some(self.label.clone()),
            expanded: Some(self.open),
            actions,
            ..WidgetSemantics::default()
        }
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target != self.id || self.disabled {
            return None;
        }
        let next_open = match action {
            crate::SemanticsAction::Activate => !self.open,
            crate::SemanticsAction::Expand => true,
            crate::SemanticsAction::Collapse | crate::SemanticsAction::Dismiss => false,
            _ => return None,
        };
        let mut update = WidgetUpdate::default();
        if self.set_open_internal(next_open) {
            update.actions.push(UiAction::new(
                self.id,
                if next_open {
                    UiActionKind::Opened
                } else {
                    UiActionKind::Closed
                },
            ));
        }
        Some(update)
    }
}

impl Dropdown {
    fn apply_event_state_impl(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = Dropdown::update_interaction(self, interaction);
        if self.open && self.menu.advance_motion(delta_seconds, motion_theme) {
            self.dirty = true;
        }
        let mut output = WidgetUpdate::default();
        if let Some((open, source)) = event.open_changed {
            output.actions.push(
                UiAction::new(
                    self.id,
                    if open {
                        UiActionKind::Opened
                    } else {
                        UiActionKind::Closed
                    },
                )
                .with_value(UiActionValue::OpenSource(match source {
                    DropdownOpenSource::Trigger => UiOpenSource::Trigger,
                    DropdownOpenSource::Menu => UiOpenSource::Content,
                    DropdownOpenSource::Outside => UiOpenSource::Outside,
                    DropdownOpenSource::Programmatic => UiOpenSource::Programmatic,
                })),
            );
        }
        if let Some(key) = event.menu.clicked {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::Activated)
                    .with_value(UiActionValue::Text(key)),
            );
        }
        if event.menu.selection_changed
            && let Some(key) = event.menu.selected
        {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::SelectionChanged)
                    .with_value(UiActionValue::Text(key)),
            );
        }
        if let Some((key, open)) = event.menu.open_changed {
            output.actions.push(
                UiAction::new(
                    self.id,
                    if open {
                        UiActionKind::Expanded
                    } else {
                        UiActionKind::Collapsed
                    },
                )
                .with_value(UiActionValue::Text(key)),
            );
        }
        output
    }
}

/// Dropdown 触发区域与浮层的样式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropdownStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub font_size: f32,
    pub text_color: Color32,
    pub disabled_text_color: Color32,
    pub background: Color32,
    pub hover_background: Color32,
    pub open_background: Color32,
    pub disabled_background: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub popup_min_width: f32,
    pub popup_min_height: f32,
    pub popup_offset: f32,
    pub popup_shadow: Option<Shadow>,
    pub arrow_size: f32,
    pub chevron_size: f32,
}

impl DropdownStyle {
    /// 从主题解析下拉触发器与命令弹层的默认视觉参数。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            size: Vec2::new(120.0, metrics.control_height),
            padding: Vec2::new(12.0, 0.0),
            font_size: theme.typography.text.font_size,
            text_color: palette.text,
            disabled_text_color: palette.muted,
            background: palette.field,
            hover_background: palette.elevated,
            open_background: palette.surface,
            disabled_background: palette.surface,
            border_color: Some(palette.border),
            border_width: 1.0,
            corner_radii: CornerRadii::same(metrics.corner_radius),
            popup_min_width: 160.0,
            popup_min_height: 40.0,
            popup_offset: 6.0,
            popup_shadow: Some(theme.shadow(crate::ShadowLevel::Popup)),
            arrow_size: 8.0,
            chevron_size: 6.0,
        }
    }
}

impl Default for DropdownStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

pub(crate) fn placement_origin(
    trigger: Rect,
    popup: Vec2,
    placement: DropdownPlacement,
    gap: f32,
) -> Vec2 {
    let center_x = (trigger.min.x + trigger.max.x - popup.x) * 0.5;
    let center_y = (trigger.min.y + trigger.max.y - popup.y) * 0.5;
    match placement {
        DropdownPlacement::Top => Vec2::new(center_x, trigger.min.y - gap - popup.y),
        DropdownPlacement::TopLeft => Vec2::new(trigger.min.x, trigger.min.y - gap - popup.y),
        DropdownPlacement::TopRight => {
            Vec2::new(trigger.max.x - popup.x, trigger.min.y - gap - popup.y)
        }
        DropdownPlacement::Bottom => Vec2::new(center_x, trigger.max.y + gap),
        DropdownPlacement::BottomLeft => Vec2::new(trigger.min.x, trigger.max.y + gap),
        DropdownPlacement::BottomRight => Vec2::new(trigger.max.x - popup.x, trigger.max.y + gap),
        DropdownPlacement::Left => Vec2::new(trigger.min.x - gap - popup.x, center_y),
        DropdownPlacement::LeftTop => Vec2::new(trigger.min.x - gap - popup.x, trigger.min.y),
        DropdownPlacement::LeftBottom => {
            Vec2::new(trigger.min.x - gap - popup.x, trigger.max.y - popup.y)
        }
        DropdownPlacement::Right => Vec2::new(trigger.max.x + gap, center_y),
        DropdownPlacement::RightTop => Vec2::new(trigger.max.x + gap, trigger.min.y),
        DropdownPlacement::RightBottom => Vec2::new(trigger.max.x + gap, trigger.max.y - popup.y),
    }
}

fn draw_trigger_chevron(
    renderer: &mut Renderer,
    bounds: Rect,
    color: Color32,
    style: &DropdownStyle,
) {
    let center = Vec2::new(
        bounds.max.x - style.padding.x,
        (bounds.min.y + bounds.max.y) * 0.5,
    );
    let half = style.chevron_size * 0.5;
    renderer.draw_polyline(
        &[
            Vec2::new(center.x - half, center.y - half * 0.4),
            Vec2::new(center.x, center.y + half * 0.5),
            Vec2::new(center.x + half, center.y - half * 0.4),
        ],
        StrokeStyle::new(color, 1.5),
        false,
    );
}

pub(crate) fn draw_popup_arrow(
    renderer: &mut Renderer,
    trigger: Rect,
    popup: Rect,
    placement: DropdownPlacement,
    color: Color32,
    size: f32,
) {
    let size = size
        .max(0.0)
        .min(popup.width().max(0.0) * 0.5)
        .min(popup.height().max(0.0) * 0.5);
    if !size.is_finite() || size <= 0.0 {
        return;
    }
    let trigger_center = Vec2::new(
        (trigger.min.x + trigger.max.x) * 0.5,
        (trigger.min.y + trigger.max.y) * 0.5,
    );
    let points = if placement.is_bottom() {
        let x = trigger_center
            .x
            .clamp(popup.min.x + size, popup.max.x - size);
        [
            Vec2::new(x - size, popup.min.y),
            Vec2::new(x, popup.min.y - size),
            Vec2::new(x + size, popup.min.y),
        ]
    } else if placement.is_top() {
        let x = trigger_center
            .x
            .clamp(popup.min.x + size, popup.max.x - size);
        [
            Vec2::new(x - size, popup.max.y),
            Vec2::new(x, popup.max.y + size),
            Vec2::new(x + size, popup.max.y),
        ]
    } else if placement.is_right() {
        let y = trigger_center
            .y
            .clamp(popup.min.y + size, popup.max.y - size);
        [
            Vec2::new(popup.min.x, y - size),
            Vec2::new(popup.min.x - size, y),
            Vec2::new(popup.min.x, y + size),
        ]
    } else {
        let y = trigger_center
            .y
            .clamp(popup.min.y + size, popup.max.y - size);
        [
            Vec2::new(popup.max.x, y - size),
            Vec2::new(popup.max.x + size, y),
            Vec2::new(popup.max.x, y + size),
        ]
    };
    renderer.draw_polygon(&points, Some(color), None);
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

impl Dropdown {
    fn apply_resolved_style(&mut self, style: DropdownStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: DropdownStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl DropdownStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.size == other.size
            && self.padding == other.padding
            && self.font_size == other.font_size
            && self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.popup_min_width == other.popup_min_width
            && self.popup_min_height == other.popup_min_height
            && self.popup_offset == other.popup_offset
            && self.arrow_size == other.arrow_size
            && self.chevron_size == other.chevron_size
    }
}

impl Dropdown {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::WidgetExt;
    use crate::widgets::{NavigationSubMenu, PointerState};

    fn click(dropdown: &mut Dropdown, position: Vec2) -> DropdownEvent {
        dropdown.update_interaction(EventState {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        dropdown.update_interaction(EventState {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            focus: true,
            focus_visible: true,
            ..Default::default()
        })
    }

    fn sample_dropdown() -> Dropdown {
        let mut dropdown = Dropdown::new("更多");
        dropdown.push(MenuEntry::item("copy", "复制")).unwrap();
        dropdown.push(MenuEntry::item("delete", "删除")).unwrap();
        dropdown.layout(Vec2::new(40.0, 40.0), Vec2::new(400.0, 300.0));
        dropdown
    }

    #[test]
    fn click_opens_then_menu_item_closes_dropdown() {
        let mut dropdown = sample_dropdown();
        let opened = click(&mut dropdown, Vec2::new(50.0, 50.0));
        assert_eq!(
            opened.open_changed,
            Some((true, DropdownOpenSource::Trigger))
        );
        let popup = dropdown.popup_bounds().unwrap();
        let selected = click(
            &mut dropdown,
            Vec2::new(popup.min.x + 20.0, popup.min.y + 20.0),
        );
        assert_eq!(selected.menu.clicked.as_deref(), Some("copy"));
        assert_eq!(
            selected.open_changed,
            Some((false, DropdownOpenSource::Menu))
        );
        assert!(!dropdown.is_open());
    }

    #[test]
    fn default_popup_opens_below_the_trigger() {
        let mut dropdown = sample_dropdown();
        assert_eq!(dropdown.placement(), DropdownPlacement::BottomLeft);
        let trigger = dropdown.bounds();

        dropdown.set_open(true);

        let popup = dropdown.popup_bounds().unwrap();
        assert!(popup.min.y > trigger.max.y);
        assert_eq!(popup.min.x, trigger.min.x);
    }

    #[test]
    fn hover_popup_stays_open_while_pointer_crosses_the_gap() {
        let mut dropdown = sample_dropdown();
        dropdown.set_trigger(DropdownTrigger::Hover);
        dropdown.set_placement(DropdownPlacement::RightTop);
        dropdown.set_arrow(true);

        dropdown.update_interaction(EventState {
            pointer: Some(PointerState {
                position: Vec2::new(50.0, 50.0),
                ..Default::default()
            }),
            ..Default::default()
        });
        let trigger = dropdown.trigger_bounds;
        let popup = dropdown.popup_bounds().unwrap();
        assert!(popup.min.x > trigger.max.x);

        let gap = Vec2::new((trigger.max.x + popup.min.x) * 0.5, trigger.min.y + 10.0);
        let event = dropdown.update_interaction(EventState {
            pointer: Some(PointerState {
                position: gap,
                ..Default::default()
            }),
            ..Default::default()
        });

        assert!(event.open_changed.is_none());
        assert!(dropdown.is_open());
    }

    #[test]
    fn all_placements_stay_inside_available_bounds_when_adjusting() {
        let placements = [
            DropdownPlacement::Top,
            DropdownPlacement::TopLeft,
            DropdownPlacement::TopRight,
            DropdownPlacement::Bottom,
            DropdownPlacement::BottomLeft,
            DropdownPlacement::BottomRight,
            DropdownPlacement::Left,
            DropdownPlacement::LeftTop,
            DropdownPlacement::LeftBottom,
            DropdownPlacement::Right,
            DropdownPlacement::RightTop,
            DropdownPlacement::RightBottom,
        ];
        for placement in placements {
            let mut dropdown = sample_dropdown();
            dropdown.set_placement(placement);
            dropdown.set_open(true);
            let popup = dropdown.popup_bounds().unwrap();
            assert!(popup.min.x >= 0.0 && popup.min.y >= 0.0);
            assert!(popup.max.x <= 440.0 && popup.max.y <= 340.0);
        }
    }

    #[test]
    fn opening_nested_menu_recomputes_popup_height() {
        let mut dropdown = Dropdown::new("更多");
        dropdown
            .push(MenuEntry::SubMenu(
                NavigationSubMenu::new("export", "导出")
                    .with_children([MenuEntry::item("pdf", "PDF")]),
            ))
            .unwrap();
        dropdown.layout(Vec2::new(20.0, 20.0), Vec2::new(500.0, 400.0));
        click(&mut dropdown, Vec2::new(30.0, 30.0));
        let before = dropdown.popup_bounds().unwrap();

        let event = click(
            &mut dropdown,
            Vec2::new(before.min.x + 20.0, before.min.y + 20.0),
        );
        let after = dropdown.popup_bounds().unwrap();

        assert_eq!(event.menu.open_changed, Some(("export".into(), true)));
        assert!(after.height() > before.height());
    }

    #[test]
    fn managed_dropdown_follows_runtime_theme_and_disabled_state_contract() {
        let mut dropdown = Dropdown::new("Theme");
        dropdown.apply_theme(&Theme::light());
        assert_eq!(dropdown.style().background, Theme::light().palette.field);
        dropdown.set_disabled(true);
        assert!(!dropdown.is_focusable());
        assert!(!WidgetExt::is_enabled(&dropdown));
    }
}
