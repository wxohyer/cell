//! 保留式多表面切换容器（`ViewSwitcher` / `ViewSwitcherLayer`）。
//!
//! 用于在同一槽位内托管多个独立保留子树（如设计画布与蓝图逻辑双视图），
//! 按当前活动键自动在 `Visible` 与 `Collapsed` 之间切换，支持延迟挂载子控件，
//! 同时保留折叠层的语义与主题传播路径。

use std::any::Any;

use eui::{
    BoundedSemanticsWidget, HitTestBehavior, LayoutConstraints, Renderer, Widget, WidgetExt,
    WidgetId, WidgetInvalidation, WidgetPolicy, WidgetRef, WidgetSurface, WidgetVisibility,
};
use math::{Rect, Vec2};

/// 单个可切换保留层：当外部状态回调返回 `key` 时显示，否则折叠。
pub struct ViewSwitcherLayer<K: Copy + Eq + 'static> {
    id: WidgetId,
    child: Option<WidgetRef>,
    current: Box<dyn Fn() -> K>,
    key: K,
    bounds: Rect,
    dirty: bool,
    last: K,
}

impl<K: Copy + Eq + 'static> ViewSwitcherLayer<K> {
    /// 创建已装载子控件的保留层。
    pub fn new(child: WidgetRef, key: K, current: impl Fn() -> K + 'static) -> Self {
        let last = current();
        Self {
            id: WidgetId::new_v4(),
            child: Some(child),
            current: Box::new(current),
            key,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            last,
        }
    }

    /// 创建延迟装载子控件的保留层；后续可通过 [`Self::install_child`] 挂载。
    pub fn lazy(key: K, current: impl Fn() -> K + 'static) -> Self {
        let last = current();
        Self {
            id: WidgetId::new_v4(),
            child: None,
            current: Box::new(current),
            key,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            last,
        }
    }

    /// 返回该层对应的切换键。
    pub fn key(&self) -> K {
        self.key
    }

    /// 延迟装载或替换该层的子控件，并在已有有效边界时立即同步槽位。
    pub fn install_child(&mut self, mut child: WidgetRef) {
        if self.bounds.width() > 0.0 || self.bounds.height() > 0.0 {
            child.arrange_in_slot(self.bounds);
        }
        self.child = Some(child);
        self.dirty = true;
    }
}

impl<K: Copy + Eq + 'static> Widget for ViewSwitcherLayer<K> {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn preferred_size(&self) -> Vec2 {
        self.child
            .as_ref()
            .map_or(Vec2::ZERO, |child| child.preferred_size())
    }

    fn measure(&self, input: LayoutConstraints) -> Vec2 {
        if self.visibility().participates_in_layout()
            && let Some(child) = self.child.as_ref()
        {
            child.measure(input)
        } else {
            Vec2::ZERO
        }
    }

    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.visibility().is_visible()
            && let Some(child) = self.child.as_ref()
        {
            renderer.render_widget(child.as_ref());
        }
    }

    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        if self.visibility().participates_in_layout()
            && let Some(child) = self.child.as_ref()
        {
            visit(child.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        if self.visibility().participates_in_layout()
            && let Some(child) = self.child.as_mut()
        {
            visit(child.as_mut());
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.last != (self.current)() {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.last = (self.current)();
        if self.visibility().participates_in_layout()
            && let Some(child) = self.child.as_mut()
        {
            child.mark_clean();
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            visibility: if (self.current)() == self.key {
                WidgetVisibility::Visible
            } else {
                WidgetVisibility::Collapsed
            },
            hit_test_behavior: HitTestBehavior::ChildrenOnly,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }
}

impl<K: Copy + Eq + 'static> BoundedSemanticsWidget for ViewSwitcherLayer<K> {
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.child.is_some()))
    }

    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        (index == 0).then_some(self.child.as_deref()).flatten()
    }

    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0 {
            self.child.as_deref_mut()
        } else {
            None
        }
    }
}

impl<K: Copy + Eq + 'static> WidgetSurface for ViewSwitcherLayer<K> {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        if let Some(child) = self.child.as_mut() {
            child.arrange_in_slot(rect);
        }
        self.dirty = true;
    }

    fn visit_all_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        if let Some(child) = self.child.as_ref() {
            visit(child.as_ref());
        }
    }

    fn visit_all_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(child) = self.child.as_mut() {
            visit(child.as_mut());
        }
    }
}

/// 托管多个 [`ViewSwitcherLayer`] 的槽位容器，仅绘制当前可见层。
pub struct ViewSwitcher<K: Copy + Eq + 'static> {
    id: WidgetId,
    bounds: Rect,
    children: Vec<ViewSwitcherLayer<K>>,
    preferred_size: Vec2,
    dirty: bool,
    on_paint: Option<Box<dyn Fn(K, Rect)>>,
}

impl<K: Copy + Eq + 'static> ViewSwitcher<K> {
    pub fn new(children: Vec<ViewSwitcherLayer<K>>) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            children,
            preferred_size: Vec2::new(640.0, 480.0),
            dirty: true,
            on_paint: None,
        }
    }

    pub fn with_preferred_size(mut self, size: Vec2) -> Self {
        self.preferred_size = size;
        self
    }

    /// 每次某个可见层完成绘制时触发的只读观察回调（如记录首帧已绘制修订）。
    pub fn with_on_paint(mut self, on_paint: impl Fn(K, Rect) + 'static) -> Self {
        self.on_paint = Some(Box::new(on_paint));
        self
    }
}

impl<K: Copy + Eq + 'static> Widget for ViewSwitcher<K> {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn preferred_size(&self) -> Vec2 {
        self.preferred_size
    }

    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }

    fn render(&self, renderer: &mut Renderer) {
        for child in &self.children {
            if child.visibility().is_visible() {
                renderer.render_widget(child);
                if let Some(on_paint) = &self.on_paint {
                    on_paint(child.key, child.bounds);
                }
            }
        }
    }

    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        for child in &self.children {
            visit(child);
        }
    }

    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        for child in &mut self.children {
            visit(child);
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
            child.mark_clean();
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            hit_test_behavior: HitTestBehavior::ChildrenOnly,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }
}

impl<K: Copy + Eq + 'static> BoundedSemanticsWidget for ViewSwitcher<K> {
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(self.children.len())
    }

    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        self.children.get(index).map(|child| child as &dyn Widget)
    }

    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        self.children
            .get_mut(index)
            .map(|child| child as &mut dyn Widget)
    }
}

impl<K: Copy + Eq + 'static> WidgetSurface for ViewSwitcher<K> {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        for child in &mut self.children {
            child.arrange_in_slot(rect);
        }
        self.dirty = true;
    }
}
