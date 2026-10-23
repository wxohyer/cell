use std::any::Any;

use math::{Rect, Vec2};

use crate::{
    motion::MotionTheme,
    renderer::Renderer,
    style::Theme,
    widgets::overlay::{OverlayDescriptor, OverlayDismissReason},
};

use super::{
    PointerEventKind, UiEventPhase,
    event_context::EventContext,
    interaction::EventState,
    runtime_update::WidgetUpdate,
    state::{
        ActivationFocusPolicy, FocusPolicy, LayoutParticipation, WidgetSemantics, WidgetState,
        WidgetVisibility,
    },
    ui_event::{UiEvent, UiEventKind},
    widget_id::WidgetId,
};

/// Size range supplied by a parent during the measure pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutConstraints {
    pub min: Vec2,
    pub max: Vec2,
}

impl LayoutConstraints {
    pub fn new(min: Vec2, max: Vec2) -> Self {
        let min = Vec2::new(min.x.max(0.0), min.y.max(0.0));
        let max = Vec2::new(max.x.max(min.x), max.y.max(min.y));
        Self { min, max }
    }

    pub fn loose(max: Vec2) -> Self {
        Self::new(Vec2::ZERO, max)
    }

    pub fn tight(size: Vec2) -> Self {
        let size = Vec2::new(size.x.max(0.0), size.y.max(0.0));
        Self {
            min: size,
            max: size,
        }
    }

    pub fn constrain(self, size: Vec2) -> Vec2 {
        let size = Vec2::new(
            if size.x.is_finite() {
                size.x.max(0.0)
            } else {
                self.min.x
            },
            if size.y.is_finite() {
                size.y.max(0.0)
            } else {
                self.min.y
            },
        );
        Vec2::new(
            size.x.clamp(self.min.x, self.max.x),
            size.y.clamp(self.min.y, self.max.y),
        )
    }

    /// Removes symmetric padding while preserving normalized min/max bounds.
    pub fn deflate(self, padding: Vec2) -> Self {
        let padding = Vec2::new(
            if padding.x.is_finite() {
                padding.x.max(0.0)
            } else {
                0.0
            },
            if padding.y.is_finite() {
                padding.y.max(0.0)
            } else {
                0.0
            },
        );
        let delta = padding * 2.0;
        Self::new(
            Vec2::new(
                (self.min.x - delta.x).max(0.0),
                (self.min.y - delta.y).max(0.0),
            ),
            Vec2::new(
                (self.max.x - delta.x).max(0.0),
                (self.max.y - delta.y).max(0.0),
            ),
        )
    }
}

/// The minimum work required to make a widget's current state visible.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum WidgetInvalidation {
    /// Cached layout and paint output remain valid.
    #[default]
    Clean,
    /// Geometry must be regenerated, but existing bounds remain valid.
    Paint,
    /// Preferred sizes or arranged bounds may have changed.
    Layout,
}

/// Whether an inline surface or only its descendants participate in hit testing.
/// This is independent of visibility and enabled state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HitTestBehavior {
    #[default]
    SelfAndChildren,
    ChildrenOnly,
    None,
}

impl WidgetInvalidation {
    pub fn needs_paint(self) -> bool {
        self >= Self::Paint
    }

    pub fn needs_layout(self) -> bool {
        self >= Self::Layout
    }
}

