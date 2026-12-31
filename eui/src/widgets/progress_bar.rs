//! 只读进度展示；配置、动画与绘制分层，数值更新不产生 Action 或作品命令。

use crate::widgets::widget::WidgetSurface;
mod config;
mod render;
mod state;
mod tooltip;

pub use config::*;

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::slider::SliderStyle;
use super::widget::{
    EventContext, PointerEventKind, SemanticsRole, UiEvent, UiEventKind, UiEventPhase,
    UiFocusEventKind, Widget, WidgetId, WidgetSemantics,
};
use crate::{renderer::Renderer, style::Theme};
use state::ProgressMotion;

const DEFAULT_LINE_SIZE: Vec2 = Vec2::new(200.0, 22.0);

/// 受控进度指示器；宿主静默修改目标，私有动画只改变绘制比例。
#[derive(Clone, Debug)]
pub struct ProgressBar {
    id: WidgetId,
    value: f32,
    min: f32,
    max: f32,
    style: ProgressBarStyle,
    config: ProgressConfig,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
    theme_style: Option<fn(&crate::Theme, &mut ProgressBarStyle)>,
    theme_managed: bool,
    declarative_managed: bool,
    rust_font_explicit: bool,
    declarative_font_explicit: bool,
    motion: ProgressMotion,
    success_color: Color32,
    exception_color: Color32,
    on_accent: Color32,
    tooltip_hovered: bool,
    tooltip_viewport: Rect,
    tooltip_background: Color32,
    tooltip_foreground: Color32,
}

impl ProgressBar {
    /// 创建跟随主题的进度条；非法范围回退到 0 至 100，等端点合法且显示 0%。
    pub fn new(min: f32, max: f32) -> Self {
        let mut progress = Self::with_style(min, max, ProgressBarStyle::default());
        progress.theme_managed = true;
        progress.rust_font_explicit = false;
        progress
    }

    /// 使用完整显式样式创建；非法范围回退到 0 至 100，后续换肤保留整份显式样式。
    pub fn with_style(min: f32, max: f32, style: ProgressBarStyle) -> Self {
        let (min, max) = if valid_range(min, max) {
            (min, max)
        } else {
            (0.0, 100.0)
        };
        let theme = Theme::dark();
        let tooltip_style = SliderStyle::from_theme(&theme);
        Self {
            id: Uuid::new_v4(),
            value: min,
            min,
            max,
            style,
            config: ProgressConfig::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            layout_dirty: true,
            theme_managed: false,
            theme_style: None,
            declarative_managed: false,
            rust_font_explicit: true,
            declarative_font_explicit: false,
            motion: ProgressMotion::default(),
            success_color: theme.palette.success,
            exception_color: theme.palette.danger,
            on_accent: theme.palette.on_accent,
            tooltip_hovered: false,
            tooltip_viewport: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            tooltip_background: tooltip_style.tooltip_background,
            tooltip_foreground: tooltip_style.tooltip_text_color,
        }
    }

    /// 返回宿主目标值；视觉过渡不会延后该值。
    pub fn value(&self) -> f32 {
        self.value
    }

    /// 将 NaN 规范为范围起点，其余数值钳制到合法范围，不修改控件。
    pub fn normalize_value(&self, value: f32) -> f32 {
        if value.is_nan() {
            self.min
        } else {
            value.clamp(self.min, self.max)
        }
    }

    /// 静默设置目标并仅请求重绘；NaN 使用 min，无穷值钳制到端点。
    pub fn set_value(&mut self, value: f32) {
        let value = self.normalize_value(value);
        if self.value != value {
            self.value = value;
            self.motion.retarget(self.progress(), self.config.animate);
            self.dirty = true;
        }
    }

    /// 返回有限、按顺序保存的范围；两个端点可以相等。
    pub fn range(&self) -> (f32, f32) {
        (self.min, self.max)
    }

    /// 静默更新合法范围并钳制当前值；非法输入保留旧状态，合法变化仅重绘。
    pub fn set_range(&mut self, min: f32, max: f32) {
        if !valid_range(min, max) || (self.min == min && self.max == max) {
            return;
        }
        self.min = min;
        self.max = max;
        self.value = self.value.clamp(min, max);
        self.motion.retarget(self.progress(), self.config.animate);
        self.dirty = true;
    }

