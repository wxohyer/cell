//! 包裹单个触发控件的纯文字提示；子控件保留输入与焦点，提示只进入统一浮层栈。
use super::{
    EventContext, LayoutConstraints, OverlayDescriptor, OverlayDismissPolicy, OverlayDismissReason,
    OverlayKind, OverlayPointerPolicy, PointerButton, PointerEventKind, SemanticsRole, UiAction,
    UiActionKind, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, Widget, WidgetId,
    WidgetInvalidation, WidgetRef, WidgetSemantics, WidgetUpdate,
};
use crate::{Renderer, SemanticsBudget, SemanticsSnapshotError, StrokeStyle, Theme};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

pub use super::dropdown::DropdownPlacement as TooltipPlacement;

/// 组合提示触发源；默认同时支持悬停和键盘焦点，手动模式全部为 false。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooltipTrigger {
    pub hover: bool,
    pub focus: bool,
    pub click: bool,
}
impl Default for TooltipTrigger {
    fn default() -> Self {
        Self {
            hover: true,
            focus: true,
            click: false,
        }
    }
}
impl TooltipTrigger {
    pub const MANUAL: Self = Self {
        hover: false,
        focus: false,
        click: false,
    };
}

/// 提示视觉快照；不持有显示或触发状态，完整显式样式不被主题切换覆盖。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TooltipStyle {
    pub background: Color32,
    pub text_color: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub shadow: Option<crate::frame::Shadow>,
    pub font_size: f32,
    pub padding: Vec2,
    pub max_width: f32,
    pub corner_radius: f32,
    pub gap: f32,
    pub arrow_size: f32,
}
impl TooltipStyle {
    /// 跟随当前明暗主题生成浮层表面、正文、边框与阴影样式。
    pub fn from_theme(theme: &Theme) -> Self {
        let shadow = theme.shadow(crate::ShadowLevel::Tooltip);
        Self {
            background: theme.palette.surface,
            text_color: theme.palette.text,
            border_color: Some(theme.palette.border),
            border_width: 1.0,
            shadow: Some(shadow),
            font_size: 14.0,
            padding: Vec2::new(10.0, 6.0),
            max_width: 250.0,
            corner_radius: 8.0,
            gap: 4.0,
            arrow_size: 6.0,
        }
    }
}
impl Default for TooltipStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 提示拥有标题、延时与派生浮层几何；应用作品状态不进入此控件。
pub struct Tooltip {
    id: WidgetId,
    child: WidgetRef,
    title: String,
    title_cache: super::visual::CachedMeasuredText,
    bounds: Rect,
    popup: Rect,
    viewport: Rect,
    placement: TooltipPlacement,
    resolved_placement: TooltipPlacement,
    trigger: TooltipTrigger,
    arrow: bool,
    point_at_center: bool,
    auto_adjust: bool,
    enabled: bool,
    open: bool,
    hovered: bool,
    focused: bool,
    pressed: bool,
    suppressed: bool,
    click_open: bool,
    keyboard_space_target: Option<WidgetId>,
    physical_enter_down: bool,
    physical_enter_ready: bool,
    enter_delay: f32,
    leave_delay: f32,
    pending: Option<(bool, f32)>,
    style: TooltipStyle,
    theme_managed: bool,
    declarative_managed: bool,
    background_override: Option<Color32>,
    foreground_override: Option<Color32>,
    dirty: bool,
}
const TOOLTIP_WARMUP_WINDOW: std::time::Duration = std::time::Duration::from_millis(400);

thread_local! {
    static FALLBACK_TOOLTIP_CLOSE: std::cell::Cell<Option<web_time::Instant>> =
        const { std::cell::Cell::new(None) };
    static ACTIVE_TOOLTIP_CLOSE: std::cell::RefCell<
        Option<std::rc::Rc<std::cell::Cell<Option<web_time::Instant>>>>,
    > = const { std::cell::RefCell::new(None) };
}

pub(crate) fn with_tooltip_warmup<R>(
    slot: &std::rc::Rc<std::cell::Cell<Option<web_time::Instant>>>,
    f: impl FnOnce() -> R,
) -> R {
    struct Guard(Option<std::rc::Rc<std::cell::Cell<Option<web_time::Instant>>>>);
    impl Drop for Guard {
        fn drop(&mut self) {
            ACTIVE_TOOLTIP_CLOSE.with(|active| {
                *active.borrow_mut() = self.0.take();
            });
        }
    }
    let previous =
        ACTIVE_TOOLTIP_CLOSE.with(|active| active.borrow_mut().replace(std::rc::Rc::clone(slot)));
    let _guard = Guard(previous);
    f()
}

fn record_tooltip_closed() {
    let now = Some(web_time::Instant::now());
    ACTIVE_TOOLTIP_CLOSE.with(|active| {
        if let Some(slot) = active.borrow().as_ref() {
            slot.set(now);
        } else {
            FALLBACK_TOOLTIP_CLOSE.with(|slot| slot.set(now));
        }
    });
}

fn clear_tooltip_warmup() {
    ACTIVE_TOOLTIP_CLOSE.with(|active| {
        if let Some(slot) = active.borrow().as_ref() {
            slot.set(None);
        } else {
            FALLBACK_TOOLTIP_CLOSE.with(|slot| slot.set(None));
        }
    });
}

fn is_tooltip_warm() -> bool {
    ACTIVE_TOOLTIP_CLOSE.with(|active| {
        if let Some(slot) = active.borrow().as_ref() {
            slot.get()
                .is_some_and(|at| at.elapsed() <= TOOLTIP_WARMUP_WINDOW)
        } else {
            FALLBACK_TOOLTIP_CLOSE.with(|slot| {
                slot.get()
                    .is_some_and(|at| at.elapsed() <= TOOLTIP_WARMUP_WINDOW)
            })
        }
    })
}

