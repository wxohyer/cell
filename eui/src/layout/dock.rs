//! Dock 布局：先放置顶部、底部、左右区域，再把剩余空间交给中心区域。
//!
//! 可调整大小的 Dock 子区域会保存拖动后的当前尺寸，下一帧布局时继续使用。

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::{
    Align, Insets, LayoutError, LayoutLength, LayoutSupport, MeasureInput, OverlaySlot, SizeLimits,
};

use crate::{
    layout::container::{ContainerStyle, draw_container_background},
    layout::metrics,
    motion::MotionTheme,
    renderer::Renderer,
    style::Theme,
    widgets::{
        CursorIcon, UiAction, UiActionKind, UiActionValue, UiDockRegion,
        widget::{EventState, LayoutConstraints, Widget, WidgetId, WidgetRef, WidgetUpdate},
    },
};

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
            // 参考 VS Code 的分隔条：静止时保留四像素间隔，悬停/拖动时高亮，
            // 并使用更大的不可见命中区域。
            splitter_size: 4.0,
            splitter_highlight_size: 4.0,
            splitter_hit_extend: 3.0,
            splitter_color: with_alpha(theme.palette.border, 80),
            splitter_hover_color: theme.palette.accent,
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

/// 当前停靠分隔条索引与抓取偏移；区域结构变化时整体退役。
#[derive(Clone, Copy, Debug)]
struct DragState {
    splitter: usize,
    grab_offset: f32,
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
    hovered_splitter: Option<usize>,
    dragging_splitter: Option<usize>,
    drag_state: Option<DragState>,
    dirty: bool,
    layout_dirty: bool,
    in_layout: bool,
    theme_managed: bool,
    declarative_managed: bool,
}

impl DockPanel {
    pub fn new() -> Self {
        let mut panel = Self::with_style(DockPanelStyle::from_theme(&Theme::default()));
        panel.theme_managed = true;
        panel
    }