    /// 返回目标的 0 至 100 百分比；使用 f64 中间计算避免极端范围溢出。
    pub fn percent(&self) -> f32 {
        self.progress() * 100.0
    }

    /// 返回已通过数值和资源预算验证的展示配置。
    pub fn config(&self) -> &ProgressConfig {
        &self.config
    }

    /// 原子验证并静默替换配置；失败保留旧状态，纯状态和颜色变化仅重绘。
    pub fn set_config(&mut self, config: ProgressConfig) -> Result<(), ProgressConfigError> {
        config.validate()?;
        if self.config == config {
            return Ok(());
        }
        self.layout_dirty |= !self.config.same_layout(&config);
        self.config = config;
        self.motion.retarget(self.progress(), self.config.animate);
        self.dirty = true;
        Ok(())
    }

    /// 返回兼容样式和显式配置解析后的信息开关。
    pub fn show_info(&self) -> bool {
        self.config.show_info.unwrap_or(self.style.show_value)
    }

    /// 显式设置信息开关并保留其他配置；固定信息槽变化请求布局。
    pub fn set_show_info(&mut self, show: bool) {
        self.change_config(|config| config.show_info = Some(show));
    }

    /// 静默切换形态并请求布局，保留当前值和其他配置。
    pub fn set_kind(&mut self, kind: ProgressKind) {
        self.change_config(|config| config.kind = kind);
    }

    /// 返回轨道形态。
    pub fn kind(&self) -> ProgressKind {
        self.config.kind
    }

    /// 静默设置状态；仅重绘，活动调度遵循共享动效设置。
    pub fn set_status(&mut self, status: ProgressStatus) {
        self.change_config(|config| config.status = status);
    }

    /// 返回宿主配置的状态；派生状态使用 effective_status 查询。
    pub fn status(&self) -> ProgressStatus {
        self.config.status
    }

    /// Auto 根据成功百分比（存在时）或当前百分比派生完成；显式状态始终保留。
    pub fn effective_status(&self) -> ProgressStatus {
        match self.config.status {
            ProgressStatus::Auto
                if self.config.success_percent.unwrap_or(self.percent()) >= 100.0 =>
            {
                ProgressStatus::Success
            }
            ProgressStatus::Auto => ProgressStatus::Normal,
            status => status,
        }
    }

    /// 设置有界自定义文字；None 恢复百分比或状态标记，失败保留旧配置。
    pub fn set_info_text(&mut self, text: Option<String>) -> Result<(), ProgressConfigError> {
        self.try_change_config(|config| config.info_text = text)
    }

    /// 设置独立的总轨道成功百分比；成功段可超过主进度，变化仅重绘。
    pub fn set_success_percent(&mut self, percent: Option<f32>) -> Result<(), ProgressConfigError> {
        self.try_change_config(|config| config.success_percent = percent)
    }

    /// 设置成功段颜色，None 恢复主题继承；仅重绘。
    pub fn set_success_color(&mut self, color: Option<Color32>) {
        self.change_config(|config| config.success_color = color);
    }

    /// 设置单色、分段颜色或渐变；非法配置保留旧状态，仅重绘。
    pub fn set_stroke(&mut self, stroke: ProgressStroke) -> Result<(), ProgressConfigError> {
        self.try_change_config(|config| config.stroke = stroke)
    }

    /// 设置有限线宽：Line 为逻辑像素，Circle/Dashboard 为直径百分比；有效变化请求布局。
    /// None 在线形恢复尺寸档位，圆形恢复直径的 6% 且至少 3 px；显式百分比不强制最小宽度。
    pub fn set_stroke_width(&mut self, width: Option<f32>) -> Result<(), ProgressConfigError> {
        self.try_change_config(|config| config.stroke_width = width)
    }

    /// 设置连续轨道端点截面，仅重绘；分段展示始终使用平截端点。
    pub fn set_linecap(&mut self, cap: ProgressLinecap) {
        self.change_config(|config| config.linecap = cap);
    }

    /// 设置尺寸档位，保留显式 preferred_size；变化请求布局。
    pub fn set_size(&mut self, size: ProgressSize) {
        self.change_config(|config| config.size = size);
    }

