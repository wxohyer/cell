//! 低频控件能力协议、策略快照与 `dyn Widget` 统一转发入口。
//!
//! 将浮层、剪贴板、有界语义、表面扩展及只读策略从核心 `Widget` trait 拆离，
//! 使核心 `Widget` 接口保持精简（< 25 方法），同时对 `dyn Widget` 消费方保持零心智负担。

use math::{Rect, Vec2};

use crate::{
    renderer::Renderer,
    widgets::overlay::{OverlayDescriptor, OverlayDismissReason},
};

use super::{
    runtime_update::WidgetUpdate,
    state::{
        ActivationFocusPolicy, FocusPolicy, LayoutParticipation, SemanticsNode, WidgetSemantics,
        WidgetState, WidgetVisibility,
    },
    widget_id::WidgetId,
    widget_trait::{HitTestBehavior, Widget},
};

/// 控件只读策略与高频状态标志的零分配值类型快照。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidgetPolicy {
    pub visibility: WidgetVisibility,
    pub enabled: bool,
    pub layout_participation: LayoutParticipation,
    pub focus_policy: FocusPolicy,
    pub activation_focus_policy: ActivationFocusPolicy,
    pub tab_index: i32,
    pub hit_test_visible: bool,
    pub hit_test_behavior: HitTestBehavior,
    /// Escape cancels this widget's active pointer capture before keyboard focus routing.
    pub escape_cancels_pointer_capture: bool,
    /// 控件显式接收中键按压、捕获与释放。
    pub accepts_middle_pointer: bool,
    pub blocks_disabled_descendants: bool,
    pub paint_affects_descendant_surfaces: bool,
    pub layout_support: crate::layout::LayoutSupport,
    pub needs_frame: bool,
    pub state_bounds_override: Option<Rect>,
}

impl WidgetPolicy {
    pub const DEFAULT: Self = Self {
        visibility: WidgetVisibility::Visible,
        enabled: true,
        layout_participation: LayoutParticipation::Flow,
        focus_policy: FocusPolicy::None,
        activation_focus_policy: ActivationFocusPolicy::Default,
        tab_index: 0,
        hit_test_visible: true,
        hit_test_behavior: HitTestBehavior::SelfAndChildren,
        escape_cancels_pointer_capture: false,
        accepts_middle_pointer: false,
        blocks_disabled_descendants: false,
        paint_affects_descendant_surfaces: true,
        layout_support: crate::layout::LayoutSupport::Slot,
        needs_frame: false,
        state_bounds_override: None,
    };
}

impl Default for WidgetPolicy {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// 拥有独立 Portal／弹层／浮层生命周期的控件能力接口。
pub trait OverlayWidget: Widget {
    /// 描述此控件拥有的可见 Portal／浮层；无浮层时返回 `None`。
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        None
    }
    /// 浮层可见的行内触发区域，使用所有者的保留坐标。
    fn overlay_trigger_bounds(&self) -> Option<Rect> {
        None
    }
    /// 此浮层模态焦点作用域允许的附加保留根；所有者子树始终包含在内。
    fn overlay_focus_roots(&self) -> &[WidgetId] {
        &[]
    }
    /// 应用全局 Overlay Manager 选定的关闭操作。
    fn dismiss_overlay(&mut self, _reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        None
    }
    /// 绘制脱离行内布局的浮层部分；默认转发到 `Widget::render`。
    fn render_overlay(&self, renderer: &mut Renderer) {
        self.render(renderer);
    }
    /// 提供用于定位浮层的场景视口，由 Scene 在布局后调用。
    fn prepare_overlay(&mut self, _viewport: Rect) {}
    /// 允许锚定弹层使用完整场景可用边界定位。
    fn overlay_escapes_parent_clip(&self) -> bool {
        false
    }
    /// 打开的浮层可接管键盘／文本命令，同时保留原文本编辑焦点。
    fn captures_overlay_keyboard(&self) -> bool {
        false
    }
}

