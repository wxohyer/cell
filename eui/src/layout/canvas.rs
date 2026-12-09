//! 可平移、可缩放的二维画布容器，适合编辑器工作区和大尺寸设计稿。

use crate::widgets::widget::WidgetSurface;
use math::{Rect, Vec2};
use uuid::Uuid;

use crate::layout::{ItemLayout, LayoutError, LayoutLength, LayoutSupport, MeasureInput};
use crate::renderer::Renderer;
use crate::widgets::widget::{
    EventContext, LayoutConstraints, PointerEvent, PointerEventKind, UiEvent, UiEventKind,
    UiEventPhase, Widget, WidgetId, WidgetRef,
};

/// [`Canvas`] 中单个子控件的画布定位与层级配置。
///
/// 子控件按 `(x, y)` 定位在画布内容坐标系中，尺寸由 `item`（宽、高、最小/最大尺寸、外边距）决定，
/// 前后绘制与指针命中顺序由 `z_index` 决定（值越大越靠前，同值保持添加顺序）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CanvasSlot {
    pub item: ItemLayout,
    pub x: f32,
    pub y: f32,
    pub z_index: i32,
}

impl CanvasSlot {
    /// 校验画布定位与尺寸字段是否为合法有限数值。
    pub fn validate(&self) -> Result<(), LayoutError> {
        self.item.validate()?;
        if !self.x.is_finite() {
            return Err(LayoutError::new("slot-x", "requires a finite number"));
        }
        if !self.y.is_finite() {
            return Err(LayoutError::new("slot-y", "requires a finite number"));
        }
        Ok(())
    }

    /// 在画布内容空间中解析子控件矩形（未应用视图平移和缩放）。
    pub fn resolve_canvas_rect(
        &self,
        basis_size: Vec2,
        intrinsic: Vec2,
    ) -> Result<Rect, LayoutError> {
        self.validate()?;
        let resolve_axis = |length: LayoutLength, basis: f32, intrinsic: f32| match length {
            LayoutLength::Auto => intrinsic.max(0.0),
            LayoutLength::Pixels(value) => value.max(0.0),
            LayoutLength::Percent(ratio) => (basis * ratio).max(0.0),
        };
        let raw_size = Vec2::new(
            resolve_axis(self.item.size.width, basis_size.x.max(0.0), intrinsic.x),
            resolve_axis(self.item.size.height, basis_size.y.max(0.0), intrinsic.y),
        );
        let size = Vec2::new(
            raw_size
                .x
                .max(self.item.limits.min.x)
                .min(self.item.limits.max[0].unwrap_or(f32::INFINITY)),
            raw_size
                .y
                .max(self.item.limits.min.y)
                .min(self.item.limits.max[1].unwrap_or(f32::INFINITY)),
        );
        let min = Vec2::new(
            self.x + self.item.margin.left,
            self.y + self.item.margin.top,
        );
        Ok(Rect::from_min_max(min, min + size))
    }
}

/// [`Canvas`] 当前视图配置的快照，负责在内容与屏幕空间之间转换坐标。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasTransform {
    /// 内容可见的屏幕空间视口矩形。
    pub viewport: Rect,
    /// 可见区域左上角在内容空间的位置。
    pub view_origin: Vec2,
    /// 内容空间到屏幕空间的缩放倍率。
    pub zoom: f32,
}

impl CanvasTransform {
    fn safe_zoom(&self) -> f32 {
        if self.zoom <= f32::EPSILON {
            1.0
        } else {
            self.zoom
        }
    }

    /// 将画布坐标转换为屏幕逻辑像素坐标。
    pub fn canvas_to_screen(&self, point: Vec2) -> Vec2 {
        let zoom = self.safe_zoom();
        Vec2::new(
            self.viewport.min.x + (point.x - self.view_origin.x) * zoom,
            self.viewport.min.y + (point.y - self.view_origin.y) * zoom,
        )
    }

    /// 将屏幕坐标转换回画布坐标，用于以指针位置为中心缩放。
    pub fn screen_to_canvas(&self, point: Vec2) -> Vec2 {
        let zoom = self.safe_zoom();
        Vec2::new(
            (point.x - self.viewport.min.x) / zoom + self.view_origin.x,
            (point.y - self.viewport.min.y) / zoom + self.view_origin.y,
        )
    }

    /// 当前可见区域在内容空间的矩形。
    pub fn visible_canvas_rect(&self) -> Rect {
        let zoom = self.safe_zoom();
        let size = self.viewport.size() / zoom;
        Rect::from_min_max(self.view_origin, self.view_origin + size)
    }
}

