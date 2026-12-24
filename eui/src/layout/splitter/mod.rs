//! 通用保留式分隔布局。面板尺寸属于视图状态，不是作者写入。
use super::{LayoutSupport, MeasureInput};
use crate::widgets::widget::{WidgetExt, WidgetSurface};
use crate::{
    EventContext, LayoutConstraints, PointerEventKind, Renderer, SemanticsRole, Theme, UiAction,
    UiActionKind, UiActionValue, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey,
    Widget, WidgetId, WidgetInvalidation, WidgetRef, WidgetSemantics, WidgetUpdate,
    renderer::StrokeStyle,
};
use math::{Color32, Rect, Vec2};
use uuid::Uuid;
mod panel;
mod solver;
pub use panel::{SplitterPanel, SplitterPanelConfig, SplitterSize};

pub const SPLITTER_MAX_PANELS: usize = 64;
const EPS: f32 = 0.0001;
fn empty_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}
fn extent(v: f32) -> f32 {
    if v.is_finite() { v.max(0.) } else { 0. }
}
fn contains(r: Rect, p: Vec2) -> bool {
    r.width() > 0.
        && r.height() > 0.
        && p.x >= r.min.x
        && p.x <= r.max.x
        && p.y >= r.min.y
        && p.y <= r.max.y
}

/// 分隔布局配置无法接受时的字段错误，修改前返回以保留有效状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitterError(pub &'static str);
impl std::fmt::Display for SplitterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for SplitterError {}

/// Splitter 面板横向或纵向排列的主轴方向。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SplitterOrientation {
    #[default]
    Horizontal,
    Vertical,
}
impl SplitterOrientation {
    pub fn parse(v: &str) -> Option<Self> {
        match v {
            "horizontal" => Some(Self::Horizontal),
            "vertical" => Some(Self::Vertical),
            _ => None,
        }
    }
}
/// 分隔条折叠按钮的自动、常显或隐藏策略。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SplitterCollapseIconMode {
    #[default]
    Auto,
    Always,
    Hidden,
}
impl SplitterCollapseIconMode {
    pub fn parse(v: &str) -> Option<Self> {
        match v {
            "auto" => Some(Self::Auto),
            "always" => Some(Self::Always),
            "hidden" => Some(Self::Hidden),
            _ => None,
        }
    }
}
/// 分隔条视觉、命中尺寸、焦点颜色与键盘步长配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitterStyle {
    pub preferred_size: Vec2,
    pub bar_size: f32,
    pub trigger_size: f32,
    pub grip_size: f32,
    pub keyboard_step: f32,
    pub bar_color: Color32,
    pub hover_color: Color32,
    pub active_color: Color32,
    pub grip_color: Color32,
    pub focus_color: Color32,
}
impl Default for SplitterStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}
impl SplitterStyle {
    pub fn from_theme(t: &Theme) -> Self {
        Self {
            preferred_size: Vec2::new(400., 200.),
            bar_size: 1.,
            trigger_size: 8.,
            grip_size: 28.,
            keyboard_step: 10.,
            bar_color: t.palette.border,
            hover_color: t.palette.accent,
            active_color: t.palette.accent,
            grip_color: t.palette.muted,
            focus_color: t.palette.accent,
        }
    }
    fn normalize(&mut self) {
        self.preferred_size =
            Vec2::new(extent(self.preferred_size.x), extent(self.preferred_size.y));
        self.bar_size = extent(self.bar_size);
        self.trigger_size = extent(self.trigger_size).max(self.bar_size);
        self.grip_size = extent(self.grip_size);
        self.keyboard_step = if self.keyboard_step.is_finite() && self.keyboard_step > 0. {
            self.keyboard_step
        } else {
            10.
        };
    }
}
/// 一次分隔条手势的基线、尺寸限制和候选；取消恢复原尺寸与折叠状态。
#[derive(Clone)]
struct Lease {
    separator: usize,
    origin: f32,
    baseline: Vec<f32>,
    collapsed: Vec<bool>,
    candidate: Vec<f32>,
    low: Vec<f32>,
    high: Vec<f32>,
    key: Option<UiKey>,
}
/// 分隔条或折叠按钮的局部命中结果，定位到当前面板边界。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Bar(usize),
    Collapse(usize, bool),
}