    /// 设置固定信息槽位置并请求布局；后续数值变化仍只重绘。
    pub fn set_percent_position(&mut self, position: ProgressPercentPosition) {
        self.change_config(|config| config.percent_position = position);
    }

    /// 设置有界分段，None 恢复连续轨道；非法配置保留旧状态，仅重绘。
    pub fn set_steps(&mut self, steps: Option<ProgressSteps>) -> Result<(), ProgressConfigError> {
        self.try_change_config(|config| config.steps = steps)
    }

    /// 设置 0 至 295 度的仪表盘缺口，仅重绘。
    pub fn set_gap_degree(&mut self, degree: f32) -> Result<(), ProgressConfigError> {
        self.try_change_config(|config| config.gap_degree = degree)
    }

    /// 设置仪表盘缺口方向，仅重绘。
    pub fn set_gap_placement(&mut self, placement: ProgressGapPlacement) {
        self.change_config(|config| config.gap_placement = placement);
    }

    /// 控制单控件动画；关闭后立即到达目标且不持续调度，仅重绘。
    pub fn set_animate(&mut self, animate: bool) {
        self.change_config(|config| config.animate = animate);
    }

    /// 返回已解析的兼容样式；扩展展示能力由 config 持有。
    pub fn style(&self) -> &ProgressBarStyle {
        &self.style
    }

    theme_style_setter!(ProgressBarStyle);

    /// 完整接管样式并退出默认及声明式样式管理；立即请求布局与重绘。
    pub fn style_mut(&mut self) -> &mut ProgressBarStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.rust_font_explicit = true;
        self.declarative_font_explicit = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 复制候选后一次验证并应用，失败不留下部分字段。
    fn try_change_config(
        &mut self,
        change: impl FnOnce(&mut ProgressConfig),
    ) -> Result<(), ProgressConfigError> {
        let mut config = self.config.clone();
        change(&mut config);
        self.set_config(config)
    }

    /// 应用枚举或布尔字段的已知合法变更。
    fn change_config(&mut self, change: impl FnOnce(&mut ProgressConfig)) {
        let result = self.try_change_config(change);
        debug_assert!(result.is_ok());
    }

    /// 派生有限的目标比例，等端点范围固定为零。
    fn progress(&self) -> f32 {
        if self.max == self.min {
            0.0
        } else {
            ((f64::from(self.value) - f64::from(self.min))
                / (f64::from(self.max) - f64::from(self.min)))
            .clamp(0.0, 1.0) as f32
        }
    }

    /// 只有连续线形且存在主填充时才需要活动高光。
    fn active(&self) -> bool {
        self.config.kind == ProgressKind::Line
            && self.config.steps.is_none()
            && self.effective_status() == ProgressStatus::Active
            && self.progress() > 0.0
    }

    /// 仅默认尺寸按形态、字号及信息槽派生，显式尺寸保持宿主所有权。
    fn natural_size(&self) -> Vec2 {
        let explicit = self.style.preferred_size != DEFAULT_LINE_SIZE;
        let mut size = if explicit {
            self.style.preferred_size
        } else {
            match (self.config.kind, self.config.size) {
                (ProgressKind::Line, ProgressSize::Default) => DEFAULT_LINE_SIZE,
                (ProgressKind::Line, ProgressSize::Small) => Vec2::new(200.0, 20.0),
                (_, ProgressSize::Default) => Vec2::splat(120.0),
                (_, ProgressSize::Small) => Vec2::splat(60.0),
            }
        };
        if !explicit && self.config.kind == ProgressKind::Line {
            let font_size = if self.style.font_size.is_finite() {
                self.style.font_size.clamp(1.0, 512.0)
            } else {
                14.0
            };
            let rail = self.config.stroke_width.unwrap_or(match self.config.size {
                ProgressSize::Default => 8.0,
                ProgressSize::Small => 6.0,
            });
            size.y = size.y.max(rail);
            if self.show_info() {
                let position = self.config.percent_position;
                if position.placement == ProgressInfoPlacement::Outer
                    && position.align == ProgressInfoAlign::Center
                {
                    size.y = size.y.max(rail + font_size * 1.3 + 4.0);
                } else if position.placement == ProgressInfoPlacement::Inner {
                    size.y = size.y.max(font_size + 8.0);
                } else {
                    size.y = size.y.max(font_size * 1.3);
                }
            }
        }
        Vec2::new(finite_size(size.x), finite_size(size.y))
    }

