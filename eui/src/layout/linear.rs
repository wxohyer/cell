//! `VBox` 与 `HBox` 共用的线性布局实现。
//!
//! 算法沿主轴依次放置子节点，交叉轴使用父容器提供的可用空间，最后根据实际
//! 放置结果计算自身边界。

use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    layout::metrics,
    renderer::Renderer,
    widgets::widget::{LayoutConstraints, LayoutParticipation, Widget, WidgetId, WidgetRef},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Orientation {
    Vertical,
    Horizontal,
}

pub(crate) struct LinearPanel {
    id: WidgetId,
    children: Vec<WidgetRef>,
    padding: Vec2,
    spacing: f32,
    bounds: Rect,
    orientation: Orientation,
    dirty: bool,
}

impl LinearPanel {
    pub(crate) fn new(orientation: Orientation) -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            padding: Vec2::splat(12.0),
            spacing: 8.0,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            orientation,
            dirty: true,
        }
    }

    pub(crate) fn id(&self) -> WidgetId {
        self.id
    }

    pub(crate) fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        let id = widget.id();
        self.children.push(Box::new(widget));
        self.dirty = true;
        id
    }

    pub(crate) fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        let id = widget.id();
        self.children.push(widget);
        self.dirty = true;
        id
    }

    pub(crate) fn children(&self) -> &[WidgetRef] {
        &self.children
    }

    pub(crate) fn children_mut(&mut self) -> &mut [WidgetRef] {
        self.dirty = true;
        &mut self.children
    }

    /// Traversal-only mutable access used by the Scene router. Unlike the
    /// public container mutation API, walking an existing child path must not
    /// imply that spacing, order, or child structure changed.
    pub(crate) fn children_mut_untracked(&mut self) -> &mut [WidgetRef] {
        &mut self.children
    }

    pub(crate) fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.dirty = true;
        self.children
            .iter_mut()
            .find(|child| child.id() == id)
            .map(|child| child.as_mut())
    }

    pub(crate) fn remove_child(&mut self, id: WidgetId) -> Option<WidgetRef> {
        let index = self.children.iter().position(|child| child.id() == id)?;
        self.dirty = true;
        Some(self.children.remove(index))
    }

    pub(crate) fn pop(&mut self) -> Option<WidgetRef> {
        let child = self.children.pop();
        self.dirty |= child.is_some();
        child
    }

    pub(crate) fn clear(&mut self) {
        if !self.children.is_empty() {
            self.children.clear();
            self.dirty = true;
        }
    }

    pub(crate) fn padding(&self) -> Vec2 {
        self.padding
    }

    pub(crate) fn set_padding(&mut self, padding: Vec2) {
        let padding = metrics::size(padding);
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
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
            self.dirty = true;
        }
    }

    pub(crate) fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        let content_constraints = constraints.deflate(self.padding);
        let mut main: f32 = 0.0;
        let mut cross: f32 = 0.0;
        let mut count = 0usize;

        for child in &self.children {
            if !child.visibility().participates_in_layout()
                || child.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            let pref = child.measure(LayoutConstraints::loose(content_constraints.max));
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

    pub(crate) fn layout(&mut self, origin: Vec2, max_size: Vec2) {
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
            // Match the constraints used by `measure`: padding is not part of
            // the child's available width. Using the full panel width here can
            // under-measure wrapped text, then arrange it into a narrower rect.
            let pref = child.measure(LayoutConstraints::loose(content_max));
            let child_origin;
            let child_max;
            match self.orientation {
                Orientation::Vertical => {
                    child_origin = Vec2::new(content_origin.x, cursor.y);
                    child_max = Vec2::new(available_cross, pref.y);
                }
                Orientation::Horizontal => {
                    child_origin = Vec2::new(cursor.x, content_origin.y);
                    child_max = Vec2::new(pref.x, available_cross);
                }
            }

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
        for child in self.children.iter().filter(|child| {
            child.visibility().is_visible()
                && child.layout_participation() == LayoutParticipation::Flow
        }) {
            renderer.render_widget(child.as_ref());
        }
        for child in self.children.iter().filter(|child| {
            child.visibility().is_visible()
                && child.layout_participation() == LayoutParticipation::Overlay
        }) {
            renderer.render_widget(child.as_ref());
        }
    }

    pub(crate) fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.children.iter().any(|child| child.is_dirty())
    }

    pub(crate) fn own_dirty(&self) -> bool {
        self.dirty
    }

    pub(crate) fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
            child.mark_clean();
        }
    }
}