/// 参与剪贴板编辑、文本编辑会话退役与 IME 光标定位的控件能力接口。
pub trait ClipboardWidget: Widget {
    /// 返回文本编辑状态快照，用于校验延后执行的剪贴板编辑。
    fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        None
    }
    /// 在宿主程序化切换前退役临时编辑。
    fn retire_text_edit_session(&mut self, _suppress_blur_once: bool) {}
    /// 仅在捕获的编辑修订仍有效时应用已确认的剪贴板读写。
    fn apply_clipboard_edit(&mut self, _edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        None
    }
    /// 子控件完成延后剪贴板编辑后通知组合祖先。
    fn descendant_clipboard_edited(&mut self, _source: WidgetId) -> WidgetUpdate {
        WidgetUpdate::default()
    }
    /// 子控件经辅助技术修改值或选择后，同步组合控件状态。
    fn descendant_semantics_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        self.descendant_clipboard_edited(source)
    }
    /// 子控件执行显式语义清空后同步组合控件。
    fn descendant_semantics_cleared(&mut self, source: WidgetId) -> WidgetUpdate {
        self.descendant_semantics_edited(source)
    }
    /// 仅在宿主确认已复制捕获的文本后调用。
    fn clipboard_copy_completed(&mut self, _text: &str) -> WidgetUpdate {
        WidgetUpdate::default()
    }
    /// 返回平台 IME 候选窗使用的逻辑像素光标矩形。
    fn ime_cursor_rect(&self) -> Option<Rect> {
        None
    }
}

/// 语义与有界辅助功能观察、虚拟子节点与语义命令执行能力接口。
pub trait BoundedSemanticsWidget: Widget {
    /// 返回此控件的平台无关辅助功能信息。
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::default()
    }
    /// Associate a form caption with this field.
    fn set_field_label(&mut self, _label: crate::semantics::FieldLabel) -> bool {
        false
    }
    /// 显式支持有预算的观察者；不能回退到会分配内存的旧 semantics 入口。
    fn bounded_semantics(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Err(crate::SemanticsSnapshotError::UnsupportedWidget)
    }
    /// 按保留子节点顺序提供常数时间的结构槽索引。
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        None
    }
    /// 常数时间读取已校验索引的活动子槽；不分配完整子列表。
    fn bounded_semantics_child(&self, _index: usize) -> Option<&dyn Widget> {
        None
    }
    /// 有界子槽的可变访问形式。
    fn bounded_semantics_child_mut(&mut self, _index: usize) -> Option<&mut dyn Widget> {
        None
    }
    /// 为有界子槽提供附加裁剪，使用父级保留坐标。
    fn bounded_semantics_child_clip(&self, _index: usize) -> Option<Rect> {
        None
    }
    /// 在给定预算内返回当前可观察的选择候选。
    fn bounded_select_options(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<Vec<crate::SemanticsSelectOption>, crate::SemanticsSnapshotError> {
        Ok(Vec::new())
    }
    /// 返回此控件拥有的稳定虚拟行／页签／条目。
    fn semantics_children(&self) -> Vec<SemanticsNode> {
        Vec::new()
    }
    /// 通过控件正常动作辅助入口执行已声明支持的语义命令。
    fn perform_semantics_action(
        &mut self,
        _target: WidgetId,
        _action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        None
    }
    /// 可选的保留后代，在所有者语义操作后接收焦点。
    fn semantics_focus_target(&self) -> Option<WidgetId> {
        None
    }
}

/// 扩展布局 Slot、绘制包络、图标收集、非活动子树遍历、定制命中与滚轮滚动能力接口。
pub trait WidgetSurface: Widget {
    /// 使用父 Slot 解析器提供的已知尺寸测量。
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            return Vec2::ZERO;
        }
        self.measure(input.constraints)
    }
    /// 分配解析后的 Slot 矩形。
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.arrange(rect);
    }
    /// 分配父布局排列阶段产生的最终矩形；默认转交 `layout`。
    fn arrange(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    /// 报告与 `bounds` 同坐标系的保守绘制包络。
    fn surface_paint_bounds(&self, _font_scale: f32) -> Option<Rect> {
        None
    }
    /// 在渲染器借用图集前声明此控件可见的图标请求。
    fn collect_icon_requests(&self, _collector: &mut crate::IconRequestCollector) {}
    /// 访问所有拥有的子节点，包括非活动页面。
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.visit_children(visitor);
    }
    /// `visit_all_children` 的可变访问形式。
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.visit_children_mut(visitor);
    }
    /// `TargetPosition` 自身命中时判断是否保留焦点。
    fn preserves_pointer_focus_at(&self, _position: Vec2) -> bool {
        false
    }
    /// 可选裁剪，限制节点中能够向子节点路由命中的区域。
    fn hit_test_children_clip(&self) -> Option<Rect> {
        None
    }
    /// 允许节点自身装饰在遍历子节点前优先取得命中。
    fn captures_pointer_before_children(&self, _position: Vec2) -> bool {
        false
    }
    /// 查询已排列控件是否可接收滚轮输入。
    fn accepts_wheel_input(&self) -> bool {
        false
    }
    /// 按位置判断仅占控件部分区域的装饰是否接收滚轮。
    fn accepts_wheel_input_at(&self, _position: Vec2) -> bool {
        self.accepts_wheel_input()
    }
    /// 尝试消费逻辑像素滚动增量。
    fn handle_scroll(&mut self, _delta: Vec2) -> bool {
        false
    }
    /// 视口容器绘制或路由子节点时应用的平移偏移。
    fn children_translation(&self) -> Vec2 {
        Vec2::ZERO
    }
}

