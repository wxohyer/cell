//! Two-pane resizable split container used inside workbench view groups.

use eui::{
    CursorIcon, EventContext, PointerButton, PointerEventKind, Renderer,
    Theme, UiActionKind, UiActionValue, UiEvent, UiEventKind, UiEventPhase, Widget, WidgetId, WidgetInvalidation,
    WidgetRef,
};
use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::layout::{SplitterGrab, expand_horizontal, expand_vertical, normalize_ratio, rect_contains, zero_rect};
use super::model::ViewSplitAxis;

#[derive(Clone, Copy, Debug)]
pub struct WorkbenchSplitViewStyle {
    pub preferred_size: Vec2,
    pub min_pane_size: f32,
    pub splitter_size: f32,
    pub splitter_hit_extend: f32,
    pub background: Color32,
    pub border: Color32,
    pub splitter_hover: Color32,
    pub splitter_active: Color32,
}

impl WorkbenchSplitViewStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            preferred_size: Vec2::new(600.0, 400.0),
            min_pane_size: 80.0,
            splitter_size: 1.0,
            splitter_hit_extend: 4.0,
            background: theme.palette.canvas,
            border: theme.palette.border,
            splitter_hover: theme.palette.accent,
            splitter_active: theme.palette.accent,
        }
    }
}

impl Default for WorkbenchSplitViewStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

