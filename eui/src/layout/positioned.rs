//! 局部堆叠布局；子节点与父容器拥有的 Slot 一同移动。

use crate::widgets::widget::WidgetSurface;
use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    HitTestBehavior, LayoutConstraints, LayoutParticipation, Renderer, Widget, WidgetId, WidgetRef,
};

use super::{
    Align, AnchorAxis, AnchorSlot, Insets, ItemLayout, LayoutError, LayoutLength, LayoutSupport,
    MeasureInput, OverlaySlot,
};

/// 局部定位容器的几何策略。
pub trait PositionedSlot: Copy + 'static {
    fn validate(&self) -> Result<(), LayoutError>;
    fn item(&self) -> ItemLayout;
    fn resolve(&self, parent: Rect, intrinsic: Vec2) -> Result<Rect, LayoutError>;
    fn fixed_axes(&self) -> [bool; 2];
    fn contributes_intrinsic() -> bool;
}

impl PositionedSlot for AnchorSlot {
    fn validate(&self) -> Result<(), LayoutError> {
        AnchorSlot::validate(self)
    }
    fn item(&self) -> ItemLayout {
        self.item
    }
    fn resolve(&self, parent: Rect, intrinsic: Vec2) -> Result<Rect, LayoutError> {
        AnchorSlot::resolve(self, parent, intrinsic)
    }
    fn fixed_axes(&self) -> [bool; 2] {
        [
            self.item.size.width != LayoutLength::Auto
                || matches!(self.x, AnchorAxis::Stretch { .. }),
            self.item.size.height != LayoutLength::Auto
                || matches!(self.y, AnchorAxis::Stretch { .. }),
        ]
    }
    fn contributes_intrinsic() -> bool {
        false
    }
}

impl PositionedSlot for OverlaySlot {
    fn validate(&self) -> Result<(), LayoutError> {
        OverlaySlot::validate(self)
    }
    fn item(&self) -> ItemLayout {
        self.item
    }
    fn resolve(&self, parent: Rect, intrinsic: Vec2) -> Result<Rect, LayoutError> {
        OverlaySlot::resolve(self, parent, intrinsic)
    }
    fn fixed_axes(&self) -> [bool; 2] {
        [
            self.item.size.width != LayoutLength::Auto || self.horizontal == Align::Stretch,
            self.item.size.height != LayoutLength::Auto || self.vertical == Align::Stretch,
        ]
    }
    fn contributes_intrinsic() -> bool {
        true
    }
}

/// 局部定位容器拥有的子控件与父侧 Slot，重排和移出时作为同一项处理。
struct PositionedChild<S> {
    widget: WidgetRef,
    slot: S,
}

/// AnchorPanel 与 OverlayPanel 共享的子节点所有权、遍历与裁剪实现。
pub struct PositionedPanel<S: PositionedSlot> {
    id: WidgetId,
    children: Vec<PositionedChild<S>>,
    padding: Insets,
    bounds: Rect,
    content: Rect,
    hit_behavior: HitTestBehavior,
    dirty: bool,
    last_error: Option<LayoutError>,
}

/// 在内容区中按点锚或拉伸锚放置子节点。
pub type AnchorPanel = PositionedPanel<AnchorSlot>;
/// 在同一内容区堆叠子节点，不创建全局 Portal。
pub type OverlayPanel = PositionedPanel<OverlaySlot>;

