//! 可滚动视图，连接内容区域、视口、滚动条和指针事件。

use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    layout::panel::{PanelStyle, ScrollAxis, ScrollMetrics, ScrollbarState},
    renderer::{Renderer, StrokeStyle},
    widgets::widget::{
        EventContext, PointerEvent, PointerEventKind, UiEvent, UiEventKind, UiEventPhase, Widget,
        WidgetId, WidgetRef, WidgetRole,
    },
};

/// 可滚动的视口控件，会裁剪子内容并按需显示滚动条。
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
    vertical_scrollbar: ScrollbarState,
    horizontal_scrollbar: ScrollbarState,
    allow_hscroll: bool,
    allow_vscroll: bool,
    dirty: bool,
    in_layout: bool,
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
            ..PanelStyle::default()
        };
        Self::with_style(style)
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
            vertical_scrollbar: ScrollbarState::new(),
            horizontal_scrollbar: ScrollbarState::new(),
            allow_hscroll: true,
            allow_vscroll: true,
            dirty: true,
            in_layout: false,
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
        self.content.as_mut()
    }

    /// 替换当前的子控件。
    pub fn set_content(&mut self, content: WidgetRef) {
        self.content = Some(content);
        self.dirty = true;
    }

    /// 移除子控件，使滚动视图为空。
    pub fn clear_content(&mut self) {
        if self.content.take().is_some() {
            self.dirty = true;
        }
    }

    /// 查询当前的内边距设置（在各轴对称应用）。
    pub fn padding(&self) -> Vec2 {
        self.padding
    }

    /// 设置视口周围的内边距。
    pub fn set_padding(&mut self, padding: Vec2) {
        if (self.padding - padding).length_squared() > f32::EPSILON {
            self.padding = padding;
            self.dirty = true;
        }
    }

    /// 获取滚动视图的样式配置。
    pub fn style(&self) -> &PanelStyle {
        &self.style
    }

    /// 获取滚动视图样式的可变引用。
    pub fn style_mut(&mut self) -> &mut PanelStyle {
        self.dirty = true;
        &mut self.style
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
            }
            self.dirty = true;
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
            }
            self.dirty = true;
        }
    }

    /// 获取当前滚动偏移量（逻辑像素）。
    pub fn scroll_offset(&self) -> Vec2 {
        Vec2::new(self.horizontal.offset, self.vertical.offset)
    }

    /// Scroll by logical pixels, returning whether either axis changed.
    pub fn scroll_by(&mut self, delta: Vec2) -> bool {
        let before = self.scroll_offset();
        self.set_scroll_offset(before + delta);
        (self.scroll_offset() - before).length_squared() > f32::EPSILON
    }

    /// Returns the vertical scroll range in logical pixels.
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

    fn set_scroll_offset_axis(&mut self, axis: ScrollAxis, value: f32) {
        let metrics = match axis {
            ScrollAxis::Horizontal => &mut self.horizontal,
            ScrollAxis::Vertical => &mut self.vertical,
        };

        if metrics.max_scroll <= f32::EPSILON {
            if metrics.offset != 0.0 {
                metrics.offset = 0.0;
                self.dirty = true;
            }
            return;
        }

        let clamped = value.clamp(0.0, metrics.max_scroll);
        if (metrics.offset - clamped).abs() > f32::EPSILON {
            metrics.offset = clamped;
            self.dirty = true;
            if !self.in_layout {
                let size = self.bounds.size();
                if size.x > 0.0 && size.y > 0.0 {
                    self.layout(self.bounds.min, size);
                }
            }
        }
    }

    fn set_scroll_fraction(&mut self, axis: ScrollAxis, fraction: f32) {
        let metrics = match axis {
            ScrollAxis::Horizontal => &self.horizontal,
            ScrollAxis::Vertical => &self.vertical,
        };
        if metrics.max_scroll <= f32::EPSILON {
            self.set_scroll_offset_axis(axis, 0.0);
        } else {
            self.set_scroll_offset_axis(axis, fraction.clamp(0.0, 1.0) * metrics.max_scroll);
        }
    }

    fn update_thumb_hover(&mut self, axis: ScrollAxis, position: Vec2) -> bool {
        let scrollbar = match axis {
            ScrollAxis::Horizontal => &mut self.horizontal_scrollbar,
            ScrollAxis::Vertical => &mut self.vertical_scrollbar,
        };
        let hovered = scrollbar
            .thumb
            .map(|thumb| rect_contains(thumb, position))
            .unwrap_or(false);
        if hovered != scrollbar.thumb_hovered {
            scrollbar.thumb_hovered = hovered;
            true
        } else {
            false
        }
    }

    fn handle_scrollbar_pointer_down(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: PointerEvent,
        axis: ScrollAxis,
    ) -> bool {
        match axis {
            ScrollAxis::Vertical => {
                let (track_rect, thumb_rect) =
                    match (self.vertical_scrollbar.track, self.vertical_scrollbar.thumb) {
                        (Some(track), Some(thumb)) => (track, thumb),
                        _ => return false,
                    };

                if rect_contains(thumb_rect, pointer.position) {
                    self.vertical_scrollbar.thumb_pressed = true;
                    self.vertical_scrollbar.thumb_hovered = true;
                    self.vertical_scrollbar.thumb_drag_anchor =
                        pointer.position.y - thumb_rect.min.y;
                    self.dirty = true;
                    ctx.capture_pointer();
                    ctx.request_layout();
                    ctx.stop_propagation();
                    return true;
                }

                if rect_contains(track_rect, pointer.position) {
                    let track_height = track_rect.height().max(0.0);
                    let thumb_height = thumb_rect.height().max(0.0);
                    let scroll_range = (track_height - thumb_height).max(0.0);
                    let mut target = pointer.position.y - track_rect.min.y - thumb_height * 0.5;
                    target = target.clamp(0.0, scroll_range);
                    let fraction = if scroll_range > 0.0 {
                        target / scroll_range
                    } else {
                        0.0
                    };
                    self.set_scroll_fraction(axis, fraction);
                    if let Some(new_thumb) = self.vertical_scrollbar.thumb {
                        self.vertical_scrollbar.thumb_drag_anchor =
                            pointer.position.y - new_thumb.min.y;
                    } else {
                        self.vertical_scrollbar.thumb_drag_anchor = thumb_height * 0.5;
                    }
                    self.vertical_scrollbar.thumb_pressed = true;
                    self.vertical_scrollbar.thumb_hovered = true;
                    self.dirty = true;
                    ctx.capture_pointer();
                    ctx.request_layout();
                    ctx.stop_propagation();
                    return true;
                }
                false
            }
            ScrollAxis::Horizontal => {
                let (track_rect, thumb_rect) = match (
                    self.horizontal_scrollbar.track,
                    self.horizontal_scrollbar.thumb,
                ) {
                    (Some(track), Some(thumb)) => (track, thumb),
                    _ => return false,
                };

                if rect_contains(thumb_rect, pointer.position) {
                    self.horizontal_scrollbar.thumb_pressed = true;
                    self.horizontal_scrollbar.thumb_hovered = true;
                    self.horizontal_scrollbar.thumb_drag_anchor =
                        pointer.position.x - thumb_rect.min.x;
                    self.dirty = true;
                    ctx.capture_pointer();
                    ctx.request_layout();
                    ctx.stop_propagation();
                    return true;
                }

                if rect_contains(track_rect, pointer.position) {
                    let track_width = track_rect.width().max(0.0);
                    let thumb_width = thumb_rect.width().max(0.0);
                    let scroll_range = (track_width - thumb_width).max(0.0);
                    let mut target = pointer.position.x - track_rect.min.x - thumb_width * 0.5;
                    target = target.clamp(0.0, scroll_range);
                    let fraction = if scroll_range > 0.0 {
                        target / scroll_range
                    } else {
                        0.0
                    };
                    self.set_scroll_fraction(axis, fraction);
                    if let Some(new_thumb) = self.horizontal_scrollbar.thumb {
                        self.horizontal_scrollbar.thumb_drag_anchor =
                            pointer.position.x - new_thumb.min.x;
                    } else {
                        self.horizontal_scrollbar.thumb_drag_anchor = thumb_width * 0.5;
                    }
                    self.horizontal_scrollbar.thumb_pressed = true;
                    self.horizontal_scrollbar.thumb_hovered = true;
                    self.dirty = true;
                    ctx.capture_pointer();
                    ctx.request_layout();
                    ctx.stop_propagation();
                    return true;
                }
                false
            }
        }
    }

    fn handle_scrollbar_pointer_move(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: PointerEvent,
        axis: ScrollAxis,
    ) -> bool {
        match axis {
            ScrollAxis::Vertical => {
                if !self.vertical_scrollbar.thumb_pressed {
                    return false;
                }
                let track = match self.vertical_scrollbar.track {
                    Some(track) => track,
                    None => return false,
                };
                let thumb = match self.vertical_scrollbar.thumb {
                    Some(thumb) => thumb,
                    None => return false,
                };
                let track_min = track.min.y;
                let track_size = track.height().max(0.0);
                let thumb_size = thumb.height().max(0.0);
                let pointer_coord = pointer.position.y;
                let scroll_range = (track_size - thumb_size).max(0.0);
                if scroll_range > 0.0 {
                    let mut target =
                        pointer_coord - self.vertical_scrollbar.thumb_drag_anchor - track_min;
                    target = target.clamp(0.0, scroll_range);
                    let fraction = target / scroll_range;
                    self.set_scroll_fraction(axis, fraction);
                }
                ctx.request_layout();
                ctx.stop_propagation();
                true
            }
            ScrollAxis::Horizontal => {
                if !self.horizontal_scrollbar.thumb_pressed {
                    return false;
                }
                let track = match self.horizontal_scrollbar.track {
                    Some(track) => track,
                    None => return false,
                };
                let thumb = match self.horizontal_scrollbar.thumb {
                    Some(thumb) => thumb,
                    None => return false,
                };
                let track_min = track.min.x;
                let track_size = track.width().max(0.0);
                let thumb_size = thumb.width().max(0.0);
                let pointer_coord = pointer.position.x;
                let scroll_range = (track_size - thumb_size).max(0.0);
                if scroll_range > 0.0 {
                    let mut target =
                        pointer_coord - self.horizontal_scrollbar.thumb_drag_anchor - track_min;
                    target = target.clamp(0.0, scroll_range);
                    let fraction = target / scroll_range;
                    self.set_scroll_fraction(axis, fraction);
                }
                ctx.request_layout();
                ctx.stop_propagation();
                true
            }
        }
    }

    fn handle_scrollbar_pointer_up(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: PointerEvent,
        axis: ScrollAxis,
    ) -> bool {
        match axis {
            ScrollAxis::Vertical => {
                if !self.vertical_scrollbar.thumb_pressed {
                    return false;
                }
                self.vertical_scrollbar.thumb_pressed = false;
                self.vertical_scrollbar.thumb_drag_anchor = 0.0;
                self.dirty = true;
                ctx.release_pointer();
                ctx.request_layout();
                ctx.stop_propagation();
                self.update_thumb_hover(axis, pointer.position);
                true
            }
            ScrollAxis::Horizontal => {
                if !self.horizontal_scrollbar.thumb_pressed {
                    return false;
                }
                self.horizontal_scrollbar.thumb_pressed = false;
                self.horizontal_scrollbar.thumb_drag_anchor = 0.0;
                self.dirty = true;
                ctx.release_pointer();
                ctx.request_layout();
                ctx.stop_propagation();
                self.update_thumb_hover(axis, pointer.position);
                true
            }
        }
    }

    fn handle_pointer_event(&mut self, ctx: &mut EventContext<'_>, pointer: PointerEvent) {
        match pointer.kind {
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
                }
            }
            PointerEventKind::Cancel => {
                let vertical_changed = self.vertical_scrollbar.cancel_interaction();
                let horizontal_changed = self.horizontal_scrollbar.cancel_interaction();
                if vertical_changed || horizontal_changed {
                    self.dirty = true;
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
        }
    }

    fn render_scrollbar(&self, renderer: &mut Renderer, state: &ScrollbarState) {
        let track = match state.track {
            Some(track) => track,
            None => return,
        };
        let track_border = self
            .style
            .scrollbar
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.scrollbar.border_width));
        renderer.draw_rounded_rect(
            track,
            self.style.scrollbar.track_corner_radii,
            Some(self.style.scrollbar.track_color),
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
            renderer.draw_rounded_rect(
                thumb,
                self.style.scrollbar.thumb_corner_radii,
                Some(color),
                track_border,
            );
        }
    }
}

