//! `VBox` 与 `HBox` 共用的线性布局实现。
//!
//! 算法沿主轴依次放置子节点，交叉轴使用父容器提供的可用空间，最后根据实际
//! 放置结果计算自身边界。

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    layout::metrics,
    renderer::Renderer,
    widgets::widget::{LayoutConstraints, LayoutParticipation, Widget, WidgetId, WidgetRef},
};

use super::{
    linear_slot::{LinearDistribution, LinearSlot, distribute_grow},
    slot::{Align, Insets, LayoutError, LayoutLength, MeasureInput},
};

/// 共享线性容器的主轴方向，统一水平与垂直布局算法。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Orientation {
    Vertical,
    Horizontal,
}

/// 线性布局规划阶段的单项候选，关联原子节点索引、可选 Slot 和已解析轴尺寸。
struct FlowItem {
    index: usize,
    slot: Option<LinearSlot>,
    size: Vec2,
    known: [Option<f32>; 2],
    first_measure_axes: [Option<f32>; 2],
}

struct MeasuredPlan {
    max: Vec2,
    basis: [Option<f32>; 2],
    dependent_axes: [bool; 2],
    items: Vec<FlowItem>,
}

type MeasuredPlans = HashMap<WidgetId, MeasuredPlan>;

thread_local! {
    static MEASURED_PLANS: RefCell<Option<MeasuredPlans>> = const { RefCell::new(None) };
}

/// Geometry plans live for one synchronous root layout. Nested scenes get
/// their own scope so their font context and child identities stay isolated.
pub(crate) fn with_linear_layout_plans<R>(layout: impl FnOnce() -> R) -> R {
    struct Restore(Option<MeasuredPlans>);
    impl Drop for Restore {
        fn drop(&mut self) {
            MEASURED_PLANS.with(|plans| plans.replace(self.0.take()));
        }
    }
    let previous = MEASURED_PLANS.with(|plans| plans.replace(Some(HashMap::new())));
    let _restore = Restore(previous);
    layout()
}

impl FlowItem {
    /// 同一次规划中，只有解析后的轴约束改变时，换行高度才需要重测。
    fn measure_at_final_width(&mut self, child: &dyn Widget, max: Vec2) -> Result<(), LayoutError> {
        let axes = [Some(self.size.x), self.known[1]];
        if axes != self.first_measure_axes {
            let measured = measure_item(child, self, max, axes)?;
            if self.known[1].is_none() {
                self.size.y = self.limit(1, measured.y);
            }
        }
        Ok(())
    }

    fn margin_start(&self, axis: usize) -> f64 {
        self.slot.map_or(0.0, |slot| {
            f64::from(if axis == 0 {
                slot.item.margin.left
            } else {
                slot.item.margin.top
            })
        })
    }
    fn margin_end(&self, axis: usize) -> f64 {
        self.slot.map_or(0.0, |slot| {
            f64::from(if axis == 0 {
                slot.item.margin.right
            } else {
                slot.item.margin.bottom
            })
        })
    }
    fn margin_total(&self, axis: usize) -> f64 {
        self.margin_start(axis) + self.margin_end(axis)
    }
    fn limit(&self, axis: usize, value: f32) -> f32 {
        self.slot.map_or(value, |slot| {
            value
                .max(slot.item.limits.min[axis])
                .min(slot.item.limits.max[axis].unwrap_or(f32::INFINITY))
        })
    }
}

fn gap_total(spacing: f32, count: usize) -> f64 {
    f64::from(spacing) * count.saturating_sub(1) as f64
}

fn finite(value: f64, field: &str) -> Result<f32, LayoutError> {
    if value.is_finite() && value >= -f64::from(f32::MAX) && value <= f64::from(f32::MAX) {
        Ok(value as f32)
    } else {
        Err(LayoutError::new(field, "result is not representable"))
    }
}

fn validate_measured(size: Vec2) -> Result<(), LayoutError> {
    if size.x.is_finite() && size.y.is_finite() && size.x >= 0.0 && size.y >= 0.0 {
        Ok(())
    } else {
        Err(LayoutError::new(
            "child.measure",
            "must return a finite nonnegative size",
        ))
    }
}

fn measure_item(
    child: &dyn Widget,
    item: &FlowItem,
    max: Vec2,
    known: [Option<f32>; 2],
) -> Result<Vec2, LayoutError> {
    let limits = item.slot.unwrap_or_default().item.limits;
    let mut minimum = Vec2::ZERO;
    let mut maximum = Vec2::ZERO;
    for axis in 0..2 {
        if let Some(known) = known[axis] {
            minimum[axis] = known;
            maximum[axis] = known;
        } else {
            minimum[axis] = limits.min[axis];
            maximum[axis] = (max[axis] - item.margin_total(axis) as f32)
                .max(limits.min[axis])
                .min(limits.max[axis].unwrap_or(f32::INFINITY));
        }
    }
    let input = MeasureInput {
        constraints: LayoutConstraints {
            min: minimum,
            max: maximum,
        },
        known_outer_size: known,
    };
    input.validate()?;
    let measured = child.measure_with(input);
    validate_measured(measured)?;
    Ok(measured)
}

/// VBox/HBox 的共享内核，独占子控件集合并维护父侧 Slot 策略。
/// 测量计划先完整校验再排列；失效、遍历与可见行绘制仍使用同一保留树。
pub(crate) struct LinearPanel {
    id: WidgetId,
    children: Vec<WidgetRef>,
    // 兼容 API 仍暴露原有子节点切片。此映射仅拥有布局项策略，
    // 控件所有权始终只属于 children。
    slots: HashMap<WidgetId, LinearSlot>,
    membership_dirty: bool,
    distribution: LinearDistribution,
    last_error: Option<LayoutError>,
    padding: Vec2,
    slot_padding: Option<Insets>,
    spacing: f32,
    bounds: Rect,
    orientation: Orientation,
    dirty: bool,
    positions_scratch: Vec<(usize, bool, Rect)>,
    measure_cache: RefCell<[Option<(MeasureInput, Vec2)>; 2]>,
}