    /// 只应用解析后的样式差异，颜色变化不触发布局。
    fn apply_resolved_style(&mut self, style: ProgressBarStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }

    /// 原地应用声明式样式，保留当前值、配置和身份。
    pub(crate) fn set_declarative_style(&mut self, style: ProgressBarStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }

    /// 仅记录声明式字号来源，不接管 Rust 样式或修改配置；圆形来源变化时重绘固定信息槽。
    pub(crate) fn set_declarative_font_explicit(&mut self, explicit: bool) {
        if self.declarative_font_explicit != explicit {
            self.declarative_font_explicit = explicit;
            if self.config.kind != ProgressKind::Line && !self.rust_font_explicit {
                self.dirty = true;
            }
        }
    }

    /// 供声明式换肤识别调用方完整接管的样式。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

impl Widget for ProgressBar {
    fn invalidation(&self) -> crate::WidgetInvalidation {
        if self.layout_dirty {
            crate::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::WidgetInvalidation::Paint
        } else {
            crate::WidgetInvalidation::Clean
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.natural_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if !origin.x.is_finite() || !origin.y.is_finite() {
            return;
        }
        let size = self.natural_size();
        let size = Vec2::new(
            size.x.min(finite_size(max_size.x)),
            size.y.min(finite_size(max_size.y)),
        );
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        self.render_progress(renderer);
    }

    fn handle_event(&mut self, context: &mut EventContext<'_>, event: &UiEvent) {
        if context.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            if self.motion.advance(
                self.progress(),
                self.active(),
                self.config.animate,
                *delta_seconds,
                context.motion_theme(),
            ) {
                self.dirty = true;
            }
            return;
        }
        let before = self.tooltip_hovered;
        if !context.is_window_focused() {
            self.tooltip_hovered = false;
        } else {
            match &event.kind {
                UiEventKind::Pointer(pointer) => match pointer.kind {
                    PointerEventKind::Leave | PointerEventKind::Cancel => {
                        self.tooltip_hovered = false
                    }
                    PointerEventKind::Enter | PointerEventKind::Move => {
                        self.tooltip_hovered = self.small_circle_info()
                            && pointer.position.x >= self.bounds.min.x
                            && pointer.position.x <= self.bounds.max.x
                            && pointer.position.y >= self.bounds.min.y
                            && pointer.position.y <= self.bounds.max.y;
                    }
                    _ => {}
                },
                UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out => {
                    self.tooltip_hovered = false
                }
                _ => {}
            }
        }
        if before != self.tooltip_hovered {
            self.dirty = true;
            context.request_paint();
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        let colors = (
            theme.palette.success,
            theme.palette.danger,
            theme.palette.on_accent,
        );
        let tooltip_style = SliderStyle::from_theme(theme);
        if (self.tooltip_background, self.tooltip_foreground)
            != (
                tooltip_style.tooltip_background,
                tooltip_style.tooltip_text_color,
            )
        {
            self.tooltip_background = tooltip_style.tooltip_background;
            self.tooltip_foreground = tooltip_style.tooltip_text_color;
            if self.tooltip_visible() {
                self.dirty = true;
            }
        }
        if (self.success_color, self.exception_color, self.on_accent) != colors {
            (self.success_color, self.exception_color, self.on_accent) = colors;
            self.dirty = true;
        }
        self.dirty |= self.motion.apply_theme(self.progress(), theme.motion);
        if self.theme_managed {
            let mut style = ProgressBarStyle::from_theme(theme);
            if let Some(customize) = self.theme_style {
                customize(theme, &mut style);
            }
            self.apply_resolved_style(style);
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: {

        self.motion
            .needs_frame(self.progress(), self.active(), self.config.animate)
    
},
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
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for ProgressBar {

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.tooltip_visible()
            .then(|| super::overlay::OverlayDescriptor {
                kind: super::overlay::OverlayKind::CustomTransient,
                bounds: self.tooltip_rect(),
                pointer_policy: super::overlay::OverlayPointerPolicy::PassThrough,
                dismiss_policy: super::overlay::OverlayDismissPolicy::MANUAL,
                focus_scope: false,
                portal: false,
                creates_stacking_context: false,
            })
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        if valid_rect(viewport) && self.tooltip_viewport != viewport {
            self.tooltip_viewport = viewport;
            if self.tooltip_visible() {
                self.dirty = true;
            }
        }
    }

    fn overlay_escapes_parent_clip(&self) -> bool {
        true
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        self.render_tooltip(renderer);
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for ProgressBar {

    fn semantics(&self) -> WidgetSemantics {
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("unlimited built-in semantics")
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::ProgressIndicator,
            value: Some(budget.copy_text(&format!("{:.0}%", self.percent()))?),
            label: self
                .config
                .info_text
                .as_deref()
                .map(|text| budget.copy_text(text))
                .transpose()?,
            description: Some(budget.copy_text(&crate::locale::current_text(
                match self.effective_status() {
                    ProgressStatus::Exception => crate::UiTextKey::ProgressStatusException,
                    ProgressStatus::Success => crate::UiTextKey::ProgressStatusSuccess,
                    ProgressStatus::Active => crate::UiTextKey::ProgressStatusActive,
                    _ => crate::UiTextKey::ProgressStatusDefault,
                },
            ))?),
            read_only: true,
            value_min: Some(f64::from(self.min)),
            value_max: Some(f64::from(self.max)),
            ..WidgetSemantics::default()
        })
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }
}

impl crate::widgets::widget::WidgetSurface for ProgressBar {

    fn arrange_in_slot(&mut self, rect: Rect) {
        if valid_rect(rect) && self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }
}

/// 兼容的八字段外观配置；扩展能力与资源预算由 ProgressConfig 持有。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProgressBarStyle {
    /// 未完成轨道颜色。
    pub background: Color32,
    /// 未显式覆盖颜色时的已完成轨道颜色。
    pub fill_color: Color32,
    /// 可选轨道边框颜色。
    pub border_color: Option<Color32>,
    /// 轨道边框宽度。
    pub border_width: f32,
    /// 信息文字颜色。
    pub text_color: Color32,
    /// 信息字号。
    pub font_size: f32,
    /// 理想尺寸；默认值随形态和尺寸档位派生。
    pub preferred_size: Vec2,
    /// 兼容的信息开关，config.show_info 显式值优先。
    pub show_value: bool,
}

impl Default for ProgressBarStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::dark())
    }
}

