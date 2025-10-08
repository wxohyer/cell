use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::button::Button;
use super::widget::{
    EventContext, PointerEvent, PointerEventKind, UiEvent, UiEventKind, UiEventPhase, Widget,
    WidgetId, WidgetRef,
};
use crate::frame::Shadow;
use crate::renderer::{Renderer, StrokeStyle};

/// 面板容器：按垂直方向排布子控件，可设置 padding / spacing
pub struct Panel {
    id: WidgetId,
    children: Vec<WidgetRef>,
    style: PanelStyle,
    padding: f32,
    spacing: f32,
    bounds: Rect,
    content_size: Vec2,
    scroll_offset: f32,
    max_scroll: f32,
    viewport: Rect,
    scrollbar_track: Option<Rect>,
    scrollbar_thumb: Option<Rect>,
    thumb_hovered: bool,
    thumb_pressed: bool,
    thumb_drag_anchor: f32,
    dirty: bool,
    in_layout: bool,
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
            scroll_offset: 0.0,
            max_scroll: 0.0,
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            scrollbar_track: None,
            scrollbar_thumb: None,
            thumb_hovered: false,
            thumb_pressed: false,
            thumb_drag_anchor: 0.0,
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

    fn set_scroll_offset(&mut self, offset: f32) {
        if self.max_scroll <= f32::EPSILON {
            if self.scroll_offset != 0.0 {
                self.scroll_offset = 0.0;
                self.dirty = true;
            }
            return;
        }
        let clamped = offset.clamp(0.0, self.max_scroll);
        if (clamped - self.scroll_offset).abs() > f32::EPSILON {
            self.scroll_offset = clamped;
            self.dirty = true;
            if !self.in_layout {
                let size = self.bounds.size();
                if size.x > 0.0 && size.y > 0.0 {
                    self.layout(self.bounds.min, size);
                }
            }
        }
    }

    fn set_scroll_fraction(&mut self, fraction: f32) {
        if self.max_scroll <= f32::EPSILON {
            self.set_scroll_offset(0.0);
        } else {
            self.set_scroll_offset(fraction.clamp(0.0, 1.0) * self.max_scroll);
        }
    }

    fn update_thumb_hover(&mut self, position: Vec2) -> bool {
        let hovered = self
            .scrollbar_thumb
            .map(|thumb| rect_contains(thumb, position))
            .unwrap_or(false);
        if hovered != self.thumb_hovered {
            self.thumb_hovered = hovered;
            true
        } else {
            false
        }
    }

