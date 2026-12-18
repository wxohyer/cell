//! A viewport-local tool body with a captured drag handle. Preferences belong to the host.

use eui::WidgetSurface;
use eui::layout::{AnchorAxis, AnchorSlot, LayoutError, LayoutSupport, MeasureInput};
use eui::widgets::UiPropertyValue;
use eui::{
    EventContext, FocusPolicy, LayoutConstraints, PointerButton, PointerEventKind, Renderer, Theme,
    UiAction, UiActionKind, UiActionValue, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind,
    UiKey, Widget, WidgetId, WidgetRef, WidgetVisibility,
};
use math::{Color32, Rect, Vec2};
use serde::{Deserialize, Serialize};

const HANDLE: f32 = 18.0;
const ACTION_KEY: &str = "floating-tool-panel.offset";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FloatingToolCorner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}
impl FloatingToolCorner {
    fn pivot(self) -> Vec2 {
        match self {
            Self::TopLeft => Vec2::ZERO,
            Self::TopRight => Vec2::new(1.0, 0.0),
            Self::BottomLeft => Vec2::new(0.0, 1.0),
            Self::BottomRight => Vec2::splat(1.0),
        }
    }
}

/// Horizontal places the handle on the left; Vertical places it above the body.
/// The host must supply/reconfigure an appropriate HBox or VBox body itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FloatingToolDirection {
    #[default]
    Horizontal,
    Vertical,
}

/// Host-serializable preference, keyed by the host's stable tool ID outside this value.
/// Offsets are signed logical pixels from the selected corner, positive right/down.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloatingToolPanelState {
    pub version: u32,
    pub corner: FloatingToolCorner,
    pub offset: [f32; 2],
    pub direction: FloatingToolDirection,
    pub visible: bool,
}
impl Default for FloatingToolPanelState {
    fn default() -> Self {
        Self {
            version: 1,
            corner: FloatingToolCorner::TopLeft,
            offset: [12.0, 12.0],
            direction: FloatingToolDirection::Horizontal,
            visible: true,
        }
    }
}
impl FloatingToolPanelState {
    pub fn validate(&self) -> Result<(), LayoutError> {
        if self.version != 1 {
            return Err(LayoutError::new(
                "version",
                "unsupported tool preference version",
            ));
        }
        if !self.offset.into_iter().all(f32::is_finite) {
            return Err(LayoutError::new("offset", "must be finite"));
        }
        Ok(())
    }
}