impl<S: PositionedSlot> Default for PositionedPanel<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: PositionedSlot> PositionedPanel<S> {
    /// 创建空局部定位容器，默认只让子节点参与命中。
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            padding: Insets::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            hit_behavior: HitTestBehavior::ChildrenOnly,
            dirty: true,
            last_error: None,
        }
    }

    /// 校验 Slot 和子节点支持能力后，接管控件及其父侧定位策略。
    pub fn add_child(&mut self, widget: WidgetRef, slot: S) -> Result<WidgetId, LayoutError> {
        slot.validate()?;
        Self::validate_support(widget.as_ref(), &slot)?;
        let id = widget.id();
        if self.children.iter().any(|child| child.widget.id() == id) {
            return Err(LayoutError::new("child", "duplicate widget ID"));
        }
        self.children.push(PositionedChild { widget, slot });
        self.dirty = true;
        Ok(id)
    }

    /// 包装 typed 控件后走同一 Slot 校验和添加路径。
    pub fn push<W: Widget + 'static>(
        &mut self,
        widget: W,
        slot: S,
    ) -> Result<WidgetId, LayoutError> {
        self.add_child(Box::new(widget), slot)
    }

    pub fn children(&self) -> impl DoubleEndedIterator<Item = &WidgetRef> {
        self.children.iter().map(|child| &child.widget)
    }

    pub fn slot(&self, id: WidgetId) -> Option<&S> {
        self.children
            .iter()
            .find(|child| child.widget.id() == id)
            .map(|child| &child.slot)
    }

    /// 非法修改在写入前被拒绝，保留上次成功值。
    pub fn set_slot(&mut self, id: WidgetId, slot: S) -> Result<bool, LayoutError> {
        slot.validate()?;
        let Some(child) = self
            .children
            .iter_mut()
            .find(|child| child.widget.id() == id)
        else {
            return Ok(false);
        };
        Self::validate_support(child.widget.as_ref(), &slot)?;
        child.slot = slot;
        self.dirty = true;
        Ok(true)
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.dirty = true;
        self.children
            .iter_mut()
            .find(|child| child.widget.id() == id)
            .map(|child| child.widget.as_mut())
    }

    /// 同时移出控件及其 Slot，保留调用者可复用的节点身份并使布局失效。
    pub fn remove_child(&mut self, id: WidgetId) -> Option<(WidgetRef, S)> {
        let index = self
            .children
            .iter()
            .position(|child| child.widget.id() == id)?;
        self.dirty = true;
        let child = self.children.remove(index);
        Some((child.widget, child.slot))
    }

    /// 移动已有子节点与 Slot 的顺序，保留控件本地状态。
    pub fn reorder_child(&mut self, id: WidgetId, index: usize) -> bool {
        let Some(previous) = self
            .children
            .iter()
            .position(|child| child.widget.id() == id)
        else {
            return false;
        };
        let child = self.children.remove(previous);
        self.children.insert(index.min(self.children.len()), child);
        self.dirty = true;
        true
    }

    /// 校验并替换四边留白；失败不修改现有布局。
    pub fn set_padding(&mut self, padding: Insets) -> Result<(), LayoutError> {
        padding.validate()?;
        self.padding = padding;
        self.dirty = true;
        Ok(())
    }
    pub fn padding(&self) -> Insets {
        self.padding
    }
    pub fn content_rect(&self) -> Rect {
        self.content
    }
    pub fn last_layout_error(&self) -> Option<&LayoutError> {
        self.last_error.as_ref()
    }
    /// 设置局部容器自身/子节点的命中策略，不创建全局浮层。
    pub fn set_hit_test_behavior(&mut self, behavior: HitTestBehavior) {
        self.hit_behavior = behavior;
        self.dirty = true;
    }

    fn validate_support(widget: &dyn Widget, slot: &S) -> Result<(), LayoutError> {
        if widget.layout_support() == LayoutSupport::LegacyIntrinsic
            && (slot.fixed_axes().into_iter().any(|fixed| fixed)
                || slot.item().limits != super::SizeLimits::default())
        {
            return Err(LayoutError::new(
                "slot",
                format!(
                    "{} does not support exact slot arrangement",
                    widget.type_name()
                ),
            ));
        }
        Ok(())
    }

    /// 在修改子节点前计算并验证完整定位计划；百分比和锚基于父内容框解析。
    pub fn arrange_checked(&mut self, rect: Rect) -> Result<(), LayoutError> {
        let content = self.padding.inset_rect(rect)?;
        let mut positions = Vec::with_capacity(self.children.len());
        for child in &self.children {
            if !child.widget.visibility().participates_in_layout() {
                positions.push(None);
                continue;
            }
            Self::validate_support(child.widget.as_ref(), &child.slot)?;
            if child.widget.layout_support() == LayoutSupport::LegacyIntrinsic {
                positions.push(Some(
                    child.slot.resolve(content, child.widget.preferred_size())?,
                ));
                continue;
            }
            let initial = child
                .widget
                .measure_with(MeasureInput::loose(content.size()));
            let first = child.slot.resolve(content, initial)?;
            // 宽度确定后，对换行内容做一次受限重测。
            // Slot 最小尺寸可超过父区域：子约束采用自身解析宽度，父级仍按自身边界裁剪。
            let fixed = child.slot.fixed_axes();
            let input = MeasureInput {
                constraints: LayoutConstraints::new(
                    Vec2::new(first.width(), if fixed[1] { first.height() } else { 0.0 }),
                    Vec2::new(
                        first.width(),
                        if fixed[1] {
                            first.height()
                        } else {
                            content.height()
                        },
                    ),
                ),
                known_outer_size: [Some(first.width()), fixed[1].then_some(first.height())],
            };
            input.validate()?;
            let intrinsic = child.widget.measure_with(input);
            positions.push(Some(
                child
                    .slot
                    .resolve(content, Vec2::new(first.width(), intrinsic.y))?,
            ));
        }
        self.bounds = rect;
        self.content = content;
        for (child, position) in self.children.iter_mut().zip(positions) {
            if let Some(position) = position {
                child.widget.arrange_in_slot(position);
            }
        }
        self.last_error = None;
        self.dirty = true;
        Ok(())
    }
}