/// 面向具体控件类型和泛型的策略读取扩展，避免与各能力 trait 方法重名冲突。
pub trait WidgetExt: Widget {
    fn is_dirty(&self) -> bool {
        self.invalidation() != super::widget_trait::WidgetInvalidation::Clean
    }
    fn visibility(&self) -> WidgetVisibility {
        self.widget_policy().visibility
    }
    fn is_enabled(&self) -> bool {
        self.widget_policy().enabled
    }
    fn layout_participation(&self) -> LayoutParticipation {
        self.widget_policy().layout_participation
    }
    fn is_focusable(&self) -> bool {
        self.widget_policy().focus_policy != FocusPolicy::None
    }
    fn focus_policy(&self) -> FocusPolicy {
        self.widget_policy().focus_policy
    }
    fn tab_index(&self) -> i32 {
        self.widget_policy().tab_index
    }
    fn activation_focus_policy(&self) -> ActivationFocusPolicy {
        self.widget_policy().activation_focus_policy
    }
    fn hit_test_visible(&self) -> bool {
        self.widget_policy().hit_test_visible
    }
    fn hit_test_behavior(&self) -> HitTestBehavior {
        self.widget_policy().hit_test_behavior
    }
    fn blocks_disabled_descendants(&self) -> bool {
        self.widget_policy().blocks_disabled_descendants
    }
    fn paint_affects_descendant_surfaces(&self) -> bool {
        self.widget_policy().paint_affects_descendant_surfaces
    }
    fn layout_support(&self) -> crate::layout::LayoutSupport {
        self.widget_policy().layout_support
    }
    fn needs_frame(&self) -> bool {
        self.widget_policy().needs_frame
    }
    fn widget_state(&self) -> WidgetState {
        let policy = self.widget_policy();
        WidgetState {
            id: self.id(),
            bounds: policy.state_bounds_override.unwrap_or_else(|| self.bounds()),
            visibility: policy.visibility,
            layout_participation: policy.layout_participation,
            enabled: policy.enabled,
            hit_test_visible: policy.hit_test_visible,
            invalidation: self.invalidation(),
            focus_policy: policy.focus_policy,
            activation_focus_policy: policy.activation_focus_policy,
            tab_index: policy.tab_index,
            semantics: self
                .as_bounded_semantics()
                .map_or_else(WidgetSemantics::default, BoundedSemanticsWidget::semantics),
        }
    }

    /// Lightweight widget state snapshot skipping `semantics()` construction.
    /// Safe for hit-testing and tree-index passes that do not read `state.semantics`.
    fn widget_state_without_semantics(&self) -> WidgetState {
        let policy = self.widget_policy();
        WidgetState {
            id: self.id(),
            bounds: policy.state_bounds_override.unwrap_or_else(|| self.bounds()),
            visibility: policy.visibility,
            layout_participation: policy.layout_participation,
            enabled: policy.enabled,
            hit_test_visible: policy.hit_test_visible,
            invalidation: self.invalidation(),
            focus_policy: policy.focus_policy,
            activation_focus_policy: policy.activation_focus_policy,
            tab_index: policy.tab_index,
            semantics: WidgetSemantics::default(),
        }
    }
}

impl<T: Widget + ?Sized> WidgetExt for T {}

