use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::widgets::{
    button::Button,
    modal::Modal,
    widget::{
        EventContext, PointerEvent, PointerEventKind, UiEvent, UiEventKind, UiEventPhase, Widget,
        WidgetId, WidgetRef,
    },
};
use crate::{frame::Shadow, renderer::{Renderer, StrokeStyle}};

/// 面板容器：按垂直方向排布子控件，可设置 padding / spacing
pub struct Panel {
    id: WidgetId,
    children: Vec<WidgetRef>,
    style: PanelStyle,
    padding: f32,
    spacing: f32,
    bounds: Rect,
    content_size: Vec2,
    scroll_offset_x: f32,
    scroll_offset_y: f32,
    max_scroll_x: f32,
    max_scroll_y: f32,
    viewport: Rect,
    vertical_scrollbar: ScrollbarState,
    horizontal_scrollbar: ScrollbarState,
    dirty: bool,
    in_layout: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScrollAxis {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug)]
struct ScrollbarState {
    track: Option<Rect>,
    thumb: Option<Rect>,
    thumb_hovered: bool,
    thumb_pressed: bool,
    thumb_drag_anchor: f32,
}

impl ScrollbarState {
    fn new() -> Self {
        Self {
            track: None,
            thumb: None,
            thumb_hovered: false,
            thumb_pressed: false,
            thumb_drag_anchor: 0.0,
        }
    }
}