impl<S: PositionedSlot> Widget for PositionedPanel<S> {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.measure_with(MeasureInput::loose(Vec2::splat(f32::INFINITY)))
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        self.measure_with(MeasureInput {
            constraints,
            known_outer_size: [None, None],
        })
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + max_size));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.push_clip(self.content);
        for child in &self.children {
            if child.widget.visibility().is_visible() {
                renderer.render_widget(child.widget.as_ref());
            }
        }
        renderer.pop_clip();
    }
    fn invalidation(&self) -> crate::WidgetInvalidation {
        if self.dirty {
            crate::WidgetInvalidation::Layout
        } else {
            crate::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
            child.widget.mark_clean();
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for child in &self.children {
            visitor(child.widget.as_ref());
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for child in &mut self.children {
            visitor(child.widget.as_mut());
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            hit_test_behavior: self.hit_behavior,
            blocks_disabled_descendants: true,
            paint_affects_descendant_surfaces: {

        // The renderer sees the current content clip before it can sample a
        // child surface. This container supplies no other child paint state.
        false
    
},
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl<S: PositionedSlot> crate::widgets::widget::BoundedSemanticsWidget for PositionedPanel<S> {
    fn bounded_semantics(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<crate::WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(crate::WidgetSemantics::default())
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(self.children.len())
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        self.children.get(index).map(|child| child.widget.as_ref())
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if let Some(child) = self.children.get_mut(index) {
            Some(child.widget.as_mut())
        } else {
            None
        }
    }
}

impl<S: PositionedSlot> crate::widgets::widget::WidgetSurface for PositionedPanel<S> {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            return Vec2::ZERO;
        }
        let mut size = Vec2::ZERO;
        if S::contributes_intrinsic() {
            let padding = self.padding.total();
            let max = Vec2::new(
                (input.constraints.max.x - padding.x).max(0.0),
                (input.constraints.max.y - padding.y).max(0.0),
            );
            for child in &self.children {
                if !child.widget.visibility().participates_in_layout()
                    || child.widget.layout_participation() == LayoutParticipation::Overlay
                {
                    continue;
                }
                let item = child.slot.item();
                let margin = item.margin.total();
                let lengths = [item.size.width, item.size.height];
                let fixed = child.slot.fixed_axes();
                let mut known = [None, None];
                for axis in 0..2 {
                    let basis =
                        input.known_outer_size[axis].map(|value| (value - padding[axis]).max(0.0));
                    known[axis] = match lengths[axis] {
                        LayoutLength::Pixels(value) => Some(value),
                        LayoutLength::Percent(value) => basis.map(|basis| basis * value),
                        LayoutLength::Auto if fixed[axis] => {
                            basis.map(|basis| (basis - margin[axis]).max(0.0))
                        }
                        LayoutLength::Auto => None,
                    }
                    .map(|value| {
                        value
                            .max(item.limits.min[axis])
                            .min(item.limits.max[axis].unwrap_or(f32::INFINITY))
                    });
                }
                let child_input = MeasureInput {
                    constraints: LayoutConstraints::new(
                        Vec2::new(known[0].unwrap_or(0.0), known[1].unwrap_or(0.0)),
                        Vec2::new(known[0].unwrap_or(max.x), known[1].unwrap_or(max.y)),
                    ),
                    known_outer_size: known,
                };
                let intrinsic = child.widget.measure_with(child_input);
                let desired = Vec2::new(
                    known[0]
                        .unwrap_or(intrinsic.x)
                        .max(item.limits.min.x)
                        .min(item.limits.max[0].unwrap_or(f32::INFINITY)),
                    known[1]
                        .unwrap_or(intrinsic.y)
                        .max(item.limits.min.y)
                        .min(item.limits.max[1].unwrap_or(f32::INFINITY)),
                );
                let outer = desired + item.margin.total();
                size = Vec2::new(size.x.max(outer.x), size.y.max(outer.y));
            }
        }
        input.constraints.constrain(size + self.padding.total())
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if let Err(error) = self.arrange_checked(rect) {
            self.last_error = Some(error);
        }
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.content)
    }
}

#[cfg(test)]
mod tests {
    use crate::widgets::widget::WidgetSurface;
    use super::*;
    use crate::{
        Button, EventContext, PointerEventKind, PointerState, UiEvent, UiEventKind, UiEventPhase,
        UiInput, UiScene,
    };

    struct Surface {
        id: WidgetId,
        bounds: Rect,
        enabled: bool,
    }
    impl Surface {
        fn new(enabled: bool) -> Self {
            Self {
                id: Uuid::new_v4(),
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                enabled,
            }
        }
    }
    impl Widget for Surface {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(100.0, 60.0)
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + size);
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn mark_clean(&mut self) {}
        fn render(&self, _: &mut Renderer) {}
        fn handle_event(&mut self, _: &mut EventContext<'_>, _: &UiEvent) {}
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
            if false {
                crate::widgets::widget::WidgetInvalidation::Layout
            } else {
                crate::widgets::widget::WidgetInvalidation::Clean
            }
        }
        fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
            crate::widgets::widget::WidgetPolicy {
                layout_support: LayoutSupport::Slot,
                enabled: self.enabled,
                ..crate::widgets::widget::WidgetPolicy::DEFAULT
            }
        }
    }
    fn fill() -> OverlaySlot {
        OverlaySlot {
            horizontal: Align::Stretch,
            vertical: Align::Stretch,
            ..Default::default()
        }
    }
    fn click(scene: &mut UiScene, position: Vec2) -> crate::UiFrame {
        scene.update(
            Vec2::new(800.0, 600.0),
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        )
    }
    fn down_targets(frame: &crate::UiFrame) -> Vec<WidgetId> {
        frame.ui_events.iter().filter(|record| record.phase == UiEventPhase::Target && matches!(&record.event.kind, UiEventKind::Pointer(pointer) if pointer.kind==PointerEventKind::Down)).map(|record| record.widget).collect()
    }

    struct LegacyStub {
        id: WidgetId,
        bounds: Rect,
        preferred: Vec2,
    }
    impl LegacyStub {
        fn new(preferred: Vec2) -> Self {
            Self {
                id: Uuid::new_v4(),
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                preferred,
            }
        }
    }
    impl Widget for LegacyStub {
        fn id(&self) -> WidgetId { self.id }
        fn preferred_size(&self) -> Vec2 { self.preferred }
        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            let size = Vec2::new(
                self.preferred.x.min(max_size.x),
                self.preferred.y.min(max_size.y),
            );
            self.bounds = Rect::from_min_max(origin, origin + size);
        }
        fn bounds(&self) -> Rect { self.bounds }
        fn render(&self, _: &mut Renderer) {}
        fn invalidation(&self) -> crate::WidgetInvalidation { crate::WidgetInvalidation::Clean }
        fn mark_clean(&mut self) {}
        fn apply_theme(&mut self, _: &crate::Theme) {}
        fn as_any(&self) -> &dyn std::any::Any { self }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any { self }
    }

    #[test]
    fn legacy_auto_anchor_uses_intrinsic_size_when_parent_is_narrower() {
        let stub = LegacyStub::new(Vec2::new(180.0, 28.0));
        let preferred = stub.preferred_size();
        let mut panel = AnchorPanel::new();
        panel
            .push(
                stub,
                AnchorSlot {
                    x: AnchorAxis::Point {
                        at: 1.0,
                        offset: 0.0,
                    },
                    pivot: Vec2::new(1.0, 0.0),
                    ..Default::default()
                },
            )
            .unwrap();
        panel
            .arrange_checked(Rect::from_min_max(Vec2::ZERO, Vec2::new(30.0, 20.0)))
            .unwrap();
        let bounds = panel.children().next().unwrap().bounds();
        assert_eq!(bounds.size(), preferred);
        assert!((bounds.max.x - 30.0).abs() < 0.001);
    }

    #[test]
    fn legacy_limits_are_rejected_and_previous_slot_is_preserved() {
        let mut panel = AnchorPanel::new();
        let id = panel
            .push(LegacyStub::new(Vec2::new(120.0, 28.0)), AnchorSlot::default())
            .unwrap();
        let mut slot = AnchorSlot::default();
        slot.item.limits.min.x = 200.0;
        assert!(panel.set_slot(id, slot).is_err());
        assert_eq!(panel.slot(id), Some(&AnchorSlot::default()));
        slot.item.limits.min.x = 0.0;
        slot.item.limits.max[0] = Some(10.0);
        assert!(panel.push(LegacyStub::new(Vec2::new(120.0, 28.0)), slot).is_err());
    }

    #[test]
    fn disabling_ancestor_hit_testing_cancels_active_capture() {
        let mut panel = OverlayPanel::new();
        let id = panel.push(Button::new("Tool"), fill()).unwrap();
        let mut scene = UiScene::new(panel);
        assert_eq!(
            down_targets(&click(&mut scene, Vec2::new(20.0, 20.0))),
            vec![id]
        );
        scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<OverlayPanel>()
            .unwrap()
            .set_hit_test_behavior(HitTestBehavior::None);
        let frame = scene.update(
            Vec2::new(800.0, 600.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(30.0, 30.0),
                    pressed: true,
                    released: false,
                }),
                ..Default::default()
            },
        );
        assert!(frame.ui_events.iter().any(|event| event.widget == id
            && matches!(event.event.kind,
            UiEventKind::Pointer(pointer) if pointer.kind==PointerEventKind::Cancel)));
        assert!(!frame.ui_events.iter().any(|event| event.widget == id
            && matches!(event.event.kind,
            UiEventKind::Pointer(pointer) if pointer.kind==PointerEventKind::Move)));
    }

    #[test]
    fn overlay_measure_propagates_percentage_width_before_wrapped_auto_height() {
        let mut panel = OverlayPanel::new();
        panel.push(crate::Typography::paragraph(
            "The paragraph must measure its automatic height using its final assigned width."
        ), OverlaySlot {
            item: ItemLayout {
                size: super::super::LayoutSize {
                    width: LayoutLength::Percent(0.5), height: LayoutLength::Auto,
                }, ..Default::default()
            }, ..Default::default()
        }).unwrap();
        let measure = |width| {
            panel.measure_with(MeasureInput {
                constraints: LayoutConstraints::new(
                    Vec2::new(width, 0.0),
                    Vec2::new(width, f32::INFINITY),
                ),
                known_outer_size: [Some(width), None],
            })
        };
        let narrow = measure(240.0);
        let wide = measure(1200.0);
        assert!(narrow.y > wide.y);
        panel
            .arrange_checked(Rect::from_min_max(Vec2::ZERO, narrow))
            .unwrap();
        let child = panel.children().next().unwrap();
        assert_eq!(child.bounds().width(), 120.0);
        assert!((child.bounds().height() - narrow.y).abs() < 0.001);
    }

    #[test]
    fn anchor_panel_slot_changes_actual_button_bounds_after_resize() {
        let mut panel = AnchorPanel::new();
        let slot = AnchorSlot {
            item: ItemLayout {
                size: super::super::LayoutSize {
                    width: LayoutLength::Pixels(100.0),
                    height: LayoutLength::Pixels(80.0),
                },
                ..Default::default()
            },
            x: AnchorAxis::Point {
                at: 1.0,
                offset: -16.0,
            },
            y: AnchorAxis::Point {
                at: 0.0,
                offset: 16.0,
            },
            pivot: Vec2::new(1.0, 0.0),
        };
        let id = panel.push(Button::new("Action"), slot).unwrap();
        panel
            .arrange_checked(Rect::from_min_max(Vec2::ZERO, Vec2::new(800.0, 600.0)))
            .unwrap();
        assert_eq!(
            panel.child_mut(id).unwrap().bounds(),
            Rect::from_min_max(Vec2::new(684.0, 16.0), Vec2::new(784.0, 96.0))
        );
        panel
            .arrange_checked(Rect::from_min_max(Vec2::ZERO, Vec2::new(1000.0, 600.0)))
            .unwrap();
        assert_eq!(panel.child_mut(id).unwrap().bounds().min.x, 884.0);
    }

    #[test]
    fn invalid_slot_edit_preserves_previous_value() {
        let mut panel = AnchorPanel::new();
        let original = AnchorSlot::default();
        let id = panel.push(Button::new("Action"), original).unwrap();
        let mut invalid = original;
        invalid.item.size.width = LayoutLength::Percent(f32::NAN);
        assert!(panel.set_slot(id, invalid).is_err());
        assert_eq!(panel.slot(id), Some(&original));
    }

    #[test]
    fn slot_minimum_larger_than_parent_is_not_truncated_twice() {
        let mut panel = OverlayPanel::new();
        let mut slot = fill();
        slot.item.limits.min.x = 200.0;
        let id = panel.push(Button::new("Action"), slot).unwrap();
        panel
            .arrange_checked(Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 80.0)))
            .unwrap();
        assert_eq!(panel.bounds().width(), 100.0);
        assert_eq!(panel.child_mut(id).unwrap().bounds().width(), 200.0);
        assert_eq!(panel.hit_test_children_clip().unwrap().width(), 100.0);
    }

    #[test]
    fn local_overlay_empty_space_reaches_scene_content() {
        let mut root = OverlayPanel::new();
        let background = root.push(Surface::new(true), fill()).unwrap();
        let mut tools = AnchorPanel::new();
        let button = tools
            .push(Surface::new(true), AnchorSlot::default())
            .unwrap();
        root.push(tools, fill()).unwrap();
        let mut scene = UiScene::new(root);
        assert_eq!(
            down_targets(&click(&mut scene, Vec2::new(300.0, 300.0))),
            vec![background]
        );
        // 新场景中的新手势，避免复用背景捕获状态。
        scene.update(
            Vec2::new(800.0, 600.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(300.0, 300.0),
                    pressed: false,
                    released: true,
                }),
                ..Default::default()
            },
        );
        assert_eq!(
            down_targets(&click(&mut scene, Vec2::new(10.0, 10.0))),
            vec![button]
        );
    }

    #[test]
    fn disabled_tool_blocks_pointer_without_dispatching_to_ancestors() {
        let mut root = OverlayPanel::new();
        root.push(Surface::new(true), fill()).unwrap();
        let mut tools = AnchorPanel::new();
        tools
            .push(Surface::new(false), AnchorSlot::default())
            .unwrap();
        root.push(tools, fill()).unwrap();
        let mut scene = UiScene::new(root);
        let frame = click(&mut scene, Vec2::new(10.0, 10.0));
        assert!(frame.ui_events.iter().all(|record| !matches!(&record.event.kind,UiEventKind::Pointer(pointer) if pointer.kind==PointerEventKind::Down)));
    }

    #[test]
    fn reordering_moves_the_slot_with_its_widget() {
        let mut panel = AnchorPanel::new();
        let a = panel
            .push(Surface::new(true), AnchorSlot::default())
            .unwrap();
        let slot = AnchorSlot {
            x: AnchorAxis::Point {
                at: 0.0,
                offset: 80.0,
            },
            ..Default::default()
        };
        let b = panel.push(Surface::new(true), slot).unwrap();
        assert!(panel.reorder_child(a, 1));
        assert_eq!(
            panel.children().map(|child| child.id()).collect::<Vec<_>>(),
            vec![b, a]
        );
        assert_eq!(panel.slot(b), Some(&slot));
    }
}

#[cfg(test)]
mod wheel_regression {
    use super::*;
    #[test]
    fn disabled_surface_blocks_wheel_without_dispatch_or_panic() {
        let mut panel = OverlayPanel::new();
        let mut tool = crate::Button::new("Disabled");
        tool.set_enabled(false);
        panel
            .push(
                tool,
                OverlaySlot {
                    horizontal: Align::Stretch,
                    vertical: Align::Stretch,
                    ..Default::default()
                },
            )
            .unwrap();
        let mut scene = crate::UiScene::new(panel);
        let frame = scene.update(
            Vec2::new(200.0, 100.0),
            crate::UiInput {
                pointer: Some(crate::PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: false,
                    released: false,
                }),
                scroll_delta: Vec2::new(0.0, 10.0),
                ..Default::default()
            },
        );
        assert!(
            !frame
                .ui_events
                .iter()
                .any(|event| matches!(event.event.kind, crate::UiEventKind::Wheel(_)))
        );
    }
}
