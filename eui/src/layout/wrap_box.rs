//! 自动换行布局：主轴空间不足时将子节点放到下一行或下一列。

use crate::widgets::widget::WidgetSurface;
use super::{Insets, ItemLayout, LayoutError, LayoutLength, LayoutSupport, MeasureInput};
use math::{Rect, Vec2};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use crate::{
    layout::metrics,
    renderer::Renderer,
    widgets::widget::{LayoutConstraints, LayoutParticipation, Widget, WidgetId, WidgetRef},
};

type WrapLayoutPlan = (Vec<Option<(Vec2, Vec2, bool)>>, Vec2);

/// 根据可用空间自动换行的容器。
pub struct WrapBox {
    id: WidgetId,
    children: Vec<WidgetRef>,
    slots: HashMap<WidgetId, ItemLayout>,
    slot_padding: Option<Insets>,
    last_error: Option<LayoutError>,
    padding: Vec2,
    spacing: Vec2,
    bounds: Rect,
    clip_bounds: Rect,
    dirty: bool,
}

impl WrapBox {
    /// 创建空换行容器，初始化默认留白和行列间距。
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            slots: HashMap::new(),
            slot_padding: None,
            last_error: None,
            padding: Vec2::splat(12.0),
            spacing: Vec2::new(8.0, 8.0),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            clip_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        self.add_child(Box::new(widget))
    }

    /// 接管兼容子控件并使布局失效；默认按固有尺寸参与换行。
    pub fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        self.sync_slots();
        let id = widget.id();
        if self.children.iter().any(|child| child.id() == id) {
            self.slots.remove(&id);
        }
        self.children.push(widget);
        self.dirty = true;
        id
    }

    /// 添加显式尺寸的流式项；百分比使用已确定的父内容轴。
    pub fn add_child_with_slot(
        &mut self,
        widget: WidgetRef,
        slot: ItemLayout,
    ) -> Result<WidgetId, LayoutError> {
        Self::validate_slot(widget.as_ref(), slot)?;
        let id = widget.id();
        if self.children.iter().any(|child| child.id() == id) {
            return Err(LayoutError::new("child", "duplicate widget ID"));
        }
        self.sync_slots();
        self.children.push(widget);
        self.slots.insert(id, slot);
        self.dirty = true;
        Ok(id)
    }

    /// 包装 typed 控件并通过显式布局项校验入口添加。
    pub fn push_with_slot<W: Widget + 'static>(
        &mut self,
        widget: W,
        slot: ItemLayout,
    ) -> Result<WidgetId, LayoutError> {
        self.add_child_with_slot(Box::new(widget), slot)
    }

    /// 先校验项尺寸、限制与边距；失败或未找到目标时不替换此前策略。
    pub fn set_slot(&mut self, id: WidgetId, slot: ItemLayout) -> Result<bool, LayoutError> {
        slot.validate()?;
        let mut matches = self.children.iter().filter(|child| child.id() == id);
        let Some(child) = matches.next() else {
            return Ok(false);
        };
        if matches.next().is_some() {
            return Err(LayoutError::new("child", "duplicate widget ID"));
        }
        Self::validate_slot(child.as_ref(), slot)?;
        self.sync_slots();
        self.slots.insert(id, slot);
        self.dirty = true;
        Ok(true)
    }

    pub fn slot(&self, id: WidgetId) -> Option<&ItemLayout> {
        if self
            .children
            .iter()
            .filter(|child| child.id() == id)
            .count()
            != 1
        {
            return None;
        }
        self.slots.get(&id)
    }

    fn sync_slots(&mut self) {
        let mut present = HashSet::new();
        let mut duplicates = HashSet::new();
        for child in &self.children {
            if !present.insert(child.id()) {
                duplicates.insert(child.id());
            }
        }
        self.slots
            .retain(|id, _| present.contains(id) && !duplicates.contains(id));
    }

    fn validate_slot(child: &dyn Widget, slot: ItemLayout) -> Result<(), LayoutError> {
        slot.validate()?;
        if child.layout_participation() == LayoutParticipation::Overlay {
            return Err(LayoutError::new("slot", "wrap slots require a flow child"));
        }
        if child.layout_support() == LayoutSupport::LegacyIntrinsic
            && (slot.size != Default::default() || slot.limits != Default::default())
        {
            return Err(LayoutError::new(
                "slot",
                format!(
                    "{} does not support exact slot arrangement",
                    child.type_name()
                ),
            ));
        }
        Ok(())
    }

    /// 返回留白内当前分配的内容区域。
    pub fn content_rect(&self) -> Option<Rect> {
        self.padding_insets().inset_rect(self.bounds).ok()
    }

    pub fn padding_insets(&self) -> Insets {
        self.slot_padding.unwrap_or(Insets {
            left: self.padding.x,
            right: self.padding.x,
            top: self.padding.y,
            bottom: self.padding.y,
        })
    }

    /// 校验四边留白并使下次布局重新规划内容区。
    pub fn set_padding_insets(&mut self, padding: Insets) -> Result<(), LayoutError> {
        padding.validate()?;
        self.slot_padding = Some(padding);
        self.dirty = true;
        Ok(())
    }

    /// 校验横纵间距后设置；非有限或负值直接拒绝。
    pub fn set_gap(&mut self, gap: Vec2) -> Result<(), LayoutError> {
        if !gap.x.is_finite() || !gap.y.is_finite() || gap.x < 0.0 || gap.y < 0.0 {
            return Err(LayoutError::new("gap", "must be finite and nonnegative"));
        }
        self.spacing = gap;
        self.dirty = true;
        Ok(())
    }

    pub fn last_layout_error(&self) -> Option<&LayoutError> {
        self.last_error.as_ref()
    }

    fn uses_slots(&self) -> bool {
        self.slot_padding.is_some() || self.slots.keys().any(|id| self.slot(*id).is_some())
    }

    /// 修改任何子节点前先计算完整几何。
    /// 有限最大值只限制换行；尚未解析的百分比按固有尺寸贡献。
    fn plan(&self, input: MeasureInput) -> Result<WrapLayoutPlan, LayoutError> {
        input.validate()?;
        let padding = self.padding_insets();
        let max = Vec2::new(
            (input.known_outer_size[0].unwrap_or(input.constraints.max.x) - padding.total().x)
                .max(0.0),
            (input.known_outer_size[1].unwrap_or(input.constraints.max.y) - padding.total().y)
                .max(0.0),
        );
        let basis = [
            input.known_outer_size[0].map(|v| (v - padding.total().x).max(0.0)),
            input.known_outer_size[1].map(|v| (v - padding.total().y).max(0.0)),
        ];
        let mut counts = HashMap::new();
        for child in &self.children {
            *counts.entry(child.id()).or_insert(0_usize) += 1;
        }
        let mut placements = Vec::with_capacity(self.children.len());
        let (mut x, mut y, mut row_height, mut used_width) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
        let mut row_count = 0;
        for child in &self.children {
            if !child.visibility().participates_in_layout()
                || child.layout_participation() == LayoutParticipation::Overlay
            {
                placements.push(None);
                continue;
            }
            let slot = self
                .slots
                .get(&child.id())
                .filter(|_| counts[&child.id()] == 1)
                .copied();
            let mut exact = false;
            let margin = slot.map_or(Insets::default(), |slot| slot.margin);
            let mut size = if let Some(slot) = slot {
                Self::validate_slot(child.as_ref(), slot)?;
                exact = child.layout_support() != LayoutSupport::LegacyIntrinsic;
                if !exact {
                    child.preferred_size()
                } else {
                    let lengths = [slot.size.width, slot.size.height];
                    let mut known = [None, None];
                    let mut constraints = LayoutConstraints::loose(Vec2::new(
                        (max.x - margin.total().x).max(0.0),
                        (max.y - margin.total().y).max(0.0),
                    ));
                    for axis in 0..2 {
                        let clamp = |value: f32| {
                            value
                                .max(slot.limits.min[axis])
                                .min(slot.limits.max[axis].unwrap_or(f32::INFINITY))
                        };
                        known[axis] = match lengths[axis] {
                            LayoutLength::Auto => None,
                            LayoutLength::Pixels(v) => Some(clamp(v)),
                            LayoutLength::Percent(v) => basis[axis].map(|b| clamp(b * v)),
                        };
                        constraints.min[axis] = known[axis].unwrap_or(slot.limits.min[axis]);
                        constraints.max[axis] = known[axis].unwrap_or(clamp(constraints.max[axis]));
                    }
                    let child_input = MeasureInput {
                        constraints,
                        known_outer_size: known,
                    };
                    child_input.validate()?;
                    let measured = child.measure_with(child_input);
                    if !measured.x.is_finite()
                        || !measured.y.is_finite()
                        || measured.x < 0.0
                        || measured.y < 0.0
                    {
                        return Err(LayoutError::new(
                            "child.measure",
                            "must return finite nonnegative size",
                        ));
                    }
                    let mut size = measured;
                    for axis in 0..2 {
                        size[axis] = known[axis]
                            .unwrap_or(measured[axis])
                            .max(slot.limits.min[axis])
                            .min(slot.limits.max[axis].unwrap_or(f32::INFINITY));
                    }
                    if known[0].is_none() && size.x.is_finite() {
                        known[0] = Some(size.x);
                        constraints.min.x = size.x;
                        constraints.max.x = size.x;
                        let remeasured = child.measure_with(MeasureInput {
                            constraints,
                            known_outer_size: known,
                        });
                        size.y = known[1]
                            .unwrap_or(remeasured.y)
                            .max(slot.limits.min.y)
                            .min(slot.limits.max[1].unwrap_or(f32::INFINITY));
                    }
                    size
                }
            } else {
                child.measure(LayoutConstraints::loose(max))
            };
            if !size.x.is_finite() || !size.y.is_finite() || size.x < 0.0 || size.y < 0.0 {
                return Err(LayoutError::new(
                    "child.measure",
                    "must return finite nonnegative size",
                ));
            }
            let outer = size + margin.total();
            let gap = if row_count > 0 { self.spacing.x } else { 0.0 };
            if row_count > 0 && x + gap + outer.x > max.x {
                used_width = used_width.max(x);
                y += row_height + self.spacing.y;
                x = 0.0;
                row_height = 0.0;
                row_count = 0;
            }
            if row_count > 0 {
                x += self.spacing.x;
            }
            let offset = Vec2::new(
                padding
                    .left
                    .min(input.known_outer_size[0].unwrap_or(f32::INFINITY))
                    + x
                    + margin.left,
                padding
                    .top
                    .min(input.known_outer_size[1].unwrap_or(f32::INFINITY))
                    + y
                    + margin.top,
            );
            // 旧子节点即使与使用 Slot 的兄弟并存，也保留旧裁剪分配；
            // 显式 Slot 允许溢出。
            if slot.is_none() {
                size.x = size.x.min(max.x);
                size.y = size.y.min((max.y - y).max(0.0));
            }
            placements.push(Some((offset, size, exact)));
            x += outer.x;
            row_height = row_height.max(outer.y);
            row_count += 1;
            if !x.is_finite()
                || !y.is_finite()
                || !(offset.x + size.x).is_finite()
                || !(offset.y + size.y).is_finite()
            {
                return Err(LayoutError::new("geometry", "result is not representable"));
            }
        }
        let size = Vec2::new(used_width.max(x), y + row_height) + padding.total();
        if !size.x.is_finite() || !size.y.is_finite() {
            return Err(LayoutError::new("geometry", "result is not representable"));
        }
        Ok((
            placements,
            input.constraints.constrain(Vec2::new(
                input.known_outer_size[0].unwrap_or(size.x),
                input.known_outer_size[1].unwrap_or(size.y),
            )),
        ))
    }

    /// 先建立完整换行计划，再校验并提交所有子节点几何。
    pub fn arrange_checked(&mut self, rect: Rect) -> Result<(), LayoutError> {
        // Insets 在修改前校验矩形端点和尺寸。
        Insets::default().inset_rect(rect)?;
        let (positions, _) = self.plan(MeasureInput::tight(rect.size()))?;
        for position in positions.iter().flatten() {
            Insets::default().inset_rect(Rect::from_min_max(
                rect.min + position.0,
                rect.min + position.0 + position.1,
            ))?;
        }
        self.sync_slots();
        for (child, position) in self.children.iter_mut().zip(positions) {
            if let Some((offset, size, exact)) = position {
                let assigned = Rect::from_min_max(rect.min + offset, rect.min + offset + size);
                if exact {
                    child.arrange_in_slot(assigned);
                } else {
                    child.arrange(assigned);
                }
            } else if child.visibility().participates_in_layout()
                && child.layout_participation() == LayoutParticipation::Overlay
            {
                child.arrange(rect);
            }
        }
        self.bounds = rect;
        self.clip_bounds = rect;
        self.last_error = None;
        self.dirty = false;
        Ok(())
    }

    pub fn children(&self) -> &[WidgetRef] {
        &self.children
    }

    pub fn children_mut(&mut self) -> &mut [WidgetRef] {
        self.dirty = true;
        &mut self.children
    }

    /// 移除并返回最后一个子节点；存在子节点时使布局失效。
    pub fn pop(&mut self) -> Option<WidgetRef> {
        let child = self.children.pop();
        if let Some(child) = &child {
            self.slots.remove(&child.id());
            self.dirty = true;
        }
        child
    }

    /// 移除全部子节点；集合发生变化时使布局失效。
    pub fn clear(&mut self) {
        if !self.children.is_empty() {
            self.children.clear();
            self.slots.clear();
            self.dirty = true;
        }
    }

    pub fn remove_child(&mut self, id: WidgetId) -> Option<WidgetRef> {
        let index = self.children.iter().position(|child| child.id() == id)?;
        self.dirty = true;
        self.slots.remove(&id);
        Some(self.children.remove(index))
    }

    pub fn padding(&self) -> Vec2 {
        self.padding
    }

    pub fn set_padding(&mut self, padding: Vec2) {
        if self.slot_padding.take().is_some() {
            self.dirty = true;
        }
        let padding = metrics::size(padding);
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.dirty = true;
        }
    }

    pub fn spacing(&self) -> Vec2 {
        self.spacing
    }

    pub fn set_spacing(&mut self, spacing: Vec2) {
        let spacing = metrics::size(spacing);
        if (self.spacing.x - spacing.x).abs() > f32::EPSILON
            || (self.spacing.y - spacing.y).abs() > f32::EPSILON
        {
            self.spacing = spacing;
            self.dirty = true;
        }
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.dirty = true;
        self.children
            .iter_mut()
            .find(|child| child.id() == id)
            .map(|child| child.as_mut())
    }
}