/// Preview is transient. Only Committed should cause a preference write.
/// Read snapshot() for the full state after a commit. Cancelled restores the saved offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FloatingToolPanelAction {
    Preview(Vec2),
    Committed(Vec2),
    Cancelled,
}
impl FloatingToolPanelAction {
    pub fn to_ui(self, source: WidgetId) -> UiAction {
        let (kind, offset) = match self {
            Self::Preview(offset) => (UiActionKind::Moved, offset),
            Self::Committed(offset) => (UiActionKind::ValueChanged, offset),
            Self::Cancelled => return UiAction::new(source, UiActionKind::Cancelled),
        };
        UiAction::new(source, kind).with_value(UiActionValue::Property {
            key: ACTION_KEY.into(),
            value: UiPropertyValue::Vector2([offset.x as f64, offset.y as f64]),
        })
    }
    pub fn from_ui(action: &UiAction, source: WidgetId) -> Option<Self> {
        if action.source != source {
            return None;
        }
        if action.kind == UiActionKind::Cancelled && action.value == UiActionValue::None {
            return Some(Self::Cancelled);
        }
        let UiActionValue::Property {
            key,
            value: UiPropertyValue::Vector2(value),
        } = &action.value
        else {
            return None;
        };
        let offset = Vec2::new(value[0] as f32, value[1] as f32);
        if key != ACTION_KEY || !finite(offset) {
            return None;
        }
        match action.kind {
            UiActionKind::Moved => Some(Self::Preview(offset)),
            UiActionKind::ValueChanged => Some(Self::Committed(offset)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ViewportBasis {
    id: WidgetId,
    rect: Rect,
    transform_generation: u64,
}
#[derive(Clone, Copy)]
struct Drag {
    pointer: Vec2,
    start_min: Vec2,
    offset: Vec2,
    dragging: bool,
}

/// An ordinary Widget subtree, not a portal. The host supplies the viewport basis and
/// copies anchor_slot() into its parent AnchorPanel after actions and viewport changes.
/// Bounds remain the exact parent slot; only a live drag previews a new local rectangle.
/// A basis change cancels immediately; capture release/action is flushed on the next routed event.
pub struct FloatingToolPanel {
    id: WidgetId,
    body: WidgetRef,
    state: FloatingToolPanelState,
    basis: Option<ViewportBasis>,
    bounds: Rect,
    handle: Rect,
    body_bounds: Rect,
    drag: Option<Drag>,
    preview: Option<Vec2>,
    pending_cancel: bool,
    enabled: bool,
    dirty: bool,
    layout_dirty: bool,
    background: Color32,
    edge: Option<Color32>,
    grip: Color32,
    shadow: Color32,
}
impl FloatingToolPanel {
    pub fn new(body: WidgetRef) -> Self {
        let theme = Theme::default();
        let empty = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Self {
            id: WidgetId::new_v4(),
            body,
            state: FloatingToolPanelState::default(),
            basis: None,
            bounds: empty,
            handle: empty,
            body_bounds: empty,
            drag: None,
            preview: None,
            pending_cancel: false,
            enabled: true,
            dirty: true,
            layout_dirty: true,
            background: theme.palette.surface,
            edge: Some(theme.palette.border),
            grip: theme.palette.muted,
            shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 62),
        }
    }
    pub fn snapshot(&self) -> FloatingToolPanelState {
        self.state
    }
    pub fn restore(&mut self, state: &FloatingToolPanelState) -> Result<(), LayoutError> {
        state.validate()?;
        self.cancel_drag();
        self.state = *state;
        self.dirty = true;
        self.layout_dirty = true;
        Ok(())
    }
    pub fn reset(&mut self) {
        self.restore(&FloatingToolPanelState::default())
            .expect("valid defaults");
    }
    pub fn set_direction(&mut self, direction: FloatingToolDirection) {
        if self.state.direction != direction {
            self.cancel_drag();
            self.state.direction = direction;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }
    pub fn set_corner(&mut self, corner: FloatingToolCorner) {
        if self.state.corner != corner {
            self.cancel_drag();
            self.state.corner = corner;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }
    pub fn set_visible(&mut self, visible: bool) {
        if self.state.visible != visible {
            self.cancel_drag();
            self.state.visible = visible;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.cancel_drag();
            self.enabled = enabled;
            self.dirty = true;
        }
    }
    pub fn body_mut(&mut self) -> &mut dyn Widget {
        self.dirty = true;
        self.layout_dirty = true;
        self.body.as_mut()
    }
    pub fn handle_bounds(&self) -> Rect {
        self.handle
    }
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some_and(|drag| drag.dragging)
    }

    /// Generation identifies only a viewport coordinate transform, never child layout passes.
    /// Returns whether an armed/active gesture was cancelled by the changed basis.
    pub fn set_viewport(
        &mut self,
        id: WidgetId,
        rect: Rect,
        transform_generation: u64,
    ) -> Result<bool, LayoutError> {
        if !finite(rect.min) || !finite(rect.max) || rect.width() < 0.0 || rect.height() < 0.0 {
            return Err(LayoutError::new(
                "viewport",
                "must be a finite nonnegative rectangle",
            ));
        }
        let next = ViewportBasis {
            id,
            rect,
            transform_generation,
        };
        let changed = self.basis != Some(next);
        let cancelled = changed && self.drag.is_some();
        if changed {
            self.cancel_drag();
            self.basis = Some(next);
            self.dirty = true;
            self.layout_dirty = true;
        }
        Ok(cancelled)
    }
    /// Effective placement is clamped without changing the user's saved desired offset.
    pub fn anchor_slot(&self) -> AnchorSlot {
        let pivot = self.state.corner.pivot();
        let mut offset = self.preview.unwrap_or(Vec2::from(self.state.offset));
        if let Some(basis) = self.basis {
            let size = self.preferred_size();
            let base = basis.rect.min + multiply(basis.rect.size() - size, pivot);
            offset = clamp_min(base + offset, size, basis.rect) - base;
        }
        AnchorSlot {
            x: AnchorAxis::Point {
                at: pivot.x,
                offset: offset.x,
            },
            y: AnchorAxis::Point {
                at: pivot.y,
                offset: offset.y,
            },
            pivot,
            ..Default::default()
        }
    }
    fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            self.preview = None;
            self.pending_cancel = true;
            self.arrange_in_slot(Rect::from_min_max(
                drag.start_min,
                drag.start_min + self.bounds.size(),
            ));
        }
    }
    fn emit(&self, ctx: &mut EventContext<'_>, action: FloatingToolPanelAction) {
        let action = action.to_ui(self.id);
        ctx.emit_action_value(action.kind, action.value);
    }
    fn flush_cancel(&mut self, ctx: &mut EventContext<'_>) {
        if self.pending_cancel {
            self.pending_cancel = false;
            ctx.release_pointer();
            ctx.request_layout();
            self.emit(ctx, FloatingToolPanelAction::Cancelled);
            ctx.stop_propagation();
        }
    }
    fn motion(&mut self, ctx: &mut EventContext<'_>, position: Vec2) {
        let Some(mut drag) = self.drag else {
            return;
        };
        let delta = position - drag.pointer;
        drag.dragging |= delta.length_squared() >= 16.0;
        self.drag = Some(drag);
        if !drag.dragging {
            return;
        }
        let size = self.bounds.size();
        let min = self.basis.map_or(drag.start_min + delta, |basis| {
            clamp_min(drag.start_min + delta, size, basis.rect)
        });
        let offset = self
            .basis
            .map_or(drag.offset + min - drag.start_min, |basis| {
                min - basis.rect.min - multiply(basis.rect.size() - size, self.state.corner.pivot())
            });
        if self.preview == Some(offset) {
            return;
        }
        self.preview = Some(offset);
        self.arrange_in_slot(Rect::from_min_max(min, min + size));
        self.emit(ctx, FloatingToolPanelAction::Preview(offset));
        ctx.request_layout();
    }
}
fn multiply(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x * b.x, a.y * b.y)
}
fn finite(value: Vec2) -> bool {
    value.x.is_finite() && value.y.is_finite()
}
fn contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.y >= rect.min.y && point.x <= rect.max.x && point.y <= rect.max.y
}
fn clamp_min(min: Vec2, size: Vec2, viewport: Rect) -> Vec2 {
    // Oversized tools keep their leading handle reachable; body scrolling belongs to the supplied body.
    let remaining = viewport.size() - size;
    let max = viewport.min + Vec2::new(remaining.x.max(0.0), remaining.y.max(0.0));
    Vec2::new(
        min.x.max(viewport.min.x).min(max.x),
        min.y.max(viewport.min.y).min(max.y),
    )
}
impl Widget for FloatingToolPanel {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        let body = if self.body.visibility().participates_in_layout() {
            self.body.preferred_size()
        } else {
            Vec2::ZERO
        };
        match self.state.direction {
            FloatingToolDirection::Horizontal => Vec2::new(body.x + HANDLE, body.y.max(HANDLE)),
            FloatingToolDirection::Vertical => Vec2::new(body.x.max(HANDLE), body.y + HANDLE),
        }
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(
            origin,
            origin + self.measure(LayoutConstraints::loose(max_size)),
        ));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        if !self.state.visible {
            return;
        }
        if let Some(edge) = self.edge {
            renderer.draw_rounded_rect_with_shadow(
                self.bounds,
                math::CornerRadii::same(7.),
                Some(self.background),
                Some(eui::StrokeStyle::new(edge, 1.)),
                Some(eui::frame::Shadow {
                    offset: Vec2::new(0., 3.),
                    spread: 0.,
                    blur: 10.,
                    color: self.shadow,
                }),
            );
        } else {
            renderer.draw_rect(self.bounds, Some(self.background), None);
        }
        renderer.push_clip(self.bounds);
        let center = (self.handle.min + self.handle.max) * 0.5;
        for step in [-1.0, 0.0, 1.0] {
            let shift = match self.state.direction {
                FloatingToolDirection::Horizontal => Vec2::new(0.0, step * 4.0),
                FloatingToolDirection::Vertical => Vec2::new(step * 4.0, 0.0),
            };
            renderer.draw_rect(
                Rect::from_min_max(
                    center + shift - Vec2::splat(1.0),
                    center + shift + Vec2::splat(1.0),
                ),
                Some(self.grip),
                None,
            );
        }
        renderer.push_clip(self.body_bounds);
        if self.body.visibility().is_visible() {
            renderer.render_widget(self.body.as_ref());
        }
        renderer.pop_clip();
        renderer.pop_clip();
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.layout_dirty {
            eui::WidgetInvalidation::Layout
        } else if self.dirty {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.body.mark_clean();
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.state.visible {
            visitor(self.body.as_ref());
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.state.visible {
            visitor(self.body.as_mut());
        }
    }
    fn apply_theme(&mut self, theme: &Theme) {
        let background = theme.palette.surface;
        let edge = (theme.mode == eui::ThemeMode::Dark).then_some(theme.palette.border);
        let grip = theme.palette.muted;
        let shadow = match theme.mode {
            eui::ThemeMode::Dark => Color32::from_rgba_unmultiplied(0, 0, 0, 62),
            eui::ThemeMode::Light => Color32::from_rgba_unmultiplied(0, 0, 0, 28),
        };
        if self.background != background
            || self.edge != edge
            || self.grip != grip
            || self.shadow != shadow
        {
            self.background = background;
            self.edge = edge;
            self.grip = grip;
            self.shadow = shadow;
            self.dirty = true;
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if self.pending_cancel {
            self.flush_cancel(ctx);
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) => {
                if pointer.kind == PointerEventKind::Cancel || !finite(pointer.position) {
                    self.cancel_drag();
                    self.flush_cancel(ctx);
                    return;
                }
                match pointer.kind {
                    PointerEventKind::Down
                        if self.enabled
                            && self.state.visible
                            && pointer.button == PointerButton::Primary
                            && self.drag.is_none()
                            && contains(self.handle, pointer.position) =>
                    {
                        self.drag = Some(Drag {
                            pointer: pointer.position,
                            start_min: self.bounds.min,
                            offset: Vec2::from(self.state.offset),
                            dragging: false,
                        });
                        ctx.capture_pointer();
                        ctx.request_focus();
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Move if self.drag.is_some() => {
                        self.motion(ctx, pointer.position);
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Up
                        if pointer.button == PointerButton::Primary && self.drag.is_some() =>
                    {
                        self.motion(ctx, pointer.position);
                        let Some(drag) = self.drag.take() else {
                            return;
                        };
                        ctx.release_pointer();
                        if drag.dragging {
                            let offset = self.preview.take().unwrap_or(drag.offset);
                            self.state.offset = [offset.x, offset.y];
                            self.emit(ctx, FloatingToolPanelAction::Committed(offset));
                        }
                        ctx.stop_propagation();
                    }
                    _ => {
                        ctx.stop_propagation();
                    }
                }
            }
            UiEventKind::Wheel(_) => ctx.stop_propagation(),
            UiEventKind::Key(key) if key.key == UiKey::Escape => {
                self.cancel_drag();
                self.flush_cancel(ctx);
            }
            UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out => {
                self.cancel_drag();
                self.flush_cancel(ctx);
            }
            _ => {}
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
            focus_policy: FocusPolicy::Strong,
            layout_support: LayoutSupport::Slot,
            visibility: {

        if self.state.visible {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        }
    
},
            enabled: self.enabled,
            blocks_disabled_descendants: true,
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

impl eui::WidgetSurface for FloatingToolPanel {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        self.measure(input.constraints)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        let extent = match self.state.direction {
            FloatingToolDirection::Horizontal => Vec2::new(HANDLE.min(rect.width()), rect.height()),
            FloatingToolDirection::Vertical => Vec2::new(rect.width(), HANDLE.min(rect.height())),
        };
        self.handle = Rect::from_min_max(rect.min, rect.min + extent);
        let start = match self.state.direction {
            FloatingToolDirection::Horizontal => Vec2::new(self.handle.max.x, rect.min.y),
            FloatingToolDirection::Vertical => Vec2::new(rect.min.x, self.handle.max.y),
        };
        self.body_bounds = Rect::from_min_max(start, rect.max);
        if self.body.visibility().participates_in_layout() {
            self.body.arrange_in_slot(self.body_bounds);
        }
        self.dirty = true;
        self.layout_dirty = false;
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.body_bounds)
    }
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.body.as_ref());
    }
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.body.as_mut());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{Label, PointerState, UiInput, UiScene};

    fn panel() -> FloatingToolPanel {
        FloatingToolPanel::new(Box::new(Label::new("Tools")))
    }
    #[test]
    fn shrink_preserves_preference_and_grow_restores_requested_position() {
        let mut panel = panel();
        let state = FloatingToolPanelState {
            offset: [180.0, 90.0],
            ..Default::default()
        };
        panel.restore(&state).unwrap();
        let viewport = WidgetId::new_v4();
        let large = Rect::from_min_max(Vec2::ZERO, Vec2::new(800.0, 500.0));
        panel.set_viewport(viewport, large, 0).unwrap();
        let original = panel.anchor_slot();
        panel
            .set_viewport(
                viewport,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(10.0)),
                0,
            )
            .unwrap();
        let small = panel
            .anchor_slot()
            .resolve(
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(10.0)),
                panel.preferred_size(),
            )
            .unwrap();
        assert_eq!(small.min, Vec2::ZERO);
        assert_eq!(panel.snapshot(), state);
        panel.set_viewport(viewport, large, 0).unwrap();
        assert_eq!(panel.anchor_slot(), original);
    }
    #[test]
    fn restore_rejects_invalid_before_mutation_and_direction_keeps_body_identity() {
        let mut panel = panel();
        let original = panel.snapshot();
        for state in [
            FloatingToolPanelState {
                version: 2,
                ..original
            },
            FloatingToolPanelState {
                offset: [f32::NAN, 0.0],
                ..original
            },
        ] {
            assert!(panel.restore(&state).is_err());
            assert_eq!(panel.snapshot(), original);
        }
        let body_id = panel.body.id();
        panel.set_direction(FloatingToolDirection::Vertical);
        panel.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(40.0, 70.0)));
        assert_eq!(panel.handle_bounds().height(), HANDLE);
        assert_eq!(panel.body.id(), body_id);
        panel.reset();
        assert_eq!(panel.snapshot(), original);
    }
    fn pointer(position: Vec2, down: bool, up: bool) -> UiInput {
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: !up,
                released: up,
            }),
            pointer_pressed: down,
            ..Default::default()
        }
    }
    fn update(scene: &mut UiScene, id: WidgetId, input: UiInput) -> Vec<FloatingToolPanelAction> {
        scene
            .update(Vec2::new(600.0, 400.0), input)
            .actions
            .iter()
            .filter_map(|action| FloatingToolPanelAction::from_ui(action, id))
            .collect()
    }
    #[test]
    fn routed_drag_survives_own_layout_and_commits_once() {
        let mut panel = panel();
        let id = panel.id();
        panel
            .set_viewport(
                WidgetId::new_v4(),
                Rect::from_min_max(Vec2::ZERO, Vec2::new(600.0, 400.0)),
                0,
            )
            .unwrap();
        let mut scene = UiScene::new(panel);
        update(&mut scene, id, UiInput::default());
        assert!(update(&mut scene, id, pointer(Vec2::new(4.0, 4.0), true, false)).is_empty());
        assert!(update(&mut scene, id, pointer(Vec2::new(6.0, 4.0), false, false)).is_empty());
        let first = update(&mut scene, id, pointer(Vec2::new(14.0, 4.0), false, false));
        assert!(matches!(
            first.as_slice(),
            [FloatingToolPanelAction::Preview(_)]
        ));
        let second = update(&mut scene, id, pointer(Vec2::new(24.0, 4.0), false, false));
        assert!(matches!(
            second.as_slice(),
            [FloatingToolPanelAction::Preview(_)]
        ));
        let release = update(&mut scene, id, pointer(Vec2::new(24.0, 4.0), false, true));
        assert_eq!(
            release
                .iter()
                .filter(|action| matches!(action, FloatingToolPanelAction::Committed(_)))
                .count(),
            1
        );
        assert!(update(&mut scene, id, pointer(Vec2::new(24.0, 4.0), false, true)).is_empty());
    }
    #[test]
    fn basis_change_cancels_but_child_rearrangement_does_not() {
        let mut panel = panel();
        let viewport = WidgetId::new_v4();
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(300.0, 200.0));
        panel.set_viewport(viewport, rect, 1).unwrap();
        panel.arrange_in_slot(Rect::from_min_max(
            Vec2::splat(12.0),
            Vec2::new(100.0, 40.0),
        ));
        panel.drag = Some(Drag {
            pointer: Vec2::splat(15.0),
            start_min: panel.bounds.min,
            offset: Vec2::splat(12.0),
            dragging: true,
        });
        panel.preview = Some(Vec2::splat(24.0));
        panel.arrange_in_slot(Rect::from_min_max(
            Vec2::splat(24.0),
            Vec2::new(112.0, 52.0),
        ));
        assert!(panel.is_dragging());
        assert!(!panel.set_viewport(viewport, rect, 1).unwrap());
        assert!(panel.set_viewport(viewport, rect, 2).unwrap());
        assert!(!panel.is_dragging());
        assert_eq!(panel.snapshot().offset, [12.0, 12.0]);
        assert_eq!(panel.bounds.min, Vec2::splat(12.0));
        assert!(panel.preview.is_none());
    }
    #[test]
    fn actions_reject_other_sources_and_nonfinite_offsets() {
        let id = WidgetId::new_v4();
        for action in [
            FloatingToolPanelAction::Preview(Vec2::splat(1.0)),
            FloatingToolPanelAction::Committed(Vec2::new(-4.0, 8.0)),
            FloatingToolPanelAction::Cancelled,
        ] {
            assert_eq!(
                FloatingToolPanelAction::from_ui(&action.to_ui(id), id),
                Some(action)
            );
            assert_eq!(
                FloatingToolPanelAction::from_ui(&action.to_ui(id), WidgetId::new_v4()),
                None
            );
        }
        assert!(
            FloatingToolPanelAction::from_ui(
                &FloatingToolPanelAction::Preview(Vec2::splat(f32::INFINITY)).to_ui(id),
                id
            )
            .is_none()
        );
    }
}
