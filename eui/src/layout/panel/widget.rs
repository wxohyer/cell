use crate::geometry::rect_contains;
use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    layout::metrics,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
    widgets::widget::{
        EventContext, LayoutConstraints, LayoutParticipation, PointerEvent, PointerEventKind,
        UiEvent, UiEventKind, UiEventPhase, Widget, WidgetId, WidgetRef,
    },
};

use super::{
    scroll::{
        SCROLL_TRANSFORM_OVERSCAN, ScrollAxis, ScrollMetrics, ScrollOverscrollState,
        ScrollTransformSnapshot, ScrollbarPress, ScrollbarState, snap_scroll_delta,
    },
    style::PanelStyle,
};

/// 面板容器：按垂直方向排布子控件，可设置 padding / spacing
pub struct Panel {
    id: WidgetId,
    children: Vec<WidgetRef>,
    style: PanelStyle,
    padding: f32,
    spacing: f32,
    bounds: Rect,
    content_size: Vec2,
    flow_layout_sizes: Vec<(WidgetId, Vec2)>,
    horizontal: ScrollMetrics,
    vertical: ScrollMetrics,
    overscroll: ScrollOverscrollState,
    viewport: Rect,
    vertical_scrollbar: ScrollbarState,
    horizontal_scrollbar: ScrollbarState,
    dirty: bool,
    paint_dirty: bool,
    layout_dirty: bool,
    in_layout: bool,
    theme_managed: bool,
    declarative_managed: bool,
    measure_cache: std::cell::RefCell<[Option<(LayoutConstraints, Vec2)>; 2]>,
}

impl Default for Panel {
    fn default() -> Self {
        Self::new()
    }
}

impl Panel {
    /// 创建采用默认主题外观的垂直滚动面板。
    pub fn new() -> Self {
        let mut panel = Self::with_style(PanelStyle::from_theme(&Theme::default()));
        panel.theme_managed = true;
        panel
    }