impl Tooltip {
    pub const MAX_TITLE_BYTES: usize = 4096;
    /// 创建恰含一个触发子控件的提示；默认上方、箭头、0.1 秒进入/离开延时。
    pub fn new(child: WidgetRef, title: impl Into<String>) -> Self {
        let mut result = Self {
            id: Uuid::new_v4(),
            child,
            title: String::new(),
            title_cache: super::visual::CachedMeasuredText::default(),
            bounds: zero_rect(),
            popup: zero_rect(),
            viewport: zero_rect(),
            placement: TooltipPlacement::Top,
            resolved_placement: TooltipPlacement::Top,
            trigger: TooltipTrigger::default(),
            arrow: true,
            point_at_center: false,
            auto_adjust: true,
            enabled: true,
            open: false,
            hovered: false,
            focused: false,
            pressed: false,
            suppressed: false,
            click_open: false,
            keyboard_space_target: None,
            physical_enter_down: false,
            physical_enter_ready: false,
            enter_delay: 0.1,
            leave_delay: 0.1,
            pending: None,
            style: TooltipStyle::default(),
            theme_managed: true,
            declarative_managed: false,
            background_override: None,
            foreground_override: None,
            dirty: true,
        };
        result.set_title(title);
        result
    }
    /// 创建完整显式样式的提示；后续 Theme 不接管样式。
    pub fn with_style(child: WidgetRef, title: impl Into<String>, style: TooltipStyle) -> Self {
        let mut result = Self::new(child, title);
        result.style = style;
        result.theme_managed = false;
        result
    }
    /// 返回提示正文。
    pub fn title(&self) -> &str {
        &self.title
    }
    /// 静默替换标题；超过 UTF-8 预算时拒绝，空串立即关闭且取消延时。
    pub fn set_title(&mut self, title: impl Into<String>) -> bool {
        let title = title.into();
        if title.len() > Self::MAX_TITLE_BYTES {
            return false;
        }
        if title == self.title {
            return true;
        }
        self.title = title;
        if self.title.is_empty() {
            self.set_open(false);
        }
        self.dirty = true;
        true
    }
    /// 返回稳定保留的触发子树。
    pub fn child(&self) -> &dyn Widget {
        self.child.as_ref()
    }
    /// 可变访问触发子树；修改仍由 Scene 的正常失效路径消费。
    pub fn child_mut(&mut self) -> &mut dyn Widget {
        self.child.as_mut()
    }
    /// 返回当前实际显示状态。
    pub fn is_open(&self) -> bool {
        self.open
    }
    /// 静默控制显示；空标题或 disabled 时不能打开，不产生用户 Action。
    pub fn set_open(&mut self, open: bool) -> bool {
        self.pending = None;
        self.change_open(open)
    }
    /// 返回本节点和触发子树的统一启用门禁。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    /// 静默禁用整棵子树并结束临时提示；只停提示而保留子项请设置空标题。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if !enabled {
            self.set_open(false);
            self.hovered = false;
            self.focused = false;
            self.pressed = false;
            self.suppressed = false;
            self.click_open = false;
            self.keyboard_space_target = None;
            self.physical_enter_down = false;
            self.physical_enter_ready = false;
        }
        self.dirty = true;
    }
    /// 返回当前组合触发源。
    pub fn trigger(&self) -> TooltipTrigger {
        self.trigger
    }
    /// 静默配置触发源并退役之前的临时触发状态；手动值通过 set_open 控制。
    pub fn set_trigger(&mut self, trigger: TooltipTrigger) {
        self.trigger = trigger;
        self.pending = None;
        self.hovered = false;
        self.focused = false;
        self.suppressed = false;
        self.click_open = false;
        self.keyboard_space_target = None;
        self.physical_enter_down = false;
        self.physical_enter_ready = false;
        self.set_open(false);
    }
    /// 返回请求的首选方位。
    pub fn placement(&self) -> TooltipPlacement {
        self.placement
    }
    /// 静默设置首选方向；最终方向可因边界翻转。
    pub fn set_placement(&mut self, p: TooltipPlacement) {
        if self.placement != p {
            self.placement = p;
            self.dirty = true;
        }
    }
    /// 返回最近准备后实际采用的方位。
    pub fn resolved_placement(&self) -> TooltipPlacement {
        self.resolved_placement
    }
    /// 返回最近准备的正文浮层边界。
    pub fn popup_bounds(&self) -> Rect {
        self.popup
    }
    /// 设置有限的进入/离开秒数，范围 0..60；非法值原子拒绝。
    pub fn set_delays(&mut self, enter: f32, leave: f32) -> bool {
        if !enter.is_finite()
            || !leave.is_finite()
            || !(0.0..=60.0).contains(&enter)
            || !(0.0..=60.0).contains(&leave)
        {
            return false;
        }
        self.enter_delay = enter;
        self.leave_delay = leave;
        self.pending = None;
        true
    }
    /// 返回进入延时秒数。
    pub fn enter_delay(&self) -> f32 {
        self.enter_delay
    }
    /// 返回离开延时秒数。
    pub fn leave_delay(&self) -> f32 {
        self.leave_delay
    }
    /// 设置是否显示箭头；不改变触发子控件尺寸。
    pub fn set_arrow(&mut self, arrow: bool) {
        if self.arrow != arrow {
            self.arrow = arrow;
            self.dirty = true;
        }
    }
    /// 查询箭头是否启用。
    pub fn arrow(&self) -> bool {
        self.arrow
    }
    /// 设置边缘方向的箭头是否仍指向触发区域中心。
    pub fn set_point_at_center(&mut self, center: bool) {
        self.point_at_center = center;
        self.dirty = true;
    }
    /// 查询边缘方位是否将箭头指向触发器中心。
    pub fn point_at_center(&self) -> bool {
        self.point_at_center
    }
    /// 开启边界翻转与约束；关闭时严格使用请求位置。
    pub fn set_auto_adjust_overflow(&mut self, adjust: bool) {
        self.auto_adjust = adjust;
        self.dirty = true;
    }
    /// 查询边界翻转与约束是否启用。
    pub fn auto_adjust_overflow(&self) -> bool {
        self.auto_adjust
    }
    /// 返回当前视觉快照，不含独立的稀疏颜色覆盖。
    pub fn style(&self) -> &TooltipStyle {
        &self.style
    }
    /// 接管完整视觉快照，退出默认及声明式主题管理；只影响浮层绘制。
    pub fn style_mut(&mut self) -> &mut TooltipStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        &mut self.style
    }
    /// 稀疏覆盖背景，None 恢复主题；无显式文字色时自动选择黑白对比色。
    pub fn set_color(&mut self, color: Option<Color32>) {
        self.background_override = color;
        self.dirty = true;
    }
    /// 稀疏覆盖文字颜色，None 恢复主题；不接管其它样式字段。
    pub fn set_text_color(&mut self, color: Option<Color32>) {
        self.foreground_override = color;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: TooltipStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        if self.style != style {
            self.style = style;
            self.dirty = true;
        }
    }
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.theme_managed && !self.declarative_managed
    }
    fn allowed(&self) -> bool {
        self.enabled && !self.title.is_empty()
    }
    fn change_open(&mut self, open: bool) -> bool {
        let open = open && self.allowed();
        if self.open == open {
            return false;
        }
        let was_open = self.open;
        self.open = open;
        if was_open && !open {
            record_tooltip_closed();
        }
        self.dirty = true;
        true
    }
    fn schedule(&mut self, open: bool) -> Option<UiAction> {
        let open = open && self.allowed() && !self.suppressed;
        if self.pending.is_some_and(|(target, _)| target == open) {
            return None;
        }
        if self.open == open {
            self.pending = None;
            return None;
        }
        let delay = if open {
            if is_tooltip_warm() {
                0.0
            } else {
                self.enter_delay
            }
        } else {
            self.leave_delay
        };
        if delay == 0. {
            self.pending = None;
            return self.change_open(open).then(|| self.action(open));
        }
        self.pending = Some((open, delay));
        None
    }
    fn action(&self, open: bool) -> UiAction {
        UiAction::new(
            self.id,
            if open {
                UiActionKind::Opened
            } else {
                UiActionKind::Closed
            },
        )
    }
    /// 只适配具有正式 Activate 能力的按钮；文本输入等其它键盘用例保持原义。
    fn activates_target(&self, target: WidgetId, button_only: bool) -> bool {
        fn find(widget: &dyn Widget, target: WidgetId, button_only: bool) -> bool {
            if widget.id() == target {
                let semantics = widget.semantics();
                return widget.is_enabled()
                    && (!button_only || semantics.role == SemanticsRole::Button)
                    && semantics
                        .actions
                        .contains(&crate::SemanticsActionKind::Activate);
            }
            let mut found = false;
            widget.visit_children(&mut |child| {
                if !found {
                    found = find(child, target, button_only);
                }
            });
            found
        }
        find(self.child.as_ref(), target, button_only)
    }
    fn toggle_click(&mut self) -> Option<UiAction> {
        self.suppressed = false;
        self.pending = None;
        self.click_open = !self.click_open;
        self.change_open(self.wanted())
            .then(|| self.action(self.open))
    }
    fn wanted(&self) -> bool {
        (self.trigger.hover && self.hovered)
            || (self.trigger.focus && self.focused)
            || (self.trigger.click && self.click_open)
    }
    fn place(&mut self) {
        if !self.open {
            return;
        }
        let padding = Vec2::new(
            finite(self.style.padding.x, 10., 0., 64.),
            finite(self.style.padding.y, 6., 0., 64.),
        );
        let font = finite(self.style.font_size, 14., 1., 96.);
        let viewport = self.viewport;
        let max_width = finite(self.style.max_width, 250., 1., 4096.).min(viewport.width().max(1.));
        let font_request = crate::FontRequest::default();
        let natural = super::widget::estimate_text_size_with_options(
            &self.title,
            font,
            &font_request,
            crate::TextLayoutOptions::default(),
        );
        let width = (natural.x.ceil() + 2.0 + padding.x * 2.)
            .min(max_width)
            .max(1.);
        let content = (width - padding.x * 2.).max(1.);
        // 使用与 render_overlay 相同的字体请求、正文宽度和行高测量，避免单行文本被误判折行。
        let measured = super::widget::estimate_text_size_with_options(
            &self.title,
            font,
            &font_request,
            crate::TextLayoutOptions {
                max_width: Some(content),
                ..crate::TextLayoutOptions::default()
            },
        );
        let height = (measured
            .y
            .max(font * crate::TextLayoutOptions::default().line_height)
            + padding.y * 2.)
            .min(viewport.height().max(1.))
            .max(1.);
        let size = Vec2::new(width, height);
        let gap = finite(self.style.gap, 4., 0., 128.)
            + if self.arrow {
                finite(self.style.arrow_size, 6., 0., 32.)
            } else {
                0.
            };
        let mut placement = self.placement;
        let mut origin = super::dropdown::placement_origin(self.bounds, size, placement, gap);
        if self.auto_adjust {
            let flipped = opposite(placement);
            let other = super::dropdown::placement_origin(self.bounds, size, flipped, gap);
            if main_overflow(origin, size, viewport, placement)
                > main_overflow(other, size, viewport, flipped)
            {
                placement = flipped;
                origin = other;
            }
            origin.x = origin
                .x
                .clamp(viewport.min.x, (viewport.max.x - width).max(viewport.min.x));
            origin.y = origin.y.clamp(
                viewport.min.y,
                (viewport.max.y - height).max(viewport.min.y),
            );
        }
        let popup = Rect::from_min_max(origin, origin + size);
        if popup != self.popup || placement != self.resolved_placement {
            self.popup = popup;
            self.resolved_placement = placement;
            self.dirty = true;
        }
    }
}
impl Widget for Tooltip {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.child.preferred_size()
    }
    fn measure(&self, c: LayoutConstraints) -> Vec2 {
        self.child.measure(c)
    }
    fn layout(&mut self, o: Vec2, s: Vec2) {
        self.child.layout(o, s);
        self.bounds = self.child.bounds();
        self.dirty = true;
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, r: &mut Renderer) {
        r.render_widget(self.child.as_ref());
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        v(self.child.as_ref());
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        v(self.child.as_mut());
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.child.invalidation().max(if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        })
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.child.mark_clean();
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            let mut result = WidgetUpdate::default();
            if let Some((open, left)) = self.pending {
                let dt = if delta_seconds.is_finite() {
                    delta_seconds.max(0.)
                } else {
                    0.
                };
                let left = (left - dt).max(0.);
                if left == 0. {
                    self.pending = None;
                    if self.change_open(open) {
                        result.actions.push(self.action(self.open));
                        result.layout_requested = true;
                    }
                } else {
                    self.pending = Some((open, left));
                }
            }
            ctx.apply_widget_update(result);
            return;
        }
        if !matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target) {
            return;
        }
        if !ctx.is_window_focused() {
            self.hovered = false;
            self.focused = false;
            self.keyboard_space_target = None;
            self.physical_enter_down = false;
            self.physical_enter_ready = false;
            self.pending = None;
            if self.change_open(false) {
                ctx.emit_action(UiActionKind::Closed);
                ctx.request_paint();
            }
            clear_tooltip_warmup();
            return;
        }
        if !self.allowed() {
            return;
        }
        if self.trigger == TooltipTrigger::MANUAL {
            return;
        }
        // Scene 保留原始语义意图身份；这里只旁观，不伪造焦点或重发子节点激活。
        if self.trigger.click
            && ctx.semantic_activation_target() == Some(event.target)
            && self.activates_target(event.target, false)
            && matches!(&event.kind, UiEventKind::Key(key) if matches!(key.key,super::UiKey::Enter|super::UiKey::Space))
        {
            if let Some(action) = self.toggle_click() {
                ctx.emit_action_value(action.kind, action.value);
                ctx.request_paint();
            }
            return;
        }
        let mut immediate = None;
        match &event.kind {
            UiEventKind::Pointer(p) => match p.kind {
                PointerEventKind::Enter | PointerEventKind::Move => {
                    self.hovered = contains(self.bounds, p.position);
                }
                PointerEventKind::Leave | PointerEventKind::Cancel => {
                    self.hovered = false;
                    self.pressed = false;
                    if p.kind == PointerEventKind::Cancel {
                        self.keyboard_space_target = None;
                        self.physical_enter_down = false;
                        self.physical_enter_ready = false;
                    }
                }
                PointerEventKind::Down if p.button == PointerButton::Primary => {
                    self.pressed = contains(self.bounds, p.position);
                }
                PointerEventKind::Up if p.button == PointerButton::Primary => {
                    if self.trigger.click && self.pressed && contains(self.bounds, p.position) {
                        immediate = self.toggle_click();
                    }
                    self.pressed = false;
                }
                _ => {}
            },
            // Capture 只旁观正式子按钮的激活键，不停止传播：子按钮仍产生自己的 Activated。
            // AX Activate 经统一 Scene 映射为 Enter，且没有物理 KeyState 边沿。
            UiEventKind::KeyState {
                key: input::UiInputKey::Enter,
                pressed,
                repeat,
                ..
            } if self.trigger.click && self.activates_target(event.target, true) => {
                self.physical_enter_down = *pressed;
                self.physical_enter_ready = *pressed && !*repeat;
            }
            UiEventKind::Key(key)
                if self.trigger.click
                    && key.modifiers == input::UiModifiers::default()
                    && self.activates_target(event.target, true) =>
            {
                match key.key {
                    super::UiKey::Enter
                        if self.focused
                            && (!self.physical_enter_down || self.physical_enter_ready) =>
                    {
                        self.physical_enter_ready = false;
                        immediate = self.toggle_click();
                    }
                    super::UiKey::Space if self.focused => {
                        self.keyboard_space_target.get_or_insert(event.target);
                    }
                    super::UiKey::Escape => {
                        self.keyboard_space_target = None;
                        self.physical_enter_ready = false;
                    }
                    _ => {}
                }
            }
            UiEventKind::KeyState {
                key: input::UiInputKey::Space,
                pressed: false,
                ..
            } if self.trigger.click => {
                if self.keyboard_space_target.take() == Some(event.target)
                    && self.focused
                    && self.activates_target(event.target, true)
                {
                    immediate = self.toggle_click();
                }
            }
            UiEventKind::Focus(f) => {
                self.focused = f.kind == UiFocusEventKind::In;
                if !self.focused {
                    self.keyboard_space_target = None;
                    self.physical_enter_down = false;
                    self.physical_enter_ready = false;
                }
            }
            _ => {}
        }
        if !self.hovered && !self.focused {
            self.suppressed = false;
        }
        if let Some(action) = immediate {
            ctx.emit_action_value(action.kind, action.value);
            ctx.request_paint();
        } else if (!self.trigger.click
            || matches!(&event.kind,UiEventKind::Pointer(p) if matches!(p.kind,PointerEventKind::Move|PointerEventKind::Enter|PointerEventKind::Leave|PointerEventKind::Cancel))
            || matches!(&event.kind, UiEventKind::Focus(_)))
            && let Some(action) = self.schedule(self.wanted())
        {
            ctx.emit_action_value(action.kind, action.value);
            ctx.request_paint();
        }
    }
    fn apply_theme(&mut self, t: &Theme) {
        if self.theme_managed {
            let style = TooltipStyle::from_theme(t);
            if self.style != style {
                self.style = style;
                self.dirty = true;
            }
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
            enabled: self.enabled,
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: self.pending.is_some(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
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
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for Tooltip {
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.open.then_some(OverlayDescriptor {
            kind: OverlayKind::CustomTransient,
            bounds: self.popup,
            pointer_policy: OverlayPointerPolicy::PassThrough,
            dismiss_policy: OverlayDismissPolicy {
                escape: true,
                outside_pointer: self.trigger.click,
                ..OverlayDismissPolicy::MANUAL
            },
            focus_scope: false,
            portal: false,
            creates_stacking_context: false,
        })
    }
    fn overlay_trigger_bounds(&self) -> Option<Rect> {
        Some(self.bounds)
    }
    fn prepare_overlay(&mut self, viewport: Rect) {
        if valid_rect(viewport) {
            self.viewport = viewport;
            self.place();
        }
    }
    fn overlay_escapes_parent_clip(&self) -> bool {
        true
    }
    fn dismiss_overlay(&mut self, _: OverlayDismissReason) -> Option<WidgetUpdate> {
        self.pending = None;
        self.click_open = false;
        self.keyboard_space_target = None;
        self.physical_enter_down = false;
        self.physical_enter_ready = false;
        self.suppressed = true;
        Some(if self.change_open(false) {
            WidgetUpdate::default().with_action(self.action(false))
        } else {
            WidgetUpdate::default()
        })
    }
    fn render_overlay(&self, r: &mut Renderer) {
        if !self.open {
            return;
        }
        let bg = self.background_override.unwrap_or(self.style.background);
        let fg = self.foreground_override.unwrap_or_else(|| {
            if self.background_override.is_some() {
                contrast_text(bg)
            } else {
                self.style.text_color
            }
        });
        let radius = finite(self.style.corner_radius, 6., 0., 64.);
        let border_width = finite(self.style.border_width, 1., 0., 16.);
        let border = if self.background_override.is_some() || border_width <= 0.0 {
            None
        } else {
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, border_width))
        };
        let arrow_len = if self.arrow {
            finite(self.style.arrow_size, 6., 0., 32.)
        } else {
            0.0
        };
        if arrow_len > 0.0 && self.popup.width() >= 4.0 && self.popup.height() >= 4.0 {
            let edge = arrow_edge_for_placement(self.resolved_placement);
            let tip = arrow_tip_coord(
                self.bounds,
                self.popup,
                self.resolved_placement,
                self.point_at_center,
            );
            let contour = tooltip_bubble_contour(self.popup, radius, arrow_len, arrow_len, edge, tip);
            r.draw_polygon_with_shadow(&contour, Some(bg), border, self.style.shadow);
        } else {
            r.draw_rounded_rect_with_shadow(
                self.popup,
                CornerRadii::same(radius),
                Some(bg),
                border,
                self.style.shadow,
            );
        }
        let padding = Vec2::new(
            finite(self.style.padding.x, 10., 0., 64.),
            finite(self.style.padding.y, 6., 0., 64.),
        );
        r.push_clip(self.popup);
        if !self.title.is_empty()
            && let Ok(measured) = self.title_cache.get_or_measure(
                r,
                &self.title,
                finite(self.style.font_size, 14., 1., 96.),
                crate::font::TextLayoutOptions {
                    max_width: Some((self.popup.width() - padding.x * 2.).max(1.)),
                    ..Default::default()
                },
                &crate::FontRequest::default(),
            )
        {
            let _ = r.draw_measured_text(&measured, self.popup.min + padding, fg);
        }
        r.pop_clip();
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Tooltip {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Group,
            description: (!self.title.is_empty()).then(|| self.title.clone()),
            ..WidgetSemantics::default()
        }
    }
    fn bounded_semantics(
        &self,
        b: &mut SemanticsBudget,
    ) -> Result<WidgetSemantics, SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Group,
            description: if self.title.is_empty() {
                None
            } else {
                Some(b.copy_text(&self.title)?)
            },
            ..WidgetSemantics::default()
        })
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(1)
    }
    fn bounded_semantics_child(&self, i: usize) -> Option<&dyn Widget> {
        (i == 0).then(|| self.child.as_ref())
    }
    fn bounded_semantics_child_mut(&mut self, i: usize) -> Option<&mut dyn Widget> {
        if i == 0 {
            Some(self.child.as_mut())
        } else {
            None
        }
    }
}