impl LinearPanel {
    /// 创建指定主轴的空线性内核，初始化父侧布局策略与失效状态。
    pub(crate) fn new(orientation: Orientation) -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            slots: HashMap::new(),
            membership_dirty: false,
            distribution: LinearDistribution::Start,
            last_error: None,
            padding: Vec2::splat(12.0),
            slot_padding: None,
            spacing: 8.0,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            orientation,
            dirty: true,
            positions_scratch: Vec::new(),
            measure_cache: RefCell::new([None, None]),
        }
    }

    pub(crate) fn id(&self) -> WidgetId {
        self.id
    }

    pub(crate) fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        self.add_child(Box::new(widget))
    }

    /// 接管一个旧式子控件并使布局失效，保持兼容子节点切片入口。
    pub(crate) fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        self.sync_slots();
        let id = widget.id();
        // 旧节点 ID 重复时无法唯一定位父容器拥有的 Slot；O(1) 哈希移除避免 O(N) 扫描。
        if !self.slots.is_empty() {
            self.slots.remove(&id);
        }
        self.children.push(widget);
        self.discard_layout_plan();
        self.dirty = true;
        id
    }

    /// 先验证 Slot 和子节点精确布局能力，再同时登记控件及父侧策略。
    pub(crate) fn add_child_with_slot(
        &mut self,
        widget: WidgetRef,
        slot: LinearSlot,
    ) -> Result<WidgetId, LayoutError> {
        self.validate_slot(widget.as_ref(), slot)?;
        let id = widget.id();
        if self.children.iter().any(|child| child.id() == id) {
            return Err(LayoutError::new("child", "duplicate widget ID"));
        }
        self.sync_slots();
        self.children.push(widget);
        self.slots.insert(id, slot);
        self.discard_layout_plan();
        self.dirty = true;
        Ok(id)
    }

    /// 修改前验证新的父侧布局策略；无变化返回 false，失败保留旧 Slot。
    pub(crate) fn set_slot(&mut self, id: WidgetId, slot: LinearSlot) -> Result<bool, LayoutError> {
        slot.validate()?;
        let mut children = self.children.iter().filter(|child| child.id() == id);
        let Some(child) = children.next() else {
            return Ok(false);
        };
        if children.next().is_some() {
            return Err(LayoutError::new("child", "duplicate widget ID"));
        }
        self.validate_slot(child.as_ref(), slot)?;
        self.sync_slots();
        self.slots.insert(id, slot);
        self.discard_layout_plan();
        self.dirty = true;
        Ok(true)
    }

    pub(crate) fn slot(&self, id: WidgetId) -> Option<&LinearSlot> {
        if !self.membership_dirty {
            return self.slots.get(&id);
        }
        let mut children = self.children.iter().filter(|child| child.id() == id);
        children.next()?;
        if children.next().is_some() {
            return None;
        }
        self.slots.get(&id)
    }

    /// 设置增长分配后的剩余空间排列策略，发生变化时使布局失效。
    pub(crate) fn set_distribution(&mut self, distribution: LinearDistribution) {
        if self.distribution != distribution {
            self.distribution = distribution;
            self.discard_layout_plan();
            self.dirty = true;
        }
    }

    pub(crate) fn distribution(&self) -> LinearDistribution {
        self.distribution
    }

    pub(crate) fn last_layout_error(&self) -> Option<&LayoutError> {
        self.last_error.as_ref()
    }

    fn sync_slots(&mut self) {
        if !self.membership_dirty {
            return;
        }
        let mut present = HashSet::new();
        let mut duplicates = HashSet::new();
        for child in &self.children {
            if !present.insert(child.id()) {
                duplicates.insert(child.id());
            }
        }
        self.slots
            .retain(|id, _| present.contains(id) && !duplicates.contains(id));
        self.membership_dirty = false;
    }

    fn uses_slots(&self) -> bool {
        self.slot_padding.is_some()
            || self.distribution != LinearDistribution::Start
            || if self.membership_dirty {
                self.slots.keys().any(|id| self.slot(*id).is_some())
            } else {
                !self.slots.is_empty()
            }
    }

    fn main_axis(&self) -> usize {
        match self.orientation {
            Orientation::Horizontal => 0,
            Orientation::Vertical => 1,
        }
    }

    fn validate_slot(&self, child: &dyn Widget, slot: LinearSlot) -> Result<(), LayoutError> {
        slot.validate()?;
        let lengths = [slot.item.size.width, slot.item.size.height];
        if slot.grow > 0.0 && lengths[self.main_axis()] != LayoutLength::Auto {
            return Err(LayoutError::new(
                "grow",
                "requires Auto on the parent's main axis",
            ));
        }
        if child.layout_participation() == LayoutParticipation::Overlay {
            return Err(LayoutError::new(
                "slot",
                "linear slots require a flow child",
            ));
        }
        Ok(())
    }

    pub(crate) fn children(&self) -> &[WidgetRef] {
        &self.children
    }

    pub(crate) fn children_mut(&mut self) -> &mut [WidgetRef] {
        self.discard_layout_plan();
        self.dirty = true;
        self.membership_dirty = true;
        &mut self.children
    }

    /// 供 Scene 路由器使用、仅遍历的可变访问。
    /// 遍历已有子路径不代表间距、顺序或子结构已改变，区别于公开容器修改 API。
    pub(crate) fn children_mut_untracked(&mut self) -> &mut [WidgetRef] {
        self.discard_layout_plan();
        &mut self.children
    }

    pub(crate) fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.discard_layout_plan();
        self.dirty = true;
        self.children
            .iter_mut()
            .find(|child| child.id() == id)
            .map(|child| child.as_mut())
    }

    pub(crate) fn remove_child(&mut self, id: WidgetId) -> Option<WidgetRef> {
        let index = self.children.iter().position(|child| child.id() == id)?;
        self.discard_layout_plan();
        self.dirty = true;
        self.slots.remove(&id);
        Some(self.children.remove(index))
    }

    /// 重排已有子节点，保留 Widget、Slot 和局部输入状态。
    /// 修改前验证完整身份集合。
    pub(crate) fn reorder_children(&mut self, order: &[WidgetId]) -> Result<bool, LayoutError> {
        let current = self
            .children
            .iter()
            .map(|child| child.id())
            .collect::<Vec<_>>();
        let existing = current.iter().copied().collect::<HashSet<_>>();
        let requested = order.iter().copied().collect::<HashSet<_>>();
        if order.len() != current.len()
            || existing.len() != current.len()
            || requested.len() != order.len()
            || existing != requested
        {
            return Err(LayoutError::new(
                "order",
                "must contain every child WidgetId exactly once",
            ));
        }
        if current == order {
            return Ok(false);
        }
        let mut by_id = std::mem::take(&mut self.children)
            .into_iter()
            .map(|child| (child.id(), child))
            .collect::<HashMap<_, _>>();
        self.children = order
            .iter()
            .map(|id| by_id.remove(id).expect("validated child identity"))
            .collect();
        self.discard_layout_plan();
        self.dirty = true;
        Ok(true)
    }

    pub(crate) fn pop(&mut self) -> Option<WidgetRef> {
        let child = self.children.pop();
        if let Some(child) = &child {
            self.slots.remove(&child.id());
            self.discard_layout_plan();
        }
        self.dirty |= child.is_some();
        child
    }

    pub(crate) fn clear(&mut self) {
        if !self.children.is_empty() {
            self.children.clear();
            self.slots.clear();
            self.discard_layout_plan();
            self.dirty = true;
        }
    }

    pub(crate) fn padding(&self) -> Vec2 {
        self.padding
    }

    pub(crate) fn set_padding(&mut self, padding: Vec2) {
        let padding = metrics::size(padding);
        if self.slot_padding.take().is_some()
            || (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.discard_layout_plan();
            self.dirty = true;
        }
    }

    pub(crate) fn spacing(&self) -> f32 {
        self.spacing
    }

    pub(crate) fn set_spacing(&mut self, spacing: f32) {
        let spacing = metrics::extent(spacing);
        if (self.spacing - spacing).abs() > f32::EPSILON {
            self.spacing = spacing;
            self.discard_layout_plan();
            self.dirty = true;
        }
    }

    /// 在兼容约束下计算子节点所需尺寸，不修改保留几何。
    pub(crate) fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        if self.uses_slots() {
            return self.measure_with(MeasureInput {
                constraints,
                known_outer_size: [None, None],
            });
        }
        self.legacy_measure(constraints)
    }

    fn legacy_measure(&self, constraints: LayoutConstraints) -> Vec2 {
        let content_constraints = constraints.deflate(self.padding);
        let known_cross = match self.orientation {
            Orientation::Vertical
                if content_constraints.max.x.is_finite()
                    && (content_constraints.min.x - content_constraints.max.x).abs()
                        <= f32::EPSILON =>
            {
                [Some(content_constraints.max.x), None]
            }
            Orientation::Horizontal
                if content_constraints.max.y.is_finite()
                    && (content_constraints.min.y - content_constraints.max.y).abs()
                        <= f32::EPSILON =>
            {
                [None, Some(content_constraints.max.y)]
            }
            _ => [None, None],
        };
        let mut main: f32 = 0.0;
        let mut cross: f32 = 0.0;
        let mut count = 0usize;

        for child in &self.children {
            if !child.visibility().participates_in_layout()
                || child.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            let pref = if known_cross[0].is_some() || known_cross[1].is_some() {
                child.measure_with(MeasureInput {
                    constraints: LayoutConstraints::loose(content_constraints.max),
                    known_outer_size: known_cross,
                })
            } else {
                child.measure(LayoutConstraints::loose(content_constraints.max))
            };
            match self.orientation {
                Orientation::Vertical => {
                    main += pref.y;
                    cross = cross.max(pref.x);
                }
                Orientation::Horizontal => {
                    main += pref.x;
                    cross = cross.max(pref.y);
                }
            }
            count += 1;
        }

        if count > 1 {
            main += self.spacing * (count as f32 - 1.0);
        }

        let desired = match self.orientation {
            Orientation::Vertical => {
                Vec2::new(cross + self.padding.x * 2.0, main + self.padding.y * 2.0)
            }
            Orientation::Horizontal => {
                Vec2::new(main + self.padding.x * 2.0, cross + self.padding.y * 2.0)
            }
        };
        constraints.constrain(desired)
    }

    pub(crate) fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
    }

    fn any_descendant_needs_layout(&self) -> bool {
        if let Some(dirty) = crate::layout::descendant_needs_layout(self.id) {
            return dirty;
        }
        self.children
            .iter()
            .any(|child| crate::widgets::widget::tree_invalidation(child.as_ref()).needs_layout())
    }

    /// 按已知轴和测量限制规划线性项；仅已解析父内容尺寸可解百分比。
    pub(crate) fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let can_cache = !self.dirty
            && !self.membership_dirty
            && self.last_error.is_none()
            && !crate::layout::layout_request_affects_subtree(self.id)
            && !self.any_descendant_needs_layout();
        if can_cache {
            let cache = self.measure_cache.borrow();
            for entry in cache.iter().flatten() {
                if entry.0 == input {
                    return entry.1;
                }
            }
        }
        let result = self.measure_checked(input).unwrap_or(Vec2::ZERO);
        if can_cache {
            let mut cache = self.measure_cache.borrow_mut();
            cache[1] = cache[0];
            cache[0] = Some((input, result));
        } else {
            *self.measure_cache.borrow_mut() = [None, None];
        }
        result
    }

    fn measure_checked(&self, input: MeasureInput) -> Result<Vec2, LayoutError> {
        input.validate()?;
        if !self.uses_slots() {
            let mut constraints = input.constraints;
            for axis in 0..2 {
                if let Some(known) = input.known_outer_size[axis] {
                    constraints.min[axis] = known;
                    constraints.max[axis] = known;
                }
            }
            let mut size = self.legacy_measure(constraints);
            for axis in 0..2 {
                if let Some(known) = input.known_outer_size[axis] {
                    size[axis] = known;
                }
            }
            return Ok(size);
        }
        let padding = self.padding_insets();
        padding.validate()?;
        let padding = padding.total();
        let max = Vec2::new(
            (input.known_outer_size[0].unwrap_or(input.constraints.max.x) - padding.x).max(0.0),
            (input.known_outer_size[1].unwrap_or(input.constraints.max.y) - padding.y).max(0.0),
        );
        let basis = [
            input.known_outer_size[0].map(|value| (value - padding.x).max(0.0)),
            input.known_outer_size[1].map(|value| (value - padding.y).max(0.0)),
        ];
        let items = self.prepare_items(max, basis)?;
        let main_axis = self.main_axis();
        let cross_axis = 1 - main_axis;
        let mut main = gap_total(self.spacing, items.len());
        let mut cross = 0.0f64;
        for item in &items {
            main += f64::from(item.size[main_axis]) + item.margin_total(main_axis);
            cross = cross.max(f64::from(item.size[cross_axis]) + item.margin_total(cross_axis));
        }
        let mut desired = Vec2::ZERO;
        desired[main_axis] = finite(main + f64::from(padding[main_axis]), "measure.main")?;
        desired[cross_axis] = finite(cross + f64::from(padding[cross_axis]), "measure.cross")?;
        desired = input.constraints.constrain(desired);
        for axis in 0..2 {
            if let Some(known) = input.known_outer_size[axis] {
                desired[axis] = known;
            }
        }
        self.store_layout_plan(max, basis, items);
        Ok(desired)
    }

    fn store_layout_plan(&self, max: Vec2, basis: [Option<f32>; 2], items: Vec<FlowItem>) {
        MEASURED_PLANS.with(|cache| {
            let mut cache = cache.borrow_mut();
            let Some(plans) = cache.as_mut() else { return };
            let main = self.main_axis();
            let cross = 1 - main;
            let mut dependent_axes = [false; 2];
            for slot in items.iter().filter_map(|item| item.slot) {
                let lengths = [slot.item.size.width, slot.item.size.height];
                for (axis, length) in lengths.into_iter().enumerate() {
                    dependent_axes[axis] |= matches!(length, LayoutLength::Percent(_));
                }
                dependent_axes[main] |= slot.grow > 0.0;
                dependent_axes[cross] |=
                    slot.cross_align == Align::Stretch && lengths[cross] == LayoutLength::Auto;
            }
            plans.insert(
                self.id,
                MeasuredPlan {
                    max,
                    basis,
                    dependent_axes,
                    items,
                },
            );
        });
    }

    fn take_layout_plan(&self, max: Vec2, basis: [Option<f32>; 2]) -> Option<Vec<FlowItem>> {
        MEASURED_PLANS.with(|cache| {
            let plan = cache.borrow_mut().as_mut()?.remove(&self.id)?;
            // Newly known axes can only change the plan where their lengths
            // control percentages, stretch, or grow. Limits always match exactly.
            (plan.max == max
                && (0..2).all(|axis| !plan.dependent_axes[axis] || plan.basis[axis] == basis[axis]))
            .then_some(plan.items)
        })
    }

    fn discard_layout_plan(&self) {
        *self.measure_cache.borrow_mut() = [None, None];
        MEASURED_PLANS.with(|cache| {
            if let Some(plans) = cache.borrow_mut().as_mut() {
                plans.remove(&self.id);
            }
        });
    }

    /// 校验四边留白后启用 Slot 路径，使下次布局使用新的内容框。
    pub(crate) fn set_padding_insets(&mut self, padding: Insets) -> Result<(), LayoutError> {
        padding.validate()?;
        self.slot_padding = Some(padding);
        self.discard_layout_plan();
        self.dirty = true;
        Ok(())
    }

    pub(crate) fn padding_insets(&self) -> Insets {
        self.slot_padding.unwrap_or(Insets {
            left: self.padding.x,
            right: self.padding.x,
            top: self.padding.y,
            bottom: self.padding.y,
        })
    }

    /// 先计算全部请求尺寸，再改变任何子节点几何。
    /// 只有已知父内容尺寸才能解析百分比和 Grow。
    fn prepare_items(
        &self,
        max: Vec2,
        basis: [Option<f32>; 2],
    ) -> Result<Vec<FlowItem>, LayoutError> {
        let main = self.main_axis();
        let cross = 1 - main;
        let mut items = Vec::new();
        for (index, child) in self.children.iter().enumerate() {
            if !child.visibility().participates_in_layout()
                || child.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            let slot = self.slot(child.id()).copied();
            if let Some(slot) = slot {
                self.validate_slot(child.as_ref(), slot)?;
            }
            let mut item = FlowItem {
                index,
                slot,
                size: Vec2::ZERO,
                known: [None, None],
                first_measure_axes: [None, None],
            };
            if let Some(slot) = slot {
                let lengths = [slot.item.size.width, slot.item.size.height];
                for axis in 0..2 {
                    item.known[axis] = match lengths[axis] {
                        LayoutLength::Pixels(value) => Some(value),
                        LayoutLength::Percent(value) => basis[axis].map(|basis| basis * value),
                        LayoutLength::Auto
                            if axis == cross && slot.cross_align == Align::Stretch =>
                        {
                            basis[axis]
                                .map(|basis| (basis - item.margin_total(axis) as f32).max(0.0))
                        }
                        LayoutLength::Auto => None,
                    }
                    .map(|value| item.limit(axis, value));
                }
                item.first_measure_axes = item.known;
                item.size = measure_item(child.as_ref(), &item, max, item.known)?;
                for axis in 0..2 {
                    item.size[axis] =
                        item.known[axis].unwrap_or_else(|| item.limit(axis, item.size[axis]));
                }
                // VBox 预留 Auto 高度前必须先确定最终宽度；
                // 所有非增长项已知后才决定 Grow 高度。
                if main == 1 && (slot.grow == 0.0 || basis[main].is_none()) {
                    item.measure_at_final_width(child.as_ref(), max)?;
                }
            } else if let Some(cross_basis) = basis[cross] {
                let mut known = [None, None];
                known[cross] = Some(cross_basis);
                item.size = child.measure_with(MeasureInput {
                    constraints: LayoutConstraints::loose(max),
                    known_outer_size: known,
                });
                validate_measured(item.size)?;
            } else {
                item.size = child.measure(LayoutConstraints::loose(max));
                validate_measured(item.size)?;
            }
            items.push(item);
        }

        if let Some(available) = basis[main] {
            const INLINE_GROW_CAP: usize = 16;
            let mut reserved = gap_total(self.spacing, items.len());
            let mut growing_inline = [0usize; INLINE_GROW_CAP];
            let mut limits_inline = [(0.0f32, 0.0f32, None); INLINE_GROW_CAP];
            let mut inline_len = 0usize;
            let mut growing_heap = Vec::new();
            let mut limits_heap = Vec::new();
            for (index, item) in items.iter().enumerate() {
                reserved += item.margin_total(main);
                if let Some(slot) = item.slot.filter(|slot| slot.grow > 0.0) {
                    let limit = (
                        slot.grow,
                        slot.item.limits.min[main],
                        slot.item.limits.max[main],
                    );
                    if growing_heap.is_empty() && inline_len < INLINE_GROW_CAP {
                        growing_inline[inline_len] = index;
                        limits_inline[inline_len] = limit;
                        inline_len += 1;
                    } else {
                        if growing_heap.is_empty() {
                            growing_heap.extend_from_slice(&growing_inline[..inline_len]);
                            limits_heap.extend_from_slice(&limits_inline[..inline_len]);
                        }
                        growing_heap.push(index);
                        limits_heap.push(limit);
                    }
                } else {
                    reserved += f64::from(item.size[main]);
                }
            }
            if growing_heap.is_empty() {
                let sizes =
                    distribute_grow(f64::from(available) - reserved, &limits_inline[..inline_len])?;
                for (&index, size) in growing_inline[..inline_len].iter().zip(sizes) {
                    items[index].size[main] = size;
                    items[index].known[main] = Some(size);
                }
            } else {
                let sizes = distribute_grow(f64::from(available) - reserved, &limits_heap)?;
                for (index, size) in growing_heap.into_iter().zip(sizes) {
                    items[index].size[main] = size;
                    items[index].known[main] = Some(size);
                }
            }
        }

        for item in &mut items {
            let Some(slot) = item.slot else {
                continue;
            };
            // HBox 在此决定增长后的宽度；VBox 非增长项已完成上述依赖宽度的二次测量。
            if main == 0 || (slot.grow > 0.0 && basis[main].is_some()) {
                item.measure_at_final_width(self.children[item.index].as_ref(), max)?;
            }
            debug_assert!(item.size[cross].is_finite());
        }
        Ok(items)
    }

    /// 在父级已解析的精确矩形内排列，失败记录布局诊断。
    pub(crate) fn arrange_in_slot(&mut self, rect: Rect) {
        if let Err(error) = self.arrange_checked(rect) {
            self.last_error = Some(error);
        }
    }

    /// 先规划并完整校验全部子几何，再提交排列；无效计划不部分改写子节点。
    pub(crate) fn arrange_checked(&mut self, rect: Rect) -> Result<(), LayoutError> {
        if !self.dirty
            && !self.membership_dirty
            && self.last_error.is_none()
            && !crate::layout::layout_request_affects_subtree(self.id)
            && self.bounds == rect
            && (rect.width() > 0.0 || rect.height() > 0.0)
            && !crate::layout::layout_request_affects_subtree(self.id)
            && !self.any_descendant_needs_layout()
        {
            return Ok(());
        }
        *self.measure_cache.borrow_mut() = [None, None];
        self.sync_slots();
        let content = self.padding_insets().inset_rect(rect)?;
        if !self.uses_slots() {
            self.legacy_layout(rect.min, rect.size());
            self.bounds = rect;
            self.last_error = None;
            return Ok(());
        }
        let main = self.main_axis();
        let cross = 1 - main;
        let max = content.size();
        let basis = [Some(max.x), Some(max.y)];
        let items = match self.take_layout_plan(max, basis) {
            Some(items) => items,
            None => self.prepare_items(max, basis)?,
        };
        let used: f64 = gap_total(self.spacing, items.len())
            + items
                .iter()
                .map(|item| f64::from(item.size[main]) + item.margin_total(main))
                .sum::<f64>();
        let free = (f64::from(content.size()[main]) - used).max(0.0);
        let mut cursor = f64::from(content.min[main])
            + match self.distribution {
                LinearDistribution::Center => free * 0.5,
                LinearDistribution::End => free,
                LinearDistribution::Start | LinearDistribution::SpaceBetween => 0.0,
            };
        let gap = f64::from(self.spacing)
            + if self.distribution == LinearDistribution::SpaceBetween && items.len() > 1 {
                free / (items.len() - 1) as f64
            } else {
                0.0
            };
        let mut positions = std::mem::take(&mut self.positions_scratch);
        positions.clear();
        let build_result: Result<(), LayoutError> = (|| {
            for item in &items {
                let mut start = [0.0f64; 2];
                let mut size = item.size;
                start[main] = cursor + item.margin_start(main);
                let available_cross =
                    (f64::from(content.size()[cross]) - item.margin_total(cross)).max(0.0);
                let align = item.slot.map_or(Align::Start, |slot| slot.cross_align);
                if item.slot.is_none() {
                    size[cross] = content.size()[cross];
                }
                let factor = match align {
                    Align::Start | Align::Stretch => 0.0,
                    Align::Center => 0.5,
                    Align::End => 1.0,
                };
                start[cross] = f64::from(content.min[cross])
                    + item.margin_start(cross)
                    + (available_cross - f64::from(size[cross])) * factor;
                let position = Rect::from_min_max(
                    Vec2::new(
                        finite(start[0], "arrange.x")?,
                        finite(start[1], "arrange.y")?,
                    ),
                    Vec2::new(
                        finite(start[0] + f64::from(size.x), "arrange.right")?,
                        finite(start[1] + f64::from(size.y), "arrange.bottom")?,
                    ),
                );
                positions.push((item.index, item.slot.is_some(), position));
                cursor = start[main] + f64::from(size[main]) + item.margin_end(main) + gap;
            }
            Ok(())
        })();
        if let Err(err) = build_result {
            positions.clear();
            if positions.capacity() > 512 {
                positions.shrink_to(256);
            }
            self.positions_scratch = positions;
            return Err(err);
        }
        // 整体校验布局计划后再提交几何。
        for &(index, slotted, position) in &positions {
            let child = &mut self.children[index];
            if slotted {
                child.arrange_in_slot(position);
            } else {
                child.arrange(position);
            }
        }
        positions.clear();
        if positions.capacity() > 512 {
            positions.shrink_to(256);
        }
        self.positions_scratch = positions;
        for child in &mut self.children {
            if child.visibility().participates_in_layout()
                && child.layout_participation() == LayoutParticipation::Overlay
            {
                child.arrange(rect);
            }
        }
        self.bounds = rect;
        self.last_error = None;
        self.dirty = false;
        Ok(())
    }

    pub(crate) fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.sync_slots();
        if self.uses_slots() {
            self.arrange_in_slot(Rect::from_min_max(origin, origin + metrics::size(max_size)));
        } else {
            self.legacy_layout(origin, max_size);
        }
    }

    fn legacy_layout(&mut self, origin: Vec2, max_size: Vec2) {
        *self.measure_cache.borrow_mut() = [None, None];
        let max_size = metrics::size(max_size);
        // 先扣除内边距，再从内容起点沿主轴移动布局游标。
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let mut cursor = content_origin;
        let mut last_end = content_origin;
        let mut max_cross: f32 = 0.0;

        let available_cross = match self.orientation {
            Orientation::Vertical => (max_size.x - self.padding.x * 2.0).max(0.0),
            Orientation::Horizontal => (max_size.y - self.padding.y * 2.0).max(0.0),
        };
        let content_max = Vec2::new(
            (max_size.x - self.padding.x * 2.0).max(0.0),
            (max_size.y - self.padding.y * 2.0).max(0.0),
        );

        for child in self.children.iter_mut() {
            if !child.visibility().participates_in_layout() {
                continue;
            }
            if child.layout_participation() == LayoutParticipation::Overlay {
                child.arrange(Rect::from_min_max(origin, origin + max_size));
                continue;
            }
            // 与 `measure` 使用相同约束：留白不属于子节点可用宽度。
            // 交叉轴将拉伸到 `available_cross`，因此需以已知交叉轴尺寸测量，
            // 使内部 WrapBox 百分比列宽与自动换行高度在测量阶段即准确收敛。
            let known_cross = match self.orientation {
                Orientation::Vertical if available_cross.is_finite() => {
                    [Some(available_cross), None]
                }
                Orientation::Horizontal if available_cross.is_finite() => {
                    [None, Some(available_cross)]
                }
                _ => [None, None],
            };
            let pref = if known_cross[0].is_some() || known_cross[1].is_some() {
                child.measure_with(MeasureInput {
                    constraints: LayoutConstraints::loose(content_max),
                    known_outer_size: known_cross,
                })
            } else {
                child.measure(LayoutConstraints::loose(content_max))
            };

            let (child_origin, child_max) = match self.orientation {
                Orientation::Vertical => (
                    Vec2::new(content_origin.x, cursor.y),
                    Vec2::new(available_cross, pref.y),
                ),
                Orientation::Horizontal => (
                    Vec2::new(cursor.x, content_origin.y),
                    Vec2::new(pref.x, available_cross),
                ),
            };

            child.arrange(Rect::from_min_max(child_origin, child_origin + child_max));
            let bounds = child.bounds();
            match self.orientation {
                Orientation::Vertical => {
                    cursor.y = bounds.max.y + self.spacing;
                    last_end = Vec2::new(bounds.max.x, bounds.max.y);
                    max_cross = max_cross.max(bounds.width());
                }
                Orientation::Horizontal => {
                    cursor.x = bounds.max.x + self.spacing;
                    last_end = Vec2::new(bounds.max.x, bounds.max.y);
                    max_cross = max_cross.max(bounds.height());
                }
            }
        }

        match self.orientation {
            Orientation::Vertical => {
                let used_main = if self.children.is_empty() {
                    0.0
                } else {
                    last_end.y - content_origin.y
                };
                let width = (max_cross + self.padding.x * 2.0).clamp(0.0, max_size.x);
                let height = (used_main + self.padding.y * 2.0).clamp(0.0, max_size.y);
                self.bounds =
                    Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
            }
            Orientation::Horizontal => {
                let used_main = if self.children.is_empty() {
                    0.0
                } else {
                    last_end.x - content_origin.x
                };
                let width = (used_main + self.padding.x * 2.0).clamp(0.0, max_size.x);
                let height = (max_cross + self.padding.y * 2.0).clamp(0.0, max_size.y);
                self.bounds =
                    Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
            }
        }

        self.dirty = false;
    }

    pub(crate) fn bounds(&self) -> Rect {
        self.bounds
    }

    pub(crate) fn render(&self, renderer: &mut Renderer) {
        self.render_with_viewport_culling(renderer, false);
    }

    /// 按当前源裁剪可选跳过有界流式行；诊断捕获仍绘制完整保留内容。
    pub(crate) fn render_with_viewport_culling(&self, renderer: &mut Renderer, cull: bool) {
        // 导出/捕获保留完整绘制树；普通绘制可在文本整形和网格生成前跳过可界定的流式行。
        let cull = cull && !renderer.is_recording_widgets();
        for child in self.children.iter().filter(|child| {
            child.visibility().is_visible()
                && child.layout_participation() == LayoutParticipation::Flow
        }) {
            let bounds = child.bounds();
            let margin = Vec2::splat(32.0);
            if !cull
                || renderer
                    .is_rect_visible(Rect::from_min_max(bounds.min - margin, bounds.max + margin))
            {
                renderer.render_widget(child.as_ref());
            }
        }
        // 覆盖层子节点可能绘制到布局边界外；
        // 其拥有者和全局浮层阶段继续沿用原裁剪策略。
        for child in self.children.iter().filter(|child| {
            child.visibility().is_visible()
                && child.layout_participation() == LayoutParticipation::Overlay
        }) {
            renderer.render_widget(child.as_ref());
        }
    }

    pub(crate) fn own_dirty(&self) -> bool {
        self.dirty
    }

    /// 清理本容器与子节点失效状态，布局/绘制时序由 Scene 统一驱动。
    pub(crate) fn mark_clean(&mut self) {
        let has_cached_measure = self.measure_cache.borrow().iter().any(Option::is_some);
        if has_cached_measure
            && (self.dirty
                || self.membership_dirty
                || self.children.iter().any(|child| {
                    crate::widgets::widget::tree_invalidation(child.as_ref()).needs_layout()
                }))
        {
            *self.measure_cache.borrow_mut() = [None, None];
        }
        self.dirty = false;
        for child in &mut self.children {
            child.mark_clean();
        }
    }
}