    /// 归一化显式停靠样式并创建空区域和分隔条状态。
    pub fn with_style(mut style: DockPanelStyle) -> Self {
        style.normalize_layout_metrics();
        Self {
            id: Uuid::new_v4(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            top: None,
            bottom: None,
            left: None,
            right: None,
            center: None,
            center_slot: None,
            padding_override: None,
            last_layout_error: None,
            splitters: Vec::new(),
            hovered_splitter: None,
            dragging_splitter: None,
            drag_state: None,
            dirty: true,
            layout_dirty: true,
            in_layout: false,
            theme_managed: false,
            declarative_managed: false,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn style(&self) -> &DockPanelStyle {
        &self.style
    }

    /// 取得显式停靠样式可变借用，退出主题托管并使布局失效。
    pub fn style_mut(&mut self) -> &mut DockPanelStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn reset_splitter_interaction(&mut self) {
        // 替换或移除区域会使分隔条索引与拖动所有权失效。
        self.splitters.clear();
        self.hovered_splitter = None;
        self.dragging_splitter = None;
        self.drag_state = None;
    }

    /// 替换顶部区域及尺寸策略，退役可能引用旧区域的分隔条手势。
    pub fn set_top(&mut self, item: DockItem) -> WidgetId {
        self.reset_splitter_interaction();
        let id = item.widget.id();
        self.top = Some(DockChild::from_item(item));
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 替换底部区域及尺寸策略，退役旧分隔条索引和拖动所有权。
    pub fn set_bottom(&mut self, item: DockItem) -> WidgetId {
        self.reset_splitter_interaction();
        let id = item.widget.id();
        self.bottom = Some(DockChild::from_item(item));
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 替换左侧区域及尺寸策略，并请求重新布局。
    pub fn set_left(&mut self, item: DockItem) -> WidgetId {
        self.reset_splitter_interaction();
        let id = item.widget.id();
        self.left = Some(DockChild::from_item(item));
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 替换右侧区域及尺寸策略，并请求重新布局。
    pub fn set_right(&mut self, item: DockItem) -> WidgetId {
        self.reset_splitter_interaction();
        let id = item.widget.id();
        self.right = Some(DockChild::from_item(item));
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    pub fn set_center<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        let id = widget.id();
        self.center_slot = None;
        self.center = Some(Box::new(widget));
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 接管中心区域动态控件，替换后使区域分配和分隔条状态失效。
    pub fn set_center_widget(&mut self, widget: WidgetRef) -> WidgetId {
        let id = widget.id();
        self.center_slot = None;
        self.center = Some(widget);
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 将子节点放入 Dock 区域，不改变区域自身的尺寸策略。
    pub fn set_item_with_slot(
        &mut self,
        region: DockRegion,
        item: DockItem,
        slot: OverlaySlot,
    ) -> Result<WidgetId, LayoutError> {
        validate_dock_slot(item.widget.as_ref(), &slot)?;
        let id = match region {
            DockRegion::Top => self.set_top(item),
            DockRegion::Bottom => self.set_bottom(item),
            DockRegion::Left => self.set_left(item),
            DockRegion::Right => self.set_right(item),
            DockRegion::Center => self.set_center_widget(item.widget),
        };
        self.set_slot(id, slot)?;
        Ok(id)
    }

    /// 将中心控件与已校验父侧 Slot 一起安装，失败保留原区域。
    pub fn set_center_widget_with_slot(
        &mut self,
        widget: WidgetRef,
        slot: OverlaySlot,
    ) -> Result<WidgetId, LayoutError> {
        validate_dock_slot(widget.as_ref(), &slot)?;
        let id = self.set_center_widget(widget);
        self.set_slot(id, slot)?;
        Ok(id)
    }

    pub fn slot(&self, id: WidgetId) -> Option<&OverlaySlot> {
        for child in [&self.top, &self.bottom, &self.left, &self.right]
            .into_iter()
            .flatten()
        {
            if child.id() == id {
                return child
                    .slot
                    .as_ref()
                    .filter(|(owner, _)| *owner == id)
                    .map(|(_, slot)| slot);
            }
        }
        self.center.as_ref().filter(|child| child.id() == id)?;
        self.center_slot
            .as_ref()
            .filter(|(owner, _)| *owner == id)
            .map(|(_, slot)| slot)
    }

    /// 值非法或旧子节点不支持该策略时，保留此前 Slot。
    pub fn set_slot(&mut self, id: WidgetId, slot: OverlaySlot) -> Result<bool, LayoutError> {
        slot.validate()?;
        for child in [
            &mut self.top,
            &mut self.bottom,
            &mut self.left,
            &mut self.right,
        ]
        .into_iter()
        .flatten()
        {
            if child.id() == id {
                validate_dock_slot(child.widget.as_ref(), &slot)?;
                child.slot = Some((id, slot));
                self.layout_dirty = true;
                self.dirty = true;
                return Ok(true);
            }
        }
        if let Some(child) = &self.center
            && child.id() == id
        {
            validate_dock_slot(child.as_ref(), &slot)?;
            self.center_slot = Some((id, slot));
            self.layout_dirty = true;
            self.dirty = true;
            return Ok(true);
        }
        Ok(false)
    }

    /// 验证四边留白后使区域布局重新计算。
    pub fn set_padding(&mut self, padding: Insets) -> Result<(), LayoutError> {
        padding.validate()?;
        self.padding_override = Some(padding);
        self.layout_dirty = true;
        self.dirty = true;
        Ok(())
    }

    pub fn padding(&self) -> Insets {
        self.padding_override.unwrap_or(Insets {
            left: self.style.padding.x,
            right: self.style.padding.x,
            top: self.style.padding.y,
            bottom: self.style.padding.y,
        })
    }

    pub fn last_layout_error(&self) -> Option<&LayoutError> {
        self.last_layout_error.as_ref()
    }

    /// 移出整个停靠区域并退役旧分隔条索引/拖动状态。
    pub fn remove(&mut self, region: DockRegion) -> Option<WidgetRef> {
        self.reset_splitter_interaction();
        self.dirty = true;
        self.layout_dirty = true;
        match region {
            DockRegion::Top => self.top.take().map(|child| child.widget),
            DockRegion::Bottom => self.bottom.take().map(|child| child.widget),
            DockRegion::Left => self.left.take().map(|child| child.widget),
            DockRegion::Right => self.right.take().map(|child| child.widget),
            DockRegion::Center => {
                self.center_slot = None;
                self.center.take()
            }
        }
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        if let Some(child) = self.top.as_mut()
            && child.id() == id
        {
            return Some(child.widget_mut());
        }
        if let Some(child) = self.bottom.as_mut()
            && child.id() == id
        {
            return Some(child.widget_mut());
        }
        if let Some(child) = self.left.as_mut()
            && child.id() == id
        {
            return Some(child.widget_mut());
        }
        if let Some(child) = self.right.as_mut()
            && child.id() == id
        {
            return Some(child.widget_mut());
        }
        if let Some(child) = self.center.as_mut()
            && child.id() == id
        {
            return Some(child.as_mut());
        }
        None
    }

    pub fn top_mut(&mut self) -> Option<&mut WidgetRef> {
        self.top.as_mut().map(|child| &mut child.widget)
    }

    pub fn bottom_mut(&mut self) -> Option<&mut WidgetRef> {
        self.bottom.as_mut().map(|child| &mut child.widget)
    }

    pub fn left_mut(&mut self) -> Option<&mut WidgetRef> {
        self.left.as_mut().map(|child| &mut child.widget)
    }

    pub fn right_mut(&mut self) -> Option<&mut WidgetRef> {
        self.right.as_mut().map(|child| &mut child.widget)
    }

    pub fn center_mut(&mut self) -> Option<&mut WidgetRef> {
        self.center.as_mut()
    }

    pub fn top(&self) -> Option<&dyn Widget> {
        self.top.as_ref().map(|child| child.widget())
    }

    pub fn bottom(&self) -> Option<&dyn Widget> {
        self.bottom.as_ref().map(|child| child.widget())
    }

    pub fn left(&self) -> Option<&dyn Widget> {
        self.left.as_ref().map(|child| child.widget())
    }

    pub fn right(&self) -> Option<&dyn Widget> {
        self.right.as_ref().map(|child| child.widget())
    }

    /// 返回应用子节点 Slot 之前的最近区域分配。
    pub fn region_rect(&self, region: DockRegion) -> Option<Rect> {
        match region {
            DockRegion::Top => self.top.as_ref().map(|child| child.region_bounds),
            DockRegion::Bottom => self.bottom.as_ref().map(|child| child.region_bounds),
            DockRegion::Left => self.left.as_ref().map(|child| child.region_bounds),
            DockRegion::Right => self.right.as_ref().map(|child| child.region_bounds),
            DockRegion::Center => self.center.as_ref().map(|_| self.content_bounds),
        }
    }

    pub fn center(&self) -> Option<&dyn Widget> {
        self.center.as_ref().map(|child| child.as_ref())
    }

    pub fn content_bounds(&self) -> Rect {
        self.content_bounds
    }

    pub(crate) fn hit_test_splitter(&self, position: Vec2) -> bool {
        self.splitters
            .iter()
            .any(|splitter| splitter.contains(position))
    }

    /// 推进停靠分隔条悬停和拖动，返回本次 UI 交互更新；不提交项目作者修改。
    pub fn update_interaction(
        &mut self,
        pointer: Option<crate::widgets::widget::PointerState>,
    ) -> Option<crate::widgets::CursorIcon> {
        self.update_interaction_output(pointer).0
    }

    fn update_interaction_output(
        &mut self,
        pointer: Option<crate::widgets::widget::PointerState>,
    ) -> (Option<CursorIcon>, Option<(DockRegion, f32)>) {
        let mut cursor = None;
        let mut resized = None;
        if let Some(pointer) = pointer {
            let hovered = self
                .splitters
                .iter()
                .enumerate()
                .find(|(_, splitter)| splitter.contains(pointer.position))
                .map(|(index, _)| index);
            if hovered != self.hovered_splitter {
                self.hovered_splitter = hovered;
                self.dirty = true;
            }

            if let Some(index) = self.dragging_splitter.or(hovered) {
                let axis = self.splitters[index].axis;
                cursor = Some(match axis {
                    SplitterAxis::Horizontal => CursorIcon::NsResize,
                    SplitterAxis::Vertical => CursorIcon::EwResize,
                });
            }

            if pointer.pressed
                && let Some(index) = hovered
            {
                let boundary = self.splitter_boundary(index);
                let axis = self.splitters[index].axis;
                let grab_offset = match axis {
                    SplitterAxis::Horizontal => pointer.position.y - boundary,
                    SplitterAxis::Vertical => pointer.position.x - boundary,
                };
                self.dragging_splitter = Some(index);
                self.drag_state = Some(DragState {
                    splitter: index,
                    grab_offset,
                });
                self.dirty = true;
            }

            if let Some(drag) = self.drag_state {
                let mut updated = false;
                if let Some(size) = self.compute_drag_target(drag, pointer.position) {
                    updated = self.apply_splitter_delta(drag.splitter, size);
                }
                if pointer.released {
                    self.dragging_splitter = None;
                    self.drag_state = None;
                }
                if updated {
                    self.dirty = true;
                    self.layout_dirty = true;
                    let region = self.splitters[drag.splitter].region;
                    resized = self.current_size(region).map(|size| (region, size));
                }
            }

            if pointer.released && (self.dragging_splitter.is_some() || self.drag_state.is_some()) {
                self.dragging_splitter = None;
                self.drag_state = None;
                self.dirty = true;
            }
        } else {
            if self.hovered_splitter.is_some() {
                self.hovered_splitter = None;
                self.dirty = true;
            }
            if self.dragging_splitter.is_some() || self.drag_state.is_some() {
                self.dragging_splitter = None;
                self.drag_state = None;
                self.dirty = true;
            }
        }

        (cursor, resized)
    }

    fn current_size(&self, region: DockRegion) -> Option<f32> {
        match region {
            DockRegion::Top => self.top.as_ref().map(|child| child.current),
            DockRegion::Bottom => self.bottom.as_ref().map(|child| child.current),
            DockRegion::Left => self.left.as_ref().map(|child| child.current),
            DockRegion::Right => self.right.as_ref().map(|child| child.current),
            DockRegion::Center => None,
        }
    }

    fn compute_drag_target(&self, drag: DragState, position: Vec2) -> Option<f32> {
        let axis = self.splitters[drag.splitter].axis;
        let value = match axis {
            SplitterAxis::Horizontal => position.y - drag.grab_offset,
            SplitterAxis::Vertical => position.x - drag.grab_offset,
        };
        let uses_slots = self.center_slot.is_some()
            || [&self.top, &self.bottom, &self.left, &self.right]
                .into_iter()
                .flatten()
                .any(|child| child.slot.is_some());
        let padding = if uses_slots || self.padding_override.is_some() {
            self.padding()
        } else {
            Insets::default()
        };
        Some(match self.splitters[drag.splitter].region {
            DockRegion::Top => value - self.bounds.min.y - padding.top,
            DockRegion::Bottom => self.bounds.max.y - value - padding.bottom,
            DockRegion::Left => value - self.bounds.min.x - padding.left,
            DockRegion::Right => self.bounds.max.x - value - padding.right,
            DockRegion::Center => return None,
        })
    }

    fn apply_splitter_delta(&mut self, splitter: usize, size: f32) -> bool {
        let region = self.splitters[splitter].region;
        let available = match region {
            DockRegion::Top => self.available_for_top(),
            DockRegion::Bottom => self.available_for_bottom(),
            DockRegion::Left => self.available_for_left(),
            DockRegion::Right => self.available_for_right(),
            DockRegion::Center => return false,
        };

        let changed = match region {
            DockRegion::Top => self
                .top
                .as_mut()
                .map(|child| child.set_current(size, available))
                .unwrap_or(false),
            DockRegion::Bottom => self
                .bottom
                .as_mut()
                .map(|child| child.set_current(size, available))
                .unwrap_or(false),
            DockRegion::Left => self
                .left
                .as_mut()
                .map(|child| child.set_current(size, available))
                .unwrap_or(false),
            DockRegion::Right => self
                .right
                .as_mut()
                .map(|child| child.set_current(size, available))
                .unwrap_or(false),
            DockRegion::Center => false,
        };

        if changed && !self.in_layout {
            let size = self.bounds.size();
            self.layout(self.bounds.min, size);
        }

        changed
    }

    fn splitter_boundary(&self, index: usize) -> f32 {
        match self.splitters[index].region {
            DockRegion::Top => self
                .top
                .as_ref()
                .map(|child| child.region_bounds.max.y)
                .unwrap_or(self.bounds.min.y),
            DockRegion::Bottom => self
                .bottom
                .as_ref()
                .map(|child| child.region_bounds.min.y)
                .unwrap_or(self.bounds.max.y),
            DockRegion::Left => self
                .left
                .as_ref()
                .map(|child| child.region_bounds.max.x)
                .unwrap_or(self.bounds.min.x),
            DockRegion::Right => self
                .right
                .as_ref()
                .map(|child| child.region_bounds.min.x)
                .unwrap_or(self.bounds.max.x),
            DockRegion::Center => 0.0,
        }
    }

    fn available_for_top(&self) -> f32 {
        let mut total = (self.bounds.height() - self.padding().total().y).max(0.0);
        if let Some(child) = &self.bottom {
            total -= child.current;
            if child.resizable {
                total -= self.style.splitter_size;
            }
        }
        if self
            .top
            .as_ref()
            .map(|child| child.resizable)
            .unwrap_or(false)
        {
            total -= self.style.splitter_size;
        }
        total.max(0.0)
    }

    fn available_for_bottom(&self) -> f32 {
        let mut total = (self.bounds.height() - self.padding().total().y).max(0.0);
        if let Some(child) = &self.top {
            total -= child.current;
            if child.resizable {
                total -= self.style.splitter_size;
            }
        }
        if self
            .bottom
            .as_ref()
            .map(|child| child.resizable)
            .unwrap_or(false)
        {
            total -= self.style.splitter_size;
        }
        total.max(0.0)
    }

    fn available_for_left(&self) -> f32 {
        let mut total = (self.bounds.width() - self.padding().total().x).max(0.0);
        if let Some(child) = &self.right {
            total -= child.current;
            if child.resizable {
                total -= self.style.splitter_size;
            }
        }
        if self
            .left
            .as_ref()
            .map(|child| child.resizable)
            .unwrap_or(false)
        {
            total -= self.style.splitter_size;
        }
        total.max(0.0)
    }

    fn available_for_right(&self) -> f32 {
        let mut total = (self.bounds.width() - self.padding().total().x).max(0.0);
        if let Some(child) = &self.left {
            total -= child.current;
            if child.resizable {
                total -= self.style.splitter_size;
            }
        }
        if self
            .right
            .as_ref()
            .map(|child| child.resizable)
            .unwrap_or(false)
        {
            total -= self.style.splitter_size;
        }
        total.max(0.0)
    }

    fn rebuild_splitters(&mut self, splitters: Vec<Splitter>) {
        if self.splitters.len() != splitters.len()
            || self.splitters.iter().zip(splitters.iter()).any(|(a, b)| {
                a.region != b.region || a.visual.min != b.visual.min || a.visual.max != b.visual.max
            })
        {
            self.splitters = splitters;
            self.dirty = true;
        } else {
            self.splitters = splitters;
        }
    }
}

impl Default for DockPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for DockPanel {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let (cursor_icon, resized) = self.update_interaction_output(interaction.pointer);
        let mut output = WidgetUpdate {
            cursor_icon,
            layout_requested: resized.is_some(),
            ..WidgetUpdate::default()
        };
        if let Some((region, size)) = resized {
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::Resized).with_value(
                    UiActionValue::DockSize {
                        region: match region {
                            DockRegion::Top => UiDockRegion::Top,
                            DockRegion::Bottom => UiDockRegion::Bottom,
                            DockRegion::Left => UiDockRegion::Left,
                            DockRegion::Right => UiDockRegion::Right,
                            DockRegion::Center => return output,
                        },
                        size,
                    },
                ));
        }
        output
    }

    fn preferred_size(&self) -> Vec2 {
        let mut width = self.padding().total().x;
        let mut height = self.padding().total().y;

        let top_pref = self
            .top
            .as_ref()
            .map(|child| child.widget().preferred_size())
            .unwrap_or(Vec2::ZERO);
        let bottom_pref = self
            .bottom
            .as_ref()
            .map(|child| child.widget().preferred_size())
            .unwrap_or(Vec2::ZERO);
        let left_pref = self
            .left
            .as_ref()
            .map(|child| child.widget().preferred_size())
            .unwrap_or(Vec2::ZERO);
        let right_pref = self
            .right
            .as_ref()
            .map(|child| child.widget().preferred_size())
            .unwrap_or(Vec2::ZERO);
        let center_pref = self
            .center
            .as_ref()
            .map(|child| child.preferred_size())
            .unwrap_or(Vec2::ZERO);

        let vertical_splitters =
            usize::from(self.left.as_ref().is_some_and(|child| child.resizable))
                + usize::from(self.right.as_ref().is_some_and(|child| child.resizable));
        let horizontal_splitters =
            usize::from(self.top.as_ref().is_some_and(|child| child.resizable))
                + usize::from(self.bottom.as_ref().is_some_and(|child| child.resizable));
        let horizontal = left_pref.x
            + right_pref.x
            + center_pref.x
            + self.style.splitter_size * vertical_splitters as f32;
        width = width.max(horizontal + self.padding().total().x);
        width = width
            .max(top_pref.x + self.padding().total().x)
            .max(bottom_pref.x + self.padding().total().x);

        let middle_height = center_pref.y.max(left_pref.y).max(right_pref.y);
        height += top_pref.y
            + bottom_pref.y
            + middle_height
            + self.style.splitter_size * horizontal_splitters as f32;
        Vec2::new(width, height)
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        self.measure_with(MeasureInput {
            constraints,
            known_outer_size: [None, None],
        })
    }

    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            return Vec2::ZERO;
        }
        let has_slots = self.center_slot.is_some()
            || [&self.top, &self.bottom, &self.left, &self.right]
                .into_iter()
                .flatten()
                .any(|child| child.slot.is_some());
        if !has_slots {
            return input.constraints.constrain(self.preferred_size());
        }
        let padding = self.padding().total();
        let mut remaining = [
            input.known_outer_size[0].map(|v| (v - padding.x).max(0.0)),
            input.known_outer_size[1].map(|v| (v - padding.y).max(0.0)),
        ];
        let max = Vec2::new(
            (input.constraints.max.x - padding.x).max(0.0),
            (input.constraints.max.y - padding.y).max(0.0),
        );
        let mut sizes = [Vec2::ZERO; 5];
        let mut gaps = Vec2::ZERO;
        for (index, child) in [&self.top, &self.bottom, &self.left, &self.right]
            .into_iter()
            .enumerate()
        {
            let Some(child) = child else {
                continue;
            };
            let axis = if index < 2 { 1 } else { 0 };
            let requested = if child.resizable && child.current > f32::EPSILON {
                Some(child.current)
            } else {
                match child.size {
                    DockSize::Pixels(value) => Some(metrics::extent(value)),
                    DockSize::Fraction(_) => remaining[axis].map(|basis| child.size.resolve(basis)),
                }
            };
            let extent = requested.map(|value| {
                value
                    .max(child.min_size)
                    .min(child.max_size.unwrap_or(f32::INFINITY))
                    .min(remaining[axis].unwrap_or(f32::INFINITY))
            });
            let mut region = remaining;
            region[axis] = extent;
            let slot = child
                .slot
                .filter(|(id, _)| *id == child.id())
                .map(|(_, slot)| slot);
            sizes[index] = measure_dock_child(child.widget(), slot, region, max)
                + slot
                    .map(|slot| slot.item.margin.total())
                    .unwrap_or(Vec2::ZERO);
            sizes[index][axis] = extent.unwrap_or(sizes[index][axis]);
            let gap = if child.resizable {
                self.style.splitter_size
            } else {
                0.0
            };
            gaps[axis] += gap;
            remaining[axis] = remaining[axis]
                .zip(extent)
                .map(|(remaining, extent)| (remaining - extent - gap).max(0.0));
        }
        if let Some(center) = &self.center {
            let slot = self
                .center_slot
                .filter(|(id, _)| *id == center.id())
                .map(|(_, slot)| slot);
            sizes[4] = measure_dock_child(center.as_ref(), slot, remaining, max)
                + slot
                    .map(|slot| slot.item.margin.total())
                    .unwrap_or(Vec2::ZERO);
        }
        input.constraints.constrain(
            Vec2::new(
                (sizes[2].x + sizes[3].x + sizes[4].x + gaps.x)
                    .max(sizes[0].x)
                    .max(sizes[1].x),
                sizes[0].y + sizes[1].y + sizes[2].y.max(sizes[3].y).max(sizes[4].y) + gaps.y,
            ) + padding,
        )
    }

    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.style.normalize_layout_metrics();
        let max_size = metrics::size(max_size);
        // 按 Top/Bottom/Left/Right 的顺序逐步收缩可用矩形，最后区域留给 Center。
        self.in_layout = true;
        let panel_width = max_size.x.max(0.0);
        let panel_height = max_size.y.max(0.0);
        let new_bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + panel_width, origin.y + panel_height),
        );
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        } else {
            self.bounds = new_bounds;
        }

