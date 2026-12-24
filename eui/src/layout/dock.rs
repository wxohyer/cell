//! 停靠面板布局门面：定义停靠区域、样式与 DockPanel 结构，并拆分面板方法、Widget 实现与单元测试子模块。

//! Dock 布局：先放置顶部、底部、左右区域，再把剩余空间交给中心区域。
//!
//! 可调整大小的 Dock 子区域会保存拖动后的当前尺寸，下一帧布局时继续使用。

use crate::widgets::widget::WidgetSurface;
use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::{
    Align, Insets, LayoutError, LayoutLength, LayoutSupport, MeasureInput, OverlaySlot, SizeLimits,
};

use crate::{
    layout::container::{ContainerStyle, draw_container_background},
    layout::metrics,
    renderer::Renderer,
    style::Theme,
    widgets::{
        CursorIcon, PointerButton, PointerEventKind, UiAction, UiActionKind, UiActionValue,
        UiDockRegion, UiEventKind, UiEventPhase, UiKey,
        widget::{
            EventContext, LayoutConstraints, UiEvent, Widget, WidgetId, WidgetRef, WidgetUpdate,
        },
    },
};

#[cfg(test)]
use crate::widgets::widget::EventState;

/// 停靠面板的四边或中心区域标识，用于稳定定位区域内容和分隔条。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockRegion {
    Top,
    Bottom,
    Left,
    Right,
    Center,
}

/// Dock 子区域的尺寸约束：固定逻辑像素或可用空间比例。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DockSize {
    Pixels(f32),
    Fraction(f32),
}

impl DockSize {
    fn resolve(self, available: f32) -> f32 {
        match self {
            DockSize::Pixels(px) => metrics::extent(px),
            DockSize::Fraction(frac) => {
                let fraction = if frac.is_finite() {
                    frac.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (available * fraction).max(0.0)
            }
        }
    }
}

/// 停靠容器外观、留白与分隔条视觉/命中尺寸配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockPanelStyle {
    pub container: ContainerStyle,
    pub padding: Vec2,
    pub splitter_size: f32,
    pub splitter_highlight_size: f32,
    pub splitter_hit_extend: f32,
    pub splitter_color: Color32,
    pub splitter_hover_color: Color32,
    pub splitter_active_color: Color32,
}

impl Default for DockPanelStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl DockPanelStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            container: ContainerStyle::from_theme(theme),
            padding: Vec2::splat(theme.metrics.spacing * 1.5),
            // 现代编辑器（VS Code / Figma / Zed）风格分隔条：
            // 静止态保持克制的 1px 发丝线，悬停/拖拽时以主题强调色平滑展开至 3px，
            // 并提供更宽的不可见热区防止 1px 线难以抓中。
            splitter_size: 1.0,
            splitter_highlight_size: 3.0,
            splitter_hit_extend: 5.0,
            splitter_color: with_alpha(theme.palette.border, 175),
            splitter_hover_color: with_alpha(theme.palette.accent, 210),
            splitter_active_color: theme.palette.accent,
        }
    }

    fn normalize_layout_metrics(&mut self) {
        self.padding = metrics::size(self.padding);
        self.splitter_size = metrics::extent(self.splitter_size);
        self.splitter_highlight_size = metrics::extent(self.splitter_highlight_size);
        self.splitter_hit_extend = metrics::extent(self.splitter_hit_extend);
        self.container.border_width = metrics::extent(self.container.border_width);
    }
}

/// Dock 面板的一个边缘或中心子节点及其尺寸约束。
pub struct DockItem {
    widget: WidgetRef,
    size: DockSize,
    min_size: f32,
    max_size: Option<f32>,
    resizable: bool,
}

impl DockItem {
    pub fn new<W: Widget + 'static>(widget: W, size: DockSize) -> Self {
        Self::with_widget(Box::new(widget), size)
    }

    pub fn with_widget(widget: WidgetRef, size: DockSize) -> Self {
        Self {
            widget,
            size,
            min_size: 48.0,
            max_size: None,
            resizable: false,
        }
    }

    pub fn min_size(mut self, min: f32) -> Self {
        self.min_size = metrics::extent(min);
        self
    }

    pub fn max_size(mut self, max: Option<f32>) -> Self {
        self.max_size = metrics::optional_extent(max);
        self
    }

    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }
}