/// `dyn Widget` 固有能力转发：调用方无需手动 `if let Some(cap) = w.as_*()`。
impl dyn Widget {
    // --- Policy & Derived State ---
    pub fn is_dirty(&self) -> bool {
        self.invalidation() != super::widget_trait::WidgetInvalidation::Clean
    }
    pub fn visibility(&self) -> WidgetVisibility {
        self.widget_policy().visibility
    }
    pub fn is_enabled(&self) -> bool {
        self.widget_policy().enabled
    }
    pub fn layout_participation(&self) -> LayoutParticipation {
        self.widget_policy().layout_participation
    }
    pub fn is_focusable(&self) -> bool {
        self.widget_policy().focus_policy != FocusPolicy::None
    }
    pub fn focus_policy(&self) -> FocusPolicy {
        self.widget_policy().focus_policy
    }
    pub fn tab_index(&self) -> i32 {
        self.widget_policy().tab_index
    }
    pub fn activation_focus_policy(&self) -> ActivationFocusPolicy {
        self.widget_policy().activation_focus_policy
    }
    pub fn hit_test_visible(&self) -> bool {
        self.widget_policy().hit_test_visible
    }
    pub fn hit_test_behavior(&self) -> HitTestBehavior {
        self.widget_policy().hit_test_behavior
    }
    pub fn blocks_disabled_descendants(&self) -> bool {
        self.widget_policy().blocks_disabled_descendants
    }
    pub fn paint_affects_descendant_surfaces(&self) -> bool {
        self.widget_policy().paint_affects_descendant_surfaces
    }
    pub fn layout_support(&self) -> crate::layout::LayoutSupport {
        self.widget_policy().layout_support
    }
    pub fn needs_frame(&self) -> bool {
        self.widget_policy().needs_frame
    }
    pub fn children_translation(&self) -> Vec2 {
        self.as_surface()
            .map_or(Vec2::ZERO, WidgetSurface::children_translation)
    }
    pub fn widget_state(&self) -> WidgetState {
        WidgetExt::widget_state(self)
    }
    pub fn widget_state_without_semantics(&self) -> WidgetState {
        WidgetExt::widget_state_without_semantics(self)
    }

