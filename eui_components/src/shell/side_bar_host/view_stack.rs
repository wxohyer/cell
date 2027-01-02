use eui::{
    CursorIcon, EventContext, PointerButton, PointerEventKind, Renderer, StrokeStyle,
    UiActionKind, UiActionValue, UiEvent, UiEventKind, UiEventPhase, Widget, WidgetId,
    WidgetInvalidation,
};
use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::types::{
    SideBarView, SideBarViewAxis, SideBarViewPlacement, rect_contains, zero_rect,
};

pub(super) struct SideBarViewStack {
    pub(super) id: WidgetId,
    pub(super) views: Vec<SideBarView>,
    pub(super) layouts: Vec<SideBarViewLayout>,
    pub(super) bounds: Rect,
    pub(super) axis: SideBarViewAxis,
    pub(super) header_height: f32,
    pub(super) min_body_extent: f32,
    pub(super) collapsed_width: f32,
    pub(super) splitter_hit_extend: f32,
    pub(super) background: Color32,
    pub(super) header_background: Color32,
    pub(super) header_hover_background: Color32,
    pub(super) border: Color32,
    pub(super) accent: Color32,
    pub(super) title: Color32,
    pub(super) hovered_header: Option<usize>,
    pub(super) pressed_header: Option<usize>,
    pub(super) hovered_splitter: Option<usize>,
    dragging_splitter: Option<SideBarViewSplitterDrag>,
    pub(super) dirty: bool,
    pub(super) layout_dirty: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SideBarViewLayout {
    pub(super) header: Rect,
    pub(super) content: Rect,
    pub(super) splitter_visual: Rect,
    pub(super) splitter_hit: Rect,
}

impl Default for SideBarViewLayout {
    fn default() -> Self {
        Self {
            header: zero_rect(),
            content: zero_rect(),
            splitter_visual: zero_rect(),
            splitter_hit: zero_rect(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct SideBarViewSplitterDrag {
    index: usize,
    pointer_start: f32,
    leading_start: f32,
    trailing_start: f32,
    leading_weight: f32,
    trailing_weight: f32,
}

impl SideBarViewStack {
    pub(super) fn new(views: Vec<SideBarView>, axis: SideBarViewAxis) -> Self {
        let theme = eui::Theme::default();
        Self {
            id: Uuid::new_v4(),
            views,
            layouts: Vec::new(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            axis,
            header_height: 27.0,
            min_body_extent: 40.0,
            collapsed_width: 96.0,
            splitter_hit_extend: 4.0,
            background: theme.palette.surface,
            header_background: theme.palette.surface,
            header_hover_background: theme.palette.elevated,
            border: theme.palette.border,
            accent: theme.palette.accent,
            title: theme.palette.text,
            hovered_header: None,
            pressed_header: None,
            hovered_splitter: None,
            dragging_splitter: None,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub(super) fn set_axis(&mut self, axis: SideBarViewAxis) {
        if self.axis != axis {
            self.axis = axis;
            self.layouts.clear();
            self.cancel_interaction();
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub(super) fn take_views(&mut self) -> Vec<SideBarView> {
        self.layouts.clear();
        self.cancel_interaction();
        self.layout_dirty = true;
        self.dirty = true;
        std::mem::take(&mut self.views)
    }

    pub(super) fn insert_views(&mut self, mut views: Vec<SideBarView>, placement: SideBarViewPlacement) {
        let target_average = self
            .views
            .iter()
            .filter(|view| view.expanded)
            .map(|view| view.weight)
            .sum::<f32>()
            / self
                .views
                .iter()
                .filter(|view| view.expanded)
                .count()
                .max(1) as f32;
        let incoming_average = views
            .iter()
            .filter(|view| view.expanded)
            .map(|view| view.weight)
            .sum::<f32>()
            / views.iter().filter(|view| view.expanded).count().max(1) as f32;
        let scale = target_average.max(0.01) / incoming_average.max(0.01);
        for view in &mut views {
            view.weight = (view.weight * scale).max(0.01);
        }
        match placement {
            SideBarViewPlacement::Top | SideBarViewPlacement::Left => {
                views.append(&mut self.views);
                self.views = views;
            }
            SideBarViewPlacement::Bottom | SideBarViewPlacement::Right => {
                self.views.append(&mut views)
            }
        }
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub(super) fn view_header_at(&self, position: Vec2) -> Option<(usize, &SideBarView)> {
        (self.views.len() > 1).then_some(())?;
        // The extended resize hot zone can overlap a neighboring title row.
        // Hover, collapse clicks and Workbench title drags must agree on its owner.
        if self.dragging_splitter.is_some() || self.splitter_at(position).is_some() {
            return None;
        }
        self.layouts
            .iter()
            .enumerate()
            .find(|(_, layout)| rect_contains(layout.header, position))
            .and_then(|(index, _)| self.views.get(index).map(|view| (index, view)))
    }

    pub(super) fn view_header_bounds(&self, key: &str) -> Option<Rect> {
        let index = self.views.iter().position(|view| view.key == key)?;
        self.layouts.get(index).map(|layout| layout.header)
    }

    pub(super) fn take_view(&mut self, key: &str) -> Option<SideBarView> {
        let index = self.views.iter().position(|view| view.key == key)?;
        let view = self.views.remove(index);
        self.layouts.clear();
        self.cancel_interaction();
        self.layout_dirty = true;
        self.dirty = true;
        Some(view)
    }

    pub(super) fn insert_view(&mut self, index: usize, mut view: SideBarView) -> bool {
        if self.views.iter().any(|current| current.key == view.key) {
            return false;
        }
        let target_average = self
            .views
            .iter()
            .filter(|view| view.expanded)
            .map(|view| view.weight)
            .sum::<f32>()
            / self
                .views
                .iter()
                .filter(|view| view.expanded)
                .count()
                .max(1) as f32;
        view.weight = target_average.max(0.01);
        self.views.insert(index.min(self.views.len()), view);
        self.layouts.clear();
        self.cancel_interaction();
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub(super) fn set_view_expanded(&mut self, key: &str, expanded: bool) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| view.key == key) else {
            return false;
        };
        if view.expanded == expanded {
            return false;
        }
        view.expanded = expanded;
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub(super) fn view_expanded(&self, key: &str) -> Option<bool> {
        self.views
            .iter()
            .find(|view| view.key == key)
            .map(|view| view.expanded)
    }

    pub(super) fn cancel_interaction(&mut self) {
        let had_hovered_header = self.hovered_header.take().is_some();
        let had_pressed_header = self.pressed_header.take().is_some();
        let had_hovered_splitter = self.hovered_splitter.take().is_some();
        let had_drag = self.dragging_splitter.take().is_some();
        self.dirty |= had_hovered_header || had_pressed_header || had_hovered_splitter || had_drag;
    }

    pub(super) fn splitter_at(&self, position: Vec2) -> Option<usize> {
        self.layouts.iter().enumerate().find_map(|(index, layout)| {
            (index + 1 < self.views.len()
                && self.views[index].expanded
                && self.views[index + 1].expanded
                && rect_contains(layout.splitter_hit, position))
            .then_some(index)
        })
    }

    pub(super) fn splitter_cursor(&self) -> CursorIcon {
        match self.axis {
            SideBarViewAxis::Vertical => CursorIcon::NsResize,
            SideBarViewAxis::Horizontal => CursorIcon::EwResize,
        }
    }

    pub(super) fn pointer_position(&self, position: Vec2) -> f32 {
        match self.axis {
            SideBarViewAxis::Vertical => position.y,
            SideBarViewAxis::Horizontal => position.x,
        }
    }

    pub(super) fn content_extent(&self, layout: SideBarViewLayout) -> f32 {
        match self.axis {
            SideBarViewAxis::Vertical => layout.content.height(),
            SideBarViewAxis::Horizontal => layout.content.width(),
        }
    }
}

impl Widget for SideBarViewStack {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        if self.axis == SideBarViewAxis::Horizontal && self.views.len() > 1 {
            let mut preferred = Vec2::ZERO;
            for view in &self.views {
                let size = view.content.preferred_size();
                preferred.x += if view.expanded {
                    size.x
                } else {
                    self.collapsed_width
                };
                if view.expanded {
                    preferred.y = preferred.y.max(size.y);
                }
            }
            preferred.y += self.header_height;
            return preferred;
        }
        let mut preferred = Vec2::ZERO;
        for view in &self.views {
            let size = view.content.preferred_size();
            preferred.x = preferred.x.max(size.x);
            if view.expanded {
                preferred.y += size.y;
            }
        }
        if self.views.len() > 1 {
            preferred.y += self.header_height * self.views.len() as f32;
        }
        preferred
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
        if self.views.is_empty() {
            self.layouts.clear();
            self.layout_dirty = false;
            return;
        }
        if self.views.len() == 1 {
            self.layouts.resize(1, SideBarViewLayout::default());
            self.layouts[0] = SideBarViewLayout {
                header: zero_rect(),
                content: next,
                splitter_visual: zero_rect(),
                splitter_hit: zero_rect(),
            };
            self.views[0].content.layout(origin, max_size);
            self.layout_dirty = false;
            return;
        }
        if self.axis == SideBarViewAxis::Horizontal {
            self.layouts
                .resize(self.views.len(), SideBarViewLayout::default());
            let expanded_weight = self
                .views
                .iter()
                .filter(|view| view.expanded)
                .map(|view| view.weight.max(0.01))
                .sum::<f32>()
                .max(0.01);
            let expanded = self
                .views
                .iter()
                .map(|view| view.expanded)
                .collect::<Vec<_>>();
            let collapsed_count = expanded.iter().filter(|expanded| !**expanded).count();
            let collapsed_width = self
                .collapsed_width
                .min(max_size.x / self.views.len().max(1) as f32);
            let available_body = (max_size.x - collapsed_width * collapsed_count as f32).max(0.0);
            let last_expanded = self.views.iter().rposition(|view| view.expanded);
            let view_count = self.views.len();
            let mut x = origin.x;
            let mut allocated_body = 0.0;
            for (index, view) in self.views.iter_mut().enumerate() {
                let width = if !view.expanded {
                    collapsed_width
                } else if Some(index) == last_expanded {
                    (available_body - allocated_body).max(0.0)
                } else {
                    let width = available_body * view.weight.max(0.01) / expanded_weight;
                    allocated_body += width;
                    width
                };
                let header = Rect::from_min_max(
                    Vec2::new(x, origin.y),
                    Vec2::new(x + width, origin.y + self.header_height),
                );
                let content = if view.expanded {
                    Rect::from_min_max(
                        Vec2::new(x, header.max.y),
                        Vec2::new(x + width, origin.y + max_size.y),
                    )
                } else {
                    Rect::from_min_max(header.max, header.max)
                };
                if view.expanded {
                    view.content.layout(content.min, content.size());
                }
                x += width;
                let splitter_visual =
                    if index + 1 < view_count && view.expanded && expanded[index + 1] {
                        Rect::from_min_max(
                            Vec2::new(x - 0.5, origin.y),
                            Vec2::new(x + 0.5, origin.y + max_size.y),
                        )
                    } else {
                        zero_rect()
                    };
                let splitter_hit = if splitter_visual.height() > 0.0 {
                    Rect::from_min_max(
                        Vec2::new(
                            splitter_visual.min.x - self.splitter_hit_extend,
                            splitter_visual.min.y,
                        ),
                        Vec2::new(
                            splitter_visual.max.x + self.splitter_hit_extend,
                            splitter_visual.max.y,
                        ),
                    )
                } else {
                    zero_rect()
                };
                self.layouts[index] = SideBarViewLayout {
                    header,
                    content,
                    splitter_visual,
                    splitter_hit,
                };
            }
            self.layout_dirty = false;
            return;
        }
        self.layouts
            .resize(self.views.len(), SideBarViewLayout::default());
        let headers = self.header_height * self.views.len() as f32;
        let available_body = (max_size.y - headers).max(0.0);
        let expanded_weight = self
            .views
            .iter()
            .filter(|view| view.expanded)
            .map(|view| view.weight.max(0.01))
            .sum::<f32>()
            .max(0.01);
        let last_expanded = self.views.iter().rposition(|view| view.expanded);
        let expanded = self
            .views
            .iter()
            .map(|view| view.expanded)
            .collect::<Vec<_>>();
        let view_count = self.views.len();
        let mut y = origin.y;
        let mut allocated_body = 0.0;
        for (index, view) in self.views.iter_mut().enumerate() {
            let header = Rect::from_min_max(
                Vec2::new(origin.x, y),
                Vec2::new(origin.x + max_size.x, y + self.header_height),
            );
            y += self.header_height;
            let body_height = if !view.expanded {
                0.0
            } else if Some(index) == last_expanded {
                (available_body - allocated_body).max(0.0)
            } else {
                let height = available_body * view.weight.max(0.01) / expanded_weight;
                allocated_body += height;
                height
            };
            let content = Rect::from_min_max(
                Vec2::new(origin.x, y),
                Vec2::new(origin.x + max_size.x, y + body_height),
            );
            if view.expanded {
                view.content.layout(content.min, content.size());
            }
            y += body_height;
            let splitter_visual = if index + 1 < view_count && view.expanded && expanded[index + 1]
            {
                Rect::from_min_max(
                    Vec2::new(origin.x, y - 0.5),
                    Vec2::new(origin.x + max_size.x, y + 0.5),
                )
            } else {
                zero_rect()
            };
            let splitter_hit = if splitter_visual.width() > 0.0 {
                Rect::from_min_max(
                    Vec2::new(
                        splitter_visual.min.x,
                        splitter_visual.min.y - self.splitter_hit_extend,
                    ),
                    Vec2::new(
                        splitter_visual.max.x,
                        splitter_visual.max.y + self.splitter_hit_extend,
                    ),
                )
            } else {
                zero_rect()
            };
            self.layouts[index] = SideBarViewLayout {
                header,
                content,
                splitter_visual,
                splitter_hit,
            };
        }
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.background), None);
        if self.views.len() == 1 {
            renderer.render_widget(self.views[0].content.as_ref());
            return;
        }
        for (index, (view, layout)) in self.views.iter().zip(&self.layouts).enumerate() {
            let header_fill =
                if self.hovered_header == Some(index) || self.pressed_header == Some(index) {
                    self.header_hover_background
                } else {
                    self.header_background
                };
            renderer.draw_rect(layout.header, Some(header_fill), None);
            // In vertical stacks, an expanded view above a collapsed view has no
            // resize splitter between them; draw a 1px top divider so the collapsed
            // header separates cleanly from the expanded body above.
            if self.axis == SideBarViewAxis::Vertical
                && index > 0
                && self.views[index - 1].expanded
                && self.layouts[index - 1].splitter_visual.width() <= 0.0
            {
                renderer.draw_rect(
                    Rect::from_min_max(
                        layout.header.min,
                        Vec2::new(
                            layout.header.max.x,
                            (layout.header.min.y + 1.0).min(layout.header.max.y),
                        ),
                    ),
                    Some(self.border),
                    None,
                );
            }
            let half_span = eui::CollapseStyle::DISCLOSURE_SIZE * 0.5;
            let center = Vec2::new(
                layout.header.min.x + 9.0 + half_span,
                (layout.header.min.y + layout.header.max.y) * 0.5,
            );
            // Center the ink centroid in both states, matching Collapse's glyph.
            let chevron = if view.expanded {
                [
                    center + Vec2::new(-half_span, -half_span / 3.0),
                    center + Vec2::new(0.0, half_span * 2.0 / 3.0),
                    center + Vec2::new(half_span, -half_span / 3.0),
                ]
            } else {
                [
                    center + Vec2::new(-half_span / 3.0, -half_span),
                    center + Vec2::new(half_span * 2.0 / 3.0, 0.0),
                    center + Vec2::new(-half_span / 3.0, half_span),
                ]
            };
            renderer.draw_polyline_aa(
                &chevron,
                StrokeStyle::new(self.title, eui::CollapseStyle::DISCLOSURE_STROKE_WIDTH),
            );
            renderer.draw_text(
                layout.header.min + Vec2::new(24.0, 8.0),
                &view.title,
                self.title,
                10.5,
                Some((layout.header.width() - 54.0).max(0.0)),
            );
            // Skip the header's bottom 1px border when a collapsed vertical view
            // sits flush against the stack's bottom edge so it does not double-draw
            // or collide with the outer rounded panel border.
            let flush_collapsed_bottom = self.axis == SideBarViewAxis::Vertical
                && !view.expanded
                && layout.header.max.y >= self.bounds.max.y - 0.5;
            if !flush_collapsed_bottom {
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(layout.header.min.x, layout.header.max.y - 1.0),
                        layout.header.max,
                    ),
                    Some(self.border),
                    None,
                );
            }
            if self.hovered_header == Some(index) {
                let center = Vec2::new(
                    layout.header.max.x - 12.0,
                    (layout.header.min.y + layout.header.max.y) * 0.5,
                );
                for offset in [-4.0, 0.0, 4.0] {
                    renderer.draw_circle(
                        center + Vec2::new(offset, 0.0),
                        1.0,
                        Some(self.title),
                        None,
                    );
                }
            }
            if view.expanded && layout.content.width() > 0.0 && layout.content.height() > 0.0 {
                renderer.render_widget(view.content.as_ref());
            }
            if layout.splitter_visual.width() > 0.0 {
                let active = self
                    .dragging_splitter
                    .is_some_and(|drag| drag.index == index);
                renderer.draw_rect(
                    layout.splitter_visual,
                    Some(if active || self.hovered_splitter == Some(index) {
                        self.accent
                    } else {
                        self.border
                    }),
                    None,
                );
            }
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        if pointer.button != PointerButton::Primary || self.views.len() <= 1 {
            return;
        }
        let (header, splitter) = match pointer.kind {
            PointerEventKind::Leave | PointerEventKind::Cancel => (None, None),
            _ => (
                self.view_header_at(pointer.position)
                    .map(|(index, _)| index),
                self.splitter_at(pointer.position),
            ),
        };
        if ctx.phase() == UiEventPhase::Bubble
            && self.dragging_splitter.is_none()
            && self.pressed_header.is_none()
        {
            if self.hovered_header != header || self.hovered_splitter != splitter {
                self.hovered_header = header;
                self.hovered_splitter = splitter;
                self.dirty = true;
                ctx.request_paint();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        self.hovered_header = header;
        self.hovered_splitter = splitter;
        if let Some(drag) = self.dragging_splitter
            && matches!(pointer.kind, PointerEventKind::Move | PointerEventKind::Up)
        {
            let total = drag.leading_start + drag.trailing_start;
            let delta = self.pointer_position(pointer.position) - drag.pointer_start;
            let weight_sum = drag.leading_weight + drag.trailing_weight;
            let (leading_weight, trailing_weight) = if delta == 0.0 || total == 0.0 {
                (drag.leading_weight, drag.trailing_weight)
            } else {
                let min = self.min_body_extent.min(total * 0.45);
                let leading = (drag.leading_start + delta).clamp(min, total - min);
                let weight = (weight_sum * leading / total).clamp(0.01, weight_sum - 0.01);
                (weight, weight_sum - weight)
            };
            let leading = total * leading_weight / weight_sum;
            let layout = self.layouts[drag.index];
            let displacement = leading - self.content_extent(layout);
            let offset = match self.axis {
                SideBarViewAxis::Vertical => Vec2::new(0.0, displacement),
                SideBarViewAxis::Horizontal => Vec2::new(displacement, 0.0),
            };
            if rect_contains(layout.splitter_hit, pointer.position - offset) {
                self.hovered_splitter = Some(drag.index);
            } else if self.hovered_splitter == Some(drag.index) {
                self.hovered_splitter = None;
            }
            if self.views[drag.index].weight != leading_weight
                || self.views[drag.index + 1].weight != trailing_weight
            {
                self.views[drag.index].weight = leading_weight;
                self.views[drag.index + 1].weight = trailing_weight;
                self.layout_dirty = true;
                self.dirty = true;
                ctx.request_layout();
                ctx.emit_action_value(
                    UiActionKind::Resized,
                    UiActionValue::Number((leading / total.max(1.0)) as f64),
                );
            }
        }
        match pointer.kind {
            PointerEventKind::Down => {
                if let Some(index) = splitter {
                    let cursor = self.splitter_cursor();
                    self.dragging_splitter = Some(SideBarViewSplitterDrag {
                        index,
                        pointer_start: self.pointer_position(pointer.position),
                        leading_start: self.content_extent(self.layouts[index]),
                        trailing_start: self.content_extent(self.layouts[index + 1]),
                        leading_weight: self.views[index].weight,
                        trailing_weight: self.views[index + 1].weight,
                    });
                    ctx.capture_pointer();
                    ctx.set_cursor_icon(cursor);
                } else if let Some(index) = header {
                    self.pressed_header = Some(index);
                    ctx.capture_pointer();
                    ctx.request_paint();
                }
            }
            PointerEventKind::Move => {
                if self.dragging_splitter.is_some() || splitter.is_some() {
                    ctx.set_cursor_icon(self.splitter_cursor());
                    ctx.request_paint();
                }
            }
            PointerEventKind::Up => {
                if self.dragging_splitter.take().is_some() {
                    if self.hovered_splitter.is_some() {
                        ctx.set_cursor_icon(self.splitter_cursor());
                    }
                    ctx.release_pointer();
                    ctx.request_paint();
                } else if let Some(pressed) = self.pressed_header.take() {
                    if header == Some(pressed) {
                        let expanded = !self.views[pressed].expanded;
                        self.views[pressed].expanded = expanded;
                        self.layout_dirty = true;
                        self.dirty = true;
                        ctx.request_layout();
                        ctx.emit_action_value(
                            UiActionKind::ViewChanged,
                            UiActionValue::Text(format!("{}:{expanded}", self.views[pressed].key)),
                        );
                    } else {
                        ctx.request_paint();
                    }
                    ctx.release_pointer();
                }
            }
            PointerEventKind::Cancel => {
                self.pressed_header = None;
                self.dragging_splitter = None;
                ctx.release_pointer();
                ctx.request_paint();
            }
            PointerEventKind::Enter | PointerEventKind::Leave => {
                if splitter.is_some() {
                    ctx.set_cursor_icon(self.splitter_cursor());
                }
                ctx.request_paint();
            }
        }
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
        for view in &mut self.views {
            view.content.mark_clean();
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for view in &self.views {
            if self.views.len() == 1 || view.expanded {
                visitor(view.content.as_ref());
            }
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        let single = self.views.len() == 1;
        for view in &mut self.views {
            if single || view.expanded {
                visitor(view.content.as_mut());
            }
        }
    }

    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.background = theme.palette.surface;
        self.header_background = theme.palette.surface;
        self.header_hover_background = theme.palette.elevated;
        self.border = theme.palette.border;
        self.accent = theme.palette.accent;
        self.title = theme.palette.text;
        self.dirty = true;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for SideBarViewStack {

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(self.views.len())
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        self.views.get(index).map(|view| view.content.as_ref())
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if let Some(view) = self.views.get_mut(index) {
            Some(view.content.as_mut())
        } else {
            None
        }
    }
}

impl eui::WidgetSurface for SideBarViewStack {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.views.len() > 1
            && (self.pressed_header.is_some()
                || self.dragging_splitter.is_some()
                || self.view_header_at(position).is_some()
                || self.splitter_at(position).is_some())
    }

    // Collapsing a View suspends its frame/overlay/input participation, but its
    // original Widget owners remain addressable for receipts and cancellation.
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for view in &self.views {
            visitor(view.content.as_ref());
        }
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for view in &mut self.views {
            visitor(view.content.as_mut());
        }
    }
}