struct CanvasEntry {
    widget: WidgetRef,
    slot: CanvasSlot,
    order: u64,
    /// 兼容旧 `Canvas::with_content` / `set_content` 的铺满内容模式。
    fill_content: bool,
}

/// 面向大型二维工作区的可滚动、可缩放、支持多子节点自由定位与层级的画布容器。
///
/// Canvas 维护虚拟内容尺寸，并在布局和绘制子控件时应用平移加缩放变换；
/// 每个子控件可通过 [`CanvasSlot`] 指定画布坐标 `(x, y)`、尺寸（宽/高）与前后层级 `z_index`。
pub struct Canvas {
    id: WidgetId,
    children: Vec<CanvasEntry>,
    next_order: u64,
    bounds: Rect,
    viewport: Rect,
    content_rect: Rect,
    explicit_content_size: Option<Vec2>,
    auto_content_size: Vec2,
    view_origin: Vec2,
    zoom: f32,
    min_zoom: f32,
    max_zoom: f32,
    padding: Vec2,
    dirty: bool,
    in_layout: bool,
    slot_layout: bool,
    panning: bool,
    last_pointer_position: Vec2,
    last_layout_error: Option<LayoutError>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self::new()
    }
}

impl Canvas {
    /// 以默认配置创建空画布。
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            next_order: 0,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            explicit_content_size: None,
            auto_content_size: Vec2::ZERO,
            view_origin: Vec2::ZERO,
            zoom: 1.0,
            min_zoom: 0.25,
            max_zoom: 4.0,
            padding: Vec2::splat(12.0),
            dirty: true,
            in_layout: false,
            slot_layout: false,
            panning: false,
            last_pointer_position: Vec2::ZERO,
            last_layout_error: None,
        }
    }

    /// 创建包含初始铺满内容子控件的画布（兼容单内容用法）。
    pub fn with_content(content: WidgetRef) -> Self {
        let mut canvas = Self::new();
        canvas.set_content(content);
        canvas
    }

    /// 控件的唯一身份。
    pub fn id(&self) -> WidgetId {
        self.id
    }

    /// 只读访问首个子控件（兼容单内容用法）。
    pub fn content(&self) -> Option<&WidgetRef> {
        self.children.first().map(|entry| &entry.widget)
    }

    /// 可变访问首个子控件（兼容单内容用法）。
    pub fn content_mut(&mut self) -> Option<&mut WidgetRef> {
        self.children.first_mut().map(|entry| &mut entry.widget)
    }

    /// 替换为单个铺满内容子控件（兼容单内容用法）。
    pub fn set_content(&mut self, content: WidgetRef) {
        self.children.clear();
        let order = self.next_order;
        self.next_order = self.next_order.saturating_add(1);
        self.children.push(CanvasEntry {
            widget: content,
            slot: CanvasSlot::default(),
            order,
            fill_content: true,
        });
        self.dirty = true;
        self.relayout_if_possible();
    }

    /// 清空全部子控件。
    pub fn clear_content(&mut self) {
        if !self.children.is_empty() {
            self.children.clear();
            self.dirty = true;
            self.relayout_if_possible();
        }
    }

    /// 按指定 [`CanvasSlot`] 添加子控件，并按 `(z_index, 添加顺序)` 维护绘制与命中层级。
    pub fn add_child(&mut self, child: WidgetRef, slot: CanvasSlot) -> Result<(), LayoutError> {
        slot.validate()?;
        let child_id = child.id();
        if self
            .children
            .iter()
            .any(|entry| entry.widget.id() == child_id)
        {
            return Err(LayoutError::new("child", "duplicate child widget id"));
        }
        let order = self.next_order;
        self.next_order = self.next_order.saturating_add(1);
        self.children.push(CanvasEntry {
            widget: child,
            slot,
            order,
            fill_content: false,
        });
        self.sort_children();
        self.dirty = true;
        self.relayout_if_possible();
        Ok(())
    }

    /// 便捷添加具体类型子控件并返回其 `WidgetId`。
    pub fn push(
        &mut self,
        child: impl Widget + 'static,
        slot: CanvasSlot,
    ) -> Result<WidgetId, LayoutError> {
        let id = child.id();
        self.add_child(Box::new(child), slot)?;
        Ok(id)
    }

    /// 查询指定直接子控件的 [`CanvasSlot`]。
    pub fn slot(&self, id: WidgetId) -> Option<&CanvasSlot> {
        self.children
            .iter()
            .find(|entry| entry.widget.id() == id)
            .map(|entry| &entry.slot)
    }

    /// 原地更新指定直接子控件的 [`CanvasSlot`]，若 `z_index` 变化则立即重排层级顺序。
    pub fn set_slot(&mut self, id: WidgetId, slot: CanvasSlot) -> Result<bool, LayoutError> {
        slot.validate()?;
        let Some(entry) = self.children.iter_mut().find(|entry| entry.widget.id() == id) else {
            return Ok(false);
        };
        if !entry.fill_content && entry.slot == slot {
            return Ok(true);
        }
        let z_changed = entry.slot.z_index != slot.z_index;
        entry.slot = slot;
        entry.fill_content = false;
        if z_changed {
            self.sort_children();
        }
        self.dirty = true;
        self.relayout_if_possible();
        Ok(true)
    }

    /// 移除指定直接子控件。
    pub fn remove_child(&mut self, id: WidgetId) -> Option<WidgetRef> {
        let index = self
            .children
            .iter()
            .position(|entry| entry.widget.id() == id)?;
        let removed = self.children.remove(index).widget;
        self.dirty = true;
        self.relayout_if_possible();
        Some(removed)
    }

    /// 按当前绘制顺序（从底到顶）遍历所有子控件。
    pub fn children(&self) -> impl Iterator<Item = &dyn Widget> {
        self.children.iter().map(|entry| entry.widget.as_ref())
    }

    /// 最近一次布局过程中的错误信息。
    pub fn last_layout_error(&self) -> Option<&LayoutError> {
        self.last_layout_error.as_ref()
    }

    fn sort_children(&mut self) {
        self.children
            .sort_by_key(|entry| (entry.slot.z_index, entry.order));
    }

    /// 外部边界与视口间的当前留边。
    pub fn padding(&self) -> Vec2 {
        self.padding
    }

    /// 设置画布留边，并钳制为非负值。
    pub fn set_padding(&mut self, padding: Vec2) {
        let clamped = Vec2::new(padding.x.max(0.0), padding.y.max(0.0));
        if (self.padding.x - clamped.x).abs() > f32::EPSILON
            || (self.padding.y - clamped.y).abs() > f32::EPSILON
        {
            self.padding = clamped;
            self.dirty = true;
            self.relayout_if_possible();
        }
    }

    /// 画布空间中的虚拟内容尺寸。
    pub fn content_size(&self) -> Vec2 {
        self.explicit_content_size.unwrap_or(self.auto_content_size)
    }

    /// 更新虚拟内容尺寸。
    pub fn set_content_size(&mut self, size: Vec2) {
        let normalized = Vec2::new(size.x.max(0.0), size.y.max(0.0));
        let changed = match self.explicit_content_size {
            Some(current) => (current - normalized).length_squared() > f32::EPSILON,
            None => true,
        };
        if changed {
            self.explicit_content_size = Some(normalized);
            self.dirty = true;
            self.clamp_view_origin_in_place();
            self.relayout_if_possible();
        }
    }

    /// 移除手动内容尺寸覆盖，改由子控件定义边界。
    pub fn clear_content_size_override(&mut self) {
        if self.explicit_content_size.take().is_some() {
            self.dirty = true;
            self.clamp_view_origin_in_place();
            self.relayout_if_possible();
        }
    }

    /// 当前视图原点的内容坐标。
    pub fn view_origin(&self) -> Vec2 {
        self.view_origin
    }

    /// 更新视图原点，并钳制到有效范围。
    pub fn set_view_origin(&mut self, origin: Vec2) {
        let clamped = self.clamp_view_origin(origin);
        if (self.view_origin.x - clamped.x).abs() > f32::EPSILON
            || (self.view_origin.y - clamped.y).abs() > f32::EPSILON
        {
            self.view_origin = clamped;
            self.dirty = true;
            self.relayout_if_possible();
        }
    }

    /// 当前缩放倍率。
    pub fn view_zoom(&self) -> f32 {
        self.zoom
    }

    /// 更新缩放倍率，并钳制到已配置的范围。
    pub fn set_view_zoom(&mut self, zoom: f32) {
        let clamped = zoom.clamp(self.min_zoom, self.max_zoom);
        if (self.zoom - clamped).abs() > f32::EPSILON {
            self.zoom = clamped;
            self.dirty = true;
            self.clamp_view_origin_in_place();
            self.relayout_if_possible();
        }
    }

    /// 读取缩放上下限 (min, max)。
    pub fn zoom_limits(&self) -> (f32, f32) {
        (self.min_zoom, self.max_zoom)
    }

    /// 设置缩放范围，归一化后保证 `min > 0` 且 `max >= min`。
    pub fn set_zoom_limits(&mut self, min_zoom: f32, max_zoom: f32) {
        let normalized_min = min_zoom.max(0.01);
        let normalized_max = max_zoom.max(normalized_min);
        if (self.min_zoom - normalized_min).abs() > f32::EPSILON
            || (self.max_zoom - normalized_max).abs() > f32::EPSILON
        {
            self.min_zoom = normalized_min;
            self.max_zoom = normalized_max;
            self.set_view_zoom(self.zoom);
        }
    }

    /// 应用视图变换后的内容边界矩形。
    pub fn content_rect(&self) -> Rect {
        self.content_rect
    }

    /// 屏幕空间中的可见视口矩形。
    pub fn viewport_rect(&self) -> Rect {
        self.viewport
    }

    /// 读取当前视图变换。
    pub fn view_transform(&self) -> CanvasTransform {
        CanvasTransform {
            viewport: self.viewport,
            view_origin: self.view_origin,
            zoom: self.zoom.max(self.min_zoom.min(self.max_zoom)),
        }
    }

    fn current_zoom(&self) -> f32 {
        if self.zoom <= f32::EPSILON {
            1.0
        } else {
            self.zoom
        }
    }

    fn viewport_canvas_size(&self) -> Vec2 {
        let zoom = self.current_zoom();
        if zoom <= f32::EPSILON {
            Vec2::ZERO
        } else {
            self.viewport.size() / zoom
        }
    }

    fn effective_content_size(&self) -> Vec2 {
        let viewport = self.viewport_canvas_size();
        let content = self.content_size();
        Vec2::new(content.x.max(viewport.x), content.y.max(viewport.y))
    }

    fn clamp_view_origin(&self, origin: Vec2) -> Vec2 {
        let viewport = self.viewport_canvas_size();
        let content = self.effective_content_size();
        let max_origin = Vec2::new(
            (content.x - viewport.x).max(0.0),
            (content.y - viewport.y).max(0.0),
        );
        Vec2::new(
            origin.x.clamp(0.0, max_origin.x),
            origin.y.clamp(0.0, max_origin.y),
        )
    }

    fn clamp_view_origin_in_place(&mut self) {
        let clamped = self.clamp_view_origin(self.view_origin);
        if (self.view_origin.x - clamped.x).abs() > f32::EPSILON
            || (self.view_origin.y - clamped.y).abs() > f32::EPSILON
        {
            self.view_origin = clamped;
            self.dirty = true;
        }
    }

    fn relayout_if_possible(&mut self) {
        if self.in_layout {
            return;
        }
        let size = self.bounds.size();
        if size.x > 0.0 && size.y > 0.0 {
            if self.slot_layout {
                self.arrange_in_slot(self.bounds);
            } else {
                self.layout(self.bounds.min, size);
            }
        }
    }

    fn content_measure_input(&self) -> MeasureInput {
        // 虚拟文档具有独立坐标空间；视口尺寸确定，
        // 不代表虚拟内容的无约束轴可作为百分比基准。
        self.explicit_content_size.map_or_else(
            || MeasureInput::loose(Vec2::splat(f32::INFINITY)),
            MeasureInput::tight,
        )
    }

    fn is_legacy_fill_mode(&self) -> bool {
        self.children.len() == 1 && self.children[0].fill_content
    }

    fn layout_rect(&mut self, new_bounds: Rect, slot: bool) {
        self.slot_layout = slot;
        self.in_layout = true;
        self.last_layout_error = None;

        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        let viewport_min = Vec2::new(
            self.bounds.min.x + self.padding.x,
            self.bounds.min.y + self.padding.y,
        );
        let viewport_max = Vec2::new(
            self.bounds.max.x - self.padding.x,
            self.bounds.max.y - self.padding.y,
        );
        let viewport_width = (viewport_max.x - viewport_min.x).max(0.0);
        let viewport_height = (viewport_max.y - viewport_min.y).max(0.0);
        let viewport = Rect::from_min_max(
            viewport_min,
            Vec2::new(
                viewport_min.x + viewport_width,
                viewport_min.y + viewport_height,
            ),
        );
        if self.viewport.min != viewport.min || self.viewport.max != viewport.max {
            self.viewport = viewport;
            self.dirty = true;
        }

        if self.is_legacy_fill_mode() {
            let child_preferred = {
                let child = &self.children[0].widget;
                if slot {
                    child.measure_with(self.content_measure_input())
                } else {
                    child.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
                }
            };
            let normalized_preferred =
                Vec2::new(child_preferred.x.max(0.0), child_preferred.y.max(0.0));
            if (self.auto_content_size - normalized_preferred).length_squared() > f32::EPSILON {
                self.auto_content_size = normalized_preferred;
                self.dirty = true;
            }

            self.clamp_view_origin_in_place();

            let effective_content = self.effective_content_size();
            let zoom = self.current_zoom();
            let scaled_size = effective_content * zoom;
            let content_origin = Vec2::new(
                self.viewport.min.x - self.view_origin.x * zoom,
                self.viewport.min.y - self.view_origin.y * zoom,
            );

            let assigned = Rect::from_min_max(content_origin, content_origin + scaled_size);
            if slot {
                self.children[0].widget.arrange_in_slot(assigned);
            } else {
                self.children[0].widget.arrange(assigned);
            }
            let bounds = self.children[0].widget.bounds();
            self.content_rect = bounds;
            let natural_size = bounds.size() / zoom.max(f32::EPSILON);
            if !slot && (self.auto_content_size - natural_size).length_squared() > f32::EPSILON {
                self.auto_content_size =
                    Vec2::new(natural_size.x.max(0.0), natural_size.y.max(0.0));
                self.dirty = true;
                if self.explicit_content_size.is_none() {
                    self.clamp_view_origin_in_place();
                }
            }
            self.in_layout = false;
            return;
        }

        // 多子节点自由定位模式：每个子节点在画布坐标系中按 (x, y, width, height) 布局。
        let basis_size = self
            .explicit_content_size
            .unwrap_or_else(|| self.viewport_canvas_size());
        let mut resolved_rects = Vec::with_capacity(self.children.len());
        let mut max_extent = Vec2::ZERO;
        for entry in &self.children {
            let intrinsic = if slot {
                entry
                    .widget
                    .measure_with(MeasureInput::loose(Vec2::splat(f32::INFINITY)))
            } else {
                entry
                    .widget
                    .measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
            };
            let rect = match entry.slot.resolve_canvas_rect(basis_size, intrinsic) {
                Ok(rect) => rect,
                Err(error) => {
                    if self.last_layout_error.is_none() {
                        self.last_layout_error = Some(error);
                    }
                    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
                }
            };
            max_extent.x = max_extent.x.max((rect.max.x + entry.slot.item.margin.right).max(0.0));
            max_extent.y = max_extent.y.max((rect.max.y + entry.slot.item.margin.bottom).max(0.0));
            resolved_rects.push(rect);
        }

        if (self.auto_content_size - max_extent).length_squared() > f32::EPSILON {
            self.auto_content_size = max_extent;
            self.dirty = true;
        }

        self.clamp_view_origin_in_place();

        let effective_content = self.effective_content_size();
        let zoom = self.current_zoom();
        let scaled_size = effective_content * zoom;
        let content_origin = Vec2::new(
            self.viewport.min.x - self.view_origin.x * zoom,
            self.viewport.min.y - self.view_origin.y * zoom,
        );
        self.content_rect = Rect::from_min_max(content_origin, content_origin + scaled_size);

        for (entry, canvas_rect) in self.children.iter_mut().zip(resolved_rects) {
            let screen_min = content_origin + canvas_rect.min * zoom;
            let screen_max = content_origin + canvas_rect.max * zoom;
            let assigned = Rect::from_min_max(screen_min, screen_max);
            if slot || entry.widget.layout_support() == LayoutSupport::Slot {
                entry.widget.arrange_in_slot(assigned);
            } else {
                entry.widget.arrange(assigned);
            }
        }

        self.in_layout = false;
    }

    fn handle_pointer_event(&mut self, pointer: PointerEvent) -> bool {
        match pointer.kind {
            PointerEventKind::Enter | PointerEventKind::Leave => {}
            PointerEventKind::Down => {
                if pointer.pressed {
                    self.panning = true;
                    self.last_pointer_position = pointer.position;
                    return true;
                }
            }
            PointerEventKind::Move => {
                if self.panning && pointer.pressed {
                    let delta = pointer.position - self.last_pointer_position;
                    self.last_pointer_position = pointer.position;
                    if delta.length_squared() > 0.0 {
                        let origin = self.view_origin - delta / self.current_zoom();
                        self.set_view_origin(origin);
                        return true;
                    }
                } else {
                    let changed = self.panning;
                    self.panning = false;
                    return changed;
                }
            }
            PointerEventKind::Up => {
                let changed = self.panning;
                self.panning = false;
                return changed;
            }
            PointerEventKind::Cancel => {
                let changed = self.panning;
                self.panning = false;
                return changed;
            }
        }
        false
    }
}

