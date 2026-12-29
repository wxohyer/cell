//! 可滚动视图，连接内容区域、视口、滚动条和指针事件。

use crate::geometry::rect_contains;
use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    layout::panel::{
        PanelStyle, SCROLL_TRANSFORM_OVERSCAN, ScrollAxis, ScrollMetrics, ScrollOverscrollState,
        ScrollTransformSnapshot, ScrollbarPress, ScrollbarState, snap_scroll_delta,
    },
    layout::{LayoutSupport, MeasureInput, metrics},
    renderer::{Renderer, StrokeStyle, analytic_rounded_paint_bounds, union_paint_bounds},
    style::Theme,
    widgets::widget::{
        EventContext, LayoutConstraints, PointerEvent, PointerEventKind, UiEvent, UiEventKind,
        UiEventPhase, Widget, WidgetId, WidgetRef,
    },
};

/// 拥有可选内容子树、视口与双轴滚动状态的容器；通过绘制平移和裁剪滚动，不改写子树布局坐标。
pub struct ScrollView {
    id: WidgetId,
    style: PanelStyle,
    padding: Vec2,
    content: Option<WidgetRef>,
    bounds: Rect,
    viewport: Rect,
    content_size: Vec2,
    horizontal: ScrollMetrics,
    vertical: ScrollMetrics,
    overscroll: ScrollOverscrollState,
    vertical_scrollbar: ScrollbarState,
    horizontal_scrollbar: ScrollbarState,
    allow_hscroll: bool,
    allow_vscroll: bool,
    dirty: bool,
    paint_dirty: bool,
    layout_dirty: bool,
    in_layout: bool,
    theme_style: Option<fn(&crate::Theme, &mut PanelStyle)>,
    theme_managed: bool,
    declarative_managed: bool,
}

impl Default for ScrollView {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollView {
    /// 使用默认面板样式（无阴影）创建一个空的滚动视图。
    pub fn new() -> Self {
        let style = PanelStyle {
            shadow: None,
            ..PanelStyle::from_theme(&Theme::default())
        };
        let mut view = Self::with_style(style);
        view.theme_managed = true;
        view
    }

    /// 使用自定义样式创建一个空的滚动视图。
    pub fn with_style(style: PanelStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            style,
            padding: Vec2::splat(8.0),
            content: None,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content_size: Vec2::ZERO,
            horizontal: ScrollMetrics::default(),
            vertical: ScrollMetrics::default(),
            overscroll: ScrollOverscrollState::default(),
            vertical_scrollbar: ScrollbarState::new(),
            horizontal_scrollbar: ScrollbarState::new(),
            allow_hscroll: true,
            allow_vscroll: true,
            dirty: true,
            paint_dirty: true,
            layout_dirty: true,
            in_layout: false,
            theme_managed: false,
            theme_style: None,
            declarative_managed: false,
        }
    }

    /// 创建带有初始子控件的滚动视图。
    pub fn with_content(content: WidgetRef) -> Self {
        let mut view = Self::new();
        view.content = Some(content);
        view
    }

    /// 获取控件的唯一标识。
    pub fn id(&self) -> WidgetId {
        self.id
    }

    /// 获取内部子控件的引用。
    pub fn content(&self) -> Option<&WidgetRef> {
        self.content.as_ref()
    }

    /// 获取内部子控件的可变引用。
    pub fn content_mut(&mut self) -> Option<&mut WidgetRef> {
        self.dirty = true;
        self.layout_dirty = true;
        self.content.as_mut()
    }

    /// 可变访问内容，用于悬停或文本选择等仅影响绘制的状态变更。
    /// 若期望尺寸或子树结构可能变化，必须使用 [`Self::content_mut`]。
    pub fn content_mut_preserving_layout(&mut self) -> Option<&mut WidgetRef> {
        self.dirty = true;
        self.paint_dirty = true;
        self.content.as_mut()
    }

    /// 可变访问内容但不使 ScrollView 失效。供组合控件先询问子节点是否实际变化，
    /// 再仅在尺寸确实变化时调用 [`Self::invalidate_content_layout`]。
    pub fn content_mut_untracked(&mut self) -> Option<&mut WidgetRef> {
        self.content.as_mut()
    }

