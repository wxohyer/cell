use eui::WidgetSurface;
use eui::{
    CursorIcon, EventContext, IconRequestCollector, PointerButton, PointerEventKind, Renderer,
    StrokeStyle, TabBarVisibility, TabPage, TabStyle, TabView, UiActionKind, UiActionValue,
    UiEvent, UiEventKind, UiEventPhase, Widget, WidgetId, WidgetInvalidation, WidgetRef,
    WidgetVisibility,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::ActivityIcon;

#[cfg(test)]
#[path = "side_bar_refresh_tests.rs"]
mod refresh_tests;

#[derive(Clone, Debug)]
pub struct SideBarPageInfo {
    pub key: String,
    pub title: String,
    pub icon: Option<ActivityIcon>,
    pub movable: bool,
}

/// A Side Bar page with its retained widget content.
pub struct SideBarPage {
    pub key: String,
    pub title: String,
    pub icon: Option<ActivityIcon>,
    pub movable: bool,
    views: Vec<SideBarView>,
}

/// One collapsible View inside a Side Bar View Container.
pub struct SideBarView {
    pub key: String,
    pub title: String,
    pub icon: Option<ActivityIcon>,
    content: WidgetRef,
    expanded: bool,
    weight: f32,
}

impl SideBarView {
    pub fn new(key: impl Into<String>, title: impl Into<String>, content: WidgetRef) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            icon: None,
            content,
            expanded: true,
            weight: 1.0,
        }
    }

    pub fn content(&self) -> &dyn Widget {
        self.content.as_ref()
    }

    pub fn content_mut(&mut self) -> &mut dyn Widget {
        self.content.as_mut()
    }

    pub fn with_icon(mut self, icon: ActivityIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    pub fn with_weight(mut self, weight: f32) -> Self {
        self.weight = weight.max(0.01);
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SideBarViewPlacement {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SideBarViewAxis {
    #[default]
    Vertical,
    Horizontal,
}

impl SideBarPage {
    pub fn new(key: impl Into<String>, title: impl Into<String>, content: WidgetRef) -> Self {
        let key = key.into();
        let title = title.into();
        Self {
            key: key.clone(),
            title: title.clone(),
            icon: None,
            movable: true,
            views: vec![SideBarView::new(key, title, content)],
        }
    }

    pub fn with_icon(mut self, icon: ActivityIcon) -> Self {
        self.icon = Some(icon.clone());
        if let Some(view) = self.views.first_mut() {
            view.icon = Some(icon);
        }
        self
    }

    pub fn with_view(mut self, view: SideBarView) -> Self {
        if !self.views.iter().any(|current| current.key == view.key) {
            self.views.push(view);
        }
        self
    }

    pub fn with_movable(mut self, movable: bool) -> Self {
        self.movable = movable;
        self
    }

    pub fn from_view(view: SideBarView) -> Self {
        Self {
            key: view.key.clone(),
            title: view.title.clone(),
            icon: view.icon.clone(),
            movable: true,
            views: vec![view],
        }
    }
}

struct SideBarViewStack {
    id: WidgetId,
    views: Vec<SideBarView>,
    layouts: Vec<SideBarViewLayout>,
    bounds: Rect,
    axis: SideBarViewAxis,
    header_height: f32,
    min_body_extent: f32,
    collapsed_width: f32,
    splitter_hit_extend: f32,
    background: Color32,
    header_background: Color32,
    header_hover_background: Color32,
    border: Color32,
    accent: Color32,
    title: Color32,
    hovered_header: Option<usize>,
    pressed_header: Option<usize>,
    hovered_splitter: Option<usize>,
    dragging_splitter: Option<SideBarViewSplitterDrag>,
    dirty: bool,
    layout_dirty: bool,
}

#[derive(Clone, Copy, Debug)]
struct SideBarViewLayout {
    header: Rect,
    content: Rect,
    splitter_visual: Rect,
    splitter_hit: Rect,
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
    fn new(views: Vec<SideBarView>, axis: SideBarViewAxis) -> Self {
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

    fn set_axis(&mut self, axis: SideBarViewAxis) {
        if self.axis != axis {
            self.axis = axis;
            self.layouts.clear();
            self.cancel_interaction();
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    fn take_views(&mut self) -> Vec<SideBarView> {
        self.layouts.clear();
        self.cancel_interaction();
        self.layout_dirty = true;
        self.dirty = true;
        std::mem::take(&mut self.views)
    }

    fn insert_views(&mut self, mut views: Vec<SideBarView>, placement: SideBarViewPlacement) {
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

    fn view_header_at(&self, position: Vec2) -> Option<(usize, &SideBarView)> {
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

    fn view_header_bounds(&self, key: &str) -> Option<Rect> {
        let index = self.views.iter().position(|view| view.key == key)?;
        self.layouts.get(index).map(|layout| layout.header)
    }

    fn take_view(&mut self, key: &str) -> Option<SideBarView> {
        let index = self.views.iter().position(|view| view.key == key)?;
        let view = self.views.remove(index);
        self.layouts.clear();
        self.cancel_interaction();
        self.layout_dirty = true;
        self.dirty = true;
        Some(view)
    }

    fn insert_view(&mut self, index: usize, mut view: SideBarView) -> bool {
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

    fn set_view_expanded(&mut self, key: &str, expanded: bool) -> bool {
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

    fn view_expanded(&self, key: &str) -> Option<bool> {
        self.views
            .iter()
            .find(|view| view.key == key)
            .map(|view| view.expanded)
    }

    fn cancel_interaction(&mut self) {
        let had_hovered_header = self.hovered_header.take().is_some();
        let had_pressed_header = self.pressed_header.take().is_some();
        let had_hovered_splitter = self.hovered_splitter.take().is_some();
        let had_drag = self.dragging_splitter.take().is_some();
        self.dirty |= had_hovered_header || had_pressed_header || had_hovered_splitter || had_drag;
    }

    fn splitter_at(&self, position: Vec2) -> Option<usize> {
        self.layouts.iter().enumerate().find_map(|(index, layout)| {
            (index + 1 < self.views.len()
                && self.views[index].expanded
                && self.views[index + 1].expanded
                && rect_contains(layout.splitter_hit, position))
            .then_some(index)
        })
    }

    fn splitter_cursor(&self) -> CursorIcon {
        match self.axis {
            SideBarViewAxis::Vertical => CursorIcon::NsResize,
            SideBarViewAxis::Horizontal => CursorIcon::EwResize,
        }
    }

    fn pointer_position(&self, position: Vec2) -> f32 {
        match self.axis {
            SideBarViewAxis::Vertical => position.y,
            SideBarViewAxis::Horizontal => position.x,
        }
    }

    fn content_extent(&self, layout: SideBarViewLayout) -> f32 {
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
                view.content.layout(content.min, content.size());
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
            view.content.layout(content.min, content.size());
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
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(layout.header.min.x, layout.header.max.y - 1.0),
                    layout.header.max,
                ),
                Some(self.border),
                None,
            );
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SideBarHostStyle {
    pub preferred_width: f32,
    pub title_height: f32,
    pub background: Color32,
    pub title_background: Color32,
    pub border: Color32,
    pub title: Color32,
}

impl SideBarHostStyle {
    pub fn from_theme(theme: &eui::Theme) -> Self {
        Self {
            preferred_width: 260.0,
            title_height: 35.0,
            background: theme.palette.surface,
            title_background: theme.palette.surface,
            border: theme.palette.border,
            title: theme.palette.text,
        }
    }
}

impl Default for SideBarHostStyle {
    fn default() -> Self {
        Self::from_theme(&eui::Theme::default())
    }
}

/// Field overrides layered over the host and its themed internal tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SideBarHostStylePatch {
    pub preferred_width: Option<f32>,
    pub title_height: Option<f32>,
    pub background: Option<Color32>,
    pub title_background: Option<Color32>,
    pub border: Option<Color32>,
    pub title: Option<Color32>,
}
impl SideBarHostStylePatch {
    fn merge(&mut self, patch: Self) {
        macro_rules! fields { ($($field:ident),+) => { $(if patch.$field.is_some() { self.$field = patch.$field; })+ }; }
        fields!(
            preferred_width,
            title_height,
            background,
            title_background,
            border,
            title
        );
    }
    fn apply_to(self, style: &mut SideBarHostStyle) {
        macro_rules! fields { ($($field:ident),+) => { $(if let Some(value) = self.$field { style.$field = value; })+ }; }
        fields!(
            preferred_width,
            title_height,
            background,
            title_background,
            border,
            title
        );
    }
}

pub struct SideBarHost {
    id: WidgetId,
    pages: Vec<SideBarPageInfo>,
    tabs: TabView,
    toolbar: Option<WidgetRef>,
    title_icon: Option<ActivityIcon>,
    view_axis: SideBarViewAxis,
    theme: eui::Theme,
    style: SideBarHostStyle,
    style_patch: SideBarHostStylePatch,
    bounds: Rect,
    visible: bool,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl SideBarHost {
    pub(crate) fn declarative_patch_state(&self) -> (SideBarHostStylePatch, bool) {
        (self.style_patch, !self.theme_managed)
    }
    fn apply_resolved_style(&mut self, style: SideBarHostStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= self.style.preferred_width != style.preferred_width
            || self.style.title_height != style.title_height;
        self.style = style;
        self.dirty = true;
    }
    pub fn apply_style_patch(&mut self, patch: SideBarHostStylePatch) {
        self.style_patch.merge(patch);
        let mut style = self.style;
        patch.apply_to(&mut style);
        self.apply_resolved_style(style);
    }

    pub fn new() -> Self {
        let mut tabs = TabView::with_style(side_bar_tab_style(&eui::Theme::default()));
        tabs.set_tab_bar_visibility(TabBarVisibility::Hidden);
        Self {
            id: Uuid::new_v4(),
            pages: Vec::new(),
            tabs,
            toolbar: None,
            title_icon: None,
            view_axis: SideBarViewAxis::Vertical,
            theme: eui::Theme::default(),
            style: SideBarHostStyle::default(),
            style_patch: SideBarHostStylePatch::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            visible: true,
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn add_page(
        &mut self,
        key: impl Into<String>,
        title: impl Into<String>,
        content: WidgetRef,
    ) -> bool {
        let index = self.pages.len();
        self.insert_page(index, SideBarPage::new(key, title, content))
    }

    pub fn insert_page(&mut self, index: usize, page: SideBarPage) -> bool {
        if page.key.is_empty() || self.pages.iter().any(|current| current.key == page.key) {
            return false;
        }
        let index = index.min(self.pages.len());
        let SideBarPage {
            key,
            title,
            icon,
            movable,
            mut views,
        } = page;
        if let Some(view) = views.first_mut()
            && view.icon.is_none()
        {
            view.icon = icon.clone();
        }
        let presentation_title = views
            .first()
            .map(|view| view.title.clone())
            .unwrap_or(title);
        let presentation_icon = views.first().and_then(|view| view.icon.clone()).or(icon);
        let mut stack = SideBarViewStack::new(views, self.view_axis);
        apply_content_theme(&mut stack, &self.theme);
        let mut tab = TabPage::new(presentation_title.clone(), stack);
        tab.set_icon(
            presentation_icon
                .as_ref()
                .and_then(ActivityIcon::icon_ref)
                .cloned(),
        );
        tab.set_key(Some(key.clone()));
        self.tabs.insert_page(index, tab);
        self.pages.insert(
            index,
            SideBarPageInfo {
                key,
                title: presentation_title,
                icon: presentation_icon,
                movable,
            },
        );
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn take_page(&mut self, key: &str) -> Option<SideBarPage> {
        if !self.page_is_movable(key) {
            return None;
        }
        self.remove_page(key)
    }

    /// Detach a page when its application context ends, including a fixed page.
    /// Interactive relocation uses `take_page` and respects the movable flag.
    pub fn remove_page(&mut self, key: &str) -> Option<SideBarPage> {
        let index = self.pages.iter().position(|page| page.key == key)?;
        let tab = self
            .tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))?
            .id();
        let page = self.tabs.take_page(tab)?;
        let (_, title, _, _, _, mut content) = page.into_parts();
        let views = content
            .as_any_mut()
            .downcast_mut::<SideBarViewStack>()?
            .take_views();
        let info = self.pages.remove(index);
        self.layout_dirty = true;
        self.dirty = true;
        Some(SideBarPage {
            key: info.key,
            title,
            icon: info.icon,
            movable: info.movable,
            views,
        })
    }

    pub fn can_merge_into(&self, key: &str) -> bool {
        if !self.page_is_movable(key) {
            return false;
        }
        self.tabs
            .pages()
            .iter()
            .any(|page| page.key() == Some(key) && page.content().as_any().is::<SideBarViewStack>())
    }

    pub fn merge_page_into(
        &mut self,
        key: &str,
        mut page: SideBarPage,
        placement: SideBarViewPlacement,
    ) -> bool {
        if !page.movable || !self.page_is_movable(key) {
            return false;
        }
        let Some(target) = self
            .tabs
            .pages_mut()
            .iter_mut()
            .find(|current| current.key() == Some(key))
        else {
            return false;
        };
        let Some(stack) = target
            .content_mut()
            .as_any_mut()
            .downcast_mut::<SideBarViewStack>()
        else {
            return false;
        };
        for view in &mut page.views {
            apply_content_theme(view.content.as_mut(), &self.theme);
        }
        stack.insert_views(page.views, placement);
        self.sync_page_presentation(key);
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn view_count(&self, key: &str) -> Option<usize> {
        self.tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))
            .and_then(|page| page.content().as_any().downcast_ref::<SideBarViewStack>())
            .map(|stack| stack.views.len())
    }

    fn page_presentation(&self, key: &str) -> Option<(String, Option<ActivityIcon>)> {
        self.tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))
            .and_then(|page| page.content().as_any().downcast_ref::<SideBarViewStack>())
            .and_then(|stack| stack.views.first())
            .map(|view| (view.title.clone(), view.icon.clone()))
    }

    fn sync_page_presentation(&mut self, key: &str) -> bool {
        let Some((title, icon)) = self.page_presentation(key) else {
            return false;
        };
        let Some(index) = self.pages.iter().position(|page| page.key == key) else {
            return false;
        };
        self.pages[index].title = title.clone();
        self.pages[index].icon = icon.clone();
        if let Some(page) = self
            .tabs
            .pages_mut()
            .iter_mut()
            .find(|page| page.key() == Some(key))
        {
            page.set_title(title);
            page.set_icon(icon.as_ref().and_then(ActivityIcon::icon_ref).cloned());
        }
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn view_keys(&self, key: &str) -> Option<Vec<&str>> {
        self.tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))
            .and_then(|page| page.content().as_any().downcast_ref::<SideBarViewStack>())
            .map(|stack| stack.views.iter().map(|view| view.key.as_str()).collect())
    }

    pub fn view_expanded(&self, container_key: &str, view_key: &str) -> Option<bool> {
        self.tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(container_key))
            .and_then(|page| page.content().as_any().downcast_ref::<SideBarViewStack>())
            .and_then(|stack| stack.view_expanded(view_key))
    }

    pub fn set_view_expanded(
        &mut self,
        container_key: &str,
        view_key: &str,
        expanded: bool,
    ) -> bool {
        let Some(current) = self.view_expanded(container_key, view_key) else {
            return false;
        };
        if current == expanded {
            return false;
        }
        let changed = self
            .tabs
            .pages_mut()
            .iter_mut()
            .find(|page| page.key() == Some(container_key))
            .and_then(|page| {
                page.content_mut()
                    .as_any_mut()
                    .downcast_mut::<SideBarViewStack>()
            })
            .is_some_and(|stack| stack.set_view_expanded(view_key, expanded));
        if changed {
            self.layout_dirty = true;
            self.dirty = true;
        }
        changed
    }

    pub fn view_header_bounds(&self, container_key: &str, view_key: &str) -> Option<Rect> {
        self.tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(container_key))
            .and_then(|page| page.content().as_any().downcast_ref::<SideBarViewStack>())
            .and_then(|stack| stack.view_header_bounds(view_key))
    }

    pub fn view_content_bounds(&self, container_key: &str, view_key: &str) -> Option<Rect> {
        let stack = self
            .tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(container_key))?
            .content()
            .as_any()
            .downcast_ref::<SideBarViewStack>()?;
        let index = stack.views.iter().position(|view| view.key == view_key)?;
        stack.layouts.get(index).map(|layout| layout.content)
    }

    pub(crate) fn view_header_at_target(
        &self,
        target: WidgetId,
        position: Vec2,
    ) -> Option<(&str, &str, &str, Option<&ActivityIcon>)> {
        let page = self
            .tabs
            .pages()
            .iter()
            .find(|page| page.content().id() == target)?;
        let container_key = page.key()?;
        self.page_is_movable(container_key).then_some(())?;
        let stack = page.content().as_any().downcast_ref::<SideBarViewStack>()?;
        let (_, view) = stack.view_header_at(position)?;
        Some((
            container_key,
            view.key.as_str(),
            view.title.as_str(),
            view.icon.as_ref(),
        ))
    }

    pub(crate) fn cancel_view_interactions(&mut self) {
        // TabView's generic mutable page accessor also invalidates tab layout.
        // Cancelling a descendant's pointer state cannot change tab structure.
        self.tabs.visit_all_children_mut(&mut |content| {
            if let Some(stack) = content.as_any_mut().downcast_mut::<SideBarViewStack>() {
                stack.cancel_interaction();
            }
        });
    }

    pub(crate) fn take_view(&mut self, container_key: &str, view_key: &str) -> Option<SideBarView> {
        self.page_is_movable(container_key).then_some(())?;
        let view = self
            .tabs
            .pages_mut()
            .iter_mut()
            .find(|page| page.key() == Some(container_key))
            .and_then(|page| {
                page.content_mut()
                    .as_any_mut()
                    .downcast_mut::<SideBarViewStack>()
            })?
            .take_view(view_key)?;
        self.sync_page_presentation(container_key);
        self.layout_dirty = true;
        self.dirty = true;
        Some(view)
    }

    pub(crate) fn insert_view(
        &mut self,
        container_key: &str,
        index: usize,
        mut view: SideBarView,
    ) -> bool {
        if !self.page_is_movable(container_key) {
            return false;
        }
        apply_content_theme(view.content.as_mut(), &self.theme);
        let inserted = self
            .tabs
            .pages_mut()
            .iter_mut()
            .find(|page| page.key() == Some(container_key))
            .and_then(|page| {
                page.content_mut()
                    .as_any_mut()
                    .downcast_mut::<SideBarViewStack>()
            })
            .is_some_and(|stack| stack.insert_view(index, view));
        if inserted {
            self.sync_page_presentation(container_key);
            self.layout_dirty = true;
            self.dirty = true;
        }
        inserted
    }

    pub fn pages(&self) -> &[SideBarPageInfo] {
        &self.pages
    }

    pub fn page_is_movable(&self, key: &str) -> bool {
        self.pages
            .iter()
            .find(|page| page.key == key)
            .is_some_and(|page| page.movable)
    }

    pub fn active_key(&self) -> Option<&str> {
        self.tabs.active_key()
    }

    pub fn set_active_key(&mut self, key: &str) -> bool {
        let changed = self.tabs.active_key() != Some(key);
        if !self.tabs.set_active_key(key) {
            return false;
        }
        if changed {
            self.dirty = true;
        }
        true
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible != visible {
            self.visible = visible;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn set_toolbar(&mut self, toolbar: Option<WidgetRef>) {
        self.toolbar = toolbar;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn set_title_icon(&mut self, icon: Option<ActivityIcon>) {
        self.title_icon = icon;
        self.dirty = true;
    }

    pub fn view_axis(&self) -> SideBarViewAxis {
        self.view_axis
    }

    pub fn set_view_axis(&mut self, axis: SideBarViewAxis) {
        if self.view_axis == axis {
            return;
        }
        self.view_axis = axis;
        for page in self.tabs.pages_mut() {
            if let Some(stack) = page
                .content_mut()
                .as_any_mut()
                .downcast_mut::<SideBarViewStack>()
            {
                stack.set_axis(axis);
            }
        }
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn tabs(&self) -> &TabView {
        &self.tabs
    }

    pub fn tabs_mut(&mut self) -> &mut TabView {
        self.dirty = true;
        &mut self.tabs
    }

    pub fn set_tab_bar_visibility(&mut self, visibility: TabBarVisibility) {
        if self.tabs.tab_bar_visibility() != visibility {
            self.tabs.set_tab_bar_visibility(visibility);
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn tab_bar_bounds(&self) -> Rect {
        self.tabs.tab_bar_bounds()
    }

    pub fn content_bounds(&self) -> Rect {
        self.tabs.content_bounds()
    }

    pub fn page_tab_at(&self, position: Vec2) -> Option<(usize, &str)> {
        let (index, id) = self.tabs.tab_at(position)?;
        self.tabs
            .pages()
            .iter()
            .find(|page| page.id() == id)
            .and_then(TabPage::key)
            .filter(|key| self.page_is_movable(key))
            .map(|key| (index, key))
    }

    pub fn page_tab_bounds(&self, key: &str) -> Option<Rect> {
        let id = self
            .tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))
            .map(TabPage::id)?;
        self.tabs.tab_bounds(id)
    }

    pub fn tab_id(&self) -> WidgetId {
        self.tabs.id()
    }

    pub fn style(&self) -> &SideBarHostStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SideBarHostStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    fn title_icon_bounds(&self) -> Rect {
        let height = self.style.title_height.min(self.bounds.height());
        Rect::from_center_size(
            self.bounds.min + Vec2::new(20.0, height * 0.5),
            Vec2::splat(16.0),
        )
    }

    fn active_title(&self) -> &str {
        self.active_key()
            .and_then(|key| self.pages.iter().find(|page| page.key == key))
            .map(|page| page.title.as_str())
            .unwrap_or_default()
    }
}

impl Default for SideBarHost {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for SideBarHost {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let content = self.tabs.preferred_size();
        let title_height = if self.tabs.tab_bar_visibility() == TabBarVisibility::Hidden {
            self.style.title_height
        } else {
            0.0
        };
        Vec2::new(
            self.style.preferred_width.max(content.x),
            title_height + content.y,
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = if self.visible {
            Rect::from_min_max(origin, origin + max_size)
        } else {
            Rect::from_min_max(origin, origin)
        };
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
        if !self.visible {
            // The collapsed geometry is settled even though retained pages do
            // not need arranging. Showing the host requests fresh layout.
            self.layout_dirty = false;
            return;
        }
        let title_height = if self.tabs.tab_bar_visibility() == TabBarVisibility::Hidden {
            self.style.title_height.min(max_size.y).max(0.0)
        } else {
            0.0
        };
        self.tabs.layout(
            Vec2::new(origin.x, origin.y + title_height),
            Vec2::new(max_size.x, (max_size.y - title_height).max(0.0)),
        );
        if let Some(toolbar) = &mut self.toolbar {
            let preferred = toolbar.preferred_size();
            let size = Vec2::new(
                preferred.x.min(max_size.x * 0.5),
                preferred.y.min(self.style.title_height),
            );
            toolbar.layout(
                Vec2::new(origin.x + max_size.x - size.x - 6.0, origin.y),
                size,
            );
        }
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.visible {
            return;
        }
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        if self.tabs.tab_bar_visibility() == TabBarVisibility::Hidden {
            let title_bounds = Rect::from_min_max(
                self.bounds.min,
                Vec2::new(
                    self.bounds.max.x,
                    (self.bounds.min.y + self.style.title_height).min(self.bounds.max.y),
                ),
            );
            renderer.draw_rect(title_bounds, Some(self.style.title_background), None);
            let title_offset = if let Some(icon) = &self.title_icon {
                icon.render(renderer, self.title_icon_bounds(), 16.0, self.style.title);
                34.0
            } else {
                12.0
            };
            renderer.draw_text(
                title_bounds.min + Vec2::new(title_offset, 11.0),
                self.active_title(),
                self.style.title,
                11.0,
                Some((title_bounds.width() - title_offset - 12.0).max(0.0)),
            );
        }
        renderer.render_widget(&self.tabs);
        if self.pages.is_empty() {
            let content = self.tabs.content_bounds();
            if content.width() > 0.0 && content.height() > 0.0 {
                let muted = Color32::from_rgba_unmultiplied(
                    self.style.title.r(),
                    self.style.title.g(),
                    self.style.title.b(),
                    150,
                );
                renderer.draw_text(
                    content.min + Vec2::new(12.0, 18.0),
                    "Drop a View here",
                    muted,
                    10.5,
                    Some((content.width() - 24.0).max(0.0)),
                );
            }
        }
        if let Some(toolbar) = &self.toolbar {
            renderer.render_widget(toolbar.as_ref());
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
        self.tabs.mark_clean();
        if let Some(toolbar) = &mut self.toolbar {
            toolbar.mark_clean();
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.visible {
            self.visit_all_children(visitor);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.visible {
            self.visit_all_children_mut(visitor);
        }
    }

    fn apply_theme(&mut self, theme: &eui::Theme) {
        // Dynamic page wrappers must use the latest scene theme even when the
        // host's own chrome has explicit style overrides.
        self.theme = *theme;
        if self.theme_managed {
            let mut style = SideBarHostStyle::from_theme(theme);
            self.style_patch.apply_to(&mut style);
            self.apply_resolved_style(style);
            self.tabs.set_style(side_bar_tab_style(theme));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            visibility: {

        if self.visible {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        }
    
},
            hit_test_visible: self.visible,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for SideBarHost {

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(1 + usize::from(self.toolbar.is_some()))
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        match index {
            0 => Some(&self.tabs),
            1 => self.toolbar.as_deref(),
            _ => None,
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        match index {
            0 => Some(&mut self.tabs),
            1 => {
                if let Some(toolbar) = &mut self.toolbar {
                    Some(toolbar.as_mut())
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

impl eui::WidgetSurface for SideBarHost {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        if self.visible
            && self.tabs.tab_bar_visibility() == TabBarVisibility::Hidden
            && let Some(icon) = &self.title_icon
        {
            icon.collect_icon_request(collector, self.title_icon_bounds(), 16.0);
        }
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.tabs);
        if let Some(toolbar) = &self.toolbar {
            visitor(toolbar.as_ref());
        }
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.tabs);
        if let Some(toolbar) = &mut self.toolbar {
            visitor(toolbar.as_mut());
        }
    }
}

fn apply_content_theme(widget: &mut dyn Widget, theme: &eui::Theme) {
    widget.apply_theme(theme);
    widget.visit_all_children_mut(&mut |child| apply_content_theme(child, theme));
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn side_bar_tab_style(theme: &eui::Theme) -> TabStyle {
    let mut style = TabStyle::from_theme(theme);
    style.container.background = None;
    style.container.border_color = None;
    style.container.border_width = 0.0;
    style.container.corner_radii = CornerRadii::ZERO;
    style.outer_padding = Vec2::ZERO;
    style.content_padding = Vec2::ZERO;
    style.bar_content_gap = 0.0;
    style.tab_padding = Vec2::new(9.0, 5.0);
    style.tab_spacing = 2.0;
    style.font_size = 10.5;
    style.tab_min_width = 0.0;
    style.tab_bar_height = 35.0;
    style.tab_vertical_inset = 4.0;
    style.tab_corner_radii = CornerRadii::same(4.0);
    style.bar_background = theme.palette.surface;
    style.active_tab_color = theme.palette.field;
    style.inactive_tab_color = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
    style.hover_tab_color = theme.palette.elevated;
    style.active_text_color = theme.palette.text;
    style.inactive_text_color = theme.palette.muted;
    style.hover_text_color = theme.palette.text;
    style
}

#[cfg(test)]
mod tests {
    use eui::WidgetExt;
    use eui::{Label, PointerState, UiInput, UiScene};

    use super::*;

    #[test]
    fn pages_inserted_after_light_theme_keep_themed_stacks_and_preserve_content_overrides() {
        let light = eui::Theme::light();
        let custom = Color32::from_rgb(37, 73, 109);
        let mut input = eui::TextInput::new();
        input.set_text("unsaved input");
        let input_id = input.id();
        let mut explicit = eui::TextInput::new();
        explicit.style_mut().background = custom;
        let explicit_id = explicit.id();
        let mut source = SideBarHost::new();
        source.insert_page(
            0,
            SideBarPage::new("moving", "Moving", Box::new(input)).with_view(SideBarView::new(
                "explicit",
                "Explicit",
                Box::new(explicit),
            )),
        );
        let page = source.take_page("moving").unwrap();

        let mut destination = SideBarHost::new();
        destination.add_page("target", "Target", Box::new(Label::new("target")));
        let id = destination.id();
        let mut scene = UiScene::new(destination);
        scene.set_theme(light).unwrap();
        scene
            .with_widget_mut(id, |widget| {
                let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
                // An explicit host chrome does not own the child contents' theme.
                host.style_mut().background = custom;
                host.apply_theme(&light);
                assert!(host.insert_page(1, page));
                assert!(host.set_active_key("moving"));
            })
            .unwrap();
        scene.update(Vec2::new(300.0, 500.0), UiInput::default());
        scene
            .with_widget(id, |widget| {
                let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
                assert_eq!(host.style.background, custom);
                let page = host
                    .tabs
                    .pages()
                    .iter()
                    .find(|page| page.key() == Some("moving"))
                    .unwrap();
                let stack = page
                    .content()
                    .as_any()
                    .downcast_ref::<SideBarViewStack>()
                    .unwrap();
                assert_eq!(stack.background, light.palette.surface);
                assert_eq!(stack.header_background, light.palette.surface);
                assert_eq!(stack.title, light.palette.text);
                assert_eq!(stack.views[0].content.id(), input_id);
                assert_eq!(stack.views[1].content.id(), explicit_id);
            })
            .unwrap();
        assert_eq!(
            scene.with_widget(input_id, |widget| {
                let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                (input.text().to_owned(), input.style().background)
            }),
            Some(("unsaved input".to_owned(), light.palette.field))
        );
        assert_eq!(
            scene.with_widget(explicit_id, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .style()
                .background),
            Some(custom)
        );

        // Merging into an existing container and detaching one View use the
        // same destination theme without reconstructing the input itself.
        scene
            .with_widget_mut(id, |widget| {
                let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
                let page = host.take_page("moving").unwrap();
                assert!(host.merge_page_into("target", page, SideBarViewPlacement::Top));
                let view = host.take_view("target", "moving").unwrap();
                assert!(host.insert_page(1, SideBarPage::from_view(view)));
                assert!(host.set_active_key("moving"));
            })
            .unwrap();
        scene.update(Vec2::new(300.0, 500.0), UiInput::default());
        scene
            .with_widget(id, |widget| {
                let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
                for page in host.tabs.pages() {
                    let stack = page
                        .content()
                        .as_any()
                        .downcast_ref::<SideBarViewStack>()
                        .unwrap();
                    assert_eq!(stack.background, light.palette.surface);
                }
            })
            .unwrap();
        assert_eq!(
            scene.with_widget(input_id, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()),
            Some("unsaved input".to_owned())
        );
    }

    #[test]
    fn registered_icons_follow_the_top_view_and_survive_host_transfers() {
        let explorer = eui::IconRef::from_static("test/explorer");
        let outline = eui::IconRef::from_static("test/outline");
        let content = Label::new("unsaved symbols");
        let content_id = content.id();
        let mut host = SideBarHost::new();
        host.insert_page(
            0,
            SideBarPage::new("explorer", "Explorer", Box::new(Label::new("files")))
                .with_icon(ActivityIcon::Ref(explorer.clone())),
        );
        host.insert_page(
            1,
            SideBarPage::new("outline", "Outline", Box::new(content))
                .with_icon(ActivityIcon::Ref(outline.clone())),
        );
        let page = host.take_page("outline").unwrap();
        assert!(host.merge_page_into("explorer", page, SideBarViewPlacement::Top));
        assert_eq!(host.tabs().pages()[0].icon(), Some(&outline));
        assert_eq!(host.tabs().pages()[0].key(), Some("explorer"));
        host.layout(Vec2::ZERO, Vec2::new(280.0, 400.0));
        let target = host.tabs().pages()[0].content().id();
        let header = host.view_header_bounds("explorer", "outline").unwrap();
        let (_, key, _, header_icon) = host
            .view_header_at_target(target, (header.min + header.max) * 0.5)
            .unwrap();
        assert_eq!(key, "outline");
        assert_eq!(header_icon.and_then(ActivityIcon::icon_ref), Some(&outline));
        let view = host.take_view("explorer", "outline").unwrap();
        assert_eq!(view.content.id(), content_id);
        assert_eq!(host.tabs().pages()[0].icon(), Some(&explorer));
        let mut other = SideBarHost::new();
        assert!(other.insert_page(0, SideBarPage::from_view(view)));
        assert_eq!(other.tabs().pages()[0].icon(), Some(&outline));
        assert_eq!(
            other.pages()[0]
                .icon
                .as_ref()
                .and_then(ActivityIcon::icon_ref),
            Some(&outline)
        );
    }

    #[test]
    fn pages_switch_by_stable_key_and_keep_the_default_tab_bar_hidden() {
        let mut host = SideBarHost::new();
        host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        host.add_page("search", "SEARCH", Box::new(Label::new("results")));

        assert!(host.set_active_key("search"));
        assert_eq!(host.active_key(), Some("search"));
        assert_eq!(
            host.tabs().tab_bar_visibility(),
            eui::TabBarVisibility::Hidden
        );
        assert_eq!(host.tabs().style().container.border_width, 0.0);
        assert!(host.tabs().style().container.border_color.is_none());
    }

    #[test]
    fn pages_move_between_hosts_without_rebuilding_content() {
        let mut primary = SideBarHost::new();
        let mut secondary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        secondary.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));

        let page = primary.take_page("explorer").unwrap();
        assert!(secondary.insert_page(1, page));
        assert!(primary.pages().is_empty());
        assert_eq!(
            secondary
                .pages()
                .iter()
                .map(|page| page.key.as_str())
                .collect::<Vec<_>>(),
            vec!["outline", "explorer"]
        );
    }

    #[test]
    fn non_movable_page_rejects_take_merge_and_nested_view_moves() {
        let mut host = SideBarHost::new();
        assert!(
            host.insert_page(
                0,
                SideBarPage::new("project", "PROJECT", Box::new(Label::new("assets")))
                    .with_movable(false),
            )
        );
        assert!(host.insert_page(
            1,
            SideBarPage::new("output", "OUTPUT", Box::new(Label::new("logs"))),
        ));

        assert!(!host.page_is_movable("project"));
        assert!(host.take_page("project").is_none());
        assert!(!host.can_merge_into("project"));
        assert!(host.take_view("project", "project").is_none());

        let output = host.take_page("output").unwrap();
        assert!(!host.merge_page_into("project", output, SideBarViewPlacement::Bottom));
        assert_eq!(host.pages().len(), 1);

        let locked = SideBarPage::new("locked", "LOCKED", Box::new(Label::new("locked")))
            .with_movable(false);
        assert!(!host.merge_page_into("project", locked, SideBarViewPlacement::Bottom));
        assert_eq!(host.view_count("project"), Some(1));
        let parked = host
            .remove_page("project")
            .expect("host can detach its fixed page");
        assert!(host.pages().is_empty());
        assert!(host.insert_page(0, parked));
        assert!(!host.page_is_movable("project"));
        assert_eq!(host.view_count("project"), Some(1));
    }

    #[test]
    fn pages_merge_as_ordered_views_inside_one_container() {
        let mut host = SideBarHost::new();
        host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        host.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
        let page = host.take_page("outline").unwrap();

        assert!(host.merge_page_into("explorer", page, SideBarViewPlacement::Top));
        assert_eq!(host.pages().len(), 1);
        assert_eq!(host.view_count("explorer"), Some(2));
        assert_eq!(
            host.view_keys("explorer"),
            Some(vec!["outline", "explorer"])
        );
    }

    #[test]
    fn outer_tab_presentation_tracks_the_top_view_without_changing_container_key() {
        let mut host = SideBarHost::new();
        host.insert_page(
            0,
            SideBarPage::new("explorer", "EXPLORER", Box::new(Label::new("files")))
                .with_icon(ActivityIcon::glyph("E")),
        );
        host.insert_page(
            1,
            SideBarPage::new("outline", "OUTLINE", Box::new(Label::new("symbols")))
                .with_icon(ActivityIcon::glyph("O")),
        );
        let outline = host.take_page("outline").unwrap();
        assert!(host.merge_page_into("explorer", outline, SideBarViewPlacement::Top));

        let page = &host.pages()[0];
        assert_eq!(page.key, "explorer");
        assert_eq!(page.title, "OUTLINE");
        assert!(matches!(page.icon, Some(ActivityIcon::Glyph(ref icon)) if icon == "O"));
        assert_eq!(
            host.tabs()
                .pages()
                .iter()
                .find(|page| page.key() == Some("explorer"))
                .unwrap()
                .title(),
            "OUTLINE"
        );

        let moved = host.take_view("explorer", "outline").unwrap();
        let page = &host.pages()[0];
        assert_eq!(page.key, "explorer");
        assert_eq!(page.title, "EXPLORER");
        assert!(matches!(page.icon, Some(ActivityIcon::Glyph(ref icon)) if icon == "E"));
        assert_eq!(
            host.tabs()
                .pages()
                .iter()
                .find(|page| page.key() == Some("explorer"))
                .unwrap()
                .title(),
            "EXPLORER"
        );
        assert_eq!(moved.title, "OUTLINE");
    }

    #[test]
    fn merged_view_header_click_collapses_and_reexpands_its_body() {
        let mut host = SideBarHost::new();
        host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        host.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
        let page = host.take_page("outline").unwrap();
        assert!(host.merge_page_into("explorer", page, SideBarViewPlacement::Top));
        let id = host.id();
        let size = Vec2::new(260.0, 420.0);
        let mut scene = UiScene::new(host);
        scene.update(size, UiInput::default());
        let header = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .view_header_bounds("explorer", "outline")
                    .unwrap()
            })
            .unwrap();
        let position = (header.min + header.max) * 0.5;
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        let (expanded, collapsed_height) = scene
            .with_widget(id, |widget| {
                let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
                (
                    host.view_expanded("explorer", "outline"),
                    host.view_content_bounds("explorer", "outline")
                        .unwrap()
                        .height(),
                )
            })
            .unwrap();
        assert_eq!(expanded, Some(false));
        assert_eq!(collapsed_height, 0.0);

        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        assert_eq!(
            scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .view_expanded("explorer", "outline"))
                .unwrap(),
            Some(true)
        );
    }

    #[test]
    fn merged_view_splitter_applies_release_position_without_a_move() {
        let mut host = SideBarHost::new();
        host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        host.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
        let page = host.take_page("outline").unwrap();
        assert!(host.merge_page_into("explorer", page, SideBarViewPlacement::Top));
        let id = host.id();
        let size = Vec2::new(260.0, 420.0);
        let mut scene = UiScene::new(host);
        scene.update(size, UiInput::default());
        let (before_upper, before_lower, splitter) = scene
            .with_widget(id, |widget| {
                let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
                let upper = host.view_content_bounds("explorer", "outline").unwrap();
                let lower = host.view_content_bounds("explorer", "explorer").unwrap();
                (
                    upper.height(),
                    lower.height(),
                    Vec2::new((upper.min.x + upper.max.x) * 0.5, upper.max.y),
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: splitter,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let target = splitter + Vec2::new(0.0, 60.0);
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        let (after_upper, after_lower) = scene
            .with_widget(id, |widget| {
                let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
                (
                    host.view_content_bounds("explorer", "outline")
                        .unwrap()
                        .height(),
                    host.view_content_bounds("explorer", "explorer")
                        .unwrap()
                        .height(),
                )
            })
            .unwrap();
        assert!(after_upper > before_upper);
        assert!(after_lower < before_lower);
    }

    #[test]
    fn sidebar_splitter_stationary_release_and_return_preserve_all_three_weights() {
        let views = [("first", 0.2), ("second", 2.0), ("third", 3.0)].map(|(key, weight)| {
            SideBarView::new(key, key, Box::new(Label::new(key))).with_weight(weight)
        });
        let mut scene = UiScene::new(SideBarViewStack::new(
            Vec::from(views),
            SideBarViewAxis::Vertical,
        ));
        let size = Vec2::new(260., 420.);
        scene.update(size, UiInput::default());
        let stack = |scene: &UiScene| {
            scene
                .root()
                .as_any()
                .downcast_ref::<SideBarViewStack>()
                .unwrap()
                .views
                .iter()
                .map(|view| view.weight)
                .collect::<Vec<_>>()
        };
        let start = {
            let stack = scene
                .root()
                .as_any()
                .downcast_ref::<SideBarViewStack>()
                .unwrap();
            let hit = stack.layouts[0].splitter_hit;
            (hit.min + hit.max) * 0.5
        };
        let pointer = |position, down, pressed, released| UiInput {
            pointer: Some(PointerState {
                position,
                pressed,
                released,
            }),
            pointer_pressed: down,
            ..Default::default()
        };
        let original = stack(&scene);
        scene.update(size, pointer(start, true, true, false));
        let click = scene.update(size, pointer(start, false, false, true));
        assert_eq!(stack(&scene), original);
        assert!(
            !click
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::Resized)
        );
        scene.update(size, pointer(start, true, true, false));
        scene.update(
            size,
            pointer(start + Vec2::new(0., 44.), false, true, false),
        );
        let moved = stack(&scene);
        assert!(moved[0] > original[0]);
        assert_eq!(moved[2], original[2]);
        let end = scene.update(size, pointer(start, false, false, true));
        assert_eq!(stack(&scene), original);
        assert_eq!(end.cursor_icon, Some(CursorIcon::NsResize));
    }

    #[test]
    fn horizontal_view_stack_docks_left_right_and_resizes_widths() {
        let mut host = SideBarHost::new();
        host.set_view_axis(SideBarViewAxis::Horizontal);
        host.add_page("terminal", "TERMINAL", Box::new(Label::new("terminal")));
        host.add_page("output", "OUTPUT", Box::new(Label::new("output")));
        let output = host.take_page("output").unwrap();
        assert!(host.merge_page_into("terminal", output, SideBarViewPlacement::Right));
        let id = host.id();
        let size = Vec2::new(640.0, 260.0);
        let mut scene = UiScene::new(host);
        scene.update(size, UiInput::default());
        let (before_left, before_right, splitter) = scene
            .with_widget(id, |widget| {
                let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
                let left = host.view_content_bounds("terminal", "terminal").unwrap();
                let right = host.view_content_bounds("terminal", "output").unwrap();
                (
                    left.width(),
                    right.width(),
                    Vec2::new(left.max.x, (left.min.y + left.max.y) * 0.5),
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: splitter,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let target = splitter + Vec2::new(80.0, 0.0);
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        let (after_left, after_right, left, right) = scene
            .with_widget(id, |widget| {
                let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
                let left = host.view_content_bounds("terminal", "terminal").unwrap();
                let right = host.view_content_bounds("terminal", "output").unwrap();
                (left.width(), right.width(), left, right)
            })
            .unwrap();
        assert_eq!(left.max.x, right.min.x);
        assert_eq!(left.min.y, right.min.y);
        assert!(after_left > before_left);
        assert!(after_right < before_right);
    }

    #[test]
    fn collapsed_host_leaves_no_hit_testable_geometry() {
        let mut host = SideBarHost::new();
        host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        host.set_visible(false);
        host.layout(Vec2::ZERO, Vec2::new(260.0, 600.0));

        assert_eq!(host.bounds().size(), Vec2::ZERO);
        assert!(!host.hit_test_visible());
    }

    #[test]
    fn hidden_host_settles_layout_during_host_updates_and_reflows_retained_content_on_show() {
        use crate::{Workbench, WorkbenchRegion};

        let content =
            eui::FrameContainer::new(eui::Frame::none(), Box::new(Label::new("retained content")));
        let content_id = content.id();
        let mut primary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(content));
        let primary_id = primary.id();
        let workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(Label::new("secondary")),
            Box::new(Label::new("panel")),
        );
        let workbench_id = workbench.id();
        let mut scene = UiScene::new(workbench);
        let size = Vec2::new(1200.0, 800.0);
        scene.update(size, UiInput::default());
        let original = scene.with_widget(content_id, Widget::bounds).unwrap();
        assert!(original.width() > 0.0 && original.height() > 0.0);

        scene.with_widget_mut(workbench_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Workbench>()
                .unwrap()
                .set_region_visible(WorkbenchRegion::PrimarySideBar, false);
        });
        scene.update(size, UiInput::default());
        assert_eq!(
            scene
                .with_widget(primary_id, Widget::bounds)
                .unwrap()
                .size(),
            Vec2::ZERO
        );

        for _ in 0..16 {
            // A Host can refresh presentation without user input or a geometry
            // change. Exercise tree invalidation instead of the idle fast path.
            scene.with_widget_mut_preserving_structure(workbench_id, |_| {});
            let frame = scene.update(size, UiInput::default());
            assert_eq!(frame.timings.layout_passes, 0);
        }
        assert_eq!(
            scene.with_widget(content_id, Widget::bounds),
            Some(original)
        );

        let resized = Vec2::new(1440.0, 1000.0);
        scene.update(resized, UiInput::default());
        assert_eq!(
            scene.with_widget(content_id, Widget::bounds),
            Some(original)
        );
        scene.with_widget_mut(workbench_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Workbench>()
                .unwrap()
                .set_region_visible(WorkbenchRegion::PrimarySideBar, true);
        });
        let shown = scene.update(resized, UiInput::default());
        assert_eq!(shown.timings.layout_passes, 1);
        let expected = scene
            .with_widget(primary_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .view_content_bounds("explorer", "explorer")
                    .unwrap()
            })
            .unwrap();
        assert_eq!(
            scene.with_widget(content_id, Widget::bounds),
            Some(expected)
        );
        assert!(expected.height() > original.height());
        assert_eq!(
            scene
                .update(resized, UiInput::default())
                .timings
                .layout_passes,
            0
        );
    }
}