impl Default for WrapBox {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for WrapBox {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        if self.uses_slots() {
            return self.measure_with(MeasureInput {
                constraints,
                known_outer_size: [None, None],
            });
        }
        if self.children.is_empty() {
            return constraints.constrain(Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0));
        }

        let content = constraints.deflate(self.padding);
        let line_limit = content.max.x;
        let mut line_width = 0.0_f32;
        let mut line_height = 0.0_f32;
        let mut used_width = 0.0_f32;
        let mut used_height = 0.0_f32;
        let mut lines = 0_usize;

        for child in &self.children {
            if !child.visibility().participates_in_layout()
                || child.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            let pref = child.measure(LayoutConstraints::loose(content.max));
            let required = if line_width > 0.0 {
                line_width + self.spacing.x + pref.x
            } else {
                pref.x
            };
            if line_width > 0.0 && required > line_limit {
                used_width = used_width.max(line_width);
                used_height += line_height;
                lines += 1;
                line_width = pref.x.min(line_limit);
                line_height = pref.y;
            } else {
                line_width = required.min(line_limit);
                line_height = line_height.max(pref.y);
            }
        }
        if lines == 0 && line_width == 0.0 && line_height == 0.0 {
            return constraints.constrain(Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0));
        }
        used_width = used_width.max(line_width);
        used_height += line_height;
        lines += 1;
        used_height += self.spacing.y * lines.saturating_sub(1) as f32;

        constraints.constrain(Vec2::new(
            used_width + self.padding.x * 2.0,
            used_height + self.padding.y * 2.0,
        ))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if self.uses_slots() {
            self.arrange_in_slot(Rect::from_min_max(origin, origin + metrics::size(max_size)));
            return;
        }
        let max_size = metrics::size(max_size);
        self.clip_bounds = Rect::from_min_max(origin, origin + max_size);
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let max_line_width = (max_size.x - self.padding.x * 2.0).max(0.0);
        let content_max_y = (origin.y + max_size.y - self.padding.y).max(content_origin.y);
        let mut cursor = content_origin;
        let mut line_height: f32 = 0.0;
        let mut max_x = content_origin.x;
        let mut max_y = content_origin.y;

        for child in self.children.iter_mut() {
            if !child.visibility().participates_in_layout() {
                continue;
            }
            if child.layout_participation() == LayoutParticipation::Overlay {
                child.arrange(Rect::from_min_max(origin, origin + max_size));
                continue;
            }
            let pref = child.measure(LayoutConstraints::loose(Vec2::new(
                max_line_width,
                max_size.y,
            )));
            let line_limit = if max_line_width > 0.0 {
                max_line_width
            } else {
                pref.x
            };
            if cursor.x > content_origin.x && cursor.x + pref.x > content_origin.x + line_limit {
                cursor.x = content_origin.x;
                cursor.y += line_height + self.spacing.y;
                line_height = 0.0;
            }

            let child_width = pref.x.min(line_limit);
            let child_height = pref.y.min((content_max_y - cursor.y).max(0.0));
            let child_size = Vec2::new(child_width, child_height);
            let arranged_bounds = Rect::from_min_max(cursor, cursor + child_size);
            child.arrange(arranged_bounds);
            cursor.x = arranged_bounds.max.x + self.spacing.x;
            line_height = line_height.max(arranged_bounds.height());
            max_x = max_x.max(arranged_bounds.max.x);
            max_y = max_y.max(arranged_bounds.max.y);
        }

        let width = (max_x - content_origin.x + self.padding.x).clamp(0.0, max_size.x);
        let height = (max_y - content_origin.y + self.padding.y).clamp(0.0, max_size.y);
        self.bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.push_clip(self.clip_bounds);
        for child in self.children.iter().filter(|child| {
            child.visibility().is_visible()
                && child.layout_participation() == LayoutParticipation::Flow
        }) {
            renderer.render_widget(child.as_ref());
        }
        renderer.pop_clip();
        for child in self.children.iter().filter(|child| {
            child.visibility().is_visible()
                && child.layout_participation() == LayoutParticipation::Overlay
        }) {
            renderer.render_widget(child.as_ref());
        }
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

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for WrapBox {

    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        self.plan(input).map(|(_, size)| size).unwrap_or(Vec2::ZERO)
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        if let Err(error) = self.arrange_checked(rect) {
            self.last_error = Some(error);
        }
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.clip_bounds)
    }
}