    // --- OverlayWidget ---
    pub fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.as_overlay().and_then(OverlayWidget::overlay_descriptor)
    }
    pub fn overlay_trigger_bounds(&self) -> Option<Rect> {
        self.as_overlay()
            .and_then(OverlayWidget::overlay_trigger_bounds)
    }
    pub fn overlay_focus_roots(&self) -> &[WidgetId] {
        self.as_overlay()
            .map_or(&[], OverlayWidget::overlay_focus_roots)
    }
    pub fn dismiss_overlay(&mut self, reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        self.as_overlay_mut()
            .and_then(|overlay| overlay.dismiss_overlay(reason))
    }
    pub fn render_overlay(&self, renderer: &mut Renderer) {
        if let Some(overlay) = self.as_overlay() {
            overlay.render_overlay(renderer);
        } else {
            self.render(renderer);
        }
    }
    pub fn prepare_overlay(&mut self, viewport: Rect) {
        if let Some(overlay) = self.as_overlay_mut() {
            overlay.prepare_overlay(viewport);
        }
    }
    pub fn overlay_escapes_parent_clip(&self) -> bool {
        self.as_overlay()
            .is_some_and(OverlayWidget::overlay_escapes_parent_clip)
    }
    pub fn captures_overlay_keyboard(&self) -> bool {
        self.as_overlay()
            .is_some_and(OverlayWidget::captures_overlay_keyboard)
    }

    // --- ClipboardWidget ---
    pub fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        self.as_clipboard()
            .and_then(ClipboardWidget::clipboard_snapshot)
    }
    pub fn retire_text_edit_session(&mut self, suppress_blur_once: bool) {
        if let Some(clipboard) = self.as_clipboard_mut() {
            clipboard.retire_text_edit_session(suppress_blur_once);
        }
    }
    pub fn apply_clipboard_edit(&mut self, edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        self.as_clipboard_mut()
            .and_then(|clipboard| clipboard.apply_clipboard_edit(edit))
    }
    pub fn descendant_clipboard_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        self.as_clipboard_mut()
            .map_or_else(WidgetUpdate::default, |clipboard| {
                clipboard.descendant_clipboard_edited(source)
            })
    }
    pub fn descendant_semantics_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        self.as_clipboard_mut()
            .map_or_else(WidgetUpdate::default, |clipboard| {
                clipboard.descendant_semantics_edited(source)
            })
    }
    pub fn descendant_semantics_cleared(&mut self, source: WidgetId) -> WidgetUpdate {
        self.as_clipboard_mut()
            .map_or_else(WidgetUpdate::default, |clipboard| {
                clipboard.descendant_semantics_cleared(source)
            })
    }
    pub fn clipboard_copy_completed(&mut self, text: &str) -> WidgetUpdate {
        self.as_clipboard_mut()
            .map_or_else(WidgetUpdate::default, |clipboard| {
                clipboard.clipboard_copy_completed(text)
            })
    }
    pub fn ime_cursor_rect(&self) -> Option<Rect> {
        self.as_clipboard().and_then(ClipboardWidget::ime_cursor_rect)
    }

    // --- BoundedSemanticsWidget ---
    pub fn semantics(&self) -> WidgetSemantics {
        self.as_bounded_semantics()
            .map_or_else(WidgetSemantics::default, BoundedSemanticsWidget::semantics)
    }
    pub fn set_field_label(&mut self, label: crate::semantics::FieldLabel) -> bool {
        self.as_bounded_semantics_mut()
            .is_some_and(|sem| sem.set_field_label(label))
    }
    pub fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        self.as_bounded_semantics().map_or(
            Err(crate::SemanticsSnapshotError::UnsupportedWidget),
            |sem| sem.bounded_semantics(budget),
        )
    }
    pub fn bounded_semantics_child_count(&self) -> Option<usize> {
        self.as_bounded_semantics()
            .and_then(BoundedSemanticsWidget::bounded_semantics_child_count)
    }
    pub fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        self.as_bounded_semantics()
            .and_then(|sem| sem.bounded_semantics_child(index))
    }
    pub fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        self.as_bounded_semantics_mut()
            .and_then(|sem| sem.bounded_semantics_child_mut(index))
    }
    pub fn bounded_semantics_child_clip(&self, index: usize) -> Option<Rect> {
        self.as_bounded_semantics()
            .and_then(|sem| sem.bounded_semantics_child_clip(index))
    }
    pub fn bounded_select_options(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<Vec<crate::SemanticsSelectOption>, crate::SemanticsSnapshotError> {
        self.as_bounded_semantics()
            .map_or_else(|| Ok(Vec::new()), |sem| sem.bounded_select_options(budget))
    }
    pub fn semantics_children(&self) -> Vec<SemanticsNode> {
        self.as_bounded_semantics()
            .map_or_else(Vec::new, BoundedSemanticsWidget::semantics_children)
    }
    pub fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        self.as_bounded_semantics_mut()
            .and_then(|sem| sem.perform_semantics_action(target, action))
    }
    pub fn semantics_focus_target(&self) -> Option<WidgetId> {
        self.as_bounded_semantics()
            .and_then(BoundedSemanticsWidget::semantics_focus_target)
    }

    // --- WidgetSurface ---
    pub fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        if let Some(surface) = self.as_surface() {
            surface.measure_with(input)
        } else if input.validate().is_err() {
            Vec2::ZERO
        } else {
            self.measure(input.constraints)
        }
    }
    pub fn arrange_in_slot(&mut self, rect: Rect) {
        if let Some(surface) = self.as_surface_mut() {
            surface.arrange_in_slot(rect);
        } else {
            self.layout(rect.min, rect.size());
        }
    }
    pub fn arrange(&mut self, rect: Rect) {
        if let Some(surface) = self.as_surface_mut() {
            surface.arrange(rect);
        } else {
            self.layout(rect.min, rect.size());
        }
    }
    pub fn surface_paint_bounds(&self, font_scale: f32) -> Option<Rect> {
        self.as_surface()
            .and_then(|surface| surface.surface_paint_bounds(font_scale))
    }
    pub fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        if let Some(surface) = self.as_surface() {
            surface.collect_icon_requests(collector);
        }
    }
    pub fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(surface) = self.as_surface() {
            surface.visit_all_children(visitor);
        } else {
            self.visit_children(visitor);
        }
    }
    pub fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(surface) = self.as_surface_mut() {
            surface.visit_all_children_mut(visitor);
        } else {
            self.visit_children_mut(visitor);
        }
    }
    pub fn preserves_pointer_focus_at(&self, position: Vec2) -> bool {
        self.as_surface()
            .is_some_and(|surface| surface.preserves_pointer_focus_at(position))
    }
    pub fn hit_test_children_clip(&self) -> Option<Rect> {
        self.as_surface()
            .and_then(WidgetSurface::hit_test_children_clip)
    }
    pub fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.as_surface()
            .is_some_and(|surface| surface.captures_pointer_before_children(position))
    }
    pub fn accepts_wheel_input(&self) -> bool {
        self.as_surface()
            .is_some_and(WidgetSurface::accepts_wheel_input)
    }
    pub fn accepts_wheel_input_at(&self, position: Vec2) -> bool {
        self.as_surface()
            .is_some_and(|surface| surface.accepts_wheel_input_at(position))
    }
    pub fn handle_scroll(&mut self, delta: Vec2) -> bool {
        self.as_surface_mut()
            .is_some_and(|surface| surface.handle_scroll(delta))
    }
}
