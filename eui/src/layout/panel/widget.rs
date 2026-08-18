use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    renderer::{Renderer, StrokeStyle},
    widgets::{
        button::Button,
        modal::Modal,
        widget::{
            EventContext, PointerEvent, PointerEventKind, UiEvent, UiEventKind, UiEventPhase,
            Widget, WidgetId, WidgetRef,
        },
    },
};

use super::{
    scroll::{ScrollAxis, ScrollMetrics, ScrollbarState},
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
    horizontal: ScrollMetrics,
    vertical: ScrollMetrics,
    viewport: Rect,
    vertical_scrollbar: ScrollbarState,
    horizontal_scrollbar: ScrollbarState,
    dirty: bool,
    in_layout: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self::new()
    }
}

impl Panel {
    pub fn new() -> Self {
        Self::with_style(PanelStyle::default())
    }

    pub fn with_style(style: PanelStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            style,
            padding: 12.0,
            spacing: 8.0,
            bounds: Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)),
            content_size: Vec2::ZERO,
            horizontal: ScrollMetrics::default(),
            vertical: ScrollMetrics::default(),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            vertical_scrollbar: ScrollbarState::new(),
            horizontal_scrollbar: ScrollbarState::new(),
            dirty: true,
            in_layout: false,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        let id = widget.id();
        self.children.push(Box::new(widget));
        self.dirty = true;
        id
    }

    pub fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        let id = widget.id();
        self.children.push(widget);
        self.dirty = true;
        id
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.children
            .iter_mut()
            .find(|child| child.id() == id)
            .map(|child| child.as_mut())
    }

    pub fn child_button_mut(&mut self, id: WidgetId) -> Option<&mut Button> {
        self.child_mut(id)?.as_any_mut().downcast_mut::<Button>()
    }

    pub fn children(&self) -> &[WidgetRef] {
        &self.children
    }

    pub fn children_mut(&mut self) -> &mut Vec<WidgetRef> {
        &mut self.children
    }

    pub fn scroll_offset(&self) -> Vec2 {
        Vec2::new(self.horizontal.offset, self.vertical.offset)
    }

    pub fn set_scroll_offsets(&mut self, offset: Vec2) {
        self.set_scroll_offset(ScrollAxis::Horizontal, offset.x);
        self.set_scroll_offset(ScrollAxis::Vertical, offset.y);
    }

    pub fn horizontal_scroll_offset(&self) -> f32 {
        self.horizontal.offset
    }

    pub fn set_horizontal_scroll_offset(&mut self, offset: f32) {
        self.set_scroll_offset(ScrollAxis::Horizontal, offset);
    }

    pub fn vertical_scroll_offset(&self) -> f32 {
        self.vertical.offset
    }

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

    /// Scroll by logical pixels, returning whether either axis changed.
    pub fn scroll_by(&mut self, delta: Vec2) -> bool {
        let before = self.scroll_offset();
        self.set_scroll_offsets(before + delta);
        (self.scroll_offset() - before).length_squared() > f32::EPSILON
    }

    pub fn style(&self) -> &PanelStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut PanelStyle {
        &mut self.style
    }

    pub fn set_padding(&mut self, padding: f32) {
        if (self.padding - padding).abs() > f32::EPSILON {
            self.padding = padding;
            self.dirty = true;
        }
    }

    pub fn set_spacing(&mut self, spacing: f32) {
        if (self.spacing - spacing).abs() > f32::EPSILON {
            self.spacing = spacing;
            self.dirty = true;
        }
    }

    fn metrics(&self, axis: ScrollAxis) -> &ScrollMetrics {
        match axis {
            ScrollAxis::Vertical => &self.vertical,
            ScrollAxis::Horizontal => &self.horizontal,
        }
    }

    fn metrics_mut(&mut self, axis: ScrollAxis) -> &mut ScrollMetrics {
        match axis {
            ScrollAxis::Vertical => &mut self.vertical,
            ScrollAxis::Horizontal => &mut self.horizontal,
        }
    }

    fn set_scroll_offset(&mut self, axis: ScrollAxis, offset: f32) {
        let metrics = self.metrics_mut(axis);

        if metrics.max_scroll <= f32::EPSILON {
            if metrics.offset != 0.0 {
                metrics.offset = 0.0;
                self.dirty = true;
            }
            return;
        }

        let clamped = offset.clamp(0.0, metrics.max_scroll);
        if (clamped - metrics.offset).abs() > f32::EPSILON {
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
        let hovered = scrollbar
            .thumb
            .map(|thumb| match axis {
                ScrollAxis::Vertical => rect_contains(thumb, position),
                ScrollAxis::Horizontal => rect_contains(thumb, position),
            })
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
                let track = match (self.vertical_scrollbar.track, self.vertical_scrollbar.thumb) {
                    (Some(track), Some(thumb)) => (track, thumb),
                    _ => return false,
                };
                let (track_rect, thumb_rect) = track;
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
                    let track_height = (track_rect.max.y - track_rect.min.y).max(0.0);
                    let thumb_height = (thumb_rect.max.y - thumb_rect.min.y).max(0.0);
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
                let track = match (
                    self.horizontal_scrollbar.track,
                    self.horizontal_scrollbar.thumb,
                ) {
                    (Some(track), Some(thumb)) => (track, thumb),
                    _ => return false,
                };
                let (track_rect, thumb_rect) = track;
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
                    let track_width = (track_rect.max.x - track_rect.min.x).max(0.0);
                    let thumb_width = (thumb_rect.max.x - thumb_rect.min.x).max(0.0);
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
        let (pressed, track, thumb, drag_anchor) = match axis {
            ScrollAxis::Vertical => (
                self.vertical_scrollbar.thumb_pressed,
                self.vertical_scrollbar.track,
                self.vertical_scrollbar.thumb,
                self.vertical_scrollbar.thumb_drag_anchor,
            ),
            ScrollAxis::Horizontal => (
                self.horizontal_scrollbar.thumb_pressed,
                self.horizontal_scrollbar.track,
                self.horizontal_scrollbar.thumb,
                self.horizontal_scrollbar.thumb_drag_anchor,
            ),
        };

        if !pressed {
            return false;
        }

        let (track_rect, thumb_rect) = match (track, thumb) {
            (Some(track_rect), Some(thumb_rect)) => (track_rect, thumb_rect),
            _ => return false,
        };

        let (track_min, track_size, thumb_size, pointer_coord) = match axis {
            ScrollAxis::Vertical => (
                track_rect.min.y,
                (track_rect.max.y - track_rect.min.y).max(0.0),
                (thumb_rect.max.y - thumb_rect.min.y).max(0.0),
                pointer.position.y,
            ),
            ScrollAxis::Horizontal => (
                track_rect.min.x,
                (track_rect.max.x - track_rect.min.x).max(0.0),
                (thumb_rect.max.x - thumb_rect.min.x).max(0.0),
                pointer.position.x,
            ),
        };

        let scroll_range = (track_size - thumb_size).max(0.0);
        if scroll_range > 0.0 {
            let mut target = pointer_coord - drag_anchor - track_min;
            target = target.clamp(0.0, scroll_range);
            let fraction = target / scroll_range;
            self.set_scroll_fraction(axis, fraction);
        }
        ctx.request_layout();
        ctx.stop_propagation();
        true
    }

    fn handle_scrollbar_pointer_up(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: PointerEvent,
        axis: ScrollAxis,
    ) -> bool {
        let scrollbar = match axis {
            ScrollAxis::Vertical => &mut self.vertical_scrollbar,
            ScrollAxis::Horizontal => &mut self.horizontal_scrollbar,
        };

        if !scrollbar.thumb_pressed {
            return false;
        }

        scrollbar.thumb_pressed = false;
        scrollbar.thumb_drag_anchor = 0.0;
        self.dirty = true;
        ctx.release_pointer();
        ctx.request_layout();
        ctx.stop_propagation();
        self.update_thumb_hover(axis, pointer.position);
        true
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
                    ctx.request_paint();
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

impl Widget for Panel {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        if self.children.is_empty() {
            return Vec2::new(self.padding * 2.0, self.padding * 2.0);
        }

        let mut total_height = self.padding * 2.0;
        let mut max_width: f32 = 0.0;
        let mut non_modal_count = 0;
        for child in self.children.iter() {
            if child.as_ref().as_any().downcast_ref::<Modal>().is_some() {
                continue;
            }

            let size = child.preferred_size();
            if non_modal_count > 0 {
                total_height += self.spacing;
            }
            total_height += size.y;
            max_width = max_width.max(size.x);
            non_modal_count += 1;
        }

        Vec2::new(max_width + self.padding * 2.0, total_height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        // 先根据内容首选尺寸判断是否需要滚动条，再扣除滚动条占用的空间。
        if self.in_layout {
            return;
        }
        self.in_layout = true;
        let mut content_height = 0.0;
        let mut max_child_width: f32 = 0.0;
        let mut non_modal_count: usize = 0;
        for child in self.children.iter() {
            if child.as_ref().as_any().downcast_ref::<Modal>().is_some() {
                continue;
            }
            let preferred = child.preferred_size();
            if non_modal_count > 0 {
                content_height += self.spacing;
            }
            content_height += preferred.y;
            max_child_width = max_child_width.max(preferred.x);
            non_modal_count += 1;
        }

        let scrollbar_space = self.style.scrollbar.padding + self.style.scrollbar.thickness;

        let mut inner_width = (max_size.x - self.padding * 2.0).max(0.0);
        let mut inner_height = (max_size.y - self.padding * 2.0).max(0.0);

        for _ in 0..2 {
            let needs_vertical = content_height > inner_height + f32::EPSILON;
            let needs_horizontal = max_child_width > inner_width + f32::EPSILON;

            let new_inner_width = (max_size.x
                - self.padding * 2.0
                - if needs_vertical { scrollbar_space } else { 0.0 })
            .max(0.0);
            let new_inner_height = (max_size.y
                - self.padding * 2.0
                - if needs_horizontal {
                    scrollbar_space
                } else {
                    0.0
                })
            .max(0.0);

            if (new_inner_width - inner_width).abs() <= f32::EPSILON
                && (new_inner_height - inner_height).abs() <= f32::EPSILON
            {
                inner_width = new_inner_width;
                inner_height = new_inner_height;
                break;
            }

            inner_width = new_inner_width;
            inner_height = new_inner_height;
        }

        let needs_vertical = content_height > inner_height + f32::EPSILON;
        let needs_horizontal = max_child_width > inner_width + f32::EPSILON;

        inner_width =
            (max_size.x - self.padding * 2.0 - if needs_vertical { scrollbar_space } else { 0.0 })
                .max(0.0);
        inner_height = (max_size.y
            - self.padding * 2.0
            - if needs_horizontal {
                scrollbar_space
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

        let mut cursor_y = origin.y + self.padding - self.vertical.offset;
        let mut laid_out_non_modal = 0;
        for child in self.children.iter_mut() {
            let child_widget = child.as_mut();
            if child_widget.as_any().downcast_ref::<Modal>().is_some() {
                child_widget.layout(origin, max_size);
                continue;
            }

            let preferred = child_widget.preferred_size();
            let child_width = preferred.x.max(viewport_width);
            child_widget.layout(
                Vec2::new(origin.x + self.padding - self.horizontal.offset, cursor_y),
                Vec2::new(child_width, preferred.y),
            );
            let bounds = child_widget.bounds();
            cursor_y = bounds.max.y;
            laid_out_non_modal += 1;
            if laid_out_non_modal < non_modal_count {
                cursor_y += self.spacing;
            }
        }

        let new_bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + max_size.x, origin.y + max_size.y),
        );
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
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
        }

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
            let track_height = (track_max.y - track_min.y).max(0.0);
            let mut thumb_height =
                track_height * (viewport_height / content_height).clamp(0.0, 1.0);
            thumb_height = thumb_height.max(self.style.scrollbar.min_thumb_size);
            let scroll_range = (track_height - thumb_height).max(0.0);
            let fraction = if self.vertical.max_scroll > f32::EPSILON {
                self.vertical.offset / self.vertical.max_scroll
            } else {
                0.0
            };
            let thumb_min_y = track_min.y + scroll_range * fraction;
            let thumb = Rect::from_min_max(
                Vec2::new(track_min.x, thumb_min_y),
                Vec2::new(track_max.x, thumb_min_y + thumb_height),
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
            let track_width = (track_max.x - track_min.x).max(0.0);
            let mut thumb_width = track_width * (viewport_width / max_child_width).clamp(0.0, 1.0);
            thumb_width = thumb_width.max(self.style.scrollbar.min_thumb_size);
            let scroll_range = (track_width - thumb_width).max(0.0);
            let fraction = if self.horizontal.max_scroll > f32::EPSILON {
                self.horizontal.offset / self.horizontal.max_scroll
            } else {
                0.0
            };
            let thumb_min_x = track_min.x + scroll_range * fraction;
            let thumb = Rect::from_min_max(
                Vec2::new(thumb_min_x, track_min.y),
                Vec2::new(thumb_min_x + thumb_width, track_max.y),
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

        let viewport_width = self.viewport.max.x - self.viewport.min.x;
        let viewport_height = self.viewport.max.y - self.viewport.min.y;
        let use_clip = viewport_width > 0.0 && viewport_height > 0.0;
        if use_clip {
            renderer.push_clip(self.viewport);
        }
        for child in &self.children {
            if child.as_ref().as_any().downcast_ref::<Modal>().is_some() {
                continue;
            }
            renderer.render_widget(child.as_ref());
        }
        if use_clip {
            renderer.pop_clip();
        }
        for child in &self.children {
            if child.as_ref().as_any().downcast_ref::<Modal>().is_some() {
                renderer.render_widget(child.as_ref());
            }
        }

        self.render_scrollbar(renderer, &self.vertical_scrollbar);
        self.render_scrollbar(renderer, &self.horizontal_scrollbar);
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.children.iter().any(|child| child.is_dirty())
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

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.viewport_rect())
    }

    fn handle_scroll(&mut self, delta: Vec2) -> bool {
        self.scroll_by(delta)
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