/// 所有 UI 控件必须实现的基础接口。
pub trait Widget: Any {
    /// Returns the concrete Rust type used to name diagnostics and exported nodes.
    fn type_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
    /// Returns the editor state used to validate deferred clipboard edits.
    fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        None
    }
    /// Retires transient editing before a programmatic host transition. Text
    /// widgets may suppress one ensuing blur commit; ordinary user blur is unchanged.
    /// Does not produce actions or change the declared submit policy.
    fn retire_text_edit_session(&mut self, _suppress_blur_once: bool) {}
    /// Applies a confirmed write/read only while the captured edit revision is valid.
    fn apply_clipboard_edit(&mut self, _edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        None
    }
    /// Notifies composite ancestors after a deferred clipboard edit of a child.
    /// This must not replay the original input event or apply the edit again.
    fn descendant_clipboard_edited(&mut self, _source: WidgetId) -> WidgetUpdate {
        WidgetUpdate::default()
    }
    /// Synchronizes a composite after an accessibility value edit or selection of a child.
    fn descendant_semantics_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        self.descendant_clipboard_edited(source)
    }
    /// Synchronizes a composite after an explicit semantic clear of a child.
    /// An empty SetValue remains an ordinary edit. Existing composites retain
    /// their previous semantic-edit notification through this default.
    fn descendant_semantics_cleared(&mut self, source: WidgetId) -> WidgetUpdate {
        self.descendant_semantics_edited(source)
    }
    /// Called only after the host confirms copying this captured text.
    fn clipboard_copy_completed(&mut self, _text: &str) -> WidgetUpdate {
        WidgetUpdate::default()
    }
    /// 控件唯一标识。
    fn id(&self) -> WidgetId;
    /// 返回在理想情况下的尺寸，用于布局。
    fn preferred_size(&self) -> Vec2;
    /// Measures desired size without assigning final coordinates.
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }
    /// Explicit opt-in to exact slot arrangement. Legacy widgets retain their
    /// intrinsic layout behavior until they implement this contract.
    fn layout_support(&self) -> crate::layout::LayoutSupport {
        crate::layout::LayoutSupport::LegacyIntrinsic
    }
    /// Measures using known dimensions supplied by the parent slot resolver.
    /// Parents validate the context before calling this method.
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            return Vec2::ZERO;
        }
        self.measure(input.constraints)
    }
    /// Assigns a resolved slot rectangle. Slot-capable implementations must
    /// retain this rectangle as their actual bounds, including hit geometry.
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.arrange(rect);
    }
    /// 根据父布局给出的矩形重新计算自身与子控件位置。
    fn layout(&mut self, origin: Vec2, max_size: Vec2);
    /// Assigns the final rectangle produced by the parent arrange pass.
    fn arrange(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    /// Whether this widget consumes a slot in a flow/grid layout.
    fn layout_participation(&self) -> LayoutParticipation {
        LayoutParticipation::Flow
    }
    /// 控件在画布上的实际矩形。
    fn bounds(&self) -> Rect;
    /// Common visibility used consistently by layout, paint, input, focus, and semantics.
    fn visibility(&self) -> WidgetVisibility {
        WidgetVisibility::Visible
    }
    /// Whether the widget can currently respond to user interaction.
    fn is_enabled(&self) -> bool {
        true
    }
    /// 将绘制命令写入渲染器。
    fn render(&self, renderer: &mut Renderer);
    /// Describes a visible portal/overlay owned by this widget, if any.
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        None
    }
    /// Visible inline trigger for this overlay, in the owner's retained coordinates.
    ///
    /// Scene translates and clips this rectangle against ancestor hit boundaries.
    /// Pointer presses here keep the popup open and route through the real child
    /// path. This does not enlarge popup bounds or change pointer blocking.
    fn overlay_trigger_bounds(&self) -> Option<Rect> {
        None
    }
    /// Additional retained roots allowed by this overlay's modal focus scope.
    /// The owner subtree is always included. Only visible `focus_scope` overlays
    /// use these roots; a higher modal scope replaces the entire allowed set.
    /// External roots inside another visible modal scope are rejected.
    /// Roots affect focus, keyboard contexts, capture validity and accessibility,
    /// while pointer blocking continues to use the overlay descriptor's bounds.
    fn overlay_focus_roots(&self) -> &[WidgetId] {
        &[]
    }
    /// Applies a dismissal selected by the global Overlay Manager.
    ///
    /// Returning `None` means this widget does not own a dismissible overlay.
    fn dismiss_overlay(&mut self, _reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        None
    }
    /// Paints the detached overlay portion. Inline widgets keep `render` separate.
    fn render_overlay(&self, renderer: &mut Renderer) {
        self.render(renderer);
    }
    /// Supplies the scene viewport used to place detached overlays.
    ///
    /// The scene calls this after layout. Widgets without detached content can
    /// keep the default no-op implementation.
    fn prepare_overlay(&mut self, _viewport: Rect) {}
    /// Opt a detached anchored popup into the full scene's available bounds.
    /// Coordinates remain local to its owner (including any scroll translation).
    /// This affects popup placement, not whether the whole widget is a portal.
    fn overlay_escapes_parent_clip(&self) -> bool {
        false
    }
    /// Declares this widget's visible icons before the renderer borrows the atlas.
    fn collect_icon_requests(&self, _collector: &mut crate::IconRequestCollector) {}
    /// Returns the logical caret rectangle used by the platform IME candidate window.
    fn ime_cursor_rect(&self) -> Option<Rect> {
        None
    }
    /// 控件当前是否需要重新生成几何。
    fn is_dirty(&self) -> bool;
    /// Describes invalidation owned by this node, excluding descendants.
    fn invalidation(&self) -> WidgetInvalidation {
        if self.is_dirty() {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }
    /// 渲染完成后清除脏标记。
    fn mark_clean(&mut self);
    /// Visits active structural children in paint order.
    fn visit_children(&self, _visitor: &mut dyn FnMut(&dyn Widget)) {}
    /// Visits active structural children in paint order.
    fn visit_children_mut(&mut self, _visitor: &mut dyn FnMut(&mut dyn Widget)) {}
    /// Visits every owned child, including inactive pages used by ID lookup.
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.visit_children(visitor);
    }
    /// Mutable counterpart of [`Widget::visit_all_children`].
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.visit_children_mut(visitor);
    }
    /// Returns true while this node requires another frame without new input.
    fn needs_frame(&self) -> bool {
        false
    }
    /// Whether this node participates in sequential keyboard focus navigation.
    fn is_focusable(&self) -> bool {
        false
    }
    /// Declares how the widget participates in pointer and sequential focus.
    fn focus_policy(&self) -> FocusPolicy {
        if self.is_focusable() {
            FocusPolicy::Strong
        } else {
            FocusPolicy::None
        }
    }
    /// Stable ordering key used before structural paint order during Tab navigation.
    fn tab_index(&self) -> i32 {
        0
    }
    /// An open overlay may own keyboard/text commands without transferring the
    /// logical editor focus. Only eligible overlays inside the active modal roots
    /// are considered. Focus-scope owners retain normal descendant keyboard routing.
    fn captures_overlay_keyboard(&self) -> bool {
        false
    }

    /// Retain the current editor focus while activating this action. Does not
    /// disable Tab navigation or explicit programmatic/accessibility Focus.
    fn activation_focus_policy(&self) -> ActivationFocusPolicy {
        ActivationFocusPolicy::Default
    }

    /// Whether this node currently participates in pointer hit testing.
    fn hit_test_visible(&self) -> bool {
        true
    }
    fn hit_test_behavior(&self) -> HitTestBehavior {
        HitTestBehavior::SelfAndChildren
    }
    /// New local tool layers may block disabled controls without dispatching
    /// input to them. Legacy trees keep their previous pass-through behavior.
    fn blocks_disabled_descendants(&self) -> bool {
        false
    }
    /// Returns platform-neutral accessibility information for this widget.
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::default()
    }
    /// Explicit opt-in for bounded observers. Never call allocating legacy
    /// semantics as a fallback: unknown/custom widgets remain inaccessible.
    fn bounded_semantics(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Err(crate::SemanticsSnapshotError::UnsupportedWidget)
    }
    /// Constant-time structural slot indexing in retained child order. Inactive
    /// slots may return None; every slot is charged before iteration.
    /// Ancestors may opt in without exposing
    /// their own semantics. None explicitly refuses bounded traversal.
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        None
    }
    fn bounded_semantics_child(&self, _index: usize) -> Option<&dyn Widget> {
        None
    }
    fn bounded_semantics_child_mut(&mut self, _index: usize) -> Option<&mut dyn Widget> {
        None
    }
    /// Additional clip for one bounded child slot, in the parent's retained
    /// coordinate space (before `children_translation`). Constant-time and
    /// read-only; None adds no clip. Empty clips mean no visible child pixels.
    /// Consumers must validate the slot against `bounded_semantics_child_count`
    /// first. This does not declare another scroll viewport or change routing.
    fn bounded_semantics_child_clip(&self, _index: usize) -> Option<Rect> {
        None
    }
    fn bounded_select_options(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<Vec<crate::SemanticsSelectOption>, crate::SemanticsSnapshotError> {
        Ok(Vec::new())
    }
    /// Stable virtual rows/tabs/items owned by this widget. Retained children are
    /// added by the scene separately; do not duplicate them in this list.
    fn semantics_children(&self) -> Vec<super::state::SemanticsNode> {
        Vec::new()
    }
    /// Handles an advertised semantic command using the widget's normal action
    /// helpers. None allows the scene's shared focus/activation routing fallback.
    fn perform_semantics_action(
        &mut self,
        _target: WidgetId,
        _action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        None
    }
    /// Optional retained descendant that receives focus after this owner's semantic
    /// action. Scene validates visibility, enabled state, ancestry and focus scope.
    fn semantics_focus_target(&self) -> Option<WidgetId> {
        None
    }
    /// Returns the common state consumed by scene services without downcasting.
    fn widget_state(&self) -> WidgetState {
        WidgetState {
            id: self.id(),
            bounds: self.bounds(),
            visibility: self.visibility(),
            layout_participation: self.layout_participation(),
            enabled: self.is_enabled(),
            hit_test_visible: self.hit_test_visible(),
            invalidation: self.invalidation(),
            focus_policy: self.focus_policy(),
            activation_focus_policy: self.activation_focus_policy(),
            tab_index: self.tab_index(),
            semantics: self.semantics(),
        }
    }
    /// Optional clip restricting which part of the node can route hits to children.
    fn hit_test_children_clip(&self) -> Option<Rect> {
        None
    }
    /// Paint-space translation applied to descendants without changing their
    /// retained layout geometry. Scroll containers use this to move a subtree
    /// without re-running child measure or layout.
    fn children_translation(&self) -> Vec2 {
        Vec2::ZERO
    }
    /// Lets node-owned chrome (splitters, tab bars) win before child traversal.
    fn captures_pointer_before_children(&self, _position: Vec2) -> bool {
        false
    }
    /// Applies the normalized state for one routed event and emits widget-independent output.
    fn apply_event_state(
        &mut self,
        _interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        WidgetUpdate::default()
    }
    /// Advances animations and timers without replaying input for routed widgets.
    fn update_frame(&mut self, _delta_seconds: f32, _motion_theme: MotionTheme) -> WidgetUpdate {
        WidgetUpdate::default()
    }
    /// Applies a logical-pixel scroll delta when this widget can consume it.
    /// Whether this arranged widget can receive wheel input. This is a read-only
    /// capability query; it must not consume a delta or change scroll position.
    fn accepts_wheel_input(&self) -> bool {
        false
    }
    /// Position-aware wheel admission for chrome that occupies only part of a widget.
    /// The position uses this widget's arranged coordinate space.
    fn accepts_wheel_input_at(&self, _position: Vec2) -> bool {
        self.accepts_wheel_input()
    }
    fn handle_scroll(&mut self, _delta: Vec2) -> bool {
        false
    }
    /// Applies runtime theme roles owned by this widget.
    fn apply_theme(&mut self, _theme: &Theme) {}
    /// 允许向下转型。
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    /// Handles one routed event through the shared normalization path.
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Pointer(pointer) = &event.kind
        {
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state(interaction, 0.0, ctx.motion_theme());
            ctx.apply_widget_update(update);
        }
    }
}

/// 简化 Box<dyn Widget> 的类型别名。
pub type WidgetRef = Box<dyn Widget>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_constraints_normalize_and_constrain_each_axis() {
        let constraints = LayoutConstraints::new(Vec2::new(20.0, 10.0), Vec2::new(5.0, 40.0));
        assert_eq!(constraints.min, Vec2::new(20.0, 10.0));
        assert_eq!(constraints.max, Vec2::new(20.0, 40.0));
        assert_eq!(
            constraints.constrain(Vec2::new(100.0, 0.0)),
            Vec2::new(20.0, 10.0)
        );

        let tight = LayoutConstraints::tight(Vec2::new(64.0, 32.0));
        assert_eq!(tight.constrain(Vec2::ZERO), Vec2::new(64.0, 32.0));

        let inner = LayoutConstraints::new(Vec2::new(20.0, 12.0), Vec2::new(100.0, 80.0))
            .deflate(Vec2::new(8.0, 10.0));
        assert_eq!(inner.min, Vec2::new(4.0, 0.0));
        assert_eq!(inner.max, Vec2::new(84.0, 60.0));
        assert_eq!(
            constraints.constrain(Vec2::new(f32::NAN, f32::INFINITY)),
            constraints.min
        );
    }
}