#[cfg(test)]
mod tests {
    use crate::widgets::widget::WidgetSurface;
    use super::*;
    use crate::widgets::{Label, WidgetInvalidation};
    use crate::{font::FontAtlas, renderer::Renderer};
    use math::Color32;

    struct OverflowPainter {
        id: WidgetId,
        bounds: Rect,
    }

    impl OverflowPainter {
        fn new() -> Self {
            Self {
                id: Uuid::new_v4(),
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            }
        }
    }

    impl Widget for OverflowPainter {
        fn id(&self) -> WidgetId {
            self.id
        }

        fn preferred_size(&self) -> Vec2 {
            Vec2::new(300.0, 300.0)
        }

        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + max_size);
        }

        fn bounds(&self) -> Rect {
            self.bounds
        }

        fn render(&self, renderer: &mut Renderer) {
            renderer.draw_rect(
                Rect::from_min_max(
                    self.bounds.min - Vec2::splat(100.0),
                    self.bounds.max + Vec2::splat(100.0),
                ),
                Some(Color32::from_rgb(255, 255, 255)),
                None,
            );
        }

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
    }

    #[test]
    fn pop_and_clear_invalidate_dynamic_children() {
        let mut wrap = WrapBox::new();
        wrap.push(Label::new("A"));
        wrap.push(Label::new("B"));
        wrap.mark_clean();

        assert!(wrap.pop().is_some());
        assert_eq!(wrap.children().len(), 1);
        assert_eq!(wrap.invalidation(), WidgetInvalidation::Layout);

        wrap.mark_clean();
        wrap.clear();
        assert!(wrap.children().is_empty());
        assert_eq!(wrap.invalidation(), WidgetInvalidation::Layout);
    }

    #[test]
    fn constrained_measure_accounts_for_wrapped_line_height() {
        let mut wrap = WrapBox::new();
        wrap.set_padding(Vec2::ZERO);
        wrap.set_spacing(Vec2::new(4.0, 6.0));
        wrap.push(crate::widgets::SizeBox::new().with_child(Label::new("AAAAAAAA")));
        wrap.push(crate::widgets::SizeBox::new().with_child(Label::new("BBBBBBBB")));

        let wide = wrap.measure(LayoutConstraints::loose(Vec2::new(400.0, 400.0)));
        let narrow = wrap.measure(LayoutConstraints::loose(Vec2::new(90.0, 400.0)));
        assert!(narrow.y > wide.y);
        assert!(narrow.x <= 90.0);
    }

    #[test]
    fn children_are_sized_and_painted_inside_the_allocated_parent() {
        let mut wrap = WrapBox::new();
        wrap.set_padding(Vec2::ZERO);
        wrap.push(OverflowPainter::new());
        wrap.layout(Vec2::new(10.0, 20.0), Vec2::new(100.0, 60.0));

        let child_bounds = wrap.children()[0].bounds();
        assert!(child_bounds.max.x <= 110.0);
        assert!(child_bounds.max.y <= 80.0);
        assert_eq!(wrap.hit_test_children_clip(), Some(wrap.clip_bounds));

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        wrap.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(!mesh.vertices.is_empty());
        assert!(mesh.vertices.iter().all(|vertex| {
            vertex.clip_min == wrap.clip_bounds.min && vertex.clip_max == wrap.clip_bounds.max
        }));
    }
    fn pixels(width: f32, height: f32) -> ItemLayout {
        ItemLayout {
            size: super::super::LayoutSize {
                width: LayoutLength::Pixels(width),
                height: LayoutLength::Pixels(height),
            },
            ..Default::default()
        }
    }

    #[test]
    fn percent_basis_excludes_padding_but_not_margin_and_wraps_outer_boxes() {
        let mut wrap = WrapBox::new();
        wrap.set_padding_insets(Insets {
            left: 10.0,
            right: 30.0,
            top: 5.0,
            bottom: 7.0,
        })
        .unwrap();
        wrap.set_gap(Vec2::new(4.0, 6.0)).unwrap();
        let mut slot = pixels(0.0, 20.0);
        slot.size.width = LayoutLength::Percent(0.5);
        slot.margin = Insets {
            left: 2.0,
            right: 3.0,
            top: 1.0,
            bottom: 4.0,
        };
        wrap.push_with_slot(Label::new("A"), slot).unwrap();
        wrap.push_with_slot(Label::new("B"), slot).unwrap();
        let rect = Rect::from_min_max(Vec2::new(100.0, 200.0), Vec2::new(340.0, 300.0));
        wrap.arrange_checked(rect).unwrap();
        assert_eq!(wrap.bounds(), rect);
        assert_eq!(
            wrap.content_rect(),
            Some(Rect::from_min_max(
                Vec2::new(110.0, 205.0),
                Vec2::new(310.0, 293.0)
            ))
        );
        assert_eq!(
            wrap.children()[0].bounds(),
            Rect::from_min_max(Vec2::new(112.0, 206.0), Vec2::new(212.0, 226.0))
        );
        assert_eq!(wrap.children()[1].bounds().min, Vec2::new(112.0, 237.0));
    }

    #[test]
    fn finite_max_does_not_resolve_percent_but_definite_zero_does() {
        let mut wrap = WrapBox::new();
        wrap.set_padding(Vec2::ZERO);
        let mut slot = pixels(0.0, 20.0);
        slot.size.width = LayoutLength::Percent(0.5);
        wrap.push_with_slot(Label::new("intrinsic"), slot).unwrap();
        let (_, size) = wrap
            .plan(MeasureInput::loose(Vec2::new(1000.0, 100.0)))
            .unwrap();
        assert!(size.x > 0.0 && size.x < 200.0);
        let (positions, _) = wrap
            .plan(MeasureInput::tight(Vec2::new(1000.0, 100.0)))
            .unwrap();
        assert_eq!(positions[0].unwrap().1.x, 500.0);
        let (positions, _) = wrap
            .plan(MeasureInput::tight(Vec2::new(0.0, 100.0)))
            .unwrap();
        assert_eq!(positions[0].unwrap().1.x, 0.0);
    }

    #[test]
    fn minimum_overflow_preserves_geometry_and_shared_clip() {
        let mut wrap = WrapBox::new();
        wrap.set_padding(Vec2::ZERO);
        let mut slot = pixels(40.0, 20.0);
        slot.limits.min = Vec2::new(200.0, 120.0);
        wrap.push_with_slot(Label::new("wide"), slot).unwrap();
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 50.0));
        wrap.arrange_checked(rect).unwrap();
        assert_eq!(wrap.children()[0].bounds().size(), Vec2::new(200.0, 120.0));
        assert_eq!(wrap.bounds(), rect);
        assert_eq!(wrap.hit_test_children_clip(), Some(rect));
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        wrap.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(
            mesh.vertices
                .iter()
                .all(|v| v.clip_min == rect.min && v.clip_max == rect.max)
        );
    }

    #[test]
    fn slots_follow_reorder_replacement_and_atomic_updates() {
        let mut wrap = WrapBox::new();
        let slot = pixels(50.0, 20.0);
        let a = wrap.push_with_slot(Label::new("A"), slot).unwrap();
        let b = wrap
            .push_with_slot(Label::new("B"), pixels(70.0, 20.0))
            .unwrap();
        wrap.children_mut().swap(0, 1);
        wrap.arrange_checked(Rect::from_min_max(Vec2::ZERO, Vec2::splat(200.0)))
            .unwrap();
        assert_eq!(wrap.children()[0].bounds().width(), 70.0);
        assert_eq!(wrap.children()[1].bounds().width(), 50.0);
        let mut invalid = slot;
        invalid.margin.left = f32::NAN;
        assert!(wrap.set_slot(a, invalid).is_err());
        assert_eq!(wrap.slot(a), Some(&slot));
        let bounds = wrap.bounds();
        wrap.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::splat(f32::NAN)));
        assert!(wrap.last_layout_error().is_some());
        assert_eq!(wrap.bounds(), bounds);
        wrap.children_mut()[0] = Box::new(Label::new("replacement"));
        assert!(wrap.slot(b).is_none());
        wrap.pop();
        assert!(wrap.slot(a).is_none());
        wrap.clear();
        assert!(wrap.slots.is_empty());
        let gap = wrap.spacing();
        assert!(wrap.set_gap(Vec2::new(-1.0, 0.0)).is_err());
        assert_eq!(wrap.spacing(), gap);
    }

    #[test]
    fn legacy_auto_uses_intrinsic_extent_and_rejects_explicit_limits() {
        let mut wrap = WrapBox::new();
        wrap.set_padding(Vec2::ZERO);
        let id = wrap
            .push_with_slot(OverflowPainter::new(), ItemLayout::default())
            .unwrap();
        assert!(wrap.set_slot(id, pixels(20.0, 20.0)).is_err());
        let mut limited = ItemLayout::default();
        limited.limits.min.x = 5.0;
        assert!(wrap.set_slot(id, limited).is_err());
        wrap.arrange_checked(Rect::from_min_max(Vec2::ZERO, Vec2::splat(50.0)))
            .unwrap();
        assert_eq!(wrap.children()[0].bounds().size(), Vec2::splat(300.0));
    }

    #[test]
    fn paragraph_remeasures_at_final_percent_width_before_wrapping_rows() {
        let mut wrap = WrapBox::new();
        wrap.set_padding(Vec2::ZERO);
        wrap.set_gap(Vec2::new(1.0, 5.0)).unwrap();
        let mut slot = ItemLayout::default();
        slot.size.width = LayoutLength::Percent(0.5);
        wrap.push_with_slot(crate::widgets::Typography::paragraph("A long paragraph with enough words to require several lines at a narrow assigned width."), slot).unwrap();
        wrap.push_with_slot(Label::new("next row"), pixels(60.0, 20.0))
            .unwrap();
        wrap.arrange_checked(Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 500.0)))
            .unwrap();
        let paragraph = wrap.children()[0].bounds();
        assert_eq!(paragraph.width(), 50.0);
        assert!(paragraph.height() > 30.0);
        assert_eq!(wrap.children()[1].bounds().min.y, paragraph.height() + 5.0);
        let direct = crate::widgets::Typography::paragraph(
            "A long paragraph with enough words to require several lines at a narrow assigned width.",
        );
        let measured = direct.measure_with(MeasureInput {
            constraints: LayoutConstraints {
                min: Vec2::new(50.0, 0.0),
                max: Vec2::new(50.0, 500.0),
            },
            known_outer_size: [Some(50.0), None],
        });
        assert_eq!(paragraph.height(), measured.y);
    }
    #[test]
    fn loose_constraints_with_known_width_use_that_width_for_row_breaks() {
        let mut wrap = WrapBox::new();
        wrap.set_padding(Vec2::ZERO);
        wrap.set_gap(Vec2::ZERO).unwrap();
        wrap.push_with_slot(Label::new("A"), pixels(60.0, 10.0))
            .unwrap();
        wrap.push_with_slot(Label::new("B"), pixels(60.0, 10.0))
            .unwrap();
        let (positions, size) = wrap
            .plan(MeasureInput {
                constraints: LayoutConstraints::loose(Vec2::splat(500.0)),
                known_outer_size: [Some(100.0), None],
            })
            .unwrap();
        assert_eq!(size, Vec2::new(100.0, 20.0));
        assert_eq!(positions[1].unwrap().0.y, 10.0);
    }
}