        let mut splitters = Vec::new();

        self.last_layout_error = None;
        let padding = self.padding();
        let mut content_min = Vec2::new(origin.x + padding.left, origin.y + padding.top);
        let mut content_max = Vec2::new(
            origin.x + panel_width - padding.right,
            origin.y + panel_height - padding.bottom,
        );

        if content_max.x < content_min.x {
            content_max.x = content_min.x;
        }
        if content_max.y < content_min.y {
            content_max.y = content_min.y;
        }

        if let Some(child) = self.top.as_mut() {
            let available = (content_max.y - content_min.y).max(0.0);
            let height = child.resolve(available).min(available);
            let size = Vec2::new((content_max.x - content_min.x).max(0.0), height);
            let position = Vec2::new(content_min.x, content_min.y);
            if let Err(error) = child.arrange_region(Rect::from_min_max(position, position + size))
            {
                self.last_layout_error = Some(error);
            }
            let end = (content_min.y + height).min(content_max.y);
            if child.resizable {
                let min_y = end;
                let max_y = (end + self.style.splitter_size).min(content_max.y);
                let visual = Rect::from_min_max(
                    Vec2::new(content_min.x, min_y),
                    Vec2::new(content_max.x, max_y),
                );
                let hit = Rect::from_min_max(
                    Vec2::new(content_min.x, min_y),
                    Vec2::new(
                        content_max.x,
                        (max_y + self.style.splitter_hit_extend).min(origin.y + panel_height),
                    ),
                );
                splitters.push(Splitter {
                    region: DockRegion::Top,
                    axis: SplitterAxis::Horizontal,
                    visual,
                    hit,
                });
                content_min.y = max_y.min(content_max.y);
            } else {
                content_min.y = end;
            }
        }