/// 已安装停靠子节点，拥有控件及父侧尺寸/Slot 策略和最近区域分配。
struct DockChild {
    widget: WidgetRef,
    size: DockSize,
    min_size: f32,
    max_size: Option<f32>,
    resizable: bool,
    current: f32,
    slot: Option<(WidgetId, OverlaySlot)>,
    region_bounds: Rect,
}

impl DockChild {
    fn from_item(item: DockItem) -> Self {
        Self {
            widget: item.widget,
            size: item.size,
            min_size: item.min_size,
            max_size: item.max_size,
            resizable: item.resizable,
            current: 0.0,
            slot: None,
            region_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        }
    }

    fn arrange_region(&mut self, rect: Rect) -> Result<(), LayoutError> {
        self.region_bounds = rect;
        let slot = self
            .slot
            .filter(|(id, _)| *id == self.widget.id())
            .map(|(_, slot)| slot);
        arrange_dock_child(self.widget.as_mut(), slot, rect)
    }

    fn widget(&self) -> &dyn Widget {
        self.widget.as_ref()
    }

    fn widget_mut(&mut self) -> &mut dyn Widget {
        self.widget.as_mut()
    }

    fn id(&self) -> WidgetId {
        self.widget.id()
    }

    fn resolve(&mut self, available: f32) -> f32 {
        let available = metrics::extent(available);
        let mut target = self.size.resolve(available);
        if self.resizable {
            if self.current <= f32::EPSILON {
                self.current = target.max(self.min_size);
            }
            target = self.current;
        }
        let mut clamped = target.max(self.min_size).min(available.max(0.0));
        if let Some(max_size) = self.max_size {
            clamped = clamped.min(max_size);
        }
        if (clamped - self.current).abs() > f32::EPSILON {
            self.current = clamped;
        }
        clamped
    }

    fn set_current(&mut self, size: f32, available: f32) -> bool {
        let size = metrics::extent(size);
        let available = metrics::extent(available);
        let mut clamped = size.max(self.min_size).min(available.max(0.0));
        if let Some(max_size) = self.max_size {
            clamped = clamped.min(max_size);
        }
        if (clamped - self.current).abs() > f32::EPSILON {
            self.current = clamped;
            true
        } else {
            false
        }
    }
}

/// 停靠分隔条的局部拖动轴。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SplitterAxis {
    Horizontal,
    Vertical,
}

/// 停靠区域边缘的临时分隔条几何，区分可见条和扩展命中区。
struct Splitter {
    region: DockRegion,
    axis: SplitterAxis,
    visual: Rect,
    hit: Rect,
}

impl Splitter {
    fn contains(&self, point: Vec2) -> bool {
        rect_contains(self.hit, point)
    }
}

/// 当前停靠分隔条拖拽状态（按 `DockRegion` 稳定定位，支持 Cancel/Escape 回滚基线）。
#[derive(Clone, Copy, Debug, PartialEq)]
struct DragState {
    region: DockRegion,
    axis: SplitterAxis,
    grab_offset: f32,
    baseline_size: f32,
}

/// 拥有各停靠区域及分隔条交互状态的容器。
/// 先分配区域，再解析子 Slot；拖动只改变 UI 视图尺寸，作品写入由宿主命令负责。
pub struct DockPanel {
    id: WidgetId,
    style: DockPanelStyle,
    bounds: Rect,
    content_bounds: Rect,
    top: Option<DockChild>,
    bottom: Option<DockChild>,
    left: Option<DockChild>,
    right: Option<DockChild>,
    center: Option<WidgetRef>,
    center_slot: Option<(WidgetId, OverlaySlot)>,
    padding_override: Option<Insets>,
    last_layout_error: Option<LayoutError>,
    splitters: Vec<Splitter>,
    hovered_region: Option<DockRegion>,
    drag_state: Option<DragState>,
    dirty: bool,
    layout_dirty: bool,
    in_layout: bool,
    theme_managed: bool,
    declarative_managed: bool,
}

impl Default for DockPanel {
    fn default() -> Self {
        Self::new()
    }
}


mod panel_methods;
mod widget_impl;

use widget_impl::{arrange_dock_child, rect_contains, validate_dock_slot, with_alpha};

#[cfg(test)]
mod tests;