impl Panel {
    pub fn new(style: PanelStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            style,
            padding: 12.0,
            spacing: 8.0,
            bounds: Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)),
            content_size: Vec2::ZERO,
            scroll_offset_x: 0.0,
            scroll_offset_y: 0.0,
            max_scroll_x: 0.0,
            max_scroll_y: 0.0,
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

    pub fn viewport_rect(&self) -> Rect {
        self.viewport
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

    fn set_scroll_offset(&mut self, axis: ScrollAxis, offset: f32) {
        let (max_scroll, scroll_offset) = match axis {
            ScrollAxis::Vertical => (&mut self.max_scroll_y, &mut self.scroll_offset_y),
            ScrollAxis::Horizontal => (&mut self.max_scroll_x, &mut self.scroll_offset_x),
        };

        if *max_scroll <= f32::EPSILON {
            if *scroll_offset != 0.0 {
                *scroll_offset = 0.0;
                self.dirty = true;
            }
            return;
        }

        let clamped = offset.clamp(0.0, *max_scroll);
        if (clamped - *scroll_offset).abs() > f32::EPSILON {
            *scroll_offset = clamped;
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
        let max_scroll = match axis {
            ScrollAxis::Vertical => self.max_scroll_y,
            ScrollAxis::Horizontal => self.max_scroll_x,
        };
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

        self.max_scroll_y = (content_height - viewport_height).max(0.0);
        if self.max_scroll_y <= f32::EPSILON {
            if self.scroll_offset_y != 0.0 {
                self.scroll_offset_y = 0.0;
                self.dirty = true;
            }
        } else {
            let clamped = self.scroll_offset_y.clamp(0.0, self.max_scroll_y);
            if (clamped - self.scroll_offset_y).abs() > f32::EPSILON {
                self.scroll_offset_y = clamped;
                self.dirty = true;
            }
        }

        self.max_scroll_x = (max_child_width - viewport_width).max(0.0);
        if self.max_scroll_x <= f32::EPSILON {
            if self.scroll_offset_x != 0.0 {
                self.scroll_offset_x = 0.0;
                self.dirty = true;
            }
        } else {
            let clamped = self.scroll_offset_x.clamp(0.0, self.max_scroll_x);
            if (clamped - self.scroll_offset_x).abs() > f32::EPSILON {
                self.scroll_offset_x = clamped;
                self.dirty = true;
            }
        }

        let mut cursor_y = origin.y + self.padding - self.scroll_offset_y;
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
                Vec2::new(origin.x + self.padding - self.scroll_offset_x, cursor_y),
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
            let fraction = if self.max_scroll_y > f32::EPSILON {
                self.scroll_offset_y / self.max_scroll_y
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
            self.vertical_scrollbar = ScrollbarState::new();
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
            let fraction = if self.max_scroll_x > f32::EPSILON {
                self.scroll_offset_x / self.max_scroll_x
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
            self.horizontal_scrollbar = ScrollbarState::new();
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
            child.render(renderer);
        }
        if use_clip {
            renderer.pop_clip();
        }
        for child in &self.children {
            if child.as_ref().as_any().downcast_ref::<Modal>().is_some() {
                child.render(renderer);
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

    fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
            child.mark_clean();
        }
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
        let UiEventKind::Pointer(pointer) = event.kind;
        self.handle_pointer_event(ctx, pointer);
    }
}

/// 面板外观相关参数
#[derive(Clone, Copy, Debug)]
pub struct PanelStyle {
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
    pub scrollbar: ScrollbarStyle,
}

impl Default for PanelStyle {
    fn default() -> Self {
        Self {
            background: Some(Color32::from_rgb(32, 32, 36)),
            border_color: Some(Color32::from_rgb(64, 64, 72)),
            border_width: 1.0,
            corner_radii: CornerRadii::same(12.0),
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 6.0),
                spread: 0.0,
                blur: 16.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 100),
            }),
            scrollbar: ScrollbarStyle::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ScrollbarStyle {
    pub thickness: f32,
    pub padding: f32,
    pub min_thumb_size: f32,
    pub track_color: Color32,
    pub thumb_color: Color32,
    pub thumb_hover_color: Color32,
    pub thumb_pressed_color: Color32,
    pub track_corner_radii: CornerRadii,
    pub thumb_corner_radii: CornerRadii,
    pub border_color: Option<Color32>,
    pub border_width: f32,
}

impl Default for ScrollbarStyle {
    fn default() -> Self {
        Self {
            thickness: 12.0,
            padding: 6.0,
            min_thumb_size: 28.0,
            track_color: Color32::from_rgba_unmultiplied(255, 255, 255, 18),
            thumb_color: Color32::from_rgba_unmultiplied(200, 200, 210, 180),
            thumb_hover_color: Color32::from_rgba_unmultiplied(220, 220, 230, 210),
            thumb_pressed_color: Color32::from_rgba_unmultiplied(180, 180, 190, 220),
            track_corner_radii: CornerRadii::same(6.0),
            thumb_corner_radii: CornerRadii::same(6.0),
            border_color: None,
            border_width: 0.0,
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{
        button::Button,
        text::{Text, TextStyle},
    };
    use math::Vec2;

    #[test]
    fn panel_preferred_size_empty_and_with_children() {
        let mut panel = Panel::new(PanelStyle::default());
        let empty_pref = panel.preferred_size();
        // when empty, preferred should be padding * 2
        assert!(empty_pref.x > 0.0 && empty_pref.y > 0.0);

        // add a text and a button and verify preferred grows
        panel.push(Text::new("Hi", TextStyle::default()));
        panel.push(Button::new("Launch"));
        let pref = panel.preferred_size();
        assert!(pref.y > empty_pref.y);
        assert!(pref.x >= empty_pref.x);
    }

    #[test]
    fn panel_layout_positions_children() {
        let mut panel = Panel::new(PanelStyle::default());
        let id_text = panel.push(Text::new("One", TextStyle::default()));
        let id_btn = panel.push(Button::new("Two"));

        panel.layout(Vec2::new(0.0, 0.0), Vec2::new(300.0, 200.0));

        // children should have bounds within panel bounds and stacked vertically
        let text_bounds = panel.child_mut(id_text).unwrap().bounds();
        let btn_bounds = panel.child_mut(id_btn).unwrap().bounds();
        assert!(text_bounds.min.y < btn_bounds.min.y);
    }
}