/// 保留多面板正文、尺寸和折叠状态的通用分隔容器。
/// 指针/键盘租约保存基线与候选，确认或取消后统一结束手势；宿主负责作品命令。
pub struct Splitter {
    id: WidgetId,
    panels: Vec<SplitterPanel>,
    sizes: Vec<f32>,
    low: Vec<f32>,
    high: Vec<f32>,
    bounds: Rect,
    last_total: f32,
    suspended_sizes: Option<Vec<f32>>,
    orientation: SplitterOrientation,
    lazy: bool,
    enabled: bool,
    icons: SplitterCollapseIconMode,
    label: Option<String>,
    style: SplitterStyle,
    theme_managed: bool,
    declarative_managed: bool,
    hovered: Option<Hit>,
    active: usize,
    focused: bool,
    focus_visible: bool,
    enter_down: bool,
    key_repeat: bool,
    release_pending: bool,
    lease: Option<Lease>,
    pressed_button: Option<(usize, bool)>,
    queued: Vec<UiAction>,
    dirty: bool,
    layout_dirty: bool,
}
impl Default for Splitter {
    fn default() -> Self {
        Self::new()
    }
}
impl Splitter {
    /// 创建由主题管理的空分隔布局。
    pub fn new() -> Self {
        let mut v = Self::with_style(Default::default());
        v.theme_managed = true;
        v
    }
    /// 归一化显式样式并创建空分隔布局，初始不包含面板或手势租约。
    pub fn with_style(mut style: SplitterStyle) -> Self {
        style.normalize();
        Self {
            id: Uuid::new_v4(),
            panels: vec![],
            sizes: vec![],
            low: vec![],
            high: vec![],
            bounds: empty_rect(),
            last_total: 0.,
            suspended_sizes: None,
            orientation: Default::default(),
            lazy: false,
            enabled: true,
            icons: Default::default(),
            label: None,
            style,
            theme_managed: false,
            declarative_managed: false,
            hovered: None,
            active: 0,
            focused: false,
            focus_visible: false,
            enter_down: false,
            key_repeat: false,
            release_pending: false,
            lease: None,
            pressed_button: None,
            queued: vec![],
            dirty: true,
            layout_dirty: true,
        }
    }
    pub fn id(&self) -> WidgetId {
        self.id
    }
    pub fn panels(&self) -> &[SplitterPanel] {
        &self.panels
    }
    pub fn panel(&self, index: usize) -> Option<&SplitterPanel> {
        self.panels.get(index)
    }
    pub fn panel_mut(&mut self, index: usize) -> Option<&mut SplitterPanel> {
        self.panels.get_mut(index)
    }
    pub fn sizes(&self) -> &[f32] {
        &self.sizes
    }
    pub fn is_dragging(&self) -> bool {
        self.lease.is_some()
    }
    /// 读取当前手势候选尺寸；没有活动租约时返回 None。
    pub fn preview_sizes(&self) -> Option<&[f32]> {
        self.lease.as_ref().map(|l| l.candidate.as_slice())
    }
    pub fn collapsed(&self) -> Vec<bool> {
        self.panels.iter().map(|p| p.collapsed).collect()
    }
    pub fn orientation(&self) -> SplitterOrientation {
        self.orientation
    }
    pub fn is_lazy(&self) -> bool {
        self.lazy
    }
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    pub fn collapse_icon_mode(&self) -> SplitterCollapseIconMode {
        self.icons
    }
    pub fn semantics_label(&self) -> Option<&str> {
        self.label.as_deref()
    }
    pub fn style(&self) -> &SplitterStyle {
        &self.style
    }
    /// 退役当前手势后取得显式样式借用，退出主题/声明式托管并使布局失效。
    pub fn style_mut(&mut self) -> &mut SplitterStyle {
        self.retire();
        self.theme_managed = false;
        self.declarative_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }
    /// 应用显式样式并退出主题/声明式托管，按统一路径退役手势和归一化尺寸。
    pub fn set_style(&mut self, style: SplitterStyle) {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.apply_style(style);
    }
    pub(crate) fn set_declarative_style(&mut self, style: SplitterStyle) {
        self.theme_managed = true;
        self.declarative_managed = true;
        self.apply_style(style);
    }
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.theme_managed && !self.declarative_managed
    }
    fn apply_style(&mut self, mut s: SplitterStyle) {
        s.normalize();
        if self.style == s {
            return;
        }
        let geometry = self.style.preferred_size != s.preferred_size
            || self.style.bar_size != s.bar_size
            || self.style.trigger_size != s.trigger_size
            || self.style.grip_size != s.grip_size;
        if geometry {
            self.retire();
            self.layout_dirty = true;
        }
        self.style = s;
        self.dirty = true;
    }
    /// 切换主轴前退役手势，随后使布局和绘制失效。
    pub fn set_orientation(&mut self, value: SplitterOrientation) {
        if self.orientation != value {
            self.retire();
            self.orientation = value;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }
    /// 切换延迟预览模式前退役当前手势，避免跨模式复用旧候选。
    pub fn set_lazy(&mut self, value: bool) {
        if self.lazy != value {
            self.retire();
            self.lazy = value;
            self.dirty = true;
        }
    }
    /// 启用状态变化时退役手势并调整活动分隔条，不延续失效租约。
    pub fn set_enabled(&mut self, value: bool) {
        if self.enabled != value {
            self.retire();
            self.enabled = value;
            self.normalize_active();
            self.dirty = true;
        }
    }
    /// 切换折叠按钮显示策略前退役手势并请求重绘。
    pub fn set_collapse_icon_mode(&mut self, value: SplitterCollapseIconMode) {
        if self.icons != value {
            self.retire();
            self.icons = value;
            self.dirty = true;
        }
    }
    pub fn set_semantics_label(&mut self, label: Option<String>) {
        if self.label != label {
            self.label = label;
            self.dirty = true;
        }
    }
    /// 验证面板配置与数量预算后接管正文，保留其他面板身份并重建尺寸分配。
    pub fn push_panel(&mut self, mut panel: SplitterPanel) -> Result<WidgetId, SplitterError> {
        panel.config.validate()?;
        if self.panels.len() >= SPLITTER_MAX_PANELS {
            return Err(SplitterError("at most 64 panels"));
        }
        if panel.content.layout_support() != LayoutSupport::Slot {
            return Err(SplitterError("Splitter content must support exact slots"));
        }
        if self
            .panels
            .iter()
            .any(|p| p.id == panel.id || p.content_id() == panel.content_id())
        {
            return Err(SplitterError("duplicate panel identity"));
        }
        self.retire();
        panel.collapsed = panel.config.collapsible
            && panel
                .config
                .default_size
                .is_some_and(|s| s.resolve(1.) == 0.);
        let id = panel.id;
        self.panels.push(panel);
        self.sizes.clear();
        self.suspended_sizes = None;
        self.last_total = 0.;
        self.layout_dirty = true;
        self.dirty = true;
        Ok(id)
    }
    /// 移出指定面板前退役手势，随后协调尺寸与活动分隔条。
    pub fn remove_panel(&mut self, index: usize) -> Option<SplitterPanel> {
        if index >= self.panels.len() {
            return None;
        }
        self.retire();
        let p = self.panels.remove(index);
        if index < self.sizes.len() {
            self.sizes.remove(index);
        }
        if let Some(saved) = &mut self.suspended_sizes
            && index < saved.len()
        {
            saved.remove(index);
        }
        self.last_total = self.sizes.iter().sum();
        self.active = self.active.min(self.panels.len().saturating_sub(2));
        self.layout_dirty = true;
        self.dirty = true;
        Some(p)
    }
    /// 校验新配置后退役旧手势并替换策略；非法配置不修改面板。
    pub fn set_panel_config(
        &mut self,
        index: usize,
        config: SplitterPanelConfig,
    ) -> Result<bool, SplitterError> {
        config.validate()?;
        let p = self
            .panels
            .get(index)
            .ok_or(SplitterError("unknown panel"))?;
        if p.config == config {
            return Ok(false);
        }
        self.retire();
        if self.panels[index].collapsed && !config.collapsible {
            self.collapse(index, false);
        }
        self.panels[index].config = config;
        self.reconcile();
        self.normalize_active();
        self.layout_dirty = true;
        self.dirty = true;
        Ok(true)
    }
    /// 验证完整像素尺寸列表后一次替换，退役手势、协调折叠状态并请求布局。
    pub fn set_sizes(&mut self, sizes: &[f32]) -> Result<bool, SplitterError> {
        if sizes.len() != self.panels.len()
            || sizes.iter().any(|s| !s.is_finite() || *s < 0.)
            || sizes.iter().map(|v| *v as f64).sum::<f64>() > f32::MAX as f64
            || (!sizes.is_empty() && sizes.iter().all(|s| *s == 0.))
        {
            return Err(SplitterError(
                "sizes require one finite nonnegative pixel value per panel and a positive finite total",
            ));
        }
        if sizes == self.sizes {
            return Ok(false);
        }
        self.retire();
        for (p, v) in self.panels.iter_mut().zip(sizes) {
            p.collapsed = *v == 0. && p.config.collapsible;
        }
        self.sizes = sizes.to_vec();
        self.last_total = sizes.iter().sum();
        self.layout_dirty = true;
        self.dirty = true;
        self.reconcile();
        Ok(true)
    }
    /// 退役手势并清除当前/暂停尺寸，按面板默认配置重建布局。
    pub fn reset_sizes(&mut self) -> bool {
        self.retire();
        self.sizes.clear();
        self.suspended_sizes = None;
        self.last_total = 0.;
        for p in &mut self.panels {
            p.collapsed =
                p.config.collapsible && p.config.default_size.is_some_and(|s| s.resolve(1.) == 0.);
        }
        self.layout_dirty = true;
        self.dirty = true;
        self.reconcile();
        true
    }
    /// 校验目标及折叠能力后修改保留视图状态；取消旧手势并重新协调尺寸。
    pub fn set_panel_collapsed(
        &mut self,
        index: usize,
        collapsed: bool,
    ) -> Result<bool, SplitterError> {
        let p = self
            .panels
            .get(index)
            .ok_or(SplitterError("unknown panel"))?;
        if collapsed && !p.config.collapsible {
            return Err(SplitterError("panel is not collapsible"));
        }
        if p.collapsed == collapsed {
            return Ok(false);
        }
        self.retire();
        Ok(self.collapse(index, collapsed))
    }
    /// 查询当前面板分配是否满足各自尺寸限制。
    pub fn constraints_satisfied(&self) -> bool {
        let total = self.total();
        self.panels.iter().zip(&self.sizes).all(|(p, size)| {
            p.collapsed
                || (*size + EPS >= p.config.min.resolve(total)
                    && p.config.max.is_none_or(|m| *size <= m.resolve(total) + EPS))
        })
    }
    fn total(&self) -> f32 {
        extent(if self.orientation == SplitterOrientation::Horizontal {
            self.bounds.width()
        } else {
            self.bounds.height()
        })
    }
    fn axis(&self, p: Vec2) -> f32 {
        if self.orientation == SplitterOrientation::Horizontal {
            p.x
        } else {
            p.y
        }
    }
    fn cross(&self, p: Vec2) -> f32 {
        if self.orientation == SplitterOrientation::Horizontal {
            p.y
        } else {
            p.x
        }
    }
    fn point(&self, main: f32, cross: f32) -> Vec2 {
        if self.orientation == SplitterOrientation::Horizontal {
            Vec2::new(main, cross)
        } else {
            Vec2::new(cross, main)
        }
    }
    fn reconcile(&mut self) {
        let n = self.panels.len();
        let total = self.total();
        if n == 0 {
            self.sizes.clear();
            self.low.clear();
            self.high.clear();
            self.last_total = total;
            return;
        }
        if total == 0. {
            if self.sizes.len() == n && self.sizes.iter().any(|v| *v > 0.) {
                self.suspended_sizes = Some(self.sizes.clone());
            }
            self.sizes = vec![0.; n];
            self.low = vec![0.; n];
            self.high = vec![0.; n];
            self.last_total = 0.;
            return;
        }
        if let Some(saved) = self.suspended_sizes.take() {
            self.last_total = saved.iter().sum();
            self.sizes = saved;
        }
        if self.panels.iter().all(|p| p.collapsed) {
            self.panels[0].collapsed = false;
        }
        let (mut wanted, initialized) = (
            self.sizes.clone(),
            self.sizes.len() == n && self.last_total > 0.,
        );
        if !initialized {
            wanted = self
                .panels
                .iter()
                .map(|p| {
                    if p.collapsed {
                        return 0.;
                    }
                    match p.config.default_size.map(|size| size.resolve(total)) {
                        // 首次布局之前展开零初值面板时，沿用常规展开的半宽回退。
                        Some(0.) if p.config.collapsible => total * 0.5,
                        size => size.unwrap_or(0.),
                    }
                })
                .collect();
            let fixed: f32 = wanted.iter().sum();
            let unspecified = self
                .panels
                .iter()
                .filter(|p| p.config.default_size.is_none() && !p.collapsed)
                .count();
            for (p, v) in self.panels.iter().zip(&mut wanted) {
                if p.config.default_size.is_none() && !p.collapsed {
                    *v = (total - fixed).max(0.) / unspecified.max(1) as f32;
                }
            }
        } else if self.last_total > 0. && self.last_total != total {
            let scale = total as f64 / self.last_total as f64;
            for v in &mut wanted {
                *v = (*v as f64 * scale) as f32;
            }
            for p in &mut self.panels {
                p.restore_size = (p.restore_size as f64 * scale) as f32;
            }
        }
        let mut low = vec![];
        let mut high = vec![];
        for (p, v) in self.panels.iter().zip(&mut wanted) {
            if p.collapsed {
                *v = 0.;
                low.push(0.);
                high.push(0.);
            } else {
                let min = p.config.min.resolve(total).min(total);
                low.push(min);
                high.push(
                    p.config
                        .max
                        .map(|s| s.resolve(total))
                        .unwrap_or(total)
                        .max(min)
                        .min(total),
                );
            }
        }
        let open: Vec<_> = self.panels.iter().map(|p| !p.collapsed).collect();
        (self.sizes, self.low, self.high) = solver::solve(&wanted, &low, &high, total, &open);
        for (p, size) in self.panels.iter_mut().zip(&self.sizes) {
            if p.config.collapsible && *size == 0. {
                p.collapsed = true;
            }
        }
        self.last_total = total;
    }
    fn arrange_panels(&mut self) {
        let mut cursor = self.axis(self.bounds.min) as f64;
        let end = self.axis(self.bounds.max) as f64;
        let last_open = self.panels.iter().rposition(|p| !p.collapsed);
        for i in 0..self.panels.len() {
            let next = if Some(i) == last_open {
                end
            } else {
                (cursor + self.sizes[i] as f64).min(end)
            };
            let rect = Rect::from_min_max(
                self.point(cursor.min(end) as f32, self.cross(self.bounds.min)),
                self.point(
                    next.max(cursor).min(end) as f32,
                    self.cross(self.bounds.max),
                ),
            );
            self.panels[i].arrange_in_slot(rect);
            cursor = next;
        }
    }
    fn separator_center(&self, i: usize) -> Option<Vec2> {
        if i >= self.panels.len().saturating_sub(1) || self.sizes.len() != self.panels.len() {
            return None;
        }
        Some(self.point(
            self.axis(self.panels[i].bounds.max),
            (self.cross(self.bounds.min) + self.cross(self.bounds.max)) * 0.5,
        ))
    }
    pub fn separator_bounds(&self, i: usize) -> Option<Rect> {
        let center = self.separator_center(i)?;
        let half = self.style.trigger_size * 0.5;
        let start = (self.axis(center) - half).max(self.axis(self.bounds.min));
        let end = (self.axis(center) + half).min(self.axis(self.bounds.max));
        Some(Rect::from_min_max(
            self.point(start, self.cross(self.bounds.min)),
            self.point(end, self.cross(self.bounds.max)),
        ))
    }
    fn can_resize(&self, i: usize) -> bool {
        self.enabled
            && self.bounds.width() > 0.
            && self.bounds.height() > 0.
            && i + 1 < self.panels.len()
            && self.total() > 0.
            && self.panels[i..=i + 1].iter().all(|p| {
                p.config.resizable && !(p.collapsed && p.config.min.resolve(self.total()) > 0.)
            })
    }
    fn operable(&self, i: usize) -> bool {
        self.enabled
            && self.bounds.width() > 0.
            && self.bounds.height() > 0.
            && (self.can_resize(i)
                || self.button_panel(i, false).is_some()
                || self.button_panel(i, true).is_some())
    }
    fn normalize_active(&mut self) {
        if !self.operable(self.active)
            && let Some(i) = (0..self.panels.len().saturating_sub(1)).find(|i| self.operable(*i))
        {
            self.active = i;
        }
    }
    fn button_panel(&self, i: usize, end: bool) -> Option<usize> {
        if i >= self.panels.len().saturating_sub(1) {
            return None;
        }
        let p = i + usize::from(end);
        self.panels
            .get(p)
            .filter(|p| p.config.collapsible)
            .map(|_| p)
    }
    fn icons_visible(&self, i: usize) -> bool {
        self.icons == SplitterCollapseIconMode::Always
            || (self.icons == SplitterCollapseIconMode::Auto
                && (self.focus_visible && self.active == i
                    || self.hovered.is_some_and(|h| match h {
                        Hit::Bar(j) | Hit::Collapse(j, _) => j == i,
                    })))
    }
    pub fn collapse_button_bounds(&self, i: usize, end: bool) -> Option<Rect> {
        if !self.enabled || !self.icons_visible(i) || self.button_panel(i, end).is_none() {
            return None;
        }
        let center = self.separator_center(i)?;
        let c = self.point(
            self.axis(center),
            self.cross(center) + if end { 24. } else { -24. },
        );
        let min = Vec2::new(
            (c.x - 10.).max(self.bounds.min.x),
            (c.y - 10.).max(self.bounds.min.y),
        );
        let max = Vec2::new(
            (c.x + 10.).min(self.bounds.max.x),
            (c.y + 10.).min(self.bounds.max.y),
        );
        (max.x > min.x && max.y > min.y).then_some(Rect::from_min_max(min, max))
    }
    fn hit(&self, p: Vec2) -> Option<Hit> {
        if !self.enabled || !contains(self.bounds, p) {
            return None;
        }
        for i in (0..self.panels.len().saturating_sub(1)).rev() {
            for end in [false, true] {
                if self
                    .collapse_button_bounds(i, end)
                    .is_some_and(|r| contains(r, p))
                {
                    return Some(Hit::Collapse(i, end));
                }
            }
        }
        for i in 0..self.panels.len().saturating_sub(1) {
            if self.separator_bounds(i).is_some_and(|r| contains(r, p)) {
                return Some(Hit::Bar(i));
            }
        }
        None
    }
    fn action(&self, kind: UiActionKind, index: usize, sizes: &[f32]) -> UiAction {
        UiAction::new(self.id, kind).with_value(UiActionValue::Splitter {
            separator: index,
            sizes: sizes.to_vec(),
            collapsed: self
                .panels
                .iter()
                .zip(sizes)
                .map(|(p, s)| p.config.collapsible && *s == 0.)
                .collect(),
        })
    }
    fn cancel(&mut self) -> WidgetUpdate {
        let mut update = WidgetUpdate::default();
        self.pressed_button = None;
        self.enter_down = false;
        if let Some(lease) = self.lease.take() {
            self.sizes = lease.baseline;
            for (p, collapsed) in self.panels.iter_mut().zip(lease.collapsed) {
                p.collapsed = collapsed;
            }
            update.actions.push(self.action(
                UiActionKind::EditCancelled,
                lease.separator,
                &self.sizes,
            ));
            self.dirty = true;
            self.layout_dirty = true;
            update.layout_requested = true;
        }
        update
    }
    fn retire(&mut self) {
        self.release_pending |=
            self.lease.as_ref().is_some_and(|l| l.key.is_none()) || self.pressed_button.is_some();
        let update = self.cancel();
        self.queued.extend(update.actions);
    }
    fn start(&mut self, separator: usize, origin: f32, key: Option<UiKey>) -> WidgetUpdate {
        self.active = separator;
        let mut low = self.low.clone();
        let mut high = self.high.clone();
        for i in separator..=separator + 1 {
            if self.panels[i].collapsed && self.panels[i].config.min.resolve(self.total()) == 0. {
                low[i] = 0.;
                high[i] = self.panels[i]
                    .config
                    .max
                    .map(|v| v.resolve(self.total()))
                    .unwrap_or(self.total());
            }
        }
        self.lease = Some(Lease {
            separator,
            origin,
            baseline: self.sizes.clone(),
            collapsed: self.collapsed(),
            candidate: self.sizes.clone(),
            low,
            high,
            key,
        });
        self.dirty = true;
        WidgetUpdate::default().with_action(self.action(
            UiActionKind::EditStarted,
            separator,
            &self.sizes,
        ))
    }
    fn change(&mut self, delta: f32) -> WidgetUpdate {
        if !delta.is_finite() {
            return WidgetUpdate::default();
        }
        let Some(l) = self.lease.as_ref() else {
            return WidgetUpdate::default();
        };
        let i = l.separator;
        let pair = l.baseline[i] + l.baseline[i + 1];
        let lo = l.low[i].max(pair - l.high[i + 1]);
        let hi = l.high[i].min(pair - l.low[i + 1]).max(lo);
        let left = (l.baseline[i] + delta).clamp(lo, hi);
        let mut values = l.baseline.clone();
        values[i] = left;
        values[i + 1] = (pair - left).max(0.);
        if values == l.candidate {
            return WidgetUpdate::default();
        }
        if let Some(lease) = self.lease.as_mut() {
            lease.candidate = values.clone();
        }
        if !self.lazy {
            self.sizes = values.clone();
            for (p, s) in self.panels.iter_mut().zip(&values) {
                p.collapsed = p.config.collapsible && *s == 0.;
            }
            self.layout_dirty = true;
        }
        self.dirty = true;
        WidgetUpdate {
            layout_requested: !self.lazy,
            ..WidgetUpdate::default().with_action(self.action(UiActionKind::Resized, i, &values))
        }
    }
    fn finish(&mut self) -> WidgetUpdate {
        let Some(lease) = self.lease.take() else {
            return WidgetUpdate::default();
        };
        self.sizes = lease.candidate;
        for (p, s) in self.panels.iter_mut().zip(&self.sizes) {
            p.collapsed = p.config.collapsible && *s == 0.;
        }
        self.dirty = true;
        self.layout_dirty = true;
        WidgetUpdate {
            layout_requested: true,
            actions: vec![
                self.action(UiActionKind::Completed, lease.separator, &self.sizes),
                self.action(UiActionKind::EditConfirmed, lease.separator, &self.sizes),
            ],
            ..Default::default()
        }
    }
    fn collapse(&mut self, index: usize, collapsed: bool) -> bool {
        let total = self.total();
        if collapsed
            && self
                .panels
                .iter()
                .enumerate()
                .all(|(i, p)| i == index || p.collapsed)
        {
            return false;
        }
        let sizes = if total == 0. {
            self.suspended_sizes.as_mut()
        } else {
            Some(&mut self.sizes)
        };
        if let Some(sizes) = sizes {
            if sizes.len() != self.panels.len() {
                return false;
            }
            let Some(other) = (index + 1..self.panels.len())
                .chain((0..index).rev())
                .find(|i| !self.panels[*i].collapsed && sizes[*i] > 0.)
            else {
                return false;
            };
            let panel = &mut self.panels[index];
            if collapsed {
                panel.restore_size = sizes[index];
                sizes[other] += sizes[index];
                sizes[index] = 0.;
            } else {
                let reference_total = sizes.iter().sum();
                let previous = if panel.restore_size > 0. {
                    panel.restore_size
                } else {
                    panel
                        .config
                        .default_size
                        .map(|v| v.resolve(reference_total))
                        .filter(|v| *v > 0.)
                        .unwrap_or(reference_total * 0.5)
                };
                let restore = previous
                    .max(panel.config.min.resolve(reference_total))
                    .min(sizes[other]);
                sizes[index] = restore;
                sizes[other] -= restore;
            }
        }
        self.panels[index].collapsed = collapsed;
        self.layout_dirty = true;
        self.dirty = true;
        self.reconcile();
        true
    }
    fn toggle(&mut self, separator: usize, end: bool) -> WidgetUpdate {
        let Some(index) = self.button_panel(separator, end) else {
            return WidgetUpdate::default();
        };
        let collapsed = !self.panels[index].collapsed;
        let first = self.action(UiActionKind::EditStarted, separator, &self.sizes);
        if !self.collapse(index, collapsed) {
            return WidgetUpdate::default();
        }
        WidgetUpdate {
            layout_requested: true,
            actions: vec![
                first,
                self.action(UiActionKind::Resized, separator, &self.sizes),
                self.action(
                    if collapsed {
                        UiActionKind::Collapsed
                    } else {
                        UiActionKind::Expanded
                    },
                    separator,
                    &self.sizes,
                ),
                self.action(UiActionKind::Completed, separator, &self.sizes),
                self.action(UiActionKind::EditConfirmed, separator, &self.sizes),
            ],
            ..Default::default()
        }
    }
    fn separator_id(&self, i: usize) -> WidgetId {
        Uuid::new_v5(
            &self.id,
            &[
                self.panels[i].id.as_bytes().as_slice(),
                self.panels[i + 1].id.as_bytes().as_slice(),
            ]
            .concat(),
        )
    }

    /// 处理焦点导航：在可交互的分隔条之间移动活动分隔条。
    fn handle_focus_navigation(
        &mut self,
        c: &mut EventContext<'_>,
        direction: &input::UiFocusNavigation,
    ) {
        if c.is_focused() {
            let indices: Vec<_> = (0..self.panels.len().saturating_sub(1))
                .filter(|i| {
                    self.can_resize(*i)
                        || self.button_panel(*i, false).is_some()
                        || self.button_panel(*i, true).is_some()
                })
                .collect();
            if let Some(at) = indices.iter().position(|i| *i == self.active) {
                let next = match direction {
                    input::UiFocusNavigation::Next => indices.get(at + 1),
                    input::UiFocusNavigation::Previous => {
                        at.checked_sub(1).and_then(|n| indices.get(n))
                    }
                };
                if let Some(i) = next {
                    let i = *i;
                    let u = self.cancel();
                    c.apply_widget_update(u);
                    self.active = i;
                    self.focus_visible = true;
                    self.dirty = true;
                    c.stop_propagation();
                }
            }
        }
    }

    /// 处理键盘按下：Enter 切换折叠，方向键／Home／End 通过键盘租约调整分隔位置。
    fn handle_key_press(&mut self, c: &mut EventContext<'_>, k: &crate::UiKeyEvent) {
        let repeat = std::mem::take(&mut self.key_repeat);
        if !c.is_focused() || self.lease.as_ref().is_some_and(|l| l.key.is_none()) {
            return;
        }
        if repeat && self.lease.is_none() {
            c.stop_propagation();
            return;
        }
        if k.key == UiKey::Enter && !self.enter_down && self.lease.is_none() {
            self.enter_down = true;
            let end = k.modifiers.shift;
            let u = self.toggle(self.active, end);
            c.apply_widget_update(u);
            c.stop_propagation();
            return;
        }
        let direction = match (self.orientation, k.key) {
            (SplitterOrientation::Horizontal, UiKey::ArrowLeft)
            | (SplitterOrientation::Vertical, UiKey::ArrowUp) => Some(-1.),
            (SplitterOrientation::Horizontal, UiKey::ArrowRight)
            | (SplitterOrientation::Vertical, UiKey::ArrowDown) => Some(1.),
            (_, UiKey::Home) | (_, UiKey::End) => Some(0.),
            _ => None,
        };
        if let Some(sign) = direction
            && self.can_resize(self.active)
        {
            if self.lease.as_ref().is_some_and(|l| l.key != Some(k.key)) {
                let u = self.finish();
                c.apply_widget_update(u);
            }
            if self.lease.is_none() {
                let u = self.start(self.active, 0., Some(k.key));
                c.apply_widget_update(u);
            }
            let Some(l) = self.lease.as_ref() else {
                return;
            };
            let current = l.candidate[l.separator];
            let target = match k.key {
                UiKey::Home => 0.,
                UiKey::End => self.total(),
                _ => {
                    current
                        + sign
                            * self.style.keyboard_step
                            * if k.modifiers.shift { 10. } else { 1. }
                            * k.repeat_count.clamp(1, 100) as f32
                }
            };
            let delta = target - l.baseline[l.separator];
            let u = self.change(delta);
            c.apply_widget_update(u);
            c.stop_propagation();
        }
    }

    /// 处理主指针事件：悬停与光标、按下开始拖动或按住折叠按钮、移动与抬起结束交互。
    fn handle_pointer_event(&mut self, c: &mut EventContext<'_>, p: &crate::PointerEvent) {
        if p.button != crate::PointerButton::Primary {
            return;
        }
        let hit = self.hit(p.position);
        if self.hovered != hit {
            self.hovered = hit;
            self.dirty = true;
            c.request_paint();
        }
        c.set_cursor_icon(
            if self.lease.is_some()
                || hit.is_some_and(|h| matches!(h,Hit::Bar(i) if self.can_resize(i)))
            {
                if self.orientation == SplitterOrientation::Horizontal {
                    crate::CursorIcon::EwResize
                } else {
                    crate::CursorIcon::NsResize
                }
            } else if matches!(hit, Some(Hit::Collapse(..))) {
                crate::CursorIcon::Pointer
            } else {
                crate::CursorIcon::Default
            },
        );
        match p.kind {
            PointerEventKind::Down => {
                if self.lease.is_some() || self.pressed_button.is_some() {
                    return;
                }
                match hit {
                    Some(Hit::Bar(i)) if self.can_resize(i) => {
                        let u = self.start(i, self.axis(p.position), None);
                        c.apply_widget_update(u);
                        c.capture_pointer();
                        c.request_focus();
                        c.stop_propagation();
                    }
                    Some(Hit::Collapse(i, end)) => {
                        self.active = i;
                        self.pressed_button = Some((i, end));
                        c.capture_pointer();
                        c.request_focus();
                        c.stop_propagation();
                    }
                    _ => {}
                }
            }
            PointerEventKind::Move if p.pressed => {
                if let Some(origin) = self
                    .lease
                    .as_ref()
                    .filter(|l| l.key.is_none())
                    .map(|l| l.origin)
                {
                    let delta = self.axis(p.position) - origin;
                    let u = self.change(delta);
                    c.apply_widget_update(u);
                    c.stop_propagation();
                }
            }
            PointerEventKind::Up => {
                if let Some(origin) = self
                    .lease
                    .as_ref()
                    .filter(|l| l.key.is_none())
                    .map(|l| l.origin)
                {
                    let delta = self.axis(p.position) - origin;
                    let u = self.change(delta);
                    c.apply_widget_update(u);
                    let u = self.finish();
                    c.apply_widget_update(u);
                    c.release_pointer();
                    c.stop_propagation();
                } else if let Some((i, end)) = self.pressed_button.take() {
                    if hit == Some(Hit::Collapse(i, end)) {
                        let u = self.toggle(i, end);
                        c.apply_widget_update(u);
                    }
                    c.release_pointer();
                    c.stop_propagation();
                }
            }
            PointerEventKind::Leave if self.lease.is_none() => {
                self.hovered = None;
                self.dirty = true;
            }
            _ => {}
        }
    }
}