#[cfg(test)]
mod slot_tests {
    use crate::widgets::widget::WidgetSurface;
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    use super::*;
    use crate::layout::{HBox, ItemLayout, LayoutSize, SizeLimits, VBox};

    struct Probe {
        id: WidgetId,
        preferred: Vec2,
        bounds: Rect,
        wrap_area: Option<f32>,
        measurements: Rc<RefCell<Vec<MeasureInput>>>,
        slot_arrangements: Rc<Cell<usize>>,
    }

    impl Probe {
        fn new(width: f32, height: f32) -> Self {
            Self {
                id: Uuid::new_v4(),
                preferred: Vec2::new(width, height),
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                wrap_area: None,
                measurements: Rc::default(),
                slot_arrangements: Rc::default(),
            }
        }
    }

    impl Widget for Probe {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            self.preferred
        }
        fn layout(&mut self, origin: Vec2, max: Vec2) {
            self.bounds = Rect::from_min_max(
                origin,
                origin + Vec2::new(self.preferred.x.min(max.x), self.preferred.y.min(max.y)),
            );
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn render(&self, _: &mut Renderer) {}
        fn mark_clean(&mut self) {}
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
            crate::widgets::widget::WidgetPolicy::DEFAULT
        }
        fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
            Some(self)
        }
        fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
            Some(self)
        }
    }