    /// 经 [`Self::content_mut_preserving_layout`] 修改内容并确认尺寸实际变化后，
    /// 使内容测量结果失效。
    pub fn invalidate_content_layout(&mut self) {
        self.dirty = true;
        self.layout_dirty = true;
    }

    /// 替换当前的子控件。
    pub fn set_content(&mut self, content: WidgetRef) {
        self.content = Some(content);
        self.dirty = true;
        self.layout_dirty = true;
    }

    /// 移除子控件，使滚动视图为空。
    pub fn clear_content(&mut self) {
        if self.content.take().is_some() {
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 查询当前的内边距设置（在各轴对称应用）。
    pub fn padding(&self) -> Vec2 {
        self.padding
    }

    /// 设置视口周围的内边距。
    pub fn set_padding(&mut self, padding: Vec2) {
        let padding = metrics::size(padding);
        if (self.padding - padding).length_squared() > f32::EPSILON {
            self.padding = padding;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 获取滚动视图的样式配置。
    pub fn style(&self) -> &PanelStyle {
        &self.style
    }

    theme_style_setter!(PanelStyle);

    /// 获取滚动视图样式的可变引用。
    pub fn style_mut(&mut self) -> &mut PanelStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: PanelStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        if self.style != style {
            self.layout_dirty |= !self.style.same_layout(&style);
            self.style = style;
            self.dirty = true;
            self.paint_dirty = true;
        }
    }

    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }

    /// 查询是否允许水平滚动。
    pub fn allow_horizontal_scroll(&self) -> bool {
        self.allow_hscroll
    }

    /// 启用或禁用水平滚动。
    pub fn set_allow_horizontal_scroll(&mut self, allow: bool) {
        if self.allow_hscroll != allow {
            self.allow_hscroll = allow;
            if !allow {
                self.horizontal.offset = 0.0;
                self.horizontal.max_scroll = 0.0;
                self.overscroll.clear_axis(ScrollAxis::Horizontal);
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 查询是否允许垂直滚动。
    pub fn allow_vertical_scroll(&self) -> bool {
        self.allow_vscroll
    }

    /// 启用或禁用垂直滚动。
    pub fn set_allow_vertical_scroll(&mut self, allow: bool) {
        if self.allow_vscroll != allow {
            self.allow_vscroll = allow;
            if !allow {
                self.vertical.offset = 0.0;
                self.vertical.max_scroll = 0.0;
                self.overscroll.clear_axis(ScrollAxis::Vertical);
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 获取当前滚动偏移量（逻辑像素）。
    pub fn scroll_offset(&self) -> Vec2 {
        Vec2::new(self.horizontal.offset, self.vertical.offset)
    }

    /// 获取包含触边橡皮筋位移后的视觉滚动偏移量（逻辑像素）。
    pub fn visual_scroll_offset(&self) -> Vec2 {
        self.scroll_offset() + self.overscroll.offset()
    }

    /// 当前双轴是否允许且存在可滚动范围。
    fn scrollable_axes(&self) -> [bool; 2] {
        [
            self.allow_hscroll
                && self.viewport.width() > f32::EPSILON
                && self.horizontal.max_scroll > f32::EPSILON,
            self.allow_vscroll
                && self.viewport.height() > f32::EPSILON
                && self.vertical.max_scroll > f32::EPSILON,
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

    /// 按逻辑像素滚动；任一轴位置变化时返回 true。
    pub fn scroll_by(&mut self, delta: Vec2) -> bool {
        let before = self.scroll_offset();
        self.set_scroll_offset(before + delta);
        (self.scroll_offset() - before).length_squared() > f32::EPSILON
    }

    /// 滚轮路径内部逻辑滚动：仅在实际移动了逻辑偏移时才清除该轴过冲，
    /// 避免在边界处每次同向滚轮输入都把已有 `overscroll` 误清零导致高频抖动。
    pub(crate) fn scroll_logical_by(&mut self, delta: Vec2) -> bool {
        let before = self.scroll_offset();
        let hx = self.set_scroll_offset_axis_inner(ScrollAxis::Horizontal, before.x + delta.x, false);
        let vy = self.set_scroll_offset_axis_inner(ScrollAxis::Vertical, before.y + delta.y, false);
        hx || vy
    }

    /// 返回以逻辑像素表示的垂直滚动范围。
    pub fn vertical_scroll_range(&self) -> f32 {
        self.vertical.max_scroll
    }

    /// 设置滚动偏移量（逻辑像素）。
    pub fn set_scroll_offset(&mut self, offset: Vec2) {
        self.set_scroll_offset_axis(ScrollAxis::Horizontal, offset.x);
        self.set_scroll_offset_axis(ScrollAxis::Vertical, offset.y);
    }

    /// 返回覆盖可见内容区域的滚动矩形。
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

    fn set_scroll_offset_axis(&mut self, axis: ScrollAxis, value: f32) {
        self.set_scroll_offset_axis_inner(axis, value, true);
    }

    fn set_scroll_offset_axis_inner(
        &mut self,
        axis: ScrollAxis,
        value: f32,
        clear_when_clamped: bool,
    ) -> bool {
        let metrics = match axis {
            ScrollAxis::Horizontal => &mut self.horizontal,
            ScrollAxis::Vertical => &mut self.vertical,
        };
        let moved = metrics.set_offset(value);
        let cleared_overscroll = if moved || clear_when_clamped {
            self.overscroll.clear_axis(axis)
        } else {
            false
        };
        if moved {
            self.dirty = true;
            if !self.in_layout {
                self.sync_scrollbar_thumb(axis);
            }
        } else if cleared_overscroll {
            self.dirty = true;
        }
        moved
    }

    fn slot_content_input(&self, available: Vec2, known: [Option<f32>; 2]) -> MeasureInput {
        let mut input = MeasureInput::loose(available);
        for (axis, scrolls) in [self.allow_hscroll, self.allow_vscroll]
            .into_iter()
            .enumerate()
        {
            if scrolls {
                input.constraints.max[axis] = f32::INFINITY;
            } else if let Some(size) = known[axis] {
                input.constraints.min[axis] = size;
                input.constraints.max[axis] = size;
                input.known_outer_size[axis] = Some(size);
            }
        }
        input
    }

    fn slot_content_size(&self, input: MeasureInput) -> Vec2 {
        self.content
            .as_ref()
            .filter(|content| content.visibility().participates_in_layout())
            .map(|content| content.measure_with(input))
            .unwrap_or(Vec2::ZERO)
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
        let target = match axis {
            ScrollAxis::Horizontal => {
                let mut metrics = self.horizontal;
                metrics.set_fraction(fraction);
                metrics.offset
            }
            ScrollAxis::Vertical => {
                let mut metrics = self.vertical;
                metrics.set_fraction(fraction);
                metrics.offset
            }
        };
        self.set_scroll_offset_axis(axis, target);
    }

    fn update_thumb_hover(&mut self, axis: ScrollAxis, position: Vec2) -> bool {
        let scrollbar = match axis {
            ScrollAxis::Horizontal => &mut self.horizontal_scrollbar,
            ScrollAxis::Vertical => &mut self.vertical_scrollbar,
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

    fn layout_scrollbars(&mut self) {
        let viewport_width = self.viewport.width();
        let viewport_height = self.viewport.height();
        let viewport_min = self.viewport.min;
        let viewport_max = self.viewport.max;
        let needs_vertical = self.allow_vscroll && self.vertical.max_scroll > f32::EPSILON;
        let needs_horizontal = self.allow_hscroll && self.horizontal.max_scroll > f32::EPSILON;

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
                let right = (self.bounds.max.x - self.padding.x).max(self.bounds.min.x);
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
                self.content_size.y,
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
                let bottom = (self.bounds.max.y - self.padding.y).max(self.bounds.min.y);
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
                self.content_size.x,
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

impl Widget for ScrollView {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        let content_constraints = constraints.deflate(self.padding);
        let child_max = Vec2::new(
            if self.allow_hscroll {
                f32::INFINITY
            } else {
                content_constraints.max.x
            },
            if self.allow_vscroll {
                f32::INFINITY
            } else {
                content_constraints.max.y
            },
        );
        let desired = match &self.content {
            Some(content) => {
                let preferred = content.measure(LayoutConstraints::loose(child_max));
                Vec2::new(
                    preferred.x + self.padding.x * 2.0,
                    preferred.y + self.padding.y * 2.0,
                )
            }
            None => Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0),
        };
        constraints.constrain(desired)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if self.in_layout {
            return;
        }
        self.in_layout = true;
        self.style.normalize_layout_metrics();
        let max_size = metrics::size(max_size);
        let padded_viewport = metrics::inset_size(max_size, self.padding);

        let scrollbar_space = self.style.scrollbar.padding + self.style.scrollbar.thickness;
        let reserved_scrollbar_space = if self.style.scrollbar.overlay {
            0.0
        } else {
            scrollbar_space
        };
        let initial_content_max = Vec2::new(
            if self.allow_hscroll {
                f32::INFINITY
            } else {
                padded_viewport.x
            },
            if self.allow_vscroll {
                f32::INFINITY
            } else {
                padded_viewport.y
            },
        );
        let initial_known = [
            (!self.allow_hscroll && padded_viewport.x.is_finite()).then_some(padded_viewport.x),
            (!self.allow_vscroll && padded_viewport.y.is_finite()).then_some(padded_viewport.y),
        ];
        let mut estimate = self
            .content
            .as_ref()
            .map(|widget| {
                if initial_known[0].is_some() || initial_known[1].is_some() {
                    widget.measure_with(MeasureInput {
                        constraints: LayoutConstraints::loose(initial_content_max),
                        known_outer_size: initial_known,
                    })
                } else {
                    widget.measure(LayoutConstraints::loose(initial_content_max))
                }
            })
            .unwrap_or(Vec2::ZERO);

        let prev_bounds = self.bounds;
        let prev_viewport = self.viewport;
        let prev_content_size = self.content_size;

        let mut viewport_width: f32;
        let mut viewport_height: f32;
        let mut viewport_min: Vec2;
        let mut viewport_max: Vec2;
        let mut actual_size: Vec2;

        let mut arranged_rect = None;
        let mut iteration = 0;
        loop {
            iteration += 1;

            let mut width = (max_size.x - self.padding.x * 2.0).max(0.0);
            let mut height = (max_size.y - self.padding.y * 2.0).max(0.0);

            for _ in 0..2 {
                let needs_vertical = self.allow_vscroll && estimate.y > height + f32::EPSILON;
                let needs_horizontal = self.allow_hscroll && estimate.x > width + f32::EPSILON;

                let new_width = (max_size.x
                    - self.padding.x * 2.0
                    - if needs_vertical {
                        reserved_scrollbar_space
                    } else {
                        0.0
                    })
                .max(0.0);
                let new_height = (max_size.y
                    - self.padding.y * 2.0
                    - if needs_horizontal {
                        reserved_scrollbar_space
                    } else {
                        0.0
                    })
                .max(0.0);

                if (new_width - width).abs() <= f32::EPSILON
                    && (new_height - height).abs() <= f32::EPSILON
                {
                    width = new_width;
                    height = new_height;
                    break;
                }

                width = new_width;
                height = new_height;
            }

            viewport_width = width;
            viewport_height = height;
            viewport_min = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
            viewport_max = Vec2::new(
                (viewport_min.x + viewport_width).max(viewport_min.x),
                (viewport_min.y + viewport_height).max(viewport_min.y),
            );

            self.horizontal.max_scroll = if self.allow_hscroll {
                (estimate.x - viewport_width).max(0.0)
            } else {
                0.0
            };
            self.vertical.max_scroll = if self.allow_vscroll {
                (estimate.y - viewport_height).max(0.0)
            } else {
                0.0
            };

            let prev_h = self.horizontal.offset;
            let prev_v = self.vertical.offset;
            self.horizontal.clamp_offset();
            self.vertical.clamp_offset();
            if (self.horizontal.offset - prev_h).abs() > f32::EPSILON
                || (self.vertical.offset - prev_v).abs() > f32::EPSILON
            {
                self.dirty = true;
            }

            if let Some(content) = self.content.as_mut() {
                let layout_size = Vec2::new(
                    if self.allow_hscroll {
                        estimate.x.max(viewport_width)
                    } else {
                        viewport_width
                    },
                    if self.allow_vscroll {
                        estimate.y.max(viewport_height)
                    } else {
                        viewport_height
                    },
                );
                // 在未滚动的原点测量；平移后的边界不能改变内容范围或后续布局结果。
                let rect = Rect::from_min_max(viewport_min, viewport_min + layout_size);
                if arranged_rect != Some(rect) {
                    content.arrange(rect);
                    arranged_rect = Some(rect);
                }
                let bounds = content.bounds();
                actual_size = Vec2::new(bounds.width().max(0.0), bounds.height().max(0.0));
            } else {
                actual_size = Vec2::ZERO;
                break;
            }

            let prev_needs_v = self.allow_vscroll && estimate.y > viewport_height + f32::EPSILON;
            let prev_needs_h = self.allow_hscroll && estimate.x > viewport_width + f32::EPSILON;
            let next_needs_v = self.allow_vscroll && actual_size.y > viewport_height + f32::EPSILON;
            let next_needs_h = self.allow_hscroll && actual_size.x > viewport_width + f32::EPSILON;
            let scrollbar_reservation_changed = reserved_scrollbar_space > f32::EPSILON
                && (prev_needs_v != next_needs_v || prev_needs_h != next_needs_h);
            if scrollbar_reservation_changed && iteration < 2 {
                estimate = actual_size;
                continue;
            }

            break;
        }

        self.content_size = actual_size;

        self.horizontal.max_scroll = if self.allow_hscroll {
            (self.content_size.x - viewport_width).max(0.0)
        } else {
            0.0
        };
        self.vertical.max_scroll = if self.allow_vscroll {
            (self.content_size.y - viewport_height).max(0.0)
        } else {
            0.0
        };

        let prev_h = self.horizontal.offset;
        let prev_v = self.vertical.offset;
        self.horizontal.clamp_offset();
        self.vertical.clamp_offset();
        if (self.horizontal.offset - prev_h).abs() > f32::EPSILON
            || (self.vertical.offset - prev_v).abs() > f32::EPSILON
        {
            self.dirty = true;
        }

        if self.content.is_none() {
            self.horizontal.offset = 0.0;
            self.vertical.offset = 0.0;
        }

        let new_bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + max_size.x, origin.y + max_size.y),
        );
        if new_bounds.min != prev_bounds.min || new_bounds.max != prev_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
            self.paint_dirty = true;
        } else {
            self.bounds = new_bounds;
        }

        let new_viewport = Rect::from_min_max(viewport_min, viewport_max);
        if new_viewport.min != prev_viewport.min || new_viewport.max != prev_viewport.max {
            self.viewport = new_viewport;
            self.dirty = true;
            self.paint_dirty = true;
        } else {
            self.viewport = new_viewport;
        }

        if (self.content_size.x - prev_content_size.x).abs() > f32::EPSILON
            || (self.content_size.y - prev_content_size.y).abs() > f32::EPSILON
        {
            self.dirty = true;
            self.paint_dirty = true;
        }

        let final_size = Vec2::new(
            if self.allow_hscroll {
                self.content_size.x.max(viewport_width)
            } else {
                viewport_width
            },
            if self.allow_vscroll {
                self.content_size.y.max(viewport_height)
            } else {
                viewport_height
            },
        );
        let final_rect = Rect::from_min_max(viewport_min, viewport_min + final_size);
        if arranged_rect != Some(final_rect)
            && let Some(content) = &mut self.content
            && content.bounds() != final_rect
        {
            content.arrange(final_rect);
        }

        self.layout_scrollbars();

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

        if let Some(content) = &self.content {
            let width = self.viewport.width();
            let height = self.viewport.height();
            if width > 0.0 && height > 0.0 {
                let r = self.style.corner_radii;
                let clip_radius = (r
                    .top_left
                    .min(r.top_right)
                    .min(r.bottom_right)
                    .min(r.bottom_left)
                    - self.style.border_width)
                    .max(0.0);
                let scale = renderer.paint_device_scale();
                let delta = snap_scroll_delta(self.visual_scroll_offset(), scale);
                let overscan = Vec2::new(
                    if self.allow_hscroll {
                        SCROLL_TRANSFORM_OVERSCAN
                    } else {
                        0.0
                    },
                    if self.allow_vscroll {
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
                    Vec2::ZERO,
                    |renderer| renderer.render_widget(content.as_ref()),
                );
            } else {
                renderer.render_widget(content.as_ref());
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
        self.layout_dirty = false;
        if let Some(content) = &mut self.content {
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
            self.style = PanelStyle {
                shadow: None,
                ..PanelStyle::from_theme(theme)
            };
            if let Some(customize) = self.theme_style {
                customize(theme, &mut self.style);
            }
            self.dirty = true;
            self.layout_dirty = true;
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
        // 边界事件也沿祖先路由；指针在后代间移动时，即使未离开滚动容器，
        // 此视图仍会收到 Leave/Enter。按位置计算悬停可避免滚动条因此闪烁。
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
            layout_support: LayoutSupport::Slot,
            needs_frame: self.overscroll.is_active()
                || self.vertical_scrollbar.is_animating()
                || self.horizontal_scrollbar.is_animating(),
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

impl crate::widgets::widget::BoundedSemanticsWidget for ScrollView {
    fn bounded_semantics(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<crate::WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(crate::WidgetSemantics::default())
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.content.is_some()))
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        if index == 0 {
            self.content.as_deref()
        } else {
            None
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0
            && let Some(child) = &mut self.content
        {
            return Some(child.as_mut());
        }
        None
    }
}

impl crate::widgets::widget::WidgetSurface for ScrollView {
    fn children_translation(&self) -> Vec2 {
        let offset = self.visual_scroll_offset();
        Vec2::new(-offset.x, -offset.y)
    }

    fn accepts_wheel_input(&self) -> bool {
        (self.allow_hscroll
            && self.viewport.width() > f32::EPSILON
            && self.horizontal.max_scroll > f32::EPSILON)
            || (self.allow_vscroll
                && self.viewport.height() > f32::EPSILON
                && self.vertical.max_scroll > f32::EPSILON)
    }

    fn handle_scroll(&mut self, delta: Vec2) -> bool {
        self.scroll_by(delta)
    }

    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            return Vec2::ZERO;
        }
        let available = input.constraints.deflate(self.padding).max;
        let known = [
            input.known_outer_size[0].map(|size| (size - self.padding.x * 2.0).max(0.0)),
            input.known_outer_size[1].map(|size| (size - self.padding.y * 2.0).max(0.0)),
        ];
        let content = self.slot_content_size(self.slot_content_input(available, known));
        let desired = content + self.padding * 2.0;
        input.constraints.constrain(Vec2::new(
            input.known_outer_size[0].unwrap_or(desired.x),
            input.known_outer_size[1].unwrap_or(desired.y),
        ))
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.in_layout {
            return;
        }
        self.in_layout = true;
        self.style.normalize_layout_metrics();
        let padded = metrics::inset_size(rect.size(), self.padding);
        let scrollbar_space = if self.style.scrollbar.overlay {
            0.0
        } else {
            self.style.scrollbar.padding + self.style.scrollbar.thickness
        };
        let mut reserved = [false, false];
        let mut viewport_size = padded;
        let mut desired = Vec2::ZERO;
        // 本次排列中每条滚动条最多预留一次空间；
        // 依赖宽度的子控件按缩小后的视口宽度重新测量。
        for _ in 0..3 {
            viewport_size = Vec2::new(
                (padded.x - if reserved[1] { scrollbar_space } else { 0.0 }).max(0.0),
                (padded.y - if reserved[0] { scrollbar_space } else { 0.0 }).max(0.0),
            );
            desired = self.slot_content_size(self.slot_content_input(
                viewport_size,
                [Some(viewport_size.x), Some(viewport_size.y)],
            ));
            let next = [
                reserved[0] || (self.allow_hscroll && desired.x > viewport_size.x + f32::EPSILON),
                reserved[1] || (self.allow_vscroll && desired.y > viewport_size.y + f32::EPSILON),
            ];
            if scrollbar_space == 0.0 || next == reserved {
                break;
            }
            reserved = next;
        }
        let viewport_min = rect.min + self.padding;
        let viewport = Rect::from_min_max(viewport_min, viewport_min + viewport_size);
        let layout_size = Vec2::new(
            if self.allow_hscroll {
                desired.x.max(viewport_size.x)
            } else {
                viewport_size.x
            },
            if self.allow_vscroll {
                desired.y.max(viewport_size.y)
            } else {
                viewport_size.y
            },
        );
        let actual = if let Some(content) = self
            .content
            .as_mut()
            .filter(|content| content.visibility().participates_in_layout())
        {
            content.arrange_in_slot(Rect::from_min_max(viewport_min, viewport_min + layout_size));
            let size = content.bounds().size();
            Vec2::new(size.x.max(0.0), size.y.max(0.0))
        } else {
            Vec2::ZERO
        };
        if self.bounds != rect || self.viewport != viewport || self.content_size != actual {
            self.dirty = true;
            self.paint_dirty = true;
        }
        self.bounds = rect;
        self.viewport = viewport;
        self.content_size = actual;
        self.horizontal.max_scroll = if self.allow_hscroll {
            (actual.x - viewport_size.x).max(0.0)
        } else {
            0.0
        };
        self.vertical.max_scroll = if self.allow_vscroll {
            (actual.y - viewport_size.y).max(0.0)
        } else {
            0.0
        };
        let old_offset = Vec2::new(self.horizontal.offset, self.vertical.offset);
        self.horizontal.clamp_offset();
        self.vertical.clamp_offset();
        self.dirty |= old_offset != Vec2::new(self.horizontal.offset, self.vertical.offset);
        self.layout_scrollbars();
        self.layout_dirty = false;
        self.in_layout = false;
    }

    fn surface_paint_bounds(&self, font_scale: f32) -> Option<Rect> {
        let mut bounds = analytic_rounded_paint_bounds(
            self.bounds,
            self.style.corner_radii,
            self.style.border_width,
            self.style.shadow,
            font_scale,
        )?;
        if self.content.is_some() {
            if self.viewport.width() <= 0.0 || self.viewport.height() <= 0.0 {
                return None;
            }
            // Descendants receive the same inherited clip whenever the clips
            // agree within this scroll viewport, including scroll translation.
            bounds = union_paint_bounds(bounds, self.viewport);
        }
        let style = &self.style.scrollbar;
        for (axis, state) in [
            (ScrollAxis::Vertical, &self.vertical_scrollbar),
            (ScrollAxis::Horizontal, &self.horizontal_scrollbar),
        ] {
            if !state.is_rendered() {
                continue;
            }
            for (rect, rounding) in [
                (state.track, style.track_corner_radii),
                (
                    state.thumb.map(|rect| state.widened_rect(axis, rect)),
                    style.thumb_corner_radii,
                ),
            ] {
                if let Some(rect) = rect {
                    bounds = union_paint_bounds(
                        bounds,
                        analytic_rounded_paint_bounds(
                            rect,
                            rounding,
                            style.border_width,
                            None,
                            font_scale,
                        )?,
                    );
                }
            }
        }
        Some(bounds)
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.viewport_rect())
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.vertical_scrollbar.captures_pointer_at(position)
            || self.horizontal_scrollbar.captures_pointer_at(position)
    }
}

#[cfg(test)]
#[path = "scroll_view_tests.rs"]
mod tests;