fn input_key(key: &input::UiInputKey) -> Option<UiKey> {
    use input::UiInputKey as K;
    Some(match key {
        K::ArrowLeft => UiKey::ArrowLeft,
        K::ArrowRight => UiKey::ArrowRight,
        K::ArrowUp => UiKey::ArrowUp,
        K::ArrowDown => UiKey::ArrowDown,
        K::Home => UiKey::Home,
        K::End => UiKey::End,
        _ => return None,
    })
}
impl Widget for Splitter {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.style.preferred_size
    }
    fn measure(&self, c: LayoutConstraints) -> Vec2 {
        c.constrain(self.style.preferred_size)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(
            origin,
            origin + self.measure(LayoutConstraints::loose(size)),
        ));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, r: &mut Renderer) {
        r.push_clip(self.bounds);
        for p in &self.panels {
            if p.visibility().is_visible() {
                r.render_widget(p);
            }
        }
        for i in 0..self.panels.len().saturating_sub(1) {
            let Some(c) = self.separator_center(i) else {
                continue;
            };
            let hovering = self.hovered.is_some_and(|h| match h {
                Hit::Bar(j) | Hit::Collapse(j, _) => j == i,
            });
            let selected = self.lease.as_ref().is_some_and(|l| l.separator == i);
            let highlighted = selected || (hovering && self.can_resize(i));
            let color = if selected {
                self.style.active_color
            } else if hovering && self.can_resize(i) {
                let [rr, gg, bb, _] = self.style.hover_color.to_rgba();
                Color32::from_rgba_unmultiplied(rr, gg, bb, 210)
            } else {
                self.style.bar_color
            };
            let visual_thickness = if highlighted {
                self.style.bar_size.max(3.0)
            } else {
                self.style.bar_size
            };
            let half = visual_thickness * 0.5;
            let bar_rect = Rect::from_min_max(
                self.point(self.axis(c) - half, self.cross(self.bounds.min)),
                self.point(self.axis(c) + half, self.cross(self.bounds.max)),
            );
            if highlighted {
                r.draw_rounded_rect(bar_rect, half.min(1.5), Some(color), None);
                // 悬停/拖拽态呈现柔和的居中圆角胶囊握柄，静止态保持克制细线
                let grip = self
                    .style
                    .grip_size
                    .min((self.cross(self.bounds.max) - self.cross(self.bounds.min)).max(0.));
                if grip >= 8.0 {
                    let pill_half_w = if selected { 1.0 } else { 0.85 };
                    let pill_rect = Rect::from_min_max(
                        self.point(self.axis(c) - pill_half_w, self.cross(c) - grip * 0.5),
                        self.point(self.axis(c) + pill_half_w, self.cross(c) + grip * 0.5),
                    );
                    let pill_col = Color32::from_rgba_unmultiplied(
                        255,
                        255,
                        255,
                        if selected { 220 } else { 165 },
                    );
                    r.draw_rounded_rect(pill_rect, pill_half_w, Some(pill_col), None);
                }
            } else {
                r.draw_rect(bar_rect, Some(color), None);
            }
            if self.focus_visible
                && self.active == i
                && let Some(b) = self.separator_bounds(i)
            {
                r.draw_rect(b, None, Some(StrokeStyle::new(self.style.focus_color, 1.)));
            }
            for end in [false, true] {
                let Some(b) = self.collapse_button_bounds(i, end) else {
                    continue;
                };
                let index = i + usize::from(end);
                let center = (b.min + b.max) * 0.5;
                let btn_hovered = self.hovered == Some(Hit::Collapse(i, end));
                let bg = if btn_hovered {
                    self.style.hover_color
                } else {
                    let [rr, gg, bb, _] = self.style.bar_color.to_rgba();
                    Color32::from_rgba_unmultiplied(rr, gg, bb, 220)
                };
                let fg = if btn_hovered {
                    Color32::white()
                } else {
                    self.style.grip_color
                };
                r.draw_rounded_rect(
                    b,
                    4.0,
                    Some(bg),
                    Some(StrokeStyle::new(self.style.bar_color, 1.0)),
                );
                let direction = if end != self.panels[index].collapsed {
                    1.
                } else {
                    -1.
                };
                r.draw_polyline(
                    &[
                        self.point(self.axis(center) - direction * 2., self.cross(center) - 3.),
                        self.point(self.axis(center) + direction * 2., self.cross(center)),
                        self.point(self.axis(center) - direction * 2., self.cross(center) + 3.),
                    ],
                    StrokeStyle::new(fg, 1.5),
                    false,
                );
            }
        }
        if self.lazy
            && let Some(l) = &self.lease
        {
            let boundary =
                self.axis(self.bounds.min) + l.candidate[..=l.separator].iter().sum::<f32>();
            r.draw_polyline(
                &[
                    self.point(boundary, self.cross(self.bounds.min)),
                    self.point(boundary, self.cross(self.bounds.max)),
                ],
                StrokeStyle::new(self.style.active_color, 2.),
                false,
            );
        }
        r.pop_clip();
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
        for p in &mut self.panels {
            p.mark_clean();
        }
    }
    fn visit_children(&self, f: &mut dyn FnMut(&dyn Widget)) {
        for p in &self.panels {
            if p.visibility().is_visible() {
                f(p);
            }
        }
    }
    fn visit_children_mut(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        for p in &mut self.panels {
            if p.visibility().is_visible() {
                f(p);
            }
        }
    }
    fn apply_theme(&mut self, t: &Theme) {
        if self.theme_managed && !self.declarative_managed {
            self.apply_style(SplitterStyle::from_theme(t));
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn handle_event(&mut self, c: &mut EventContext<'_>, e: &UiEvent) {
        if c.phase() == UiEventPhase::Capture
            && self.icons == SplitterCollapseIconMode::Auto
            && let UiEventKind::Pointer(p) = &e.kind
            && p.kind == PointerEventKind::Move
            && p.button == crate::PointerButton::Primary
        {
            let hit = self.hit(p.position);
            if self.hovered != hit {
                self.hovered = hit;
                self.dirty = true;
                c.request_paint();
            }
        }
        if matches!(e.kind, UiEventKind::Frame { .. }) {
            if !self.queued.is_empty() {
                c.apply_widget_update(WidgetUpdate {
                    actions: std::mem::take(&mut self.queued),
                    ..Default::default()
                });
            }
            return;
        }
        if c.phase() != UiEventPhase::Target {
            return;
        }
        if self.release_pending {
            c.release_pointer();
            self.release_pending = false;
        }
        if !self.queued.is_empty() {
            c.apply_widget_update(WidgetUpdate {
                actions: std::mem::take(&mut self.queued),
                ..Default::default()
            });
        }
        let cancel = matches!(&e.kind,UiEventKind::Pointer(p) if p.kind == PointerEventKind::Cancel)
            || matches!(&e.kind,UiEventKind::Key(k) if k.key == UiKey::Escape)
            || matches!(&e.kind,UiEventKind::Focus(f) if f.kind == UiFocusEventKind::Out);
        if cancel {
            let active = self.lease.is_some() || self.pressed_button.is_some();
            let u = self.cancel();
            c.release_pointer();
            c.apply_widget_update(u);
            c.set_cursor_icon(crate::CursorIcon::Default);
            if active && matches!(&e.kind, UiEventKind::Key(_)) {
                c.stop_propagation();
            }
        }
        if let UiEventKind::Focus(f) = &e.kind {
            self.focused = f.kind == UiFocusEventKind::In;
            self.focus_visible = self.focused && c.is_focus_visible();
            self.normalize_active();
            self.dirty = true;
            return;
        }
        if cancel || !self.enabled {
            return;
        }
        if let UiEventKind::KeyState {
            pressed: true,
            repeat,
            ..
        } = &e.kind
        {
            self.key_repeat = *repeat;
            return;
        }
        if let UiEventKind::FocusNavigation(direction) = &e.kind {
            self.handle_focus_navigation(c, direction);
            return;
        }
        if let UiEventKind::KeyState {
            key,
            pressed: false,
            ..
        } = &e.kind
        {
            if *key == input::UiInputKey::Enter {
                self.enter_down = false;
            }
            if self
                .lease
                .as_ref()
                .is_some_and(|l| l.key.is_some() && l.key == input_key(key))
            {
                let u = self.finish();
                c.apply_widget_update(u);
                c.stop_propagation();
            }
            return;
        }
        if let UiEventKind::Key(k) = &e.kind {
            self.handle_key_press(c, k);
            return;
        }
        if let UiEventKind::Pointer(p) = &e.kind {
            self.handle_pointer_event(c, p);
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if self.enabled
                && self.bounds.width() > 0.
                && self.bounds.height() > 0.
                && (0..self.panels.len().saturating_sub(1)).any(|i| {
                    self.can_resize(i)
                        || self.button_panel(i, false).is_some()
                        || self.button_panel(i, true).is_some()
                }) {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            layout_support: LayoutSupport::Slot,
            enabled: self.enabled,
            needs_frame: !self.queued.is_empty(),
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

impl crate::widgets::widget::BoundedSemanticsWidget for Splitter {
    fn bounded_semantics(
        &self,
        b: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Group,
            label: self.label.as_deref().map(|v| b.copy_text(v)).transpose()?,
            ..Default::default()
        })
    }
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Group,
            label: self.label.clone(),
            ..Default::default()
        }
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(self.panels.len())
    }
    fn bounded_semantics_child(&self, i: usize) -> Option<&dyn Widget> {
        self.panels
            .get(i)
            .filter(|p| p.visibility().is_visible())
            .map(|p| p as &dyn Widget)
    }
    fn bounded_semantics_child_mut(&mut self, i: usize) -> Option<&mut dyn Widget> {
        self.panels
            .get_mut(i)
            .filter(|p| p.visibility().is_visible())
            .map(|p| p as &mut dyn Widget)
    }
    fn bounded_semantics_child_clip(&self, i: usize) -> Option<Rect> {
        self.panels.get(i).map(|p| p.bounds)
    }
    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        let mut nodes = vec![];
        for i in 0..self.panels.len().saturating_sub(1) {
            if let Some(bounds) = self.separator_bounds(i) {
                nodes.push(crate::SemanticsNode {
                    id: self.separator_id(i),
                    owner: self.id,
                    clips_children: false,
                    bounds,
                    enabled: self.can_resize(i),
                    focused: self.focused && self.active == i,
                    semantics: WidgetSemantics {
                        role: SemanticsRole::Separator,
                        label: Some(format!("分隔条 {}", i + 1)),
                        value: self.sizes.get(i).map(ToString::to_string),
                        actions: if self.can_resize(i) {
                            vec![
                                crate::SemanticsActionKind::Focus,
                                crate::SemanticsActionKind::SetValue,
                            ]
                        } else {
                            vec![]
                        },
                        ..Default::default()
                    },
                    children: vec![],
                });
            }
            for end in [false, true] {
                if let Some(bounds) = self.collapse_button_bounds(i, end) {
                    let p = i + usize::from(end);
                    nodes.push(crate::SemanticsNode {
                        id: Uuid::new_v5(
                            &self.separator_id(i),
                            if end { b"end" } else { b"start" },
                        ),
                        owner: self.id,
                        clips_children: false,
                        bounds,
                        enabled: self.enabled,
                        focused: false,
                        semantics: WidgetSemantics {
                            role: SemanticsRole::Button,
                            label: Some(format!(
                                "{}面板 {}",
                                if self.panels[p].collapsed {
                                    "展开"
                                } else {
                                    "折叠"
                                },
                                p + 1
                            )),
                            actions: vec![crate::SemanticsActionKind::Activate],
                            ..Default::default()
                        },
                        children: vec![],
                    });
                }
            }
        }
        nodes
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        a: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.enabled || self.lease.is_some() || self.pressed_button.is_some() {
            return None;
        }
        for i in 0..self.panels.len().saturating_sub(1) {
            if target == self.separator_id(i) && self.can_resize(i) {
                self.active = i;
                self.focus_visible = true;
                self.dirty = true;
                return match a {
                    crate::SemanticsAction::Focus => Some(Default::default()),
                    crate::SemanticsAction::SetValue(text) => {
                        let value = text.parse::<f32>().ok().filter(|v| v.is_finite())?;
                        let mut u = self.start(i, 0., None);
                        let delta = value - self.sizes[i];
                        let changed = self.change(delta);
                        if changed.actions.is_empty() {
                            self.lease = None;
                            return Some(WidgetUpdate::default());
                        }
                        u.actions.extend(changed.actions);
                        u.actions.extend(self.finish().actions);
                        u.layout_requested = true;
                        Some(u)
                    }
                    _ => None,
                };
            }
            for end in [false, true] {
                if target
                    == Uuid::new_v5(&self.separator_id(i), if end { b"end" } else { b"start" })
                    && self.button_panel(i, end).is_some()
                    && self.collapse_button_bounds(i, end).is_some()
                    && matches!(a, crate::SemanticsAction::Activate)
                {
                    return Some(self.toggle(i, end));
                }
            }
        }
        None
    }
    fn semantics_focus_target(&self) -> Option<WidgetId> {
        Some(self.id)
    }
}