impl crate::widgets::widget::WidgetSurface for Probe {
        fn measure_with(&self, input: MeasureInput) -> Vec2 {
            input.validate().unwrap();
            self.measurements.borrow_mut().push(input);
            let width =
                input.known_outer_size[0].unwrap_or(self.preferred.x.min(input.constraints.max.x));
            let height = self
                .wrap_area
                .map_or(self.preferred.y, |area| (area / width.max(1.0)).ceil());
            input.constraints.constrain(Vec2::new(width, height))
        }
        fn arrange_in_slot(&mut self, rect: Rect) {
            self.slot_arrangements.set(self.slot_arrangements.get() + 1);
            self.bounds = rect;
        }
}

    fn size_slot(width: LayoutLength, height: LayoutLength) -> LinearSlot {
        LinearSlot {
            item: ItemLayout {
                size: LayoutSize { width, height },
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn rect(width: f32, height: f32) -> Rect {
        Rect::from_min_max(Vec2::ZERO, Vec2::new(width, height))
    }

    #[test]
    fn horizontal_fixed_percentage_and_weighted_growth_share_one_content_basis() {
        let mut panel = HBox::new();
        panel.set_padding(Vec2::ZERO);
        panel.set_spacing(10.0);
        for slot in [
            size_slot(LayoutLength::Pixels(100.0), LayoutLength::Auto),
            size_slot(LayoutLength::Percent(0.25), LayoutLength::Auto),
            LinearSlot {
                grow: 1.0,
                ..Default::default()
            },
            LinearSlot {
                grow: 3.0,
                ..Default::default()
            },
        ] {
            panel
                .add_child_with_slot(Box::new(Probe::new(20.0, 20.0)), slot)
                .unwrap();
        }
        panel.arrange_checked(rect(600.0, 100.0)).unwrap();
        let geometry: Vec<_> = panel
            .children()
            .iter()
            .map(|child| (child.bounds().min.x, child.bounds().width()))
            .collect();
        assert_eq!(
            geometry,
            vec![(0.0, 100.0), (110.0, 150.0), (270.0, 80.0), (360.0, 240.0)]
        );
        assert_eq!(panel.bounds(), rect(600.0, 100.0));
    }

    #[test]
    fn l6_equal_growth_redistributes_space_after_a_child_reaches_its_maximum() {
        let mut panel = HBox::new();
        panel.set_padding(Vec2::ZERO);
        panel.set_spacing(8.0);
        let slot = LinearSlot {
            grow: 1.0,
            ..Default::default()
        };
        let first = panel
            .add_child_with_slot(Box::new(Probe::new(20.0, 24.0)), slot)
            .unwrap();
        let second = panel
            .add_child_with_slot(Box::new(Probe::new(20.0, 24.0)), slot)
            .unwrap();
        panel.arrange_checked(rect(600.0, 40.0)).unwrap();
        assert_eq!(panel.children()[0].bounds().width(), 296.0);
        assert_eq!(panel.children()[1].bounds().width(), 296.0);
        assert_eq!(panel.children()[1].bounds().min.x, 304.0);
        let mut capped = slot;
        capped.item.limits.max[0] = Some(120.0);
        panel.set_slot(first, capped).unwrap();
        panel.arrange_checked(rect(600.0, 40.0)).unwrap();
        assert_eq!(panel.children()[0].bounds().width(), 120.0);
        assert_eq!(panel.children()[1].bounds().width(), 472.0);
        assert_eq!(panel.children()[1].bounds().min.x, 128.0);
        assert_eq!(panel.children()[1].bounds().max.x, 600.0);
        assert_eq!(
            (panel.children()[0].id(), panel.children()[1].id()),
            (first, second)
        );
    }

    #[test]
    fn vertical_growth_obeys_the_same_main_axis_contract() {
        let mut panel = VBox::new();
        panel.set_padding(Vec2::ZERO);
        panel.set_spacing(0.0);
        panel
            .add_child_with_slot(
                Box::new(Probe::new(20.0, 10.0)),
                size_slot(LayoutLength::Auto, LayoutLength::Percent(0.5)),
            )
            .unwrap();
        panel
            .add_child_with_slot(
                Box::new(Probe::new(20.0, 10.0)),
                LinearSlot {
                    grow: 1.0,
                    cross_align: Align::End,
                    ..Default::default()
                },
            )
            .unwrap();
        panel.arrange_checked(rect(100.0, 200.0)).unwrap();
        assert_eq!(panel.children()[0].bounds(), rect(20.0, 100.0));
        assert_eq!(
            panel.children()[1].bounds(),
            Rect::from_min_max(Vec2::new(80.0, 100.0), Vec2::new(100.0, 200.0))
        );
    }

    #[test]
    fn cross_alignment_accounts_for_margins_and_explicit_stretch_size() {
        let mut panel = HBox::new();
        panel.set_padding(Vec2::splat(10.0));
        panel.set_spacing(0.0);
        let mut slot = size_slot(LayoutLength::Pixels(20.0), LayoutLength::Pixels(20.0));
        slot.item.margin.top = 5.0;
        slot.item.margin.bottom = 15.0;
        let id = panel
            .add_child_with_slot(Box::new(Probe::new(20.0, 20.0)), slot)
            .unwrap();
        for (align, top, height) in [
            (Align::Center, 35.0, 20.0),
            (Align::End, 55.0, 20.0),
            (Align::Stretch, 15.0, 20.0),
        ] {
            slot.cross_align = align;
            panel.set_slot(id, slot).unwrap();
            panel.arrange_checked(rect(100.0, 100.0)).unwrap();
            assert_eq!(
                (
                    panel.children()[0].bounds().min.y,
                    panel.children()[0].bounds().height()
                ),
                (top, height)
            );
        }
        slot.item.size.height = LayoutLength::Auto;
        panel.set_slot(id, slot).unwrap();
        panel.arrange_checked(rect(100.0, 100.0)).unwrap();
        assert_eq!(
            (
                panel.children()[0].bounds().min.y,
                panel.children()[0].bounds().height()
            ),
            (15.0, 60.0)
        );
    }

    #[test]
    fn distribution_uses_only_positive_space_and_single_item_space_between_starts() {
        let mut panel = HBox::new();
        panel.set_padding(Vec2::ZERO);
        panel.set_spacing(10.0);
        for width in [20.0, 30.0] {
            panel
                .add_child_with_slot(Box::new(Probe::new(width, 10.0)), LinearSlot::default())
                .unwrap();
        }
        for (distribution, expected) in [
            (LinearDistribution::Center, [20.0, 50.0]),
            (LinearDistribution::End, [40.0, 70.0]),
            (LinearDistribution::SpaceBetween, [0.0, 70.0]),
        ] {
            panel.set_distribution(distribution);
            panel.arrange_checked(rect(100.0, 30.0)).unwrap();
            assert_eq!(
                [
                    panel.children()[0].bounds().min.x,
                    panel.children()[1].bounds().min.x
                ],
                expected
            );
        }
        panel.pop();
        panel.arrange_checked(rect(100.0, 30.0)).unwrap();
        assert_eq!(panel.children()[0].bounds().min.x, 0.0);
        panel.clear();
        panel.arrange_checked(rect(100.0, 30.0)).unwrap();
        assert_eq!(panel.bounds(), rect(100.0, 30.0));
    }

    #[test]
    fn minimum_overflow_never_shrinks_or_turns_distribution_gap_negative() {
        let mut panel = HBox::new();
        panel.set_padding(Vec2::ZERO);
        panel.set_distribution(LinearDistribution::SpaceBetween);
        let slot = LinearSlot {
            grow: 1.0,
            item: ItemLayout {
                limits: SizeLimits {
                    min: Vec2::new(70.0, 0.0),
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        for _ in 0..2 {
            panel
                .add_child_with_slot(Box::new(Probe::new(10.0, 10.0)), slot)
                .unwrap();
        }
        panel.arrange_checked(rect(100.0, 30.0)).unwrap();
        assert_eq!(panel.children()[0].bounds().width(), 70.0);
        assert_eq!(panel.children()[1].bounds().min.x, 78.0);
        assert_eq!(panel.children()[1].bounds().max.x, 148.0);
    }

    #[test]
    fn percentage_excludes_padding_but_not_margin_or_siblings() {
        let mut panel = HBox::new();
        panel.set_padding(Vec2::splat(20.0));
        let mut slot = size_slot(LayoutLength::Percent(0.5), LayoutLength::Auto);
        slot.item.margin.left = 10.0;
        slot.item.margin.right = 10.0;
        panel
            .add_child_with_slot(Box::new(Probe::new(40.0, 10.0)), slot)
            .unwrap();
        panel
            .add_child_with_slot(
                Box::new(Probe::new(100.0, 10.0)),
                size_slot(LayoutLength::Pixels(100.0), LayoutLength::Auto),
            )
            .unwrap();
        panel.arrange_checked(rect(840.0, 100.0)).unwrap();
        assert_eq!(panel.children()[0].bounds().min.x, 30.0);
        assert_eq!(panel.children()[0].bounds().width(), 400.0);
        assert_eq!(panel.children()[1].bounds().min.x, 448.0);
    }

    #[test]
    fn unknown_percentage_and_grow_use_intrinsic_measurement_and_known_zero_resolves() {
        let mut panel = HBox::new();
        panel.set_padding(Vec2::ZERO);
        panel.set_spacing(0.0);
        panel
            .add_child_with_slot(
                Box::new(Probe::new(40.0, 10.0)),
                size_slot(LayoutLength::Percent(0.5), LayoutLength::Auto),
            )
            .unwrap();
        panel
            .add_child_with_slot(
                Box::new(Probe::new(30.0, 10.0)),
                LinearSlot {
                    grow: 1.0,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            panel.measure_with(MeasureInput::loose(Vec2::new(1000.0, 100.0))),
            Vec2::new(70.0, 10.0)
        );
        panel.arrange_checked(rect(0.0, 100.0)).unwrap();
        assert_eq!(panel.children()[0].bounds().width(), 0.0);
        assert_eq!(panel.children()[1].bounds().width(), 0.0);
    }

    #[test]
    fn nested_percentage_uses_the_resolved_child_outer_size() {
        let mut inner = VBox::new();
        inner.set_padding(Vec2::ZERO);
        inner
            .add_child_with_slot(
                Box::new(Probe::new(10.0, 10.0)),
                size_slot(LayoutLength::Percent(0.5), LayoutLength::Auto),
            )
            .unwrap();
        let mut outer = HBox::new();
        outer.set_padding(Vec2::ZERO);
        outer
            .add_child_with_slot(
                Box::new(inner),
                size_slot(LayoutLength::Percent(0.5), LayoutLength::Auto),
            )
            .unwrap();
        outer.arrange_checked(rect(800.0, 100.0)).unwrap();
        let inner = outer.children()[0].as_any().downcast_ref::<VBox>().unwrap();
        assert_eq!(inner.bounds().width(), 400.0);
        assert_eq!(inner.children()[0].bounds().width(), 200.0);
    }

    #[test]
    fn measurement_plan_is_consumed_once_only_under_matching_constraints() {
        let child = Probe::new(20., 12.);
        let measurements = child.measurements.clone();
        let mut panel = VBox::new();
        panel.set_padding(Vec2::ZERO);
        panel
            .add_child_with_slot(
                Box::new(child),
                size_slot(LayoutLength::Pixels(20.), LayoutLength::Pixels(12.)),
            )
            .unwrap();

        with_linear_layout_plans(|| {
            panel.measure(LayoutConstraints::loose(Vec2::new(120., 200.)));
            assert_eq!(measurements.borrow().len(), 1);
            panel.arrange_checked(rect(120., 200.)).unwrap();
            assert_eq!(measurements.borrow().len(), 1);
            assert_eq!(panel.children()[0].bounds().size(), Vec2::new(20., 12.));
            // Clean same-rect arrange skips redundant layout work completely.
            panel.arrange_checked(rect(120., 200.)).unwrap();
            assert_eq!(measurements.borrow().len(), 1);
            // When dirty again without a new measure plan, arrange must re-measure.
            panel.set_spacing(0.0);
            panel.arrange_checked(rect(120., 200.)).unwrap();
            assert_eq!(measurements.borrow().len(), 2);
        });

        with_linear_layout_plans(|| {
            // Prior set_spacing invalidated cache, so measure rebuilds once;
            // a mismatched rect then rebuilds again instead of reusing the 120x200 plan.
            panel.measure(LayoutConstraints::loose(Vec2::new(120., 200.)));
            assert_eq!(measurements.borrow().len(), 3);
            panel.arrange_checked(rect(110., 200.)).unwrap();
            assert_eq!(measurements.borrow().len(), 4);
        });
    }

    #[test]
    fn measurement_plan_is_rebuilt_when_a_percentage_basis_becomes_known() {
        let mut panel = VBox::new();
        panel.set_padding(Vec2::ZERO);
        panel
            .add_child_with_slot(
                Box::new(Probe::new(20., 12.)),
                size_slot(LayoutLength::Percent(0.5), LayoutLength::Pixels(12.)),
            )
            .unwrap();

        with_linear_layout_plans(|| {
            let width = panel
                .measure(LayoutConstraints::loose(Vec2::new(120., 200.)))
                .x;
            assert_eq!(width, 20.);
            panel.arrange_checked(rect(120., 200.)).unwrap();
            assert_eq!(panel.children()[0].bounds().width(), 60.);
        });
    }

    #[test]
    fn stretch_width_measures_wrapping_once_before_vertical_flow_placement() {
        let mut text = Probe::new(300.0, 12.0);
        text.wrap_area = Some(3600.0);
        let measurements = text.measurements.clone();
        let mut panel = VBox::new();
        panel.set_padding(Vec2::ZERO);
        panel
            .add_child_with_slot(
                Box::new(text),
                LinearSlot {
                    cross_align: Align::Stretch,
                    ..Default::default()
                },
            )
            .unwrap();
        panel
            .add_child_with_slot(Box::new(Probe::new(20.0, 10.0)), LinearSlot::default())
            .unwrap();
        panel.arrange_checked(rect(120.0, 200.0)).unwrap();
        assert_eq!(panel.children()[0].bounds().size(), Vec2::new(120.0, 30.0));
        assert_eq!(panel.children()[1].bounds().min.y, 38.0);
        assert_eq!(measurements.borrow().len(), 1);
        assert_eq!(measurements.borrow()[0].known_outer_size[0], Some(120.0));
    }

    #[test]
    fn grown_width_remeasures_auto_height_once_and_minimum_width_is_tight() {
        let mut text = Probe::new(300.0, 12.0);
        text.wrap_area = Some(3600.0);
        let measurements = text.measurements.clone();
        let mut panel = HBox::new();
        panel.set_padding(Vec2::ZERO);
        panel
            .add_child_with_slot(
                Box::new(text),
                LinearSlot {
                    grow: 1.0,
                    ..Default::default()
                },
            )
            .unwrap();
        panel.arrange_checked(rect(100.0, 100.0)).unwrap();
        assert_eq!(panel.children()[0].bounds().size(), Vec2::new(100.0, 36.0));
        assert_eq!(measurements.borrow().len(), 2);
        let id = panel.children()[0].id();
        let mut slot = *panel.slot(id).unwrap();
        slot.item.limits.min.x = 200.0;
        panel.set_slot(id, slot).unwrap();
        measurements.borrow_mut().clear();
        panel.arrange_checked(rect(100.0, 100.0)).unwrap();
        let inputs = measurements.borrow();
        let last = inputs.last().unwrap();
        assert_eq!(last.known_outer_size[0], Some(200.0));
        assert_eq!(
            (last.constraints.min.x, last.constraints.max.x),
            (200.0, 200.0)
        );
        assert_eq!(panel.children()[0].bounds().width(), 200.0);
    }

    #[test]
    fn slot_metadata_tracks_ids_through_legacy_slice_reorder_and_replacement() {
        let mut panel = HBox::new();
        panel.set_padding(Vec2::ZERO);
        let a = panel
            .add_child_with_slot(
                Box::new(Probe::new(10.0, 10.0)),
                size_slot(LayoutLength::Pixels(50.0), LayoutLength::Auto),
            )
            .unwrap();
        let b = panel
            .add_child_with_slot(
                Box::new(Probe::new(10.0, 10.0)),
                size_slot(LayoutLength::Pixels(80.0), LayoutLength::Auto),
            )
            .unwrap();
        panel.children_mut().swap(0, 1);
        panel.arrange_checked(rect(200.0, 50.0)).unwrap();
        assert_eq!(panel.children()[0].bounds().width(), 80.0);
        let replacement = Probe::new(20.0, 10.0);
        let replacement_id = replacement.id;
        panel.children_mut()[0] = Box::new(replacement);
        assert!(panel.slot(b).is_none());
        assert!(panel.slot(replacement_id).is_none());
        panel.arrange_checked(rect(200.0, 50.0)).unwrap();
        assert_eq!(panel.children()[1].bounds().width(), 50.0);
        panel.pop();
        assert!(panel.slot(a).is_none());
        panel.clear();
        assert!(panel.children().is_empty());
    }

    #[test]
    fn invalid_slot_changes_and_invalid_arrange_preserve_successful_values() {
        let mut panel = HBox::new();
        let slot = size_slot(LayoutLength::Pixels(50.0), LayoutLength::Auto);
        let id = panel
            .add_child_with_slot(Box::new(Probe::new(20.0, 20.0)), slot)
            .unwrap();
        panel.arrange_checked(rect(200.0, 100.0)).unwrap();
        let previous = panel.children()[0].bounds();
        assert!(
            panel
                .set_slot(id, LinearSlot { grow: 1.0, ..slot })
                .is_err()
        );
        assert_eq!(panel.slot(id), Some(&slot));
        panel.arrange_in_slot(rect(f32::NAN, 100.0));
        assert!(panel.last_layout_error().is_some());
        assert_eq!(panel.children()[0].bounds(), previous);
        assert_eq!(panel.bounds(), rect(200.0, 100.0));
    }
}
