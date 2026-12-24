//! 徽标数控件：在内容右上角显示数量或圆点，也可独立显示语义状态。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInvalidation, WidgetRef, estimate_text_size};
use crate::{
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// Badge 当前展示的指示器类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeIndicator {
    Count(u64),
    Dot,
    Status(BadgeStatus),
}

/// 数字徽标的尺寸。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BadgeSize {
    #[default]
    Medium,
    Small,
}

/// 状态点的语义。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeStatus {
    Success,
    Processing,
    Default,
    Error,
    Warning,
}

/// 保留徽标展示状态，可包裹一个内容控件或独立显示状态信息。
///
/// 数量和圆点会覆盖在内容右上角；状态模式则作为“状态点 + 文本”的独立控件显示。
pub struct Badge {
    id: WidgetId,
    indicator: BadgeIndicator,
    content: Option<WidgetRef>,
    status_text: String,
    show_zero: bool,
    overflow_count: u64,
    size: BadgeSize,
    offset: Vec2,
    custom_color: Option<Color32>,
    style: BadgeStyle,
    bounds: Rect,
    indicator_bounds: Rect,
    text_origin: Vec2,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Badge {
    /// 创建数字徽标；数量为 0 时默认隐藏。
    pub fn new(count: u64) -> Self {
        Self::themed(BadgeIndicator::Count(count), String::new())
    }

    /// 创建不显示数字的圆点徽标。
    pub fn dot() -> Self {
        Self::themed(BadgeIndicator::Dot, String::new())
    }

    /// 创建带可选说明文字的语义状态点。
    pub fn status(status: BadgeStatus, text: impl Into<String>) -> Self {
        Self::themed(BadgeIndicator::Status(status), text.into())
    }

    fn themed(indicator: BadgeIndicator, status_text: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            indicator,
            content: None,
            status_text,
            show_zero: false,
            overflow_count: 99,
            size: BadgeSize::Medium,
            offset: Vec2::ZERO,
            custom_color: None,
            style: BadgeStyle::from_theme(&Theme::default()),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            indicator_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            text_origin: Vec2::ZERO,
            theme_managed: true,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn indicator(&self) -> BadgeIndicator {
        self.indicator
    }

    pub fn count(&self) -> Option<u64> {
        match self.indicator {
            BadgeIndicator::Count(count) => Some(count),
            BadgeIndicator::Dot | BadgeIndicator::Status(_) => None,
        }
    }

    /// 静默切换为数字徽标；数值改变时请求布局与绘制。
    pub fn set_count(&mut self, count: u64) {
        if self.indicator != BadgeIndicator::Count(count) {
            self.indicator = BadgeIndicator::Count(count);
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 静默切换为圆点徽标，并在模式变化时重新布局。
    pub fn set_dot(&mut self) {
        if self.indicator != BadgeIndicator::Dot {
            self.indicator = BadgeIndicator::Dot;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 静默切换语义状态点与文本；模式或文字改变时布局，同占位的状态颜色只重绘。
    pub fn set_status(&mut self, status: BadgeStatus, text: impl Into<String>) {
        let text = text.into();
        if self.indicator != BadgeIndicator::Status(status) || self.status_text != text {
            let layout_changed =
                !matches!(self.indicator, BadgeIndicator::Status(_)) || self.status_text != text;
            self.indicator = BadgeIndicator::Status(status);
            self.status_text = text;
            self.dirty = true;
            // Processing 的外环在 render 内绘制，不改变原状态点与文字的布局占位。
            self.layout_dirty |= layout_changed;
        }
    }

    pub fn status_text(&self) -> &str {
        &self.status_text
    }

    /// 静默更新状态文字，并在变化时重新布局。
    pub fn set_status_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.status_text != text {
            self.status_text = text;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn show_zero(&self) -> bool {
        self.show_zero
    }

    /// 设置零计数是否显示；变化时重新计算徽标占位。
    pub fn set_show_zero(&mut self, show_zero: bool) {
        if self.show_zero != show_zero {
            self.show_zero = show_zero;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn overflow_count(&self) -> u64 {
        self.overflow_count
    }

    /// 设置数字封顶显示阈值；变化时重新测量徽标文字。
    pub fn set_overflow_count(&mut self, overflow_count: u64) {
        if self.overflow_count != overflow_count {
            self.overflow_count = overflow_count;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前尺寸等级。
    pub fn size(&self) -> BadgeSize {
        self.size
    }

    /// 切换数字徽标尺寸，并在变化时请求布局与绘制。
    pub fn set_size(&mut self, size: BadgeSize) {
        if self.size != size {
            self.size = size;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn offset(&self) -> Vec2 {
        self.offset
    }

    /// 设置相对内容右上角的 `(x, y)` 位移。
    pub fn set_offset(&mut self, offset: Vec2) {
        if self.offset != offset {
            self.offset = offset;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn color(&self) -> Option<Color32> {
        self.custom_color
    }

    /// 覆盖数字、圆点或状态点的语义颜色；传入 `None` 恢复主题颜色。
    pub fn set_color(&mut self, color: Option<Color32>) {
        if self.custom_color != color {
            self.custom_color = color;
            self.dirty = true;
        }
    }

    /// 返回当前保留内容的不可变引用。
    pub fn content(&self) -> Option<&dyn Widget> {
        self.content.as_deref()
    }

    pub fn content_mut(&mut self) -> Option<&mut dyn Widget> {
        self.content
            .as_mut()
            .map(|content| content.as_mut() as &mut dyn Widget)
    }

    /// 替换被包裹的内容子树，并请求布局与绘制。
    pub fn set_content(&mut self, content: WidgetRef) {
        self.content = Some(content);
        self.dirty = true;
        self.layout_dirty = true;
    }

    /// 移出并返回内容子树；确有内容时请求布局与绘制。
    pub fn clear_content(&mut self) -> Option<WidgetRef> {
        let content = self.content.take();
        if content.is_some() {
            self.dirty = true;
            self.layout_dirty = true;
        }
        content
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &BadgeStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut BadgeStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 返回最近一次布局得到的徽标矩形。
    pub fn indicator_bounds(&self) -> Rect {
        self.indicator_bounds
    }

    /// 返回数字徽标实际显示的文字，包括封顶后的 `99+`；非数字或隐藏时返回 `None`。
    pub fn display_text(&self) -> Option<String> {
        let BadgeIndicator::Count(count) = self.indicator else {
            return None;
        };
        if count == 0 && !self.show_zero {
            return None;
        }
        if count > self.overflow_count {
            Some(format!("{}+", self.overflow_count))
        } else {
            Some(count.to_string())
        }
    }

    fn indicator_visible(&self) -> bool {
        !matches!(self.indicator, BadgeIndicator::Count(0)) || self.show_zero
    }

    fn current_font_size(&self) -> f32 {
        match self.size {
            BadgeSize::Medium => self.style.font_size,
            BadgeSize::Small => self.style.small_font_size,
        }
    }

    fn count_indicator_size(&self) -> Vec2 {
        let height = match self.size {
            BadgeSize::Medium => self.style.indicator_height,
            BadgeSize::Small => self.style.small_indicator_height,
        };
        let text_width = self
            .display_text()
            .map(|text| estimate_text_size(&text, self.current_font_size()).x)
            .unwrap_or(0.0);
        Vec2::new(
            height.max(text_width + self.style.horizontal_padding * 2.0),
            height,
        )
    }

    fn standalone_preferred_size(&self) -> Vec2 {
        if !self.indicator_visible() {
            return Vec2::ZERO;
        }
        match self.indicator {
            BadgeIndicator::Count(_) => self.count_indicator_size(),
            BadgeIndicator::Dot => Vec2::splat(self.style.dot_size),
            BadgeIndicator::Status(_) => {
                let text = if self.status_text.is_empty() {
                    Vec2::ZERO
                } else {
                    estimate_text_size(&self.status_text, self.style.status_font_size)
                };
                let gap = if text.x > 0.0 {
                    self.style.status_text_gap
                } else {
                    0.0
                };
                Vec2::new(
                    self.style.status_size + gap + text.x,
                    self.style.status_size.max(text.y),
                )
            }
        }
    }

    fn indicator_size(&self) -> Vec2 {
        match self.indicator {
            BadgeIndicator::Count(_) => self.count_indicator_size(),
            BadgeIndicator::Dot | BadgeIndicator::Status(_) => {
                let diameter = match self.indicator {
                    BadgeIndicator::Dot => self.style.dot_size,
                    BadgeIndicator::Status(_) => self.style.status_size,
                    BadgeIndicator::Count(_) => unreachable!(),
                };
                Vec2::splat(diameter)
            }
        }
    }

    fn indicator_color(&self) -> Color32 {
        self.custom_color.unwrap_or(match self.indicator {
            BadgeIndicator::Count(_) | BadgeIndicator::Dot => self.style.count_color,
            BadgeIndicator::Status(status) => match status {
                BadgeStatus::Success => self.style.success_color,
                BadgeStatus::Processing => self.style.processing_color,
                BadgeStatus::Default => self.style.default_color,
                BadgeStatus::Error => self.style.error_color,
                BadgeStatus::Warning => self.style.warning_color,
            },
        })
    }

    fn layout_indicator(&mut self) {
        if !self.indicator_visible() {
            self.indicator_bounds = Rect::from_min_max(self.bounds.min, self.bounds.min);
            self.text_origin = self.bounds.min;
            return;
        }

        if self.content.is_some() {
            let size = self.indicator_size();
            let center = Vec2::new(self.bounds.max.x, self.bounds.min.y) + self.offset;
            self.indicator_bounds = Rect::from_min_max(center - size * 0.5, center + size * 0.5);
        } else {
            let size = match self.indicator {
                BadgeIndicator::Status(_) => Vec2::splat(self.style.status_size),
                _ => self.indicator_size(),
            };
            let center = match self.indicator {
                BadgeIndicator::Status(_) => Vec2::new(
                    self.bounds.min.x + size.x * 0.5,
                    self.bounds.min.y + self.bounds.height() * 0.5,
                ),
                _ => self.bounds.min + size * 0.5,
            };
            self.indicator_bounds = Rect::from_min_max(center - size * 0.5, center + size * 0.5);
        }

        self.text_origin = match self.indicator {
            BadgeIndicator::Count(_) => {
                let text = self.display_text().unwrap_or_default();
                let text_size = estimate_text_size(&text, self.current_font_size());
                Vec2::new(
                    self.indicator_bounds.min.x
                        + (self.indicator_bounds.width() - text_size.x) * 0.5,
                    self.indicator_bounds.min.y
                        + (self.indicator_bounds.height() - text_size.y) * 0.5,
                )
            }
            BadgeIndicator::Status(_) => Vec2::new(
                self.indicator_bounds.max.x + self.style.status_text_gap,
                self.bounds.min.y
                    + (self.bounds.height()
                        - estimate_text_size(&self.status_text, self.style.status_font_size).y)
                        * 0.5,
            ),
            BadgeIndicator::Dot => self.indicator_bounds.min,
        };
    }
}

impl Widget for Badge {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.content
            .as_ref()
            .map(|content| content.preferred_size())
            .unwrap_or_else(|| self.standalone_preferred_size())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let new_bounds = if let Some(content) = self.content.as_mut() {
            let preferred = content.preferred_size();
            let size = Vec2::new(
                preferred.x.min(max_size.x.max(0.0)),
                preferred.y.min(max_size.y.max(0.0)),
            );
            content.arrange(Rect::from_min_max(origin, origin + size));
            content.bounds()
        } else {
            let preferred = self.standalone_preferred_size();
            let size = Vec2::new(
                preferred.x.min(max_size.x.max(0.0)),
                preferred.y.min(max_size.y.max(0.0)),
            );
            Rect::from_min_max(origin, origin + size)
        };

        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.layout_indicator();
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if let Some(content) = &self.content {
            renderer.render_widget(content.as_ref());
        }
        if !self.indicator_visible() {
            return;
        }

        let color = self.indicator_color();
        match self.indicator {
            BadgeIndicator::Count(_) => {
                renderer.draw_rounded_rect(
                    self.indicator_bounds,
                    CornerRadii::same(self.indicator_bounds.height() * 0.5),
                    Some(color),
                    self.style
                        .border_color
                        .map(|border| StrokeStyle::new(border, self.style.border_width)),
                );
                if let Some(text) = self.display_text() {
                    renderer.draw_text(
                        self.text_origin,
                        &text,
                        self.style.text_color,
                        self.current_font_size(),
                        None,
                    );
                }
            }
            BadgeIndicator::Dot => {
                renderer.draw_circle(
                    rect_center(self.indicator_bounds),
                    self.indicator_bounds.width() * 0.5,
                    Some(color),
                    self.style
                        .border_color
                        .map(|border| StrokeStyle::new(border, self.style.border_width)),
                );
            }
            BadgeIndicator::Status(status) => {
                if status == BadgeStatus::Processing {
                    let ring = Color32::from_rgba_unmultiplied(
                        color.r(),
                        color.g(),
                        color.b(),
                        self.style.processing_ring_alpha,
                    );
                    renderer.draw_circle(
                        rect_center(self.indicator_bounds),
                        self.indicator_bounds.width() * 0.5 + self.style.processing_ring_width,
                        None,
                        Some(StrokeStyle::new(ring, self.style.processing_ring_width)),
                    );
                }
                renderer.draw_circle(
                    rect_center(self.indicator_bounds),
                    self.indicator_bounds.width() * 0.5,
                    Some(color),
                    None,
                );
                if !self.status_text.is_empty() {
                    renderer.draw_text(
                        self.text_origin,
                        &self.status_text,
                        self.style.status_text_color,
                        self.style.status_font_size,
                        None,
                    );
                }
            }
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
        if let Some(content) = self.content.as_mut() {
            content.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(content) = &self.content {
            visitor(content.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(content) = &mut self.content {
            visitor(content.as_mut());
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(BadgeStyle::from_theme(theme));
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
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for Badge {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let size = if let Some(content) = self.content.as_ref() {
            content.measure_with(input)
        } else {
            let mut pref = self.standalone_preferred_size();
            pref.x = input.known_outer_size[0].unwrap_or(pref.x);
            pref.y = input.known_outer_size[1].unwrap_or(pref.y);
            input.constraints.constrain(pref)
        };
        size
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        let new_bounds = if let Some(content) = self.content.as_mut() {
            content.arrange_in_slot(rect);
            content.bounds()
        } else {
            rect
        };
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.layout_indicator();
        self.layout_dirty = false;
    }
}

/// Badge 的视觉配置，尺寸命名与 Ant Design Badge 的设计令牌保持对应。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BadgeStyle {
    pub count_color: Color32,
    pub text_color: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub success_color: Color32,
    pub processing_color: Color32,
    pub default_color: Color32,
    pub error_color: Color32,
    pub warning_color: Color32,
    pub status_text_color: Color32,
    pub indicator_height: f32,
    pub small_indicator_height: f32,
    pub horizontal_padding: f32,
    pub dot_size: f32,
    pub status_size: f32,
    pub status_text_gap: f32,
    pub font_size: f32,
    pub small_font_size: f32,
    pub status_font_size: f32,
    pub processing_ring_width: f32,
    pub processing_ring_alpha: u8,
}

impl BadgeStyle {
    /// 从主题解析数字、圆点与状态徽标的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            count_color: palette.danger,
            text_color: Color32::white(),
            border_color: Some(palette.surface),
            border_width: 1.0,
            success_color: palette.success,
            processing_color: palette.accent,
            default_color: palette.muted,
            error_color: palette.danger,
            warning_color: palette.warning,
            status_text_color: palette.text,
            indicator_height: 20.0,
            small_indicator_height: 14.0,
            horizontal_padding: 6.0,
            dot_size: 6.0,
            status_size: 6.0,
            status_text_gap: 8.0,
            font_size: 12.0,
            small_font_size: 11.0,
            status_font_size: 14.0,
            processing_ring_width: 2.0,
            processing_ring_alpha: 100,
        }
    }
}

impl Default for BadgeStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn rect_center(rect: Rect) -> Vec2 {
    (rect.min + rect.max) * 0.5
}

/// 缎带相对内容的水平位置。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BadgeRibbonPlacement {
    Start,
    #[default]
    End,
}

/// 覆盖在内容顶部边缘的缎带型徽标。
pub struct BadgeRibbon {
    id: WidgetId,
    content: WidgetRef,
    text: String,
    placement: BadgeRibbonPlacement,
    custom_color: Option<Color32>,
    style: BadgeRibbonStyle,
    bounds: Rect,
    indicator_bounds: Rect,
    text_origin: Vec2,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl BadgeRibbon {
    /// 创建包裹指定内容的文字缎带，初始使用默认主题与起始侧位置。
    pub fn new(text: impl Into<String>, content: WidgetRef) -> Self {
        Self {
            id: Uuid::new_v4(),
            content,
            text: text.into(),
            placement: BadgeRibbonPlacement::End,
            custom_color: None,
            style: BadgeRibbonStyle::from_theme(&Theme::default()),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            indicator_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            text_origin: Vec2::ZERO,
            theme_managed: true,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 返回当前文本内容。
    pub fn text(&self) -> &str {
        &self.text
    }

    /// 静默更新缎带文字；变化时重新布局。
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.text != text {
            self.text = text;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn placement(&self) -> BadgeRibbonPlacement {
        self.placement
    }

    /// 设置缎带位于内容的起始侧或结束侧，并重新布局。
    pub fn set_placement(&mut self, placement: BadgeRibbonPlacement) {
        if self.placement != placement {
            self.placement = placement;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn color(&self) -> Option<Color32> {
        self.custom_color
    }

    /// 静默设置缎带显式颜色；None 恢复主题颜色，仅请求绘制。
    pub fn set_color(&mut self, color: Option<Color32>) {
        if self.custom_color != color {
            self.custom_color = color;
            self.dirty = true;
        }
    }

    /// 返回当前保留内容的不可变引用。
    pub fn content(&self) -> &dyn Widget {
        self.content.as_ref()
    }

    pub fn content_mut(&mut self) -> &mut dyn Widget {
        self.content.as_mut()
    }

    /// 替换缎带包裹的内容并请求布局与绘制。
    pub fn set_content(&mut self, content: WidgetRef) {
        self.content = content;
        self.dirty = true;
        self.layout_dirty = true;
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &BadgeRibbonStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut BadgeRibbonStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 返回最近一次布局得到的徽标矩形。
    pub fn indicator_bounds(&self) -> Rect {
        self.indicator_bounds
    }

    fn background_color(&self) -> Color32 {
        self.custom_color.unwrap_or(self.style.background_color)
    }

    fn layout_indicator(&mut self) {
        let text_size = estimate_text_size(&self.text, self.style.font_size);
        let width = (text_size.x + self.style.horizontal_padding * 2.0).max(self.style.min_width);
        let y = self.bounds.min.y + self.style.inset;
        let (min_x, max_x) = match self.placement {
            BadgeRibbonPlacement::Start => {
                let min_x = self.bounds.min.x - self.style.overhang;
                (min_x, min_x + width)
            }
            BadgeRibbonPlacement::End => {
                let max_x = self.bounds.max.x + self.style.overhang;
                (max_x - width, max_x)
            }
        };
        self.indicator_bounds =
            Rect::from_min_max(Vec2::new(min_x, y), Vec2::new(max_x, y + self.style.height));
        self.text_origin = Vec2::new(
            self.indicator_bounds.min.x + (self.indicator_bounds.width() - text_size.x) * 0.5,
            self.indicator_bounds.min.y + (self.indicator_bounds.height() - text_size.y) * 0.5,
        );
    }

    fn fold_points(&self) -> [Vec2; 3] {
        match self.placement {
            BadgeRibbonPlacement::Start => [
                Vec2::new(self.bounds.min.x, self.indicator_bounds.max.y),
                Vec2::new(self.indicator_bounds.min.x, self.indicator_bounds.max.y),
                Vec2::new(
                    self.bounds.min.x,
                    self.indicator_bounds.max.y + self.style.fold_size,
                ),
            ],
            BadgeRibbonPlacement::End => [
                Vec2::new(self.bounds.max.x, self.indicator_bounds.max.y),
                Vec2::new(self.indicator_bounds.max.x, self.indicator_bounds.max.y),
                Vec2::new(
                    self.bounds.max.x,
                    self.indicator_bounds.max.y + self.style.fold_size,
                ),
            ],
        }
    }
}

impl Widget for BadgeRibbon {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.content.preferred_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.content
            .arrange(Rect::from_min_max(origin, origin + max_size));
        let new_bounds = self.content.bounds();
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.layout_indicator();
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.render_widget(self.content.as_ref());
        let color = self.background_color();
        renderer.draw_rounded_rect(
            self.indicator_bounds,
            CornerRadii::same(self.style.corner_radius),
            Some(color),
            None,
        );
        renderer.draw_polygon_aa(
            &self.fold_points(),
            Some(darken(color, self.style.fold_darkening)),
            None,
        );
        if !self.text.is_empty() {
            renderer.draw_text(
                self.text_origin,
                &self.text,
                self.style.text_color,
                self.style.font_size,
                None,
            );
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
        self.content.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.content.as_ref());
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.content.as_mut());
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(BadgeRibbonStyle::from_theme(theme));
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
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for BadgeRibbon {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        self.content.measure_with(input)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.content.arrange_in_slot(rect);
        let new_bounds = self.content.bounds();
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.layout_indicator();
        self.layout_dirty = false;
    }
}

/// 缎带型 Badge 的视觉配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BadgeRibbonStyle {
    pub background_color: Color32,
    pub text_color: Color32,
    pub height: f32,
    pub min_width: f32,
    pub horizontal_padding: f32,
    pub font_size: f32,
    pub inset: f32,
    pub overhang: f32,
    pub fold_size: f32,
    pub fold_darkening: f32,
    pub corner_radius: f32,
}

impl BadgeRibbonStyle {
    /// 从主题解析缎带徽标的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            background_color: theme.palette.accent,
            text_color: Color32::white(),
            height: 24.0,
            min_width: 48.0,
            horizontal_padding: 10.0,
            font_size: 12.0,
            inset: 8.0,
            overhang: 8.0,
            fold_size: 8.0,
            fold_darkening: 0.68,
            corner_radius: 2.0,
        }
    }
}

impl Default for BadgeRibbonStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn darken(color: Color32, factor: f32) -> Color32 {
    let factor = factor.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (color.r() as f32 * factor).round() as u8,
        (color.g() as f32 * factor).round() as u8,
        (color.b() as f32 * factor).round() as u8,
        color.a(),
    )
}

impl Badge {
    declarative_style_methods!(BadgeStyle);
}

impl BadgeStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.indicator_height == other.indicator_height
            && self.small_indicator_height == other.small_indicator_height
            && self.horizontal_padding == other.horizontal_padding
            && self.dot_size == other.dot_size
            && self.status_size == other.status_size
            && self.status_text_gap == other.status_text_gap
            && self.font_size == other.font_size
            && self.small_font_size == other.small_font_size
            && self.status_font_size == other.status_font_size
            && self.processing_ring_width == other.processing_ring_width
            && self.processing_ring_alpha == other.processing_ring_alpha
    }
}

impl BadgeRibbon {
    fn apply_resolved_style(&mut self, style: BadgeRibbonStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: BadgeRibbonStyle) {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.apply_resolved_style(style);
    }
}

impl BadgeRibbonStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.height == other.height
            && self.min_width == other.min_width
            && self.horizontal_padding == other.horizontal_padding
            && self.font_size == other.font_size
            && self.inset == other.inset
            && self.overhang == other.overhang
            && self.fold_size == other.fold_size
            && self.fold_darkening == other.fold_darkening
            && self.corner_radius == other.corner_radius
    }
}

impl Badge {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

impl BadgeRibbon {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{Button, Widget};

    #[test]
    fn count_hides_zero_and_caps_overflow() {
        let mut badge = Badge::new(0);
        assert_eq!(badge.display_text(), None);

        badge.set_show_zero(true);
        assert_eq!(badge.display_text().as_deref(), Some("0"));

        badge.set_count(100);
        assert_eq!(badge.display_text().as_deref(), Some("99+"));
        badge.set_overflow_count(9);
        assert_eq!(badge.display_text().as_deref(), Some("9+"));
    }

    #[test]
    fn wrapped_badge_positions_indicator_at_content_top_right_with_offset() {
        let mut badge = Badge::new(5);
        badge.set_content(Box::new(Button::new("Inbox")));
        badge.set_offset(Vec2::new(4.0, -2.0));
        badge.layout(Vec2::new(20.0, 30.0), Vec2::new(120.0, 40.0));

        let indicator = badge.indicator_bounds();
        assert_eq!(rect_center(indicator).x, badge.bounds().max.x + 4.0);
        assert_eq!(rect_center(indicator).y, badge.bounds().min.y - 2.0);
        assert!(badge.content().is_some());
    }

    #[test]
    fn status_badge_measures_dot_and_text() {
        let mut badge = Badge::status(BadgeStatus::Success, "Ready");
        let preferred = badge.preferred_size();
        assert!(preferred.x > badge.style().status_size);
        assert!(preferred.y >= badge.style().status_size);

        badge.layout(Vec2::ZERO, preferred);
        assert_eq!(
            rect_center(badge.indicator_bounds()).y,
            rect_center(badge.bounds()).y
        );
    }

    #[test]
    fn theme_updates_semantic_colors_without_replacing_custom_indicator_color() {
        let mut badge = Badge::status(BadgeStatus::Success, "Ready");
        let custom = Color32::from_rgb(12, 34, 56);
        badge.set_color(Some(custom));
        badge.apply_theme(&Theme::light());

        assert_eq!(badge.color(), Some(custom));
        assert_eq!(badge.style().success_color, Theme::light().palette.success);
        assert_eq!(badge.style().status_text_color, Theme::light().palette.text);
    }

    #[test]
    fn ribbon_overhangs_the_selected_content_edge() {
        let mut ribbon = BadgeRibbon::new("NEW", Box::new(Button::new("Content")));
        ribbon.layout(Vec2::new(20.0, 30.0), Vec2::new(120.0, 40.0));
        assert_eq!(
            ribbon.indicator_bounds().max.x,
            ribbon.bounds().max.x + ribbon.style().overhang
        );

        ribbon.set_placement(BadgeRibbonPlacement::Start);
        ribbon.layout(Vec2::new(20.0, 30.0), Vec2::new(120.0, 40.0));
        assert_eq!(
            ribbon.indicator_bounds().min.x,
            ribbon.bounds().min.x - ribbon.style().overhang
        );
    }
}