impl crate::widgets::widget::WidgetSurface for Splitter {
    fn measure_with(&self, i: MeasureInput) -> Vec2 {
        if i.validate().is_err() {
            return Vec2::ZERO;
        }
        i.constraints.constrain(Vec2::new(
            i.known_outer_size[0].unwrap_or(self.style.preferred_size.x),
            i.known_outer_size[1].unwrap_or(self.style.preferred_size.y),
        ))
    }
    fn arrange(&mut self, rect: Rect) {
        // 旧包装器也会把已解析矩形传给 arrange。
        self.arrange_in_slot(rect);
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.retire();
            self.bounds = rect;
        }
        self.style.normalize();
        self.reconcile();
        self.arrange_panels();
        self.normalize_active();
        self.layout_dirty = false;
        self.dirty = true;
    }
    fn captures_pointer_before_children(&self, p: Vec2) -> bool {
        match self.hit(p) {
            Some(Hit::Bar(i)) => self.can_resize(i),
            Some(Hit::Collapse(..)) => true,
            None => false,
        }
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
    fn visit_all_children(&self, f: &mut dyn FnMut(&dyn Widget)) {
        for p in &self.panels {
            f(p);
        }
    }
    fn visit_all_children_mut(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        for p in &mut self.panels {
            f(p);
        }
    }
}

#[cfg(test)]
mod tests;