        if let Some(child) = self.bottom.as_mut() {
            let available = (content_max.y - content_min.y).max(0.0);
            let height = child.resolve(available).min(available);
            let start = (content_max.y - height).max(content_min.y);
            let size = Vec2::new((content_max.x - content_min.x).max(0.0), height);
            let position = Vec2::new(content_min.x, start);
            if let Err(error) = child.arrange_region(Rect::from_min_max(position, position + size))
            {
                self.last_layout_error = Some(error);
            }
            if child.resizable {
                let min_y = (start - self.style.splitter_size).max(content_min.y);
                let visual = Rect::from_min_max(
                    Vec2::new(content_min.x, min_y),
                    Vec2::new(content_max.x, start),
                );
                let hit = Rect::from_min_max(
                    Vec2::new(content_min.x, min_y),
                    Vec2::new(
                        content_max.x,
                        (start + self.style.splitter_hit_extend).min(origin.y + panel_height),
                    ),
                );
                splitters.push(Splitter {
                    region: DockRegion::Bottom,
                    axis: SplitterAxis::Horizontal,
                    visual,
                    hit,
                });
                content_max.y = min_y.max(content_min.y);
            } else {
                content_max.y = start;
            }
        }

        if let Some(child) = self.left.as_mut() {
            let available = (content_max.x - content_min.x).max(0.0);
            let width = child.resolve(available).min(available);
            let size = Vec2::new(width, (content_max.y - content_min.y).max(0.0));
            let position = Vec2::new(content_min.x, content_min.y);
            if let Err(error) = child.arrange_region(Rect::from_min_max(position, position + size))
            {
                self.last_layout_error = Some(error);
            }
            let end = (content_min.x + width).min(content_max.x);
            if child.resizable {
                let min_x = end;
                let max_x = (end + self.style.splitter_size).min(content_max.x);
                let visual = Rect::from_min_max(
                    Vec2::new(min_x, content_min.y),
                    Vec2::new(max_x, content_max.y),
                );
                let hit = Rect::from_min_max(
                    Vec2::new(min_x, content_min.y),
                    Vec2::new(
                        (max_x + self.style.splitter_hit_extend).min(origin.x + panel_width),
                        content_max.y,
                    ),
                );
                splitters.push(Splitter {
                    region: DockRegion::Left,
                    axis: SplitterAxis::Vertical,
                    visual,
                    hit,
                });
                content_min.x = max_x.min(content_max.x);
            } else {
                content_min.x = end;
            }
        }