    fn handle_pointer_event(&mut self, ctx: &mut EventContext<'_>, pointer: PointerEvent) {
        let track = match (self.scrollbar_track, self.scrollbar_thumb) {
            (Some(track), Some(thumb)) => (track, thumb),
            _ => {
                self.thumb_pressed = false;
                self.thumb_hovered = false;
                return;
            }
        };
        match pointer.kind {
            PointerEventKind::Down => {
                let (track_rect, thumb_rect) = track;
                if rect_contains(thumb_rect, pointer.position) {
                    self.thumb_pressed = true;
                    self.thumb_hovered = true;
                    self.thumb_drag_anchor = pointer.position.y - thumb_rect.min.y;
                    self.dirty = true;
                    ctx.stop_propagation();
                } else if rect_contains(track_rect, pointer.position) {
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
                    self.set_scroll_fraction(fraction);
                    if let Some(new_thumb) = self.scrollbar_thumb {
                        self.thumb_drag_anchor = pointer.position.y - new_thumb.min.y;
                    } else {
                        self.thumb_drag_anchor = thumb_height * 0.5;
                    }
                    self.thumb_pressed = true;
                    self.thumb_hovered = true;
                    self.dirty = true;
                    ctx.stop_propagation();
                }
            }
            PointerEventKind::Move => {
                if self.thumb_pressed {
                    if let (Some(track_rect), Some(thumb_rect)) =
                        (self.scrollbar_track, self.scrollbar_thumb)
                    {
                        let track_height = (track_rect.max.y - track_rect.min.y).max(0.0);
                        let thumb_height = (thumb_rect.max.y - thumb_rect.min.y).max(0.0);
                        let scroll_range = (track_height - thumb_height).max(0.0);
                        if scroll_range > 0.0 {
                            let mut target =
                                pointer.position.y - self.thumb_drag_anchor - track_rect.min.y;
                            target = target.clamp(0.0, scroll_range);
                            let fraction = target / scroll_range;
                            self.set_scroll_fraction(fraction);
                        }
                        ctx.stop_propagation();
                    }
                } else if self.update_thumb_hover(pointer.position) {
                    self.dirty = true;
                }
            }
            PointerEventKind::Up => {
                if self.thumb_pressed {
                    self.thumb_pressed = false;
                    self.thumb_drag_anchor = 0.0;
                    self.dirty = true;
                    ctx.stop_propagation();
                }
                if self.update_thumb_hover(pointer.position) {
                    self.dirty = true;
                }
            }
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
        for (index, child) in self.children.iter().enumerate() {
            let size = child.preferred_size();
            total_height += size.y;
            if index + 1 < self.children.len() {
                total_height += self.spacing;
            }
            max_width = max_width.max(size.x);
        }

        Vec2::new(max_width + self.padding * 2.0, total_height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if self.in_layout {
            return;
        }
        self.in_layout = true;
        let child_count = self.children.len();
        let mut content_height = 0.0;
        let mut max_child_width: f32 = 0.0;
        for (index, child) in self.children.iter().enumerate() {
            let preferred = child.preferred_size();
            content_height += preferred.y;
            if index + 1 < child_count {
                content_height += self.spacing;
            }
            max_child_width = max_child_width.max(preferred.x);
        }

        let inner_width = (max_size.x - self.padding * 2.0).max(0.0);
        let inner_height = (max_size.y - self.padding * 2.0).max(0.0);
        self.content_size = Vec2::new(max_child_width, content_height);

        let needs_scroll = content_height > inner_height + f32::EPSILON;
        let scrollbar_padding = if needs_scroll {
            self.style.scrollbar.padding + self.style.scrollbar.thickness
        } else {
            0.0
        };
        let viewport_width = (inner_width - scrollbar_padding).max(0.0);

        self.max_scroll = (content_height - inner_height).max(0.0);
        if self.max_scroll <= f32::EPSILON {
            if self.scroll_offset != 0.0 {
                self.scroll_offset = 0.0;
                self.dirty = true;
            }
        } else {
            let clamped = self.scroll_offset.clamp(0.0, self.max_scroll);
            if (clamped - self.scroll_offset).abs() > f32::EPSILON {
                self.scroll_offset = clamped;
                self.dirty = true;
            }
        }

        let mut cursor_y = origin.y + self.padding - self.scroll_offset;
        for (index, child) in self.children.iter_mut().enumerate() {
            let preferred = child.preferred_size();
            let child_width = preferred.x.max(viewport_width);
            child.layout(
                Vec2::new(origin.x + self.padding, cursor_y),
                Vec2::new(child_width, preferred.y),
            );
            let bounds = child.bounds();
            cursor_y = bounds.max.y;
            if index + 1 < child_count {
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
            (origin.x + max_size.x - self.padding - scrollbar_padding).max(viewport_min.x),
            (origin.y + max_size.y - self.padding).max(viewport_min.y),
        );
        let new_viewport = Rect::from_min_max(viewport_min, viewport_max);
        if new_viewport.min != self.viewport.min || new_viewport.max != self.viewport.max {
            self.viewport = new_viewport;
            self.dirty = true;
        }

        if needs_scroll && inner_height > f32::EPSILON {
            let track_min = Vec2::new(
                viewport_max.x + self.style.scrollbar.padding,
                viewport_min.y,
            );
            let track_max = Vec2::new(
                track_min.x + self.style.scrollbar.thickness,
                origin.y + max_size.y - self.padding,
            );
            let track = Rect::from_min_max(track_min, track_max);
            let track_height = (track_max.y - track_min.y).max(0.0);
            let mut thumb_height = track_height * (inner_height / content_height).clamp(0.0, 1.0);
            thumb_height = thumb_height.max(self.style.scrollbar.min_thumb_size);
            let scroll_range = (track_height - thumb_height).max(0.0);
            let fraction = if self.max_scroll > f32::EPSILON {
                self.scroll_offset / self.max_scroll
            } else {
                0.0
            };
            let thumb_min_y = track_min.y + scroll_range * fraction;
            let thumb = Rect::from_min_max(
                Vec2::new(track_min.x, thumb_min_y),
                Vec2::new(track_max.x, thumb_min_y + thumb_height),
            );
            if self
                .scrollbar_track
                .map(|old| old.min != track.min || old.max != track.max)
                .unwrap_or(true)
                || self
                    .scrollbar_thumb
                    .map(|old| old.min != thumb.min || old.max != thumb.max)
                    .unwrap_or(true)
            {
                self.dirty = true;
            }
            self.scrollbar_track = Some(track);
            self.scrollbar_thumb = Some(thumb);
        } else {
            if self.scrollbar_track.is_some() || self.scrollbar_thumb.is_some() {
                self.dirty = true;
            }
            self.scrollbar_track = None;
            self.scrollbar_thumb = None;
            self.thumb_hovered = false;
            self.thumb_pressed = false;
            self.thumb_drag_anchor = 0.0;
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
            child.render(renderer);
        }
        if use_clip {
            renderer.pop_clip();
        }

        if let Some(track) = self.scrollbar_track {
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
            if let Some(thumb) = self.scrollbar_thumb {
                let color = if self.thumb_pressed {
                    self.style.scrollbar.thumb_pressed_color
                } else if self.thumb_hovered {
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
    use super::super::button::Button;
    use super::super::text::{Text, TextStyle};
    use super::*;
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