pub struct WorkbenchSplitView {
    id: WidgetId,
    bounds: Rect,
    pub(super) primary: WidgetRef,
    pub(super) secondary: WidgetRef,
    axis: ViewSplitAxis,
    ratio: f32,
    split_visible: bool,
    pub(super) splitter: Rect,
    pub(super) splitter_hit: Rect,
    pub(super) splitter_hovered: bool,
    pub(super) splitter_grab: Option<SplitterGrab>,
    pub(super) style: WorkbenchSplitViewStyle,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl WorkbenchSplitView {
    pub fn new(primary: WidgetRef, secondary: WidgetRef, axis: ViewSplitAxis) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: zero_rect(),
            primary,
            secondary,
            axis,
            ratio: 0.5,
            split_visible: false,
            splitter: zero_rect(),
            splitter_hit: zero_rect(),
            splitter_hovered: false,
            splitter_grab: None,
            style: WorkbenchSplitViewStyle::default(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_split_visible(&mut self, visible: bool) {
        if self.split_visible != visible {
            self.split_visible = visible;
            if !visible {
                self.splitter_grab = None;
                self.splitter_hovered = false;
            }
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn is_split_visible(&self) -> bool {
        self.split_visible
    }

    pub fn set_axis(&mut self, axis: ViewSplitAxis) {
        if self.axis != axis {
            self.axis = axis;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn axis(&self) -> ViewSplitAxis {
        self.axis
    }

    pub fn set_ratio(&mut self, ratio: f32) {
        let ratio = normalize_ratio(ratio);
        if (self.ratio - ratio).abs() > f32::EPSILON {
            self.ratio = ratio;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn ratio(&self) -> f32 {
        self.ratio
    }

    fn children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.primary.as_ref());
        if self.split_visible {
            visitor(self.secondary.as_ref());
        }
    }

    fn children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.primary.as_mut());
        if self.split_visible {
            visitor(self.secondary.as_mut());
        }
    }
}

impl Widget for WorkbenchSplitView {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.preferred_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        if !self.split_visible {
            self.primary.layout(origin, max_size);
            self.secondary.layout(origin, Vec2::ZERO);
            self.splitter = zero_rect();
            self.splitter_hit = zero_rect();
        } else {
            let size = self.style.splitter_size.max(0.0);
            match self.axis {
                ViewSplitAxis::Horizontal => {
                    let available = (max_size.x - size).max(0.0);
                    let first = available * self.ratio;
                    self.splitter = Rect::from_min_max(
                        Vec2::new(origin.x + first, origin.y),
                        Vec2::new(origin.x + first + size, origin.y + max_size.y),
                    );
                    self.splitter_hit =
                        expand_horizontal(self.splitter, self.style.splitter_hit_extend);
                    self.primary.layout(origin, Vec2::new(first, max_size.y));
                    self.secondary.layout(
                        Vec2::new(self.splitter.max.x, origin.y),
                        Vec2::new((available - first).max(0.0), max_size.y),
                    );
                }
                ViewSplitAxis::Vertical => {
                    let available = (max_size.y - size).max(0.0);
                    let first = available * self.ratio;
                    self.splitter = Rect::from_min_max(
                        Vec2::new(origin.x, origin.y + first),
                        Vec2::new(origin.x + max_size.x, origin.y + first + size),
                    );
                    self.splitter_hit =
                        expand_vertical(self.splitter, self.style.splitter_hit_extend);
                    self.primary.layout(origin, Vec2::new(max_size.x, first));
                    self.secondary.layout(
                        Vec2::new(origin.x, self.splitter.max.y),
                        Vec2::new(max_size.x, (available - first).max(0.0)),
                    );
                }
            }
        }
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        renderer.render_widget(self.primary.as_ref());
        if self.split_visible {
            renderer.render_widget(self.secondary.as_ref());
            renderer.draw_rect(
                self.splitter,
                Some(if self.splitter_grab.is_some() {
                    self.style.splitter_active
                } else if self.splitter_hovered {
                    self.style.splitter_hover
                } else {
                    self.style.border
                }),
                None,
            );
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        if pointer.button != PointerButton::Primary {
            return;
        }
        if !self.split_visible {
            if ctx.phase() == UiEventPhase::Target {
                ctx.release_pointer();
            }
            return;
        }
        let hit = !matches!(
            pointer.kind,
            PointerEventKind::Leave | PointerEventKind::Cancel
        ) && rect_contains(self.splitter_hit, pointer.position);
        if ctx.phase() == UiEventPhase::Bubble && self.splitter_grab.is_none() {
            if self.splitter_hovered != hit {
                self.splitter_hovered = hit;
                self.dirty = true;
                ctx.request_paint();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        // A host may hide and show the split between input transactions. Retire
        // capture from the cancelled sash instead of consuming a new gesture.
        if pointer.kind == PointerEventKind::Move && self.splitter_grab.is_none() {
            ctx.release_pointer();
        }
        self.splitter_hovered = hit;
        if let Some(grab) = self.splitter_grab
            && matches!(pointer.kind, PointerEventKind::Move | PointerEventKind::Up)
        {
            let (ratio, edge) = self.axis.dragged_geometry(
                self.bounds,
                self.splitter,
                pointer.position,
                grab,
                self.style.min_pane_size,
            );
            self.splitter_hovered = self.axis.hit_after_resize(
                self.splitter_hit,
                pointer.position,
                edge - self.axis.coord(self.splitter.min),
            );
            if (self.ratio - ratio).abs() > f32::EPSILON {
                self.ratio = ratio;
                self.layout_dirty = true;
                self.dirty = true;
                ctx.request_layout();
                ctx.emit_action_value(UiActionKind::Resized, UiActionValue::Number(ratio as f64));
            }
        }
        match pointer.kind {
            PointerEventKind::Down if hit => {
                self.splitter_grab = Some(SplitterGrab {
                    pointer_start: self.axis.coord(pointer.position),
                    ratio_start: self.ratio,
                });
                ctx.capture_pointer();
            }
            PointerEventKind::Up | PointerEventKind::Cancel => {
                self.splitter_grab = None;
                ctx.release_pointer();
                ctx.request_paint();
            }
            PointerEventKind::Enter
            | PointerEventKind::Leave
            | PointerEventKind::Down
            | PointerEventKind::Move => {
                ctx.request_paint();
            }
        }
        if self.splitter_hovered || self.splitter_grab.is_some() {
            ctx.set_cursor_icon(match self.axis {
                ViewSplitAxis::Horizontal => CursorIcon::EwResize,
                ViewSplitAxis::Vertical => CursorIcon::NsResize,
            });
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
        self.primary.mark_clean();
        self.secondary.mark_clean();
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.children_mut(visitor);
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = WorkbenchSplitViewStyle::from_theme(theme);
            self.layout_dirty = true;
            self.dirty = true;
        }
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

impl eui::BoundedSemanticsWidget for WorkbenchSplitView {

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(2)
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        match index {
            0 => Some(self.primary.as_ref()),
            1 => Some(self.secondary.as_ref()),
            _ => None,
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        match index {
            0 => Some(self.primary.as_mut()),
            1 => Some(self.secondary.as_mut()),
            _ => None,
        }
    }
}

impl eui::WidgetSurface for WorkbenchSplitView {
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
        self.split_visible
            && (self.splitter_grab.is_some() || rect_contains(self.splitter_hit, position))
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.primary.as_ref());
        visitor(self.secondary.as_ref());
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.primary.as_mut());
        visitor(self.secondary.as_mut());
    }
}