        if let Some(child) = self.right.as_mut() {
            let available = (content_max.x - content_min.x).max(0.0);
            let width = child.resolve(available).min(available);
            let start = (content_max.x - width).max(content_min.x);
            let size = Vec2::new(width, (content_max.y - content_min.y).max(0.0));
            let position = Vec2::new(start, content_min.y);
            if let Err(error) = child.arrange_region(Rect::from_min_max(position, position + size))
            {
                self.last_layout_error = Some(error);
            }
            if child.resizable {
                let min_x = (start - self.style.splitter_size).max(content_min.x);
                let visual = Rect::from_min_max(
                    Vec2::new(min_x, content_min.y),
                    Vec2::new(start, content_max.y),
                );
                let hit = Rect::from_min_max(
                    Vec2::new(min_x, content_min.y),
                    Vec2::new(
                        (start + self.style.splitter_hit_extend).min(origin.x + panel_width),
                        content_max.y,
                    ),
                );
                splitters.push(Splitter {
                    region: DockRegion::Right,
                    axis: SplitterAxis::Vertical,
                    visual,
                    hit,
                });
                content_max.x = min_x.max(content_min.x);
            } else {
                content_max.x = start;
            }
        }

        let new_content = Rect::from_min_max(content_min, content_max);
        if self.content_bounds.min != new_content.min || self.content_bounds.max != new_content.max
        {
            self.content_bounds = new_content;
            self.dirty = true;
        } else {
            self.content_bounds = new_content;
        }
        if let Some(center) = self.center.as_mut() {
            let width = (content_max.x - content_min.x).max(0.0);
            let height = (content_max.y - content_min.y).max(0.0);
            let slot = self
                .center_slot
                .filter(|(id, _)| *id == center.id())
                .map(|(_, slot)| slot);
            if let Err(error) = arrange_dock_child(
                center.as_mut(),
                slot,
                Rect::from_min_max(content_min, content_min + Vec2::new(width, height)),
            ) {
                self.last_layout_error = Some(error);
            }
        }

        self.rebuild_splitters(splitters);

        self.in_layout = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        draw_container_background(renderer, self.bounds, &self.style.container);

        if let Some(center) = &self.center {
            renderer.render_widget(center.as_ref());
        }
        if let Some(child) = &self.left {
            renderer.render_widget(child.widget());
        }
        if let Some(child) = &self.right {
            renderer.render_widget(child.widget());
        }
        if let Some(child) = &self.top {
            renderer.render_widget(child.widget());
        }
        if let Some(child) = &self.bottom {
            renderer.render_widget(child.widget());
        }