impl Widget for ScrollView {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn role(&self) -> WidgetRole {
        WidgetRole::ScrollView
    }

    fn handle_scroll(&mut self, delta: Vec2) -> bool {
        self.scroll_by(delta)
    }

    fn preferred_size(&self) -> Vec2 {
        match &self.content {
            Some(content) => {
                let preferred = content.preferred_size();
                Vec2::new(
                    preferred.x + self.padding.x * 2.0,
                    preferred.y + self.padding.y * 2.0,
                )
            }
            None => Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0),
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if self.in_layout {
            return;
        }
        self.in_layout = true;

        let scrollbar_space = self.style.scrollbar.padding + self.style.scrollbar.thickness;
        let mut estimate = self
            .content
            .as_ref()
            .map(|widget| widget.preferred_size())
            .unwrap_or(Vec2::ZERO);

        let prev_bounds = self.bounds;
        let prev_viewport = self.viewport;
        let prev_content_size = self.content_size;

        let mut viewport_width: f32;
        let mut viewport_height: f32;
        let mut viewport_min: Vec2;
        let mut viewport_max: Vec2;
        let mut actual_size: Vec2;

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
                    - if needs_vertical { scrollbar_space } else { 0.0 })
                .max(0.0);
                let new_height = (max_size.y
                    - self.padding.y * 2.0
                    - if needs_horizontal {
                        scrollbar_space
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
                let child_origin = Vec2::new(
                    viewport_min.x - self.horizontal.offset,
                    viewport_min.y - self.vertical.offset,
                );
                content.layout(child_origin, layout_size);
                let bounds = content.bounds();
                actual_size = Vec2::new(bounds.width().max(0.0), bounds.height().max(0.0));
            } else {
                actual_size = Vec2::ZERO;
                break;
            }

            if ((actual_size.x - estimate.x).abs() > f32::EPSILON
                || (actual_size.y - estimate.y).abs() > f32::EPSILON)
                && iteration < 2
            {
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
        } else {
            self.bounds = new_bounds;
        }

        let new_viewport = Rect::from_min_max(viewport_min, viewport_max);
        if new_viewport.min != prev_viewport.min || new_viewport.max != prev_viewport.max {
            self.viewport = new_viewport;
            self.dirty = true;
        } else {
            self.viewport = new_viewport;
        }

        if (self.content_size.x - prev_content_size.x).abs() > f32::EPSILON
            || (self.content_size.y - prev_content_size.y).abs() > f32::EPSILON
        {
            self.dirty = true;
        }

        if let Some(content) = self.content.as_mut() {
            let layout_size = Vec2::new(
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
            let child_origin = Vec2::new(
                viewport_min.x - self.horizontal.offset,
                viewport_min.y - self.vertical.offset,
            );
            content.layout(child_origin, layout_size);
        }

        let needs_vertical = self.allow_vscroll && self.vertical.max_scroll > f32::EPSILON;
        let needs_horizontal = self.allow_hscroll && self.horizontal.max_scroll > f32::EPSILON;

        if needs_vertical && viewport_height > f32::EPSILON {
            let track_min = Vec2::new(
                viewport_max.x + self.style.scrollbar.padding,
                viewport_min.y,
            );
            let track_max = Vec2::new(
                track_min.x + self.style.scrollbar.thickness,
                viewport_min.y + viewport_height,
            );
            let track = Rect::from_min_max(track_min, track_max);
            let track_len = track.height().max(0.0);
            let mut thumb_len = track_len
                * (viewport_height / self.content_size.y.max(viewport_height)).clamp(0.0, 1.0);
            thumb_len = thumb_len.max(self.style.scrollbar.min_thumb_size);
            let scroll_range = (track_len - thumb_len).max(0.0);
            let fraction = if self.vertical.max_scroll > f32::EPSILON {
                self.vertical.offset / self.vertical.max_scroll
            } else {
                0.0
            };
            let thumb_min_y = track_min.y + scroll_range * fraction;
            let thumb = Rect::from_min_max(
                Vec2::new(track_min.x, thumb_min_y),
                Vec2::new(track_max.x, thumb_min_y + thumb_len),
            );
            let track_changed = self
                .vertical_scrollbar
                .track
                .map(|old| old.min != track.min || old.max != track.max)
                .unwrap_or(true);
            let thumb_changed = self
                .vertical_scrollbar
                .thumb
                .map(|old| old.min != thumb.min || old.max != thumb.max)
                .unwrap_or(true);
            if track_changed || thumb_changed {
                self.dirty = true;
            }
            self.vertical_scrollbar.track = Some(track);
            self.vertical_scrollbar.thumb = Some(thumb);
        } else {
            if self.vertical_scrollbar.track.is_some() || self.vertical_scrollbar.thumb.is_some() {
                self.dirty = true;
            }
            self.vertical_scrollbar.reset();
        }

        if needs_horizontal && viewport_width > f32::EPSILON {
            let track_min = Vec2::new(
                viewport_min.x,
                viewport_max.y + self.style.scrollbar.padding,
            );
            let track_max = Vec2::new(
                viewport_min.x + viewport_width,
                track_min.y + self.style.scrollbar.thickness,
            );
            let track = Rect::from_min_max(track_min, track_max);
            let track_len = track.width().max(0.0);
            let mut thumb_len = track_len
                * (viewport_width / self.content_size.x.max(viewport_width)).clamp(0.0, 1.0);
            thumb_len = thumb_len.max(self.style.scrollbar.min_thumb_size);
            let scroll_range = (track_len - thumb_len).max(0.0);
            let fraction = if self.horizontal.max_scroll > f32::EPSILON {
                self.horizontal.offset / self.horizontal.max_scroll
            } else {
                0.0
            };
            let thumb_min_x = track_min.x + scroll_range * fraction;
            let thumb = Rect::from_min_max(
                Vec2::new(thumb_min_x, track_min.y),
                Vec2::new(thumb_min_x + thumb_len, track_max.y),
            );
            let track_changed = self
                .horizontal_scrollbar
                .track
                .map(|old| old.min != track.min || old.max != track.max)
                .unwrap_or(true);
            let thumb_changed = self
                .horizontal_scrollbar
                .thumb
                .map(|old| old.min != thumb.min || old.max != thumb.max)
                .unwrap_or(true);
            if track_changed || thumb_changed {
                self.dirty = true;
            }
            self.horizontal_scrollbar.track = Some(track);
            self.horizontal_scrollbar.thumb = Some(thumb);
        } else {
            if self.horizontal_scrollbar.track.is_some()
                || self.horizontal_scrollbar.thumb.is_some()
            {
                self.dirty = true;
            }
            self.horizontal_scrollbar.reset();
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
        renderer.draw_rounded_rect_with_shadow(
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
                renderer.push_clip(self.viewport);
                renderer.render_widget(content.as_ref());
                renderer.pop_clip();
            } else {
                renderer.render_widget(content.as_ref());
            }
        }

        self.render_scrollbar(renderer, &self.vertical_scrollbar);
        self.render_scrollbar(renderer, &self.horizontal_scrollbar);
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.content
            .as_ref()
            .map(|child| child.is_dirty())
            .unwrap_or(false)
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

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.viewport_rect())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id || ctx.phase() != UiEventPhase::Target {
            return;
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        self.handle_pointer_event(ctx, *pointer);
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