impl crate::widgets::widget::WidgetSurface for Tooltip {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        self.child.measure_with(input)
    }
    fn arrange_in_slot(&mut self, r: Rect) {
        self.child.arrange_in_slot(r);
        self.bounds = r;
        self.dirty = true;
    }
}
fn finite(x: f32, fallback: f32, min: f32, max: f32) -> f32 {
    if x.is_finite() {
        x.clamp(min, max)
    } else {
        fallback
    }
}
fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}
fn valid_rect(r: Rect) -> bool {
    r.min.x.is_finite()
        && r.min.y.is_finite()
        && r.max.x.is_finite()
        && r.max.y.is_finite()
        && r.width() > 0.
        && r.height() > 0.
}
fn contains(r: Rect, p: Vec2) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}
fn opposite(p: TooltipPlacement) -> TooltipPlacement {
    use TooltipPlacement::*;
    match p {
        Top => Bottom,
        TopLeft => BottomLeft,
        TopRight => BottomRight,
        Bottom => Top,
        BottomLeft => TopLeft,
        BottomRight => TopRight,
        Left => Right,
        LeftTop => RightTop,
        LeftBottom => RightBottom,
        Right => Left,
        RightTop => LeftTop,
        RightBottom => LeftBottom,
    }
}
fn main_overflow(o: Vec2, s: Vec2, v: Rect, p: TooltipPlacement) -> f32 {
    if matches!(
        p,
        TooltipPlacement::Top
            | TooltipPlacement::TopLeft
            | TooltipPlacement::TopRight
            | TooltipPlacement::Bottom
            | TooltipPlacement::BottomLeft
            | TooltipPlacement::BottomRight
    ) {
        (v.min.y - o.y).max(0.) + (o.y + s.y - v.max.y).max(0.)
    } else {
        (v.min.x - o.x).max(0.) + (o.x + s.x - v.max.x).max(0.)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TooltipArrowEdge {
    Top,
    Right,
    Bottom,
    Left,
}

fn arrow_edge_for_placement(placement: TooltipPlacement) -> TooltipArrowEdge {
    use TooltipPlacement::*;
    match placement {
        Top | TopLeft | TopRight => TooltipArrowEdge::Bottom,
        Bottom | BottomLeft | BottomRight => TooltipArrowEdge::Top,
        Left | LeftTop | LeftBottom => TooltipArrowEdge::Right,
        Right | RightTop | RightBottom => TooltipArrowEdge::Left,
    }
}

fn arrow_tip_coord(
    anchor: Rect,
    popup: Rect,
    placement: TooltipPlacement,
    point_at_center: bool,
) -> f32 {
    use TooltipPlacement::*;
    let edge_inset = 16.0;
    match placement {
        Top | Bottom => (anchor.min.x + anchor.max.x) * 0.5,
        TopLeft | BottomLeft => {
            if point_at_center {
                (anchor.min.x + anchor.max.x) * 0.5
            } else {
                popup.min.x + edge_inset
            }
        }
        TopRight | BottomRight => {
            if point_at_center {
                (anchor.min.x + anchor.max.x) * 0.5
            } else {
                popup.max.x - edge_inset
            }
        }
        Left | Right => (anchor.min.y + anchor.max.y) * 0.5,
        LeftTop | RightTop => {
            if point_at_center {
                (anchor.min.y + anchor.max.y) * 0.5
            } else {
                popup.min.y + edge_inset
            }
        }
        LeftBottom | RightBottom => {
            if point_at_center {
                (anchor.min.y + anchor.max.y) * 0.5
            } else {
                popup.max.y - edge_inset
            }
        }
    }
}

/// 生成四向带箭头的单一闭合圆角气泡轮廓（顺时针），确保填充、边框与阴影连续无接缝。
fn tooltip_bubble_contour(
    rect: Rect,
    radius: f32,
    arrow_len: f32,
    arrow_half_w: f32,
    edge: TooltipArrowEdge,
    tip_coord: f32,
) -> Vec<Vec2> {
    const ARC_SEGMENTS: usize = 6;
    let r = radius
        .clamp(0.0, (rect.width() * 0.5).min(rect.height() * 0.5).max(0.0));
    let mut pts = Vec::with_capacity((ARC_SEGMENTS + 1) * 4 + 3);
    let push_arc = |pts: &mut Vec<Vec2>, center: Vec2, r: f32, start: f32, end: f32| {
        if r <= f32::EPSILON {
            pts.push(center);
            return;
        }
        for i in 0..=ARC_SEGMENTS {
            let t = i as f32 / ARC_SEGMENTS as f32;
            let a = start + (end - start) * t;
            pts.push(Vec2::new(center.x + a.cos() * r, center.y + a.sin() * r));
        }
    };

    // Top-left corner
    push_arc(
        &mut pts,
        Vec2::new(rect.min.x + r, rect.min.y + r),
        r,
        std::f32::consts::PI,
        std::f32::consts::PI * 1.5,
    );
    // Top edge (left -> right)
    if edge == TooltipArrowEdge::Top && arrow_len > 0.0 {
        let min_x = rect.min.x + r;
        let max_x = rect.max.x - r;
        let half_w = arrow_half_w.min(((max_x - min_x) * 0.5).max(0.0));
        if half_w > 0.5 {
            let cx = tip_coord.clamp(min_x + half_w, (max_x - half_w).max(min_x + half_w));
            pts.push(Vec2::new(cx - half_w, rect.min.y));
            pts.push(Vec2::new(cx, rect.min.y - arrow_len));
            pts.push(Vec2::new(cx + half_w, rect.min.y));
        }
    }
    // Top-right corner
    push_arc(
        &mut pts,
        Vec2::new(rect.max.x - r, rect.min.y + r),
        r,
        std::f32::consts::PI * 1.5,
        std::f32::consts::TAU,
    );
    // Right edge (top -> bottom)
    if edge == TooltipArrowEdge::Right && arrow_len > 0.0 {
        let min_y = rect.min.y + r;
        let max_y = rect.max.y - r;
        let half_w = arrow_half_w.min(((max_y - min_y) * 0.5).max(0.0));
        if half_w > 0.5 {
            let cy = tip_coord.clamp(min_y + half_w, (max_y - half_w).max(min_y + half_w));
            pts.push(Vec2::new(rect.max.x, cy - half_w));
            pts.push(Vec2::new(rect.max.x + arrow_len, cy));
            pts.push(Vec2::new(rect.max.x, cy + half_w));
        }
    }
    // Bottom-right corner
    push_arc(
        &mut pts,
        Vec2::new(rect.max.x - r, rect.max.y - r),
        r,
        0.0,
        std::f32::consts::FRAC_PI_2,
    );
    // Bottom edge (right -> left)
    if edge == TooltipArrowEdge::Bottom && arrow_len > 0.0 {
        let min_x = rect.min.x + r;
        let max_x = rect.max.x - r;
        let half_w = arrow_half_w.min(((max_x - min_x) * 0.5).max(0.0));
        if half_w > 0.5 {
            let cx = tip_coord.clamp(min_x + half_w, (max_x - half_w).max(min_x + half_w));
            pts.push(Vec2::new(cx + half_w, rect.max.y));
            pts.push(Vec2::new(cx, rect.max.y + arrow_len));
            pts.push(Vec2::new(cx - half_w, rect.max.y));
        }
    }
    // Bottom-left corner
    push_arc(
        &mut pts,
        Vec2::new(rect.min.x + r, rect.max.y - r),
        r,
        std::f32::consts::FRAC_PI_2,
        std::f32::consts::PI,
    );
    // Left edge (bottom -> top)
    if edge == TooltipArrowEdge::Left && arrow_len > 0.0 {
        let min_y = rect.min.y + r;
        let max_y = rect.max.y - r;
        let half_w = arrow_half_w.min(((max_y - min_y) * 0.5).max(0.0));
        if half_w > 0.5 {
            let cy = tip_coord.clamp(min_y + half_w, (max_y - half_w).max(min_y + half_w));
            pts.push(Vec2::new(rect.min.x, cy + half_w));
            pts.push(Vec2::new(rect.min.x - arrow_len, cy));
            pts.push(Vec2::new(rect.min.x, cy - half_w));
        }
    }

    // 去除极近重合顶点，避免退化边影响描边与三角剖分。
    let mut deduped: Vec<Vec2> = Vec::with_capacity(pts.len());
    for pt in pts {
        if deduped
            .last()
            .is_none_or(|prev| (*prev - pt).length_squared() > 1e-4)
        {
            deduped.push(pt);
        }
    }
    if deduped.len() > 2
        && let (Some(first), Some(last)) = (deduped.first(), deduped.last())
        && (*first - *last).length_squared() <= 1e-4
    {
        deduped.pop();
    }
    deduped
}

fn relative_luminance(color: Color32) -> f32 {
    let linear = |channel: u8| {
        let value = channel as f32 / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

fn is_light_color(color: Color32) -> bool {
    relative_luminance(color) > 0.179
}

/// 在不带其它背景事实的纯色提示上，选择相对亮度对比更高的黑或白。
fn contrast_text(color: Color32) -> Color32 {
    if is_light_color(color) {
        Color32::from_rgb(0, 0, 0)
    } else {
        Color32::from_rgb(255, 255, 255)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_style_follows_dark_and_light_themes() {
        let dark = TooltipStyle::from_theme(&Theme::dark());
        let light = TooltipStyle::from_theme(&Theme::light());
        assert_eq!(dark.background, Theme::dark().palette.surface);
        assert_eq!(dark.text_color, Theme::dark().palette.text);
        assert_eq!(dark.border_color, Some(Theme::dark().palette.border));
        assert_eq!(light.background, Theme::light().palette.surface);
        assert_eq!(light.text_color, Theme::light().palette.text);
        assert_eq!(light.border_color, Some(Theme::light().palette.border));
        assert_ne!(dark.background, light.background);
        assert_ne!(dark.text_color, light.text_color);
    }

    #[test]
    fn managed_tooltip_updates_on_apply_theme() {
        let mut tooltip = Tooltip::new(Box::new(crate::Label::new("Trigger")), "Hint");
        tooltip.apply_theme(&Theme::light());
        assert_eq!(tooltip.style().background, Theme::light().palette.surface);
        assert_eq!(tooltip.style().text_color, Theme::light().palette.text);
        tooltip.apply_theme(&Theme::dark());
        assert_eq!(tooltip.style().background, Theme::dark().palette.surface);
        assert_eq!(tooltip.style().text_color, Theme::dark().palette.text);
    }

    #[test]
    fn contour_protrudes_on_each_of_four_edges() {
        let rect = Rect::from_min_max(Vec2::new(100.0, 100.0), Vec2::new(220.0, 136.0));
        let arrow = 6.0;
        let top = tooltip_bubble_contour(rect, 6.0, arrow, arrow, TooltipArrowEdge::Top, 160.0);
        assert!(top.iter().any(|p| (p.y - (rect.min.y - arrow)).abs() < 1e-3));
        let bottom =
            tooltip_bubble_contour(rect, 6.0, arrow, arrow, TooltipArrowEdge::Bottom, 160.0);
        assert!(bottom.iter().any(|p| (p.y - (rect.max.y + arrow)).abs() < 1e-3));
        let left = tooltip_bubble_contour(rect, 6.0, arrow, arrow, TooltipArrowEdge::Left, 118.0);
        assert!(left.iter().any(|p| (p.x - (rect.min.x - arrow)).abs() < 1e-3));
        let right = tooltip_bubble_contour(rect, 6.0, arrow, arrow, TooltipArrowEdge::Right, 118.0);
        assert!(right.iter().any(|p| (p.x - (rect.max.x + arrow)).abs() < 1e-3));
    }
}

#[cfg(test)]
mod warmup_tests {
    use super::*;
    use crate::{PointerState, UiInput, UiScene, VBox};

    #[test]
    fn tooltip_warmup_skips_enter_delay_after_recent_close() {
        FALLBACK_TOOLTIP_CLOSE.with(|slot| slot.set(None));
        let mut first = Tooltip::new(Box::new(crate::widgets::Label::new("A")), "Tip A");
        first.enter_delay = 0.35;
        first.open = true;
        assert!(first.change_open(false));

        let mut second = Tooltip::new(Box::new(crate::widgets::Label::new("B")), "Tip B");
        second.enter_delay = 0.35;
        let action = second.schedule(true);
        assert!(action.is_some(), "warm tooltip should open immediately");
        assert!(second.open);
        assert!(second.pending.is_none());

        // After warm-up window expires, enter_delay applies again
        FALLBACK_TOOLTIP_CLOSE.with(|slot| {
            slot.set(Some(
                web_time::Instant::now()
                    .checked_sub(std::time::Duration::from_millis(500))
                    .unwrap_or_else(web_time::Instant::now),
            ))
        });
        let mut third = Tooltip::new(Box::new(crate::widgets::Label::new("C")), "Tip C");
        third.enter_delay = 0.35;
        if is_tooltip_warm() {
            // Skip expiry assertion only if platform clock cannot subtract past boot.
            return;
        }
        assert!(third.schedule(true).is_none());
        assert!(!third.open);
        assert_eq!(third.pending, Some((true, 0.35)));
    }

    #[test]
    fn tooltip_warmup_is_isolated_per_scene_and_resets_on_window_blur() {
        let make_scene = || {
            let mut tip_a = Tooltip::new(Box::new(crate::widgets::Label::new("Trigger A")), "Tip A");
            tip_a.set_delays(0.35, 0.0);
            let id_a = tip_a.id();
            let mut tip_b = Tooltip::new(Box::new(crate::widgets::Label::new("Trigger B")), "Tip B");
            tip_b.set_delays(0.35, 0.0);
            let id_b = tip_b.id();
            let mut col = VBox::new();
            col.push(tip_a);
            col.push(tip_b);
            let mut scene = UiScene::new(col);
            scene.update(Vec2::new(320.0, 200.0), UiInput::default());
            (scene, id_a, id_b)
        };

        let (mut scene_a, a1, a2) = make_scene();
        let (mut scene_b, b1, _b2) = make_scene();

        let center_of = |scene: &UiScene, id: WidgetId| {
            scene
                .with_widget(id, |w| (w.bounds().min + w.bounds().max) * 0.5)
                .unwrap()
        };
        let a1_pos = center_of(&scene_a, a1);
        let a2_pos = center_of(&scene_a, a2);
        let b1_pos = center_of(&scene_b, b1);

        // Hover A1 in scene_a and advance past enter_delay so it opens
        scene_a.update(
            Vec2::new(320.0, 200.0),
            UiInput {
                pointer: Some(PointerState {
                    position: a1_pos,
                    ..Default::default()
                }),
                delta_seconds: 0.4,
                ..Default::default()
            },
        );
        assert!(scene_a.with_widget_as::<Tooltip, _>(a1, |t| t.is_open()).unwrap());

        // Move off A1 -> closes immediately (leave_delay = 0) and warms up scene_a only
        scene_a.update(
            Vec2::new(320.0, 200.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(300.0, 190.0),
                    ..Default::default()
                }),
                delta_seconds: 0.016,
                ..Default::default()
            },
        );
        assert!(!scene_a.with_widget_as::<Tooltip, _>(a1, |t| t.is_open()).unwrap());

        // Scene B must NOT inherit warm-up from Scene A
        scene_b.update(
            Vec2::new(320.0, 200.0),
            UiInput {
                pointer: Some(PointerState {
                    position: b1_pos,
                    ..Default::default()
                }),
                delta_seconds: 0.016,
                ..Default::default()
            },
        );
        assert!(
            !scene_b.with_widget_as::<Tooltip, _>(b1, |t| t.is_open()).unwrap(),
            "separate UiScene must not share tooltip warm-up"
        );

        // Window blur in scene_a must clear its warm-up state
        scene_a.update(
            Vec2::new(320.0, 200.0),
            UiInput {
                window_focused: Some(false),
                ..Default::default()
            },
        );
        scene_a.update(
            Vec2::new(320.0, 200.0),
            UiInput {
                window_focused: Some(true),
                pointer: Some(PointerState {
                    position: a2_pos,
                    ..Default::default()
                }),
                delta_seconds: 0.016,
                ..Default::default()
            },
        );
        assert!(
            !scene_a.with_widget_as::<Tooltip, _>(a2, |t| t.is_open()).unwrap(),
            "window blur must reset tooltip warm-up"
        );
    }
}