    /// 按显式样式创建空面板，初始化双轴滚动与滚动条状态。
    pub fn with_style(style: PanelStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            style,
            padding: 12.0,
            spacing: 8.0,
            bounds: Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)),
            content_size: Vec2::ZERO,
            flow_layout_sizes: Vec::new(),
            horizontal: ScrollMetrics::default(),
            vertical: ScrollMetrics::default(),
            overscroll: ScrollOverscrollState::default(),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            vertical_scrollbar: ScrollbarState::new(),
            horizontal_scrollbar: ScrollbarState::new(),
            dirty: true,
            paint_dirty: true,
            layout_dirty: true,
            in_layout: false,
            theme_managed: false,
            declarative_managed: false,
            measure_cache: std::cell::RefCell::new([None, None]),
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        let id = widget.id();
        self.children.push(Box::new(widget));
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 接管子控件并请求布局；子节点按面板内容流排列。
    pub fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        let id = widget.id();
        self.children.push(widget);
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.dirty = true;
        self.layout_dirty = true;
        self.children
            .iter_mut()
            .find(|child| child.id() == id)
            .map(|child| child.as_mut())
    }

    pub fn children(&self) -> &[WidgetRef] {
        &self.children
    }

    pub fn children_mut(&mut self) -> &mut [WidgetRef] {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.children
    }

    /// 移出指定子控件；成功时重新布局并更新滚动范围。
    pub fn remove_child(&mut self, id: WidgetId) -> Option<WidgetRef> {
        let index = self.children.iter().position(|child| child.id() == id)?;
        self.dirty = true;
        self.layout_dirty = true;
        Some(self.children.remove(index))
    }

    pub fn pop(&mut self) -> Option<WidgetRef> {
        let child = self.children.pop();
        self.dirty |= child.is_some();
        self.layout_dirty |= child.is_some();
        child
    }

    /// 清空子节点并请求布局，后续滚动几何由统一测量重新计算。
    pub fn clear(&mut self) {
        if !self.children.is_empty() {
            self.children.clear();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn scroll_offset(&self) -> Vec2 {
        Vec2::new(self.horizontal.offset, self.vertical.offset)
    }

    /// 获取包含触边橡皮筋位移后的视觉滚动偏移量（逻辑像素）。
    pub fn visual_scroll_offset(&self) -> Vec2 {
        self.scroll_offset() + self.overscroll.offset()
    }

    fn scrollable_axes(&self) -> [bool; 2] {
        [
            self.viewport.width() > f32::EPSILON && self.horizontal.max_scroll > f32::EPSILON,
            self.viewport.height() > f32::EPSILON && self.vertical.max_scroll > f32::EPSILON,
        ]
    }

    pub(crate) fn begin_scroll_gesture(&mut self) {
        self.overscroll.begin_gesture();
    }

    pub(crate) fn unwind_overscroll_delta(&mut self, delta: Vec2, touch_held: bool) -> (Vec2, bool) {
        let (remaining, changed) =
            self.overscroll
                .unwind_opposing(delta, self.scrollable_axes(), touch_held);
        if changed {
            self.dirty = true;
        }
        (remaining, changed)
    }

    pub(crate) fn apply_overscroll_delta(
        &mut self,
        delta: Vec2,
        touch_held: bool,
        theme: crate::MotionTheme,
    ) -> bool {
        let changed =
            self.overscroll
                .apply_overflow(delta, self.scrollable_axes(), touch_held, theme);
        if changed {
            self.dirty = true;
        }
        changed
    }

    pub(crate) fn apply_momentum_overscroll_delta(
        &mut self,
        delta: Vec2,
        theme: crate::MotionTheme,
    ) -> bool {
        let bounced =
            self.overscroll
                .apply_momentum_overflow(delta, self.scrollable_axes(), theme);
        if bounced {
            self.dirty = true;
        }
        bounced
    }

    pub(crate) fn release_overscroll(&mut self) -> bool {
        let released = self.overscroll.release();
        if released {
            self.dirty = true;
        }
        released
    }

    /// 设置双轴逻辑偏移，通过同一滚动模型钳制到当前有效范围。
    pub fn set_scroll_offsets(&mut self, offset: Vec2) {
        self.set_scroll_offset(ScrollAxis::Horizontal, offset.x);
        self.set_scroll_offset(ScrollAxis::Vertical, offset.y);
    }

    pub fn horizontal_scroll_offset(&self) -> f32 {
        self.horizontal.offset
    }

    /// 设置水平逻辑偏移，通过共享滚动入口更新可见内容。
    pub fn set_horizontal_scroll_offset(&mut self, offset: f32) {
        self.set_scroll_offset(ScrollAxis::Horizontal, offset);
    }

    pub fn vertical_scroll_offset(&self) -> f32 {
        self.vertical.offset
    }

    /// 设置垂直逻辑偏移，通过共享滚动入口更新可见内容。
    pub fn set_vertical_scroll_offset(&mut self, offset: f32) {
        self.set_scroll_offset(ScrollAxis::Vertical, offset);
    }

    pub fn horizontal_scroll_range(&self) -> f32 {
        self.horizontal.max_scroll
    }

    pub fn vertical_scroll_range(&self) -> f32 {
        self.vertical.max_scroll
    }

    pub fn viewport_rect(&self) -> Rect {
        self.viewport
    }

    pub(crate) fn scroll_transform_snapshot(&self) -> ScrollTransformSnapshot {
        ScrollTransformSnapshot {
            offset: self.visual_scroll_offset(),
            viewport: self.viewport,
            scroll_only_dirty: self.dirty && !self.paint_dirty && !self.layout_dirty,
            vertical_thumb: self.vertical_scrollbar.thumb_snapshot(),
            horizontal_thumb: self.horizontal_scrollbar.thumb_snapshot(),
        }
    }

    #[cfg(test)]
    pub(crate) fn has_visible_scrollbar(&self) -> bool {
        self.vertical_scrollbar.is_visible() || self.horizontal_scrollbar.is_visible()
    }

    /// 按逻辑像素滚动，返回任一轴是否改变。
    pub fn scroll_by(&mut self, delta: Vec2) -> bool {
        let before = self.scroll_offset();
        self.set_scroll_offsets(before + delta);
        (self.scroll_offset() - before).length_squared() > f32::EPSILON
    }

    /// 滚轮路径内部逻辑滚动：仅在实际移动了逻辑偏移时才清除该轴过冲，
    /// 避免在边界处每次同向滚轮输入都把已有 `overscroll` 误清零导致高频抖动。
    pub(crate) fn scroll_logical_by(&mut self, delta: Vec2) -> bool {
        let before = self.scroll_offset();
        let hx = self.set_scroll_offset_inner(ScrollAxis::Horizontal, before.x + delta.x, false);
        let vy = self.set_scroll_offset_inner(ScrollAxis::Vertical, before.y + delta.y, false);
        hx || vy
    }

    pub fn style(&self) -> &PanelStyle {
        &self.style
    }

    /// 取得显式样式可变借用并使布局/绘制失效，后续不由主题覆盖该样式。
    pub fn style_mut(&mut self) -> &mut PanelStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 归一化留白，变化时使面板布局失效。
    pub fn set_padding(&mut self, padding: f32) {
        let padding = metrics::extent(padding);
        if (self.padding - padding).abs() > f32::EPSILON {
            self.padding = padding;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 归一化子节点间距，变化时重新排列内容。
    pub fn set_spacing(&mut self, spacing: f32) {
        let spacing = metrics::extent(spacing);
        if (self.spacing - spacing).abs() > f32::EPSILON {
            self.spacing = spacing;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn metrics(&self, axis: ScrollAxis) -> &ScrollMetrics {
        match axis {
            ScrollAxis::Vertical => &self.vertical,
            ScrollAxis::Horizontal => &self.horizontal,
        }
    }

    fn set_scroll_offset(&mut self, axis: ScrollAxis, offset: f32) {
        self.set_scroll_offset_inner(axis, offset, true);
    }

    fn set_scroll_offset_inner(
        &mut self,
        axis: ScrollAxis,
        offset: f32,
        clear_when_clamped: bool,
    ) -> bool {
        let metrics = match axis {
            ScrollAxis::Vertical => &mut self.vertical,
            ScrollAxis::Horizontal => &mut self.horizontal,
        };

        if metrics.max_scroll <= f32::EPSILON {
            let moved = metrics.offset != 0.0;
            let cleared_overscroll = if clear_when_clamped || moved {
                self.overscroll.clear_axis(axis)
            } else {
                false
            };
            if moved || cleared_overscroll {
                metrics.offset = 0.0;
                self.dirty = true;
                return moved;
            }
            return false;
        }

        let clamped = offset.clamp(0.0, metrics.max_scroll);
        let moved = (clamped - metrics.offset).abs() > f32::EPSILON;
        let cleared_overscroll = if moved || clear_when_clamped {
            self.overscroll.clear_axis(axis)
        } else {
            false
        };
        if moved {
            metrics.offset = clamped;
            self.dirty = true;
            if !self.in_layout {
                self.sync_scrollbar_thumb(axis);
            }
        } else if cleared_overscroll {
            self.dirty = true;
        }
        moved
    }

    fn arrange_flow_children(&mut self) {
        let mut cursor_y = self.viewport.min.y;
        let mut layout_index = 0;
        let flow_count = self.flow_layout_sizes.len();
        for child in &mut self.children {
            if !child.visibility().participates_in_layout()
                || child.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            let Some((expected_id, size)) = self.flow_layout_sizes.get(layout_index).copied()
            else {
                break;
            };
            debug_assert_eq!(child.id(), expected_id);
            let child_origin = Vec2::new(self.viewport.min.x, cursor_y);
            child.arrange(Rect::from_min_max(child_origin, child_origin + size));
            cursor_y += size.y;
            layout_index += 1;
            if layout_index < flow_count {
                cursor_y += self.spacing;
            }
        }
    }

    fn measure_flow_intrinsics(&self) -> Vec<(WidgetId, Vec2)> {
        let mut intrinsics = Vec::new();
        for child in &self.children {
            if !child.visibility().participates_in_layout()
                || child.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            let intrinsic = child.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)));
            intrinsics.push((child.id(), intrinsic));
        }
        intrinsics
    }

    fn measure_flow_children_with_intrinsics(
        &self,
        viewport_width: f32,
        intrinsics: &[(WidgetId, Vec2)],
    ) -> (f32, f32, Vec<(WidgetId, Vec2)>) {
        let mut content_height = 0.0;
        let mut max_child_width: f32 = 0.0;
        let mut flow_count = 0usize;
        let mut sizes = Vec::with_capacity(intrinsics.len());

        let mut intrinsic_index = 0usize;
        for child in &self.children {
            if !child.visibility().participates_in_layout()
                || child.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }

            let intrinsic = intrinsics[intrinsic_index].1;
            intrinsic_index += 1;
            // 真正宽内容保留固有宽度；宽度被拉大到视口宽度时才按 arrange 宽度重测高度。
            let width = intrinsic.x.max(viewport_width);
            let height = if width > intrinsic.x + f32::EPSILON {
                child
                    .measure(LayoutConstraints::loose(Vec2::new(width, f32::INFINITY)))
                    .y
            } else {
                intrinsic.y
            };
            let size = Vec2::new(width, height);
            if flow_count > 0 {
                content_height += self.spacing;
            }
            content_height += size.y;
            max_child_width = max_child_width.max(size.x);
            flow_count += 1;
            sizes.push((child.id(), size));
        }

        (content_height, max_child_width, sizes)
    }

    fn sync_scrollbar_thumb(&mut self, axis: ScrollAxis) {
        let (track, viewport_extent, content_extent, metrics) = match axis {
            ScrollAxis::Horizontal => (
                self.horizontal_scrollbar.track,
                self.viewport.width(),
                self.content_size.x,
                self.horizontal,
            ),
            ScrollAxis::Vertical => (
                self.vertical_scrollbar.track,
                self.viewport.height(),
                self.content_size.y,
                self.vertical,
            ),
        };
        let Some(track) = track else { return };
        let scrollbar = match axis {
            ScrollAxis::Horizontal => &mut self.horizontal_scrollbar,
            ScrollAxis::Vertical => &mut self.vertical_scrollbar,
        };
        scrollbar.layout(
            axis,
            track,
            viewport_extent,
            content_extent,
            metrics,
            self.style.scrollbar.min_thumb_size,
        );
    }

    fn set_scroll_fraction(&mut self, axis: ScrollAxis, fraction: f32) {
        let max_scroll = self.metrics(axis).max_scroll;
        if max_scroll <= f32::EPSILON {
            self.set_scroll_offset(axis, 0.0);
        } else {
            self.set_scroll_offset(axis, fraction.clamp(0.0, 1.0) * max_scroll);
        }
    }

    fn update_thumb_hover(&mut self, axis: ScrollAxis, position: Vec2) -> bool {
        let scrollbar = match axis {
            ScrollAxis::Vertical => &mut self.vertical_scrollbar,
            ScrollAxis::Horizontal => &mut self.horizontal_scrollbar,
        };
        scrollbar.update_hover(position)
    }

    fn set_scrollbar_container_hovered(&mut self, hovered: bool) -> bool {
        let vertical_changed = self.vertical_scrollbar.set_container_hovered(hovered);
        let horizontal_changed = self.horizontal_scrollbar.set_container_hovered(hovered);
        vertical_changed || horizontal_changed
    }

    fn handle_scrollbar_pointer_down(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: PointerEvent,
        axis: ScrollAxis,
    ) -> bool {
        let press = match axis {
            ScrollAxis::Vertical => self.vertical_scrollbar.pointer_down(axis, pointer.position),
            ScrollAxis::Horizontal => self
                .horizontal_scrollbar
                .pointer_down(axis, pointer.position),
        };
        let Some(press) = press else { return false };
        self.overscroll.clear();
        if let ScrollbarPress::Track { fraction } = press {
            self.set_scroll_fraction(axis, fraction);
            match axis {
                ScrollAxis::Vertical => self
                    .vertical_scrollbar
                    .refresh_drag_anchor(axis, pointer.position),
                ScrollAxis::Horizontal => self
                    .horizontal_scrollbar
                    .refresh_drag_anchor(axis, pointer.position),
            }
        }
        self.dirty = true;
        self.paint_dirty = true;
        ctx.capture_pointer();
        ctx.request_paint();
        ctx.stop_propagation();
        true
    }

    fn handle_scrollbar_pointer_move(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: PointerEvent,
        axis: ScrollAxis,
    ) -> bool {
        let fraction = match axis {
            ScrollAxis::Vertical => self
                .vertical_scrollbar
                .drag_fraction(axis, pointer.position),
            ScrollAxis::Horizontal => self
                .horizontal_scrollbar
                .drag_fraction(axis, pointer.position),
        };
        let Some(fraction) = fraction else {
            return false;
        };
        self.set_scroll_fraction(axis, fraction);
        ctx.request_paint();
        ctx.stop_propagation();
        true
    }

    fn handle_scrollbar_pointer_up(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: PointerEvent,
        axis: ScrollAxis,
    ) -> bool {
        let released = match axis {
            ScrollAxis::Vertical => self.vertical_scrollbar.pointer_up(pointer.position),
            ScrollAxis::Horizontal => self.horizontal_scrollbar.pointer_up(pointer.position),
        };
        if !released {
            return false;
        }
        self.dirty = true;
        self.paint_dirty = true;
        ctx.release_pointer();
        ctx.request_paint();
        ctx.stop_propagation();
        true
    }

    fn handle_pointer_event(&mut self, ctx: &mut EventContext<'_>, pointer: PointerEvent) {
        match pointer.kind {
            PointerEventKind::Enter | PointerEventKind::Leave => {
                let position = if pointer.kind == PointerEventKind::Enter {
                    pointer.position
                } else {
                    Vec2::new(f32::INFINITY, f32::INFINITY)
                };
                let vertical_changed = self.update_thumb_hover(ScrollAxis::Vertical, position);
                let horizontal_changed = self.update_thumb_hover(ScrollAxis::Horizontal, position);
                if vertical_changed || horizontal_changed {
                    self.dirty = true;
                    self.paint_dirty = true;
                    ctx.request_paint();
                }
            }
            PointerEventKind::Down => {
                if self.handle_scrollbar_pointer_down(ctx, pointer, ScrollAxis::Vertical) {
                    return;
                }
                if self.handle_scrollbar_pointer_down(ctx, pointer, ScrollAxis::Horizontal) {
                    return;
                }
                self.update_thumb_hover(ScrollAxis::Vertical, pointer.position);
                self.update_thumb_hover(ScrollAxis::Horizontal, pointer.position);
            }
            PointerEventKind::Move => {
                let mut handled = false;
                handled |= self.handle_scrollbar_pointer_move(ctx, pointer, ScrollAxis::Vertical);
                handled |= self.handle_scrollbar_pointer_move(ctx, pointer, ScrollAxis::Horizontal);
                if handled {
                    return;
                }
                let vertical_changed =
                    self.update_thumb_hover(ScrollAxis::Vertical, pointer.position);
                let horizontal_changed =
                    self.update_thumb_hover(ScrollAxis::Horizontal, pointer.position);
                if vertical_changed || horizontal_changed {
                    self.dirty = true;
                    self.paint_dirty = true;
                    ctx.request_paint();
                }
            }
            PointerEventKind::Up => {
                let mut handled = false;
                handled |= self.handle_scrollbar_pointer_up(ctx, pointer, ScrollAxis::Vertical);
                handled |= self.handle_scrollbar_pointer_up(ctx, pointer, ScrollAxis::Horizontal);
                if handled {
                    return;
                }
                let vertical_changed =
                    self.update_thumb_hover(ScrollAxis::Vertical, pointer.position);
                let horizontal_changed =
                    self.update_thumb_hover(ScrollAxis::Horizontal, pointer.position);
                if vertical_changed || horizontal_changed {
                    self.dirty = true;
                    self.paint_dirty = true;
                    ctx.request_paint();
                }
            }
            PointerEventKind::Cancel => {
                let vertical_changed = self.vertical_scrollbar.cancel_interaction();
                let horizontal_changed = self.horizontal_scrollbar.cancel_interaction();
                if vertical_changed || horizontal_changed {
                    self.dirty = true;
                    self.paint_dirty = true;
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
        }
    }

    fn render_scrollbar(&self, renderer: &mut Renderer, axis: ScrollAxis, state: &ScrollbarState) {
        if !state.is_rendered() {
            return;
        }
        let opacity = state.opacity.clamp(0.0, 1.0);
        if opacity <= 0.005 {
            return;
        }
        let scale_alpha = |color: math::Color32| {
            color.with_alpha((f32::from(color.a()) * opacity).round().clamp(0.0, 255.0) as u8)
        };
        let track = match state.track {
            Some(track) => track,
            None => return,
        };
        let track_border = self
            .style
            .scrollbar
            .border_color
            .map(|color| StrokeStyle::new(scale_alpha(color), self.style.scrollbar.border_width));
        renderer.draw_rounded_rect(
            track,
            self.style.scrollbar.track_corner_radii,
            Some(scale_alpha(self.style.scrollbar.track_color)),
            track_border,
        );

        if let Some(thumb) = state.thumb {
            let color = if state.thumb_pressed {
                self.style.scrollbar.thumb_pressed_color
            } else if state.thumb_hovered {
                self.style.scrollbar.thumb_hover_color
            } else {
                self.style.scrollbar.thumb_color
            };
            let thumb_rect = state.widened_rect(axis, thumb);
            if let Some(snapshot) = state.thumb_snapshot() {
                renderer.render_scrollbar_thumb_slot(self.id, axis, snapshot, |renderer| {
                    renderer.draw_rounded_rect(
                        thumb_rect,
                        self.style.scrollbar.thumb_corner_radii,
                        Some(scale_alpha(color)),
                        track_border,
                    );
                });
            } else {
                renderer.draw_rounded_rect(
                    thumb_rect,
                    self.style.scrollbar.thumb_corner_radii,
                    Some(scale_alpha(color)),
                    track_border,
                );
            }
        }
    }
}

impl Widget for Panel {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        if self.children.is_empty() {
            return constraints.constrain(Vec2::splat(self.padding * 2.0));
        }

        let can_cache = !self.layout_dirty
            && !crate::layout::layout_request_affects_subtree(self.id)
            && !crate::layout::descendant_needs_layout(self.id).unwrap_or_else(|| {
                self.children.iter().any(|child| {
                    crate::widgets::widget::tree_invalidation(child.as_ref()).needs_layout()
                })
            });
        if can_cache {
            let cache = self.measure_cache.borrow();
            for entry in cache.iter().flatten() {
                if entry.0 == constraints {
                    return entry.1;
                }
            }
        }

        let mut total_height = self.padding * 2.0;
        let mut max_width: f32 = 0.0;
        let mut non_modal_count = 0;
        let content_constraints = constraints.deflate(Vec2::splat(self.padding));
        for child in self.children.iter() {
            if !child.visibility().participates_in_layout()
                || child.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }

            let size = child.measure(LayoutConstraints::loose(content_constraints.max));
            if non_modal_count > 0 {
                total_height += self.spacing;
            }
            total_height += size.y;
            max_width = max_width.max(size.x);
            non_modal_count += 1;
        }

        let result = constraints.constrain(Vec2::new(max_width + self.padding * 2.0, total_height));
        if can_cache {
            let mut cache = self.measure_cache.borrow_mut();
            cache[1] = cache[0];
            cache[0] = Some((constraints, result));
        } else {
            *self.measure_cache.borrow_mut() = [None, None];
        }
        result
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let max_size = metrics::size(max_size);
        // 先根据内容首选尺寸判断是否需要滚动条，再扣除滚动条占用的空间。
        if self.in_layout {
            return;
        }
        if !self.layout_dirty
            && !crate::layout::layout_request_affects_subtree(self.id)
            && self.bounds.min == origin
            && self.bounds.size() == max_size
            && (max_size.x > 0.0 || max_size.y > 0.0)
            && !crate::layout::layout_request_affects_subtree(self.id)
            && !crate::layout::descendant_needs_layout(self.id).unwrap_or_else(|| {
                self.children.iter().any(|child| {
                    crate::widgets::widget::tree_invalidation(child.as_ref()).needs_layout()
                })
            })
        {
            return;
        }
        *self.measure_cache.borrow_mut() = [None, None];
        self.in_layout = true;
        self.style.normalize_layout_metrics();
        let scrollbar_space = self.style.scrollbar.padding + self.style.scrollbar.thickness;
        let reserved_scrollbar_space = if self.style.scrollbar.overlay {
            0.0
        } else {
            scrollbar_space
        };

        let intrinsics = self.measure_flow_intrinsics();
        let mut inner_width = (max_size.x - self.padding * 2.0).max(0.0);
        let mut inner_height = (max_size.y - self.padding * 2.0).max(0.0);
        let mut converged_measure = None;

        for _ in 0..4 {
            let measured = self.measure_flow_children_with_intrinsics(inner_width, &intrinsics);
            let needs_vertical = measured.0 > inner_height + f32::EPSILON;
            let needs_horizontal = measured.1 > inner_width + f32::EPSILON;

            let new_inner_width = (max_size.x
                - self.padding * 2.0
                - if needs_vertical {
                    reserved_scrollbar_space
                } else {
                    0.0
                })
            .max(0.0);
            let new_inner_height = (max_size.y
                - self.padding * 2.0
                - if needs_horizontal {
                    reserved_scrollbar_space
                } else {
                    0.0
                })
            .max(0.0);

            if (new_inner_width - inner_width).abs() <= f32::EPSILON
                && (new_inner_height - inner_height).abs() <= f32::EPSILON
            {
                inner_width = new_inner_width;
                inner_height = new_inner_height;
                converged_measure = Some(measured);
                break;
            }

            inner_width = new_inner_width;
            inner_height = new_inner_height;
        }

        let (content_height, max_child_width, flow_preferred_sizes) = converged_measure
            .unwrap_or_else(|| {
                self.measure_flow_children_with_intrinsics(inner_width, &intrinsics)
            });

        let needs_vertical = content_height > inner_height + f32::EPSILON;
        let needs_horizontal = max_child_width > inner_width + f32::EPSILON;

        inner_width = (max_size.x
            - self.padding * 2.0
            - if needs_vertical {
                reserved_scrollbar_space
            } else {
                0.0
            })
        .max(0.0);
        inner_height = (max_size.y
            - self.padding * 2.0
            - if needs_horizontal {
                reserved_scrollbar_space
            } else {
                0.0
            })
        .max(0.0);

        self.content_size = Vec2::new(max_child_width, content_height);

        let viewport_width = inner_width;
        let viewport_height = inner_height;

        let previous_vertical_offset = self.vertical.offset;
        self.vertical.max_scroll = (content_height - viewport_height).max(0.0);
        self.vertical.clamp_offset();
        if (self.vertical.offset - previous_vertical_offset).abs() > f32::EPSILON {
            self.dirty = true;
        }

        let previous_horizontal_offset = self.horizontal.offset;
        self.horizontal.max_scroll = (max_child_width - viewport_width).max(0.0);
        self.horizontal.clamp_offset();
        if (self.horizontal.offset - previous_horizontal_offset).abs() > f32::EPSILON {
            self.dirty = true;
        }

        self.flow_layout_sizes = flow_preferred_sizes;
        for child in self.children.iter_mut() {
            let child_widget = child.as_mut();
            if !child_widget.visibility().participates_in_layout() {
                continue;
            }
            if child_widget.layout_participation() == LayoutParticipation::Overlay {
                child_widget.arrange(Rect::from_min_max(origin, origin + max_size));
            }
        }

        let new_bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + max_size.x, origin.y + max_size.y),
        );
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
            self.paint_dirty = true;
        }

        let viewport_min = Vec2::new(origin.x + self.padding, origin.y + self.padding);
        let viewport_max = Vec2::new(
            (viewport_min.x + viewport_width).max(viewport_min.x),
            (viewport_min.y + viewport_height).max(viewport_min.y),
        );
        let new_viewport = Rect::from_min_max(viewport_min, viewport_max);
        if new_viewport.min != self.viewport.min || new_viewport.max != self.viewport.max {
            self.viewport = new_viewport;
            self.dirty = true;
            self.paint_dirty = true;
        }
        self.arrange_flow_children();

        if needs_vertical && viewport_height > f32::EPSILON {
            let (track_min, track_max) = if self.style.scrollbar.overlay {
                let max_x = (viewport_max.x - self.style.scrollbar.padding).max(viewport_min.x);
                let min_y = (viewport_min.y + self.style.scrollbar.padding).min(viewport_max.y);
                let max_y = (viewport_max.y
                    - self.style.scrollbar.padding
                    - if needs_horizontal {
                        self.style.scrollbar.thickness
                    } else {
                        0.0
                    })
                .max(min_y);
                (
                    Vec2::new(
                        (max_x - self.style.scrollbar.thickness).max(viewport_min.x),
                        min_y,
                    ),
                    Vec2::new(max_x, max_y),
                )
            } else {
                let right = (self.bounds.max.x - self.padding).max(self.bounds.min.x);
                let track_min = Vec2::new(
                    (viewport_max.x + self.style.scrollbar.padding).min(right),
                    viewport_min.y,
                );
                (
                    track_min,
                    Vec2::new(
                        (track_min.x + self.style.scrollbar.thickness).min(right),
                        viewport_min.y + viewport_height,
                    ),
                )
            };
            let track = Rect::from_min_max(track_min, track_max);
            if self.vertical_scrollbar.layout(
                ScrollAxis::Vertical,
                track,
                viewport_height,
                content_height,
                self.vertical,
                self.style.scrollbar.min_thumb_size,
            ) {
                self.dirty = true;
                self.paint_dirty = true;
            }
        } else if self.vertical_scrollbar.hide() {
            self.dirty = true;
            self.paint_dirty = true;
        }

        if needs_horizontal && viewport_width > f32::EPSILON {
            let (track_min, track_max) = if self.style.scrollbar.overlay {
                let min_x = (viewport_min.x + self.style.scrollbar.padding).min(viewport_max.x);
                let max_x = (viewport_max.x
                    - self.style.scrollbar.padding
                    - if needs_vertical {
                        self.style.scrollbar.thickness
                    } else {
                        0.0
                    })
                .max(min_x);
                let max_y = (viewport_max.y - self.style.scrollbar.padding).max(viewport_min.y);
                (
                    Vec2::new(
                        min_x,
                        (max_y - self.style.scrollbar.thickness).max(viewport_min.y),
                    ),
                    Vec2::new(max_x, max_y),
                )
            } else {
                let bottom = (self.bounds.max.y - self.padding).max(self.bounds.min.y);
                let track_min = Vec2::new(
                    viewport_min.x,
                    (viewport_max.y + self.style.scrollbar.padding).min(bottom),
                );
                (
                    track_min,
                    Vec2::new(
                        viewport_min.x + viewport_width,
                        (track_min.y + self.style.scrollbar.thickness).min(bottom),
                    ),
                )
            };
            let track = Rect::from_min_max(track_min, track_max);
            if self.horizontal_scrollbar.layout(
                ScrollAxis::Horizontal,
                track,
                viewport_width,
                max_child_width,
                self.horizontal,
                self.style.scrollbar.min_thumb_size,
            ) {
                self.dirty = true;
                self.paint_dirty = true;
            }
        } else if self.horizontal_scrollbar.hide() {
            self.dirty = true;
            self.paint_dirty = true;
        }
        self.in_layout = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let border = self
            .style
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.border_width));
        crate::widgets::visual::draw_rounded_frame_inset_stroke(
            renderer,
            self.bounds,
            self.style.corner_radii,
            self.style.background,
            border,
            self.style.shadow,
        );

        let viewport_width = self.viewport.max.x - self.viewport.min.x;
        let viewport_height = self.viewport.max.y - self.viewport.min.y;
        let use_clip = viewport_width > 0.0 && viewport_height > 0.0;
        let cull = use_clip && !renderer.is_recording_widgets();
        let cull_margin = Vec2::splat(32.0);
        let paint_flow_children = |renderer: &mut Renderer| {
            for child in &self.children {
                if !child.visibility().is_visible()
                    || child.layout_participation() == LayoutParticipation::Overlay
                {
                    continue;
                }
                if cull {
                    let bounds = child.bounds();
                    if !renderer.is_rect_visible(Rect::from_min_max(
                        bounds.min - cull_margin,
                        bounds.max + cull_margin,
                    )) {
                        continue;
                    }
                }
                renderer.render_widget(child.as_ref());
            }
        };
        if use_clip {
            let r = self.style.corner_radii;
            let clip_radius = (r
                .top_left
                .min(r.top_right)
                .min(r.bottom_right)
                .min(r.bottom_left)
                - self.style.border_width)
                .max(0.0);
            let delta = snap_scroll_delta(self.visual_scroll_offset(), renderer.paint_device_scale());
            let overscan = Vec2::new(
                if self.horizontal.max_scroll > f32::EPSILON {
                    SCROLL_TRANSFORM_OVERSCAN
                } else {
                    0.0
                },
                if self.vertical.max_scroll > f32::EPSILON {
                    SCROLL_TRANSFORM_OVERSCAN
                } else {
                    0.0
                },
            );
            renderer.render_scroll_clipped_rounded(
                self.id,
                self.viewport,
                clip_radius,
                delta,
                overscan,
                cull_margin,
                paint_flow_children,
            );
        } else {
            paint_flow_children(renderer);
        }
        for child in &self.children {
            if child.visibility().is_visible()
                && child.layout_participation() == LayoutParticipation::Overlay
            {
                renderer.render_widget(child.as_ref());
            }
        }

        self.render_scrollbar(renderer, ScrollAxis::Vertical, &self.vertical_scrollbar);
        self.render_scrollbar(renderer, ScrollAxis::Horizontal, &self.horizontal_scrollbar);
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
        self.paint_dirty = false;
        let has_cached_measure = self.measure_cache.borrow().iter().any(Option::is_some);
        if has_cached_measure
            && (self.layout_dirty
                || self.children.iter().any(|child| {
                    crate::widgets::widget::tree_invalidation(child.as_ref()).needs_layout()
                }))
        {
            *self.measure_cache.borrow_mut() = [None, None];
        }
        self.layout_dirty = false;
        for child in &mut self.children {
            child.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for child in &self.children {
            visitor(child.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for child in &mut self.children {
            visitor(child.as_mut());
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(PanelStyle::from_theme(theme));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            let overscroll_changed = self.overscroll.step(*delta_seconds, ctx.motion_theme());
            let scrollbar_changed = self.vertical_scrollbar.step_visual_state(*delta_seconds)
                | self.horizontal_scrollbar.step_visual_state(*delta_seconds);
            if overscroll_changed || scrollbar_changed {
                self.dirty = true;
                if scrollbar_changed {
                    self.paint_dirty = true;
                }
                ctx.request_paint();
            }
            return;
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        let container_hover_changed = match pointer.kind {
            PointerEventKind::Cancel => self.set_scrollbar_container_hovered(false),
            PointerEventKind::Leave if ctx.target() == self.id => {
                self.set_scrollbar_container_hovered(false)
            }
            _ => self.set_scrollbar_container_hovered(rect_contains(self.bounds, pointer.position)),
        };
        if container_hover_changed {
            self.dirty = true;
            self.paint_dirty = true;
            ctx.request_paint();
        }
        if ctx.current_target() != self.id || ctx.phase() != UiEventPhase::Target {
            return;
        }
        self.handle_pointer_event(ctx, *pointer);
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: self.overscroll.is_active()
                || self.vertical_scrollbar.is_animating()
                || self.horizontal_scrollbar.is_animating(),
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

impl crate::widgets::widget::WidgetSurface for Panel {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.measure(input.constraints);
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn children_translation(&self) -> Vec2 {
        let offset = self.visual_scroll_offset();
        Vec2::new(-offset.x, -offset.y)
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.viewport_rect())
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.vertical_scrollbar.captures_pointer_at(position)
            || self.horizontal_scrollbar.captures_pointer_at(position)
    }

    fn accepts_wheel_input(&self) -> bool {
        (self.viewport.width() > f32::EPSILON && self.horizontal.max_scroll > f32::EPSILON)
            || (self.viewport.height() > f32::EPSILON && self.vertical.max_scroll > f32::EPSILON)
    }

    fn handle_scroll(&mut self, delta: Vec2) -> bool {
        self.scroll_by(delta)
    }
}

impl Panel {
    fn apply_resolved_style(&mut self, style: PanelStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
        self.paint_dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: PanelStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl Panel {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}