impl ProgressBarStyle {
    /// 从共享语义色和排版令牌生成样式快照，不增加主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            background: theme.palette.field,
            fill_color: theme.palette.accent,
            border_color: None,
            border_width: 0.0,
            text_color: theme.palette.text,
            font_size: theme.typography.text.font_size,
            preferred_size: DEFAULT_LINE_SIZE,
            show_value: true,
        }
    }

    /// 比较固定尺寸、排版及信息槽；颜色变化只请求重绘。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.font_size == other.font_size
            && self.preferred_size == other.preferred_size
            && self.show_value == other.show_value
    }
}

/// 范围必须有限且按顺序，允许相等端点。
fn valid_range(min: f32, max: f32) -> bool {
    min.is_finite() && max.is_finite() && min <= max
}

/// 将样式和布局尺寸限制为有限的非负值，避免无界顶点与浮点溢出。
fn finite_size(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1_000_000.0)
    } else if value == f32::INFINITY {
        1_000_000.0
    } else {
        0.0
    }
}

/// 只接受位置、差值和方向全部有效的布局矩形。
fn valid_rect(rect: Rect) -> bool {
    rect.min.x.is_finite()
        && rect.min.y.is_finite()
        && rect.max.x.is_finite()
        && rect.max.y.is_finite()
        && rect.width().is_finite()
        && rect.height().is_finite()
        && rect.width() >= 0.0
        && rect.height() >= 0.0
}

#[cfg(test)]
mod normalization_tests {
    use super::*;
    #[test]
    fn normalization_matches_setter_without_mutation() {
        let mut progress = ProgressBar::new(-2., 10.);
        for requested in [-10., -1., 0.5, 4.4, 20.] {
            let before = progress.value();
            let normalized = progress.normalize_value(requested);
            assert_eq!(progress.value(), before);
            progress.set_value(requested);
            assert_eq!(progress.value(), normalized);
        }
    }
}