        for (index, splitter) in self.splitters.iter().enumerate() {
            let highlighted =
                self.dragging_splitter == Some(index) || self.hovered_splitter == Some(index);
            let color = if self.dragging_splitter == Some(index) {
                self.style.splitter_active_color
            } else if self.hovered_splitter == Some(index) {
                self.style.splitter_hover_color
            } else {
                self.style.splitter_color
            };
            let paint_rect = if highlighted {
                self.splitter_highlight_rect(splitter)
            } else {
                splitter.visual
            };
            renderer.draw_rect(paint_rect, Some(color), None);

            let handle_color = if highlighted {
                Color32::from_rgba_unmultiplied(220, 235, 248, 210)
            } else {
                Color32::from_rgba_unmultiplied(140, 150, 172, 170)
            };
            self.render_splitter_handle(renderer, paint_rect, splitter.axis, handle_color);
        }
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.top
            .as_ref()
            .map(|child| child.widget().is_dirty())
            .unwrap_or(false)
            || self
                .bottom
                .as_ref()
                .map(|child| child.widget().is_dirty())
                .unwrap_or(false)
            || self
                .left
                .as_ref()
                .map(|child| child.widget().is_dirty())
                .unwrap_or(false)
            || self
                .right
                .as_ref()
                .map(|child| child.widget().is_dirty())
                .unwrap_or(false)
            || self
                .center
                .as_ref()
                .map(|child| child.is_dirty())
                .unwrap_or(false)
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.layout_dirty {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::widgets::widget::WidgetInvalidation::Paint
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        if let Some(child) = self.top.as_mut() {
            child.widget_mut().mark_clean();
        }
        if let Some(child) = self.bottom.as_mut() {
            child.widget_mut().mark_clean();
        }
        if let Some(child) = self.left.as_mut() {
            child.widget_mut().mark_clean();
        }
        if let Some(child) = self.right.as_mut() {
            child.widget_mut().mark_clean();
        }
        if let Some(child) = self.center.as_mut() {
            child.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for child in [
            self.top(),
            self.bottom(),
            self.left(),
            self.right(),
            self.center(),
        ]
        .into_iter()
        .flatten()
        {
            visitor(child);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(child) = self.top_mut() {
            visitor(child.as_mut());
        }
        if let Some(child) = self.bottom_mut() {
            visitor(child.as_mut());
        }
        if let Some(child) = self.left_mut() {
            visitor(child.as_mut());
        }
        if let Some(child) = self.right_mut() {
            visitor(child.as_mut());
        }
        if let Some(child) = self.center_mut() {
            visitor(child.as_mut());
        }
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.hit_test_splitter(position)
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(DockPanelStyle::from_theme(theme));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl DockPanel {
    fn render_splitter_handle(
        &self,
        renderer: &mut Renderer,
        rect: Rect,
        axis: SplitterAxis,
        color: Color32,
    ) {
        let radius = 1.2;
        for center in splitter_handle_centers(rect, axis) {
            renderer.draw_circle(center, radius, Some(color), None);
        }
    }

    fn splitter_highlight_rect(&self, splitter: &Splitter) -> Rect {
        let center = (splitter.visual.min + splitter.visual.max) * 0.5;
        let highlight_size = self
            .style
            .splitter_highlight_size
            .max(self.style.splitter_size);
        let size = match splitter.axis {
            SplitterAxis::Horizontal => Vec2::new(splitter.visual.width(), highlight_size),
            SplitterAxis::Vertical => Vec2::new(highlight_size, splitter.visual.height()),
        };
        Rect::from_center_size(center, size)
    }
}

fn validate_dock_slot(widget: &dyn Widget, slot: &OverlaySlot) -> Result<(), LayoutError> {
    slot.validate()?;
    if widget.layout_support() == LayoutSupport::LegacyIntrinsic
        && (slot.item.size.width != LayoutLength::Auto
            || slot.item.size.height != LayoutLength::Auto
            || slot.horizontal == Align::Stretch
            || slot.vertical == Align::Stretch
            || slot.item.limits != SizeLimits::default())
    {
        return Err(LayoutError::new(
            "slot",
            "child does not support exact slot arrangement",
        ));
    }
    Ok(())
}

fn measure_dock_child(
    widget: &dyn Widget,
    slot: Option<OverlaySlot>,
    region: [Option<f32>; 2],
    max: Vec2,
) -> Vec2 {
    let Some(slot) = slot else {
        return widget.measure_with(MeasureInput {
            constraints: LayoutConstraints::loose(max),
            known_outer_size: [None, None],
        });
    };
    let item = slot.item;
    let mut known = [None, None];
    for (axis, (length, align)) in [
        (item.size.width, slot.horizontal),
        (item.size.height, slot.vertical),
    ]
    .into_iter()
    .enumerate()
    {
        known[axis] = match length {
            LayoutLength::Pixels(value) => Some(value),
            LayoutLength::Percent(value) => region[axis].map(|basis| basis * value),
            LayoutLength::Auto if align == Align::Stretch => {
                region[axis].map(|basis| (basis - item.margin.total()[axis]).max(0.0))
            }
            LayoutLength::Auto => None,
        }
        .map(|value| {
            value
                .max(item.limits.min[axis])
                .min(item.limits.max[axis].unwrap_or(f32::INFINITY))
        });
    }
    let intrinsic = widget.measure_with(MeasureInput {
        constraints: LayoutConstraints::new(
            Vec2::new(known[0].unwrap_or(0.0), known[1].unwrap_or(0.0)),
            Vec2::new(known[0].unwrap_or(max.x), known[1].unwrap_or(max.y)),
        ),
        known_outer_size: known,
    });
    Vec2::new(
        known[0]
            .unwrap_or(intrinsic.x)
            .max(item.limits.min.x)
            .min(item.limits.max[0].unwrap_or(f32::INFINITY)),
        known[1]
            .unwrap_or(intrinsic.y)
            .max(item.limits.min.y)
            .min(item.limits.max[1].unwrap_or(f32::INFINITY)),
    )
}

fn arrange_dock_child(
    widget: &mut dyn Widget,
    slot: Option<OverlaySlot>,
    rect: Rect,
) -> Result<(), LayoutError> {
    let Some(slot) = slot else {
        widget.arrange(rect);
        return Ok(());
    };
    validate_dock_slot(widget, &slot)?;
    let intrinsic = if widget.layout_support() == LayoutSupport::LegacyIntrinsic {
        widget.preferred_size()
    } else {
        measure_dock_child(
            widget,
            Some(slot),
            [Some(rect.width()), Some(rect.height())],
            rect.size(),
        )
    };
    let target = slot.resolve(rect, intrinsic)?;
    widget.arrange_in_slot(target);
    Ok(())
}

fn splitter_handle_centers(rect: Rect, axis: SplitterAxis) -> [Vec2; 3] {
    let gap = 4.5;
    let center = (rect.min + rect.max) * 0.5;
    match axis {
        SplitterAxis::Horizontal => [
            Vec2::new(center.x - gap, center.y),
            center,
            Vec2::new(center.x + gap, center.y),
        ],
        SplitterAxis::Vertical => [
            Vec2::new(center.x, center.y - gap),
            center,
            Vec2::new(center.x, center.y + gap),
        ],
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [red, green, blue, _] = color.to_rgba();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

impl DockPanel {
    fn apply_resolved_style(&mut self, style: DockPanelStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: DockPanelStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl DockPanelStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.container.border_width == other.container.border_width
            && self.container.corner_radii == other.container.corner_radii
            && self.padding == other.padding
            && self.splitter_size == other.splitter_size
            && self.splitter_highlight_size == other.splitter_highlight_size
            && self.splitter_hit_extend == other.splitter_hit_extend
    }
}

impl DockPanel {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{
        Label, UiDockRegion,
        widget::{PointerState, WidgetInvalidation},
    };

    #[test]
    fn managed_dock_uses_theme_surface_and_accent_splitter() {
        let light = Theme::light();
        let mut panel = DockPanel::new();
        panel.apply_theme(&light);

        assert_eq!(
            panel.style().container.background,
            Some(light.palette.surface)
        );
        assert_eq!(panel.style().splitter_hover_color, light.palette.accent);
        assert_eq!(panel.style().splitter_active_color, light.palette.accent);
    }

    #[test]
    fn runtime_resize_action_reports_region_and_clamped_size() {
        let mut panel = DockPanel::new();
        panel.set_left(
            DockItem::new(Label::new("Explorer"), DockSize::Pixels(160.0))
                .min_size(96.0)
                .max_size(Some(240.0))
                .resizable(true),
        );
        panel.set_center(Label::new("Editor"));
        panel.layout(Vec2::ZERO, Vec2::new(640.0, 480.0));
        let splitter = panel.splitters[0].hit;
        let start = splitter.min + splitter.size() * 0.5;

        Widget::apply_event_state(
            &mut panel,
            EventState {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        let output = Widget::apply_event_state(
            &mut panel,
            EventState {
                pointer: Some(PointerState {
                    position: start + Vec2::new(400.0, 0.0),
                    pressed: false,
                    released: false,
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );

        assert_eq!(output.cursor_icon, Some(CursorIcon::EwResize));
        assert_eq!(output.actions.len(), 1);
        assert_eq!(output.actions[0].kind, UiActionKind::Resized);
        assert_eq!(
            output.actions[0].value,
            UiActionValue::DockSize {
                region: UiDockRegion::Left,
                size: 240.0,
            }
        );
    }

    #[test]
    fn default_splitter_matches_vscode_resting_and_highlight_widths() {
        let mut panel = DockPanel::new();
        panel.set_left(
            DockItem::new(Label::new("Explorer"), DockSize::Pixels(160.0)).resizable(true),
        );
        panel.set_top(DockItem::new(Label::new("Toolbar"), DockSize::Pixels(48.0)).resizable(true));
        panel.set_center(Label::new("Editor"));
        panel.layout(Vec2::ZERO, Vec2::new(640.0, 480.0));

        for splitter in &panel.splitters {
            let highlight = panel.splitter_highlight_rect(splitter);
            let handle_centers = splitter_handle_centers(highlight, splitter.axis);
            match splitter.axis {
                SplitterAxis::Horizontal => {
                    assert_eq!(splitter.visual.height(), 4.0);
                    assert_eq!(highlight.height(), 4.0);
                    assert_eq!(highlight.width(), splitter.visual.width());
                    assert_eq!(handle_centers[1].x - handle_centers[0].x, 4.5);
                    assert_eq!(handle_centers[2].x - handle_centers[1].x, 4.5);
                }
                SplitterAxis::Vertical => {
                    assert_eq!(splitter.visual.width(), 4.0);
                    assert_eq!(highlight.width(), 4.0);
                    assert_eq!(highlight.height(), splitter.visual.height());
                    assert_eq!(handle_centers[1].y - handle_centers[0].y, 4.5);
                    assert_eq!(handle_centers[2].y - handle_centers[1].y, 4.5);
                }
            }
            assert_eq!(
                (highlight.min + highlight.max) * 0.5,
                (splitter.visual.min + splitter.visual.max) * 0.5
            );
        }
    }

    #[test]
    fn splitter_cursor_uses_only_the_configured_hot_zone_and_stays_during_drag() {
        let style = DockPanelStyle {
            splitter_size: 1.0,
            splitter_hit_extend: 3.0,
            ..DockPanelStyle::default()
        };
        let mut panel = DockPanel::with_style(style);
        panel.set_left(
            DockItem::new(Label::new("Explorer"), DockSize::Pixels(160.0)).resizable(true),
        );
        panel.set_right(
            DockItem::new(Label::new("Inspector"), DockSize::Pixels(180.0)).resizable(true),
        );
        panel.set_center(Label::new("Editor"));
        panel.layout(Vec2::ZERO, Vec2::new(800.0, 480.0));
        panel.mark_clean();

        let left_hit = panel.splitters[0].hit;
        let left_y = (left_hit.min.y + left_hit.max.y) * 0.5;
        assert_eq!(left_hit.width(), 4.0);
        assert_eq!(
            panel.update_interaction(Some(PointerState {
                position: Vec2::new(left_hit.min.x - 0.01, left_y),
                ..Default::default()
            })),
            None
        );
        assert_eq!(panel.invalidation(), WidgetInvalidation::Clean);
        assert_eq!(
            panel.update_interaction(Some(PointerState {
                position: Vec2::new(left_hit.max.x, left_y),
                ..Default::default()
            })),
            Some(CursorIcon::EwResize)
        );
        assert_eq!(panel.invalidation(), WidgetInvalidation::Paint);

        panel.update_interaction(Some(PointerState {
            position: Vec2::new(left_hit.max.x, left_y),
            pressed: true,
            released: false,
        }));
        assert_eq!(
            panel.update_interaction(Some(PointerState {
                position: Vec2::new(left_hit.max.x + 80.0, left_y),
                pressed: true,
                released: false,
            })),
            Some(CursorIcon::EwResize)
        );

        let right = &panel.splitters[1];
        assert_eq!(right.hit.width(), 4.0);
        assert_eq!(right.hit.min.x, right.visual.min.x);
        assert_eq!(right.hit.max.x, right.visual.max.x + 3.0);
    }

    #[test]
    fn splitter_hot_zones_avoid_neighbor_scrollbar_edges() {
        let mut panel = DockPanel::new();
        panel.set_top(DockItem::new(Label::new("Top"), DockSize::Pixels(80.0)).resizable(true));
        panel.set_bottom(
            DockItem::new(Label::new("Bottom"), DockSize::Pixels(80.0)).resizable(true),
        );
        panel.set_left(DockItem::new(Label::new("Left"), DockSize::Pixels(120.0)).resizable(true));
        panel
            .set_right(DockItem::new(Label::new("Right"), DockSize::Pixels(120.0)).resizable(true));
        panel.set_center(Label::new("Editor"));
        panel.layout(Vec2::ZERO, Vec2::new(640.0, 480.0));

        for splitter in &panel.splitters {
            match splitter.region {
                DockRegion::Top => {
                    assert_eq!(splitter.hit.min.y, splitter.visual.min.y);
                    assert!(splitter.hit.max.y > splitter.visual.max.y);
                }
                DockRegion::Bottom => {
                    assert_eq!(splitter.hit.min.y, splitter.visual.min.y);
                    assert!(splitter.hit.max.y > splitter.visual.max.y);
                }
                DockRegion::Left => {
                    assert_eq!(splitter.hit.min.x, splitter.visual.min.x);
                    assert!(splitter.hit.max.x > splitter.visual.max.x);
                }
                DockRegion::Right => {
                    assert_eq!(splitter.hit.min.x, splitter.visual.min.x);
                    assert!(splitter.hit.max.x > splitter.visual.max.x);
                }
                DockRegion::Center => unreachable!("center never owns a splitter"),
            }
        }
    }

    fn zero_padding_panel() -> DockPanel {
        DockPanel::with_style(DockPanelStyle {
            padding: Vec2::ZERO,
            ..Default::default()
        })
    }

    fn half_slot() -> OverlaySlot {
        let mut slot = OverlaySlot {
            horizontal: Align::End,
            vertical: Align::Stretch,
            ..Default::default()
        };
        slot.item.size.width = LayoutLength::Percent(0.5);
        slot
    }

    #[test]
    fn slot_percent_uses_allocated_region_and_tracks_resizing() {
        let mut panel = zero_padding_panel();
        let id = panel
            .set_item_with_slot(
                DockRegion::Left,
                DockItem::new(crate::Button::new("left"), DockSize::Pixels(160.0)).resizable(true),
                half_slot(),
            )
            .unwrap();
        panel
            .set_center_widget_with_slot(Box::new(crate::Button::new("center")), half_slot())
            .unwrap();
        panel.arrange_in_slot(Rect::from_min_max(
            Vec2::new(10.0, 20.0),
            Vec2::new(650.0, 420.0),
        ));
        assert_eq!(panel.bounds().size(), Vec2::new(640.0, 400.0));
        assert_eq!(panel.left().unwrap().bounds().min, Vec2::new(90.0, 20.0));
        assert_eq!(
            panel.left().unwrap().bounds().size(),
            Vec2::new(80.0, 400.0)
        );
        assert_eq!(panel.center().unwrap().bounds().width(), 238.0);
        assert_eq!(panel.region_rect(DockRegion::Left).unwrap().width(), 160.0);
        assert_eq!(
            panel.region_rect(DockRegion::Center).unwrap().width(),
            476.0
        );
        assert_eq!(panel.region_rect(DockRegion::Top), None);
        assert!(panel.apply_splitter_delta(0, 240.0));
        assert_eq!(panel.left().unwrap().bounds().width(), 120.0);
        assert_eq!(panel.region_rect(DockRegion::Left).unwrap().width(), 240.0);
        let old_splitter = panel.splitters[0].visual;
        let mut slot = half_slot();
        slot.horizontal = Align::Start;
        slot.item.margin.left = 10.0;
        panel.set_slot(id, slot).unwrap();
        panel.arrange_in_slot(panel.bounds());
        assert_eq!(panel.splitters[0].visual, old_splitter);
        assert_eq!(panel.splitter_boundary(0), 250.0);
        let hit = panel.splitters[0].hit;
        assert!(panel.captures_pointer_before_children(hit.min + hit.size() * 0.5));
        panel.update_interaction(Some(PointerState {
            position: hit.min,
            pressed: true,
            released: false,
        }));
        panel.update_interaction(Some(PointerState {
            position: hit.min + Vec2::new(20.0, 0.0),
            pressed: false,
            released: false,
        }));
        assert_eq!(panel.left.as_ref().unwrap().current, 260.0);
        assert_eq!(panel.left().unwrap().bounds().width(), 130.0);
    }

    #[test]
    fn invalid_slots_are_atomic_and_replace_remove_clear_identity() {
        let mut panel = zero_padding_panel();
        let id = panel
            .set_item_with_slot(
                DockRegion::Top,
                DockItem::new(crate::Button::new("top"), DockSize::Pixels(60.0)),
                half_slot(),
            )
            .unwrap();
        panel.mark_clean();
        let mut invalid = half_slot();
        invalid.item.margin.right = f32::NAN;
        assert!(panel.set_slot(id, invalid).is_err());
        assert_eq!(panel.slot(id), Some(&half_slot()));
        assert_eq!(panel.invalidation(), WidgetInvalidation::Clean);
        assert!(
            panel
                .set_item_with_slot(
                    DockRegion::Top,
                    DockItem::new(crate::RadioButton::new("legacy"), DockSize::Pixels(60.0)),
                    half_slot()
                )
                .is_err()
        );
        assert_eq!(panel.top().unwrap().id(), id);
        panel.set_top(DockItem::new(
            crate::Button::new("replacement"),
            DockSize::Pixels(60.0),
        ));
        assert_eq!(panel.slot(id), None);
        let center = panel
            .set_center_widget_with_slot(Box::new(crate::Button::new("center")), half_slot())
            .unwrap();
        panel.remove(DockRegion::Center);
        assert_eq!(panel.slot(center), None);
    }

    #[test]
    fn legacy_fraction_remains_fraction_of_remaining_area() {
        let mut panel = zero_padding_panel();
        panel.set_top(
            DockItem::new(crate::Button::new("top"), DockSize::Fraction(0.5)).min_size(0.0),
        );
        panel.set_bottom(
            DockItem::new(crate::Button::new("bottom"), DockSize::Fraction(0.5)).min_size(0.0),
        );
        panel.set_left(
            DockItem::new(crate::Button::new("left"), DockSize::Fraction(0.5)).min_size(0.0),
        );
        panel.set_right(
            DockItem::new(crate::Button::new("right"), DockSize::Fraction(0.5)).min_size(0.0),
        );
        panel.set_center(crate::Button::new("center"));
        panel.layout(Vec2::ZERO, Vec2::new(800.0, 600.0));
        assert_eq!(panel.top.as_ref().unwrap().region_bounds.height(), 300.0);
        assert_eq!(panel.bottom.as_ref().unwrap().region_bounds.height(), 150.0);
        assert_eq!(panel.left.as_ref().unwrap().region_bounds.width(), 400.0);
        assert_eq!(panel.right.as_ref().unwrap().region_bounds.width(), 200.0);
        assert_eq!(panel.content_bounds().size(), Vec2::new(200.0, 150.0));
    }

    #[test]
    fn asymmetric_padding_is_validated_and_used_for_regions() {
        let mut panel = zero_padding_panel();
        let padding = Insets {
            left: 10.0,
            top: 20.0,
            right: 30.0,
            bottom: 40.0,
        };
        panel.set_padding(padding).unwrap();
        assert!(
            panel
                .set_padding(Insets {
                    left: -1.0,
                    ..padding
                })
                .is_err()
        );
        assert_eq!(panel.padding(), padding);
        panel
            .set_center_widget_with_slot(Box::new(crate::Button::new("center")), half_slot())
            .unwrap();
        panel.layout(Vec2::ZERO, Vec2::new(240.0, 160.0));
        assert_eq!(panel.content_bounds().size(), Vec2::new(200.0, 100.0));
        assert_eq!(
            panel.center().unwrap().bounds(),
            Rect::from_min_max(Vec2::new(110.0, 20.0), Vec2::new(210.0, 120.0))
        );
    }

    #[test]
    fn finite_measure_max_is_not_a_percentage_basis() {
        let mut panel = zero_padding_panel();
        let mut slot = half_slot();
        slot.vertical = Align::Start;
        let button = crate::Button::new("intrinsic");
        let intrinsic = button.measure(LayoutConstraints::loose(Vec2::new(500.0, 200.0)));
        panel
            .set_center_widget_with_slot(Box::new(button), slot)
            .unwrap();
        let loose = panel.measure_with(MeasureInput::loose(Vec2::new(500.0, 200.0)));
        assert_eq!(loose, intrinsic);
        let known = panel.measure_with(MeasureInput {
            constraints: LayoutConstraints::loose(Vec2::new(500.0, 200.0)),
            known_outer_size: [Some(500.0), None],
        });
        assert_eq!(known.x, 250.0);
    }

    #[test]
    fn removing_a_dragged_region_releases_splitter_ownership() {
        let mut panel = zero_padding_panel();
        panel.set_left(
            DockItem::new(crate::Button::new("left"), DockSize::Pixels(160.0)).resizable(true),
        );
        panel.set_right(
            DockItem::new(crate::Button::new("right"), DockSize::Pixels(160.0)).resizable(true),
        );
        panel.layout(Vec2::ZERO, Vec2::new(800.0, 400.0));
        let position = panel.splitters[1].hit.min;
        panel.update_interaction(Some(PointerState {
            position,
            pressed: true,
            released: false,
        }));
        assert!(panel.drag_state.is_some());
        panel.remove(DockRegion::Right);
        panel.layout(Vec2::ZERO, Vec2::new(800.0, 400.0));
        assert!(panel.drag_state.is_none());
        panel.update_interaction(Some(PointerState {
            position,
            pressed: false,
            released: false,
        }));
        assert_eq!(panel.left.as_ref().unwrap().current, 160.0);
    }

    #[test]
    fn slot_drag_uses_region_origin_with_padding() {
        let mut panel = DockPanel::new();
        panel
            .set_item_with_slot(
                DockRegion::Left,
                DockItem::new(crate::Button::new("left"), DockSize::Pixels(160.0)).resizable(true),
                half_slot(),
            )
            .unwrap();
        panel.layout(Vec2::new(20.0, 30.0), Vec2::new(800.0, 400.0));
        let position = panel.splitters[0].hit.min;
        panel.update_interaction(Some(PointerState {
            position,
            pressed: true,
            released: false,
        }));
        panel.update_interaction(Some(PointerState {
            position: position + Vec2::new(20.0, 0.0),
            pressed: false,
            released: false,
        }));
        assert_eq!(panel.left.as_ref().unwrap().current, 180.0);
    }
}