impl Widget for Canvas {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let child_preferred = if self.is_legacy_fill_mode() {
            self.children[0].widget.preferred_size()
        } else if self.children.is_empty() {
            Vec2::new(320.0, 240.0)
        } else {
            let mut extent = Vec2::ZERO;
            for entry in &self.children {
                let intrinsic = entry.widget.preferred_size();
                if let Ok(rect) = entry.slot.resolve_canvas_rect(Vec2::ZERO, intrinsic) {
                    extent.x = extent.x.max((rect.max.x + entry.slot.item.margin.right).max(0.0));
                    extent.y = extent.y.max((rect.max.y + entry.slot.item.margin.bottom).max(0.0));
                }
            }
            if extent == Vec2::ZERO {
                Vec2::new(320.0, 240.0)
            } else {
                extent
            }
        };
        let explicit = self.explicit_content_size.unwrap_or(child_preferred);
        let width = if explicit.x > 0.0 {
            explicit.x * self.zoom
        } else {
            child_preferred.x
        };
        let height = if explicit.y > 0.0 {
            explicit.y * self.zoom
        } else {
            child_preferred.y
        };
        Vec2::new(width + self.padding.x * 2.0, height + self.padding.y * 2.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.layout_rect(Rect::from_min_max(origin, origin + max_size), false);
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.children.is_empty() {
            return;
        }
        let viewport = self.viewport;
        let clip = viewport.width() > 0.0 && viewport.height() > 0.0;
        if clip {
            renderer.push_clip(viewport);
        }
        for entry in &self.children {
            renderer.render_widget(entry.widget.as_ref());
        }
        if clip {
            renderer.pop_clip();
        }
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.dirty {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for entry in &mut self.children {
            entry.widget.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for entry in &self.children {
            visitor(entry.widget.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for entry in &mut self.children {
            visitor(entry.widget.as_mut());
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        if !rect_contains(self.viewport, pointer.position) && !self.panning {
            return;
        }
        if self.handle_pointer_event(*pointer) {
            match pointer.kind {
                PointerEventKind::Enter | PointerEventKind::Leave => ctx.request_paint(),
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Move => ctx.request_layout(),
                PointerEventKind::Up => ctx.release_pointer(),
                PointerEventKind::Cancel => {
                    ctx.release_pointer();
                    ctx.request_paint();
                }
            }
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: LayoutSupport::Slot,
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

impl crate::widgets::widget::WidgetSurface for Canvas {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            return Vec2::ZERO;
        }
        let intrinsic = if self.is_legacy_fill_mode() {
            self.children[0]
                .widget
                .measure_with(self.content_measure_input())
        } else if self.children.is_empty() {
            Vec2::new(320.0, 240.0)
        } else {
            let mut extent = Vec2::ZERO;
            for entry in &self.children {
                let child_intrinsic = entry
                    .widget
                    .measure_with(MeasureInput::loose(Vec2::splat(f32::INFINITY)));
                if let Ok(rect) = entry.slot.resolve_canvas_rect(Vec2::ZERO, child_intrinsic) {
                    extent.x = extent.x.max((rect.max.x + entry.slot.item.margin.right).max(0.0));
                    extent.y = extent.y.max((rect.max.y + entry.slot.item.margin.bottom).max(0.0));
                }
            }
            if extent == Vec2::ZERO {
                Vec2::new(320.0, 240.0)
            } else {
                extent
            }
        };
        let content = self.explicit_content_size.unwrap_or(intrinsic);
        let desired = content * self.current_zoom() + self.padding * 2.0;
        input.constraints.constrain(Vec2::new(
            input.known_outer_size[0].unwrap_or(desired.x),
            input.known_outer_size[1].unwrap_or(desired.y),
        ))
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout_rect(rect, true);
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.viewport_rect())
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::WidgetSurface;

    #[test]
    fn canvas_positions_multiple_children_with_size_and_z_order() {
        use crate::Button;
        use crate::layout::{ItemLayout, LayoutLength, LayoutSize};

        let mut canvas = Canvas::new();
        canvas.set_padding(Vec2::ZERO);
        let back = canvas
            .push(
                Button::new("Back"),
                CanvasSlot {
                    item: ItemLayout {
                        size: LayoutSize {
                            width: LayoutLength::Pixels(120.0),
                            height: LayoutLength::Pixels(40.0),
                        },
                        ..ItemLayout::default()
                    },
                    x: 20.0,
                    y: 30.0,
                    z_index: 5,
                },
            )
            .unwrap();
        let front = canvas
            .push(
                Button::new("Front"),
                CanvasSlot {
                    item: ItemLayout {
                        size: LayoutSize {
                            width: LayoutLength::Pixels(80.0),
                            height: LayoutLength::Pixels(32.0),
                        },
                        ..ItemLayout::default()
                    },
                    x: 50.0,
                    y: 60.0,
                    z_index: 1,
                },
            )
            .unwrap();
        canvas.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(400.0, 300.0)));
        let order: Vec<_> = canvas.children().map(|w| w.id()).collect();
        assert_eq!(order, vec![front, back]);
        let back_bounds = canvas.children().find(|w| w.id() == back).unwrap().bounds();
        assert_eq!(
            back_bounds,
            Rect::from_min_max(Vec2::new(20.0, 30.0), Vec2::new(140.0, 70.0))
        );
        // 提升 front 层级到 back 之上后，绘制顺序应立即反转。
        let mut updated = *canvas.slot(front).unwrap();
        updated.z_index = 10;
        canvas.set_slot(front, updated).unwrap();
        let order_after: Vec<_> = canvas.children().map(|w| w.id()).collect();
        assert_eq!(order_after, vec![back, front]);
    }

    #[test]
    fn slot_canvas_uses_virtual_content_extent_and_keeps_slot_path_after_zoom_changes() {
        use crate::Button;
        use crate::layout::{AnchorPanel, AnchorSlot, ItemLayout, LayoutLength, LayoutSize};

        let mut content = AnchorPanel::new();
        content
            .push(
                Button::new("Half of virtual content"),
                AnchorSlot {
                    item: ItemLayout {
                        size: LayoutSize {
                            width: LayoutLength::Percent(0.5),
                            height: LayoutLength::Pixels(24.0),
                        },
                        ..ItemLayout::default()
                    },
                    ..AnchorSlot::default()
                },
            )
            .unwrap();
        let mut canvas = Canvas::with_content(Box::new(content));
        canvas.set_padding(Vec2::ZERO);
        canvas.set_content_size(Vec2::new(1000.0, 800.0));
        let slot = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(410.0, 320.0));
        canvas.arrange_in_slot(slot);
        let child_width = |canvas: &Canvas| {
            canvas
                .content()
                .unwrap()
                .as_any()
                .downcast_ref::<AnchorPanel>()
                .unwrap()
                .children()
                .next()
                .unwrap()
                .bounds()
                .width()
        };
        assert_eq!(canvas.bounds(), slot);
        assert_eq!(child_width(&canvas), 500.0);
        canvas.set_view_zoom(2.0);
        assert_eq!(canvas.bounds(), slot);
        assert_eq!(canvas.content_size(), Vec2::new(1000.0, 800.0));
        assert_eq!(child_width(&canvas), 1000.0);
        canvas.set_view_origin(Vec2::new(100.0, 50.0));
        assert_eq!(child_width(&canvas), 1000.0);
        assert_eq!(canvas.viewport_rect(), slot);
        assert_eq!(
            canvas.content_rect().min,
            slot.min - Vec2::new(200.0, 100.0)
        );
    }

    struct TestWidget {
        id: WidgetId,
        bounds: Rect,
        preferred: Vec2,
        dirty: bool,
    }

    impl TestWidget {
        fn new(preferred: Vec2) -> Self {
            Self {
                id: Uuid::new_v4(),
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                preferred,
                dirty: true,
            }
        }
    }

    impl Widget for TestWidget {
        fn id(&self) -> WidgetId {
            self.id
        }

        fn preferred_size(&self) -> Vec2 {
            self.preferred
        }

        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + max_size);
        }

        fn bounds(&self) -> Rect {
            self.bounds
        }

        fn render(&self, _renderer: &mut Renderer) {}

        fn mark_clean(&mut self) {
            self.dirty = false;
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
            if self.dirty {
                crate::widgets::widget::WidgetInvalidation::Layout
            } else {
                crate::widgets::widget::WidgetInvalidation::Clean
            }
        }
    }

    #[test]
    fn layout_clamps_view_origin() {
        let child = Box::new(TestWidget::new(Vec2::new(800.0, 600.0)));
        let mut canvas = Canvas::with_content(child);
        canvas.set_content_size(Vec2::new(1000.0, 800.0));
        let requested = Vec2::new(900.0, 400.0);
        canvas.set_view_origin(requested);
        canvas.layout(Vec2::ZERO, Vec2::new(400.0, 300.0));
        let viewport = canvas.viewport_rect();
        let expected_max = Vec2::new(
            (canvas.content_size().x - viewport.width() / canvas.view_zoom()).max(0.0),
            (canvas.content_size().y - viewport.height() / canvas.view_zoom()).max(0.0),
        );
        let origin = canvas.view_origin();
        let expected_origin = Vec2::new(
            requested.x.clamp(0.0, expected_max.x),
            requested.y.clamp(0.0, expected_max.y),
        );
        let diff_x = (origin.x - expected_origin.x).abs();
        let diff_y = (origin.y - expected_origin.y).abs();
        assert!(diff_x < 1.0e-3, "diff_x={diff_x}");
        assert!(diff_y < 1.0e-3, "diff_y={diff_y}");
    }

    #[test]
    fn pan_updates_view_origin() {
        let child = Box::new(TestWidget::new(Vec2::new(1200.0, 900.0)));
        let mut canvas = Canvas::with_content(child);
        canvas.set_content_size(Vec2::new(1600.0, 1200.0));
        canvas.layout(Vec2::ZERO, Vec2::new(600.0, 400.0));
        let down = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Down,
                button: Default::default(),
                position: Vec2::new(100.0, 100.0),
                pressed: true,
                modifiers: Default::default(),
            }),
            target: canvas.id(),
        };
        let path = [canvas.id()];
        let mut ctx = EventContext::new(UiEventPhase::Target, canvas.id(), canvas.id(), &path);
        canvas.handle_event(&mut ctx, &down);

        let move_event = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Move,
                button: Default::default(),
                position: Vec2::new(80.0, 120.0),
                pressed: true,
                modifiers: Default::default(),
            }),
            target: canvas.id(),
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, canvas.id(), canvas.id(), &path);
        canvas.handle_event(&mut ctx, &move_event);

        assert!((canvas.view_origin().x - 20.0).abs() < 1.0e-3);
        assert!((canvas.view_origin().y - 0.0).abs() < 1.0e-3);
    }

    #[test]
    fn pointer_cancel_ends_an_active_pan() {
        let child = Box::new(TestWidget::new(Vec2::new(1200.0, 900.0)));
        let mut canvas = Canvas::with_content(child);
        canvas.layout(Vec2::ZERO, Vec2::new(600.0, 400.0));
        let canvas_id = canvas.id();
        let path = [canvas_id];
        let down = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Down,
                button: Default::default(),
                position: Vec2::new(100.0, 100.0),
                pressed: true,
                modifiers: Default::default(),
            }),
            target: canvas_id,
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, canvas_id, canvas_id, &path);
        canvas.handle_event(&mut ctx, &down);
        assert!(canvas.panning);

        let cancel = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Cancel,
                button: Default::default(),
                position: Vec2::new(900.0, 900.0),
                pressed: false,
                modifiers: Default::default(),
            }),
            target: canvas_id,
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, canvas_id, canvas_id, &path);
        canvas.handle_event(&mut ctx, &cancel);

        assert!(!canvas.panning);
    }

    #[test]
    fn auto_content_size_allows_panning() {
        let child = Box::new(TestWidget::new(Vec2::new(1200.0, 900.0)));
        let mut canvas = Canvas::with_content(child);
        canvas.layout(Vec2::ZERO, Vec2::new(600.0, 400.0));

        let size = canvas.content_size();
        assert!((size.x - 1200.0).abs() < 1.0e-3);
        assert!((size.y - 900.0).abs() < 1.0e-3);

        let path = [canvas.id()];
        let down = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Down,
                button: Default::default(),
                position: Vec2::new(150.0, 150.0),
                pressed: true,
                modifiers: Default::default(),
            }),
            target: canvas.id(),
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, canvas.id(), canvas.id(), &path);
        canvas.handle_event(&mut ctx, &down);

        let move_event = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Move,
                button: Default::default(),
                position: Vec2::new(100.0, 150.0),
                pressed: true,
                modifiers: Default::default(),
            }),
            target: canvas.id(),
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, canvas.id(), canvas.id(), &path);
        canvas.handle_event(&mut ctx, &move_event);

        assert!(canvas.view_origin().x > 0.0);
    }

    #[test]
    fn clearing_content_size_override_reverts_to_child_bounds() {
        let child = Box::new(TestWidget::new(Vec2::new(640.0, 480.0)));
        let mut canvas = Canvas::with_content(child);
        canvas.layout(Vec2::ZERO, Vec2::new(600.0, 400.0));
        canvas.set_content_size(Vec2::new(1024.0, 768.0));
        canvas.layout(Vec2::ZERO, Vec2::new(600.0, 400.0));
        let overridden = canvas.content_size();
        assert!((overridden.x - 1024.0).abs() < 1.0e-3);
        assert!((overridden.y - 768.0).abs() < 1.0e-3);

        canvas.clear_content_size_override();
        let natural = canvas.content_size();
        assert!((natural.x - 640.0).abs() < 1.0e-3);
        assert!((natural.y - 480.0).abs() < 1.0e-3);
    }

    #[test]
    fn transform_conversions_are_consistent() {
        let mut canvas = Canvas::new();
        canvas.layout(Vec2::ZERO, Vec2::new(400.0, 300.0));
        canvas.set_view_origin(Vec2::new(50.0, 20.0));
        canvas.set_view_zoom(2.0);
        let transform = canvas.view_transform();
        let canvas_point = Vec2::new(75.0, 60.0);
        let screen = transform.canvas_to_screen(canvas_point);
        let roundtrip = transform.screen_to_canvas(screen);
        assert!((roundtrip.x - canvas_point.x).abs() < 1.0e-3);
        assert!((roundtrip.y - canvas_point.y).abs() < 1.0e-3);
    }
}
