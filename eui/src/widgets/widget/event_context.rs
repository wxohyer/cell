use math::{Rect, Vec2};

use crate::motion::MotionTheme;
use crate::widgets::{
    action::{UiAction, UiActionKind, UiActionValue},
    cursor::CursorIcon,
};

use super::{
    event_phase::UiEventPhase, runtime_update::WidgetUpdate, widget_id::WidgetId,
    widget_trait::WidgetInvalidation,
};

/// 处理路由事件时请求的指针捕获变更，由场景统一落实。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerCaptureRequest {
    /// 将后续指针事件路由到此控件的路径。
    Capture(WidgetId),
    /// 结束沿当前捕获路径进行的指针路由。
    Release,
}

/// 当前事件回调产生的请求集合，持有 Action 与焦点／捕获／失效等意图；全局状态由场景落实。
#[derive(Debug, Default)]
pub(crate) struct EventOutput {
    pub(crate) actions: Vec<UiAction>,
    pub(crate) focus_request: Option<WidgetId>,
    pub(crate) pointer_capture: Option<PointerCaptureRequest>,
    pub(crate) invalidation: WidgetInvalidation,
    pub(crate) captured_move_layout_surface: Option<Rect>,
    pub(crate) cursor_icon: Option<CursorIcon>,
    pub(crate) clipboard_text: Option<String>,
    pub(crate) clipboard_intents: Vec<crate::ClipboardIntent>,
}

/// 一次路由回调的上下文，借用目标路径并提供焦点等观察值；积累传播控制和宿主请求，不直接拥有全局输入状态。
pub struct EventContext<'a> {
    phase: UiEventPhase,
    target: WidgetId,
    current: WidgetId,
    path: &'a [WidgetId],
    scene_translation: Vec2,
    focused_widget: Option<WidgetId>,
    focus_visible: bool,
    motion_theme: MotionTheme,
    propagation_stopped: bool,
    preserve_activation_focus: bool,
    semantic_activation: bool,
    semantic_activation_target: Option<WidgetId>,
    overlay_keyboard_target: bool,
    window_focused: bool,
    pub(crate) focus_invalidated: bool,
    output: EventOutput,
}

impl<'a> EventContext<'a> {
    /// 创建新的事件上下文对象。
    pub fn new(
        phase: UiEventPhase,
        target: WidgetId,
        current: WidgetId,
        path: &'a [WidgetId],
    ) -> Self {
        Self::new_for_scene(
            phase,
            target,
            current,
            path,
            None,
            false,
            MotionTheme::default(),
        )
    }

    pub(crate) fn new_for_scene(
        phase: UiEventPhase,
        target: WidgetId,
        current: WidgetId,
        path: &'a [WidgetId],
        focused_widget: Option<WidgetId>,
        focus_visible: bool,
        motion_theme: MotionTheme,
    ) -> Self {
        Self {
            phase,
            target,
            current,
            path,
            scene_translation: Vec2::ZERO,
            focused_widget,
            focus_visible,
            motion_theme,
            propagation_stopped: false,
            preserve_activation_focus: false,
            semantic_activation: false,
            semantic_activation_target: None,
            overlay_keyboard_target: false,
            window_focused: true,
            focus_invalidated: false,
            output: EventOutput::default(),
        }
    }

    pub(crate) fn set_activation_context(&mut self, preserve_focus: bool, semantic: bool) {
        self.preserve_activation_focus = preserve_focus;
        self.semantic_activation = semantic;
    }

    pub(crate) fn set_overlay_keyboard_target(&mut self, owns_keyboard: bool) {
        self.overlay_keyboard_target = owns_keyboard;
    }

    /// 此浮层拥有当前键盘流，而另一控件仍可保留逻辑焦点；
    /// 不表示 `is_focused` 或焦点可见。
    pub fn owns_overlay_keyboard(&self) -> bool {
        self.overlay_keyboard_target
    }

    pub fn is_window_focused(&self) -> bool {
        self.window_focused
    }
    pub(crate) fn set_window_focused(&mut self, focused: bool) {
        self.window_focused = focused;
    }

    /// 连续编辑的取消边界；普通切焦仍由各控件决定是否确认。
    pub(crate) fn cancels_edit(&self, event: &crate::UiEvent) -> bool {
        use crate::{PointerEventKind, UiEventKind, UiFocusEventKind, UiKey};
        match &event.kind {
            UiEventKind::Pointer(p) => p.kind == PointerEventKind::Cancel,
            UiEventKind::Key(k) => k.key == UiKey::Escape,
            UiEventKind::Focus(f) => {
                f.kind == UiFocusEventKind::Out && (!self.window_focused || self.focus_invalidated)
            }
            _ => false,
        }
    }
    /// 目标收到显式辅助技术激活，与键盘焦点相互独立。
    pub fn is_semantic_activation(&self) -> bool {
        self.semantic_activation
    }

    /// 本次统一路由正在执行的辅助技术 Activate 目标；所有传播阶段读取相同身份。
    /// 不改变 is_semantic_activation 对“当前节点正被激活”的既有含义。
    pub fn semantic_activation_target(&self) -> Option<WidgetId> {
        self.semantic_activation_target
    }
    pub(crate) fn set_semantic_activation_target(&mut self, target: Option<WidgetId>) {
        self.semantic_activation_target = target;
    }

    /// 当前事件所处的传播阶段。
    pub fn phase(&self) -> UiEventPhase {
        self.phase
    }

    /// 当前处理事件的控件 ID。
    pub fn current_target(&self) -> WidgetId {
        self.current
    }

    /// 事件的最终目标控件 ID。
    pub fn target(&self) -> WidgetId {
        self.target
    }

    /// 获取从根节点到目标控件的路径。
    pub fn path(&self) -> &'a [WidgetId] {
        self.path
    }

    /// 将路由给当前控件的逻辑坐标转换为场景坐标，用于跨控件交互。
    pub fn scene_position(&self, position: Vec2) -> Vec2 {
        position + self.scene_translation
    }

    pub(crate) fn set_scene_translation(&mut self, translation: Vec2) {
        self.scene_translation = translation;
    }

    pub fn is_focused(&self) -> bool {
        self.focused_widget == Some(self.current)
    }

    pub fn is_focus_visible(&self) -> bool {
        self.is_focused() && self.focus_visible
    }

    pub fn motion_theme(&self) -> MotionTheme {
        self.motion_theme
    }

    /// 在当前阶段阻止事件继续传播。
    pub fn stop_propagation(&mut self) {
        self.propagation_stopped = true;
    }

    /// 是否已经请求停止传播。
    pub fn is_propagation_stopped(&self) -> bool {
        self.propagation_stopped
    }

    /// 只读查看本次事件回调产生的回执；组合适配器在同一上下文委托标准控件后，
    /// 可检查新增的尾部回执。
    pub(crate) fn current_actions(&self) -> &[UiAction] {
        &self.output.actions
    }

    /// 以当前处理事件的控件为来源发出控件无关的 Action。
    pub fn emit_action(&mut self, kind: UiActionKind) {
        self.output.actions.push(UiAction::new(self.current, kind));
    }

    /// 以当前控件为来源发出携带结构化值的控件无关 Action。
    pub fn emit_action_value(&mut self, kind: UiActionKind, value: UiActionValue) {
        self.output
            .actions
            .push(UiAction::new(self.current, kind).with_value(value));
    }

    /// 为当前处理事件的控件请求键盘焦点。
    pub fn request_focus(&mut self) {
        self.request_focus_for(self.current);
    }

    /// 为活动焦点作用域内可聚焦的控件请求键盘焦点；最终有效性由场景校验。
    pub fn request_focus_for(&mut self, widget: WidgetId) {
        if widget != self.current || !self.preserve_activation_focus {
            self.output.focus_request = Some(widget);
        }
    }

    /// 请求将指针捕获到当前处理事件的控件。
    pub fn capture_pointer(&mut self) {
        self.output.pointer_capture = Some(PointerCaptureRequest::Capture(self.current));
    }

    /// 请求释放活动指针捕获。
    pub fn release_pointer(&mut self) {
        self.output.pointer_capture = Some(PointerCaptureRequest::Release);
    }

    /// 请求重绘，不使布局失效。
    pub fn request_paint(&mut self) {
        self.output.invalidation = self.output.invalidation.max(WidgetInvalidation::Paint);
    }

    /// 请求重新布局并重绘。
    pub fn request_layout(&mut self) {
        self.output.invalidation = self.output.invalidation.max(WidgetInvalidation::Layout);
    }

    /// Permit an existing layout request to share a pass with the next captured
    /// primary Move. The rectangle is a priority hit surface of this target in
    /// the pending layout, in Widget coordinates. The owner must preserve its
    /// bounds, ancestor/sibling geometry and interaction state. Changes to
    /// visibility, routing or gesture phase require an ordinary layout.
    pub fn coalesce_captured_move_layout_in(&mut self, surface: Rect) {
        self.output.captured_move_layout_surface = Some(surface);
    }

    /// 为本次事件处理请求平台光标。
    pub fn set_cursor_icon(&mut self, cursor_icon: CursorIcon) {
        self.output.cursor_icon = Some(cursor_icon);
    }

    /// 提供应由平台宿主写入剪贴板的文本。
    pub fn set_clipboard_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.output.clipboard_intents.push(crate::ClipboardIntent {
            source: self.current,
            edit_revision: 0,
            operation: crate::ClipboardOperation::Copy,
            text: Some(text.clone()),
        });
        self.output.clipboard_text = Some(text);
    }

    pub fn request_clipboard(&mut self, intent: crate::ClipboardIntent) {
        self.output.clipboard_intents.push(intent);
    }

    /// 将保留控件的更新结果合并到本次路由事件的输出集合。
    pub fn apply_widget_update(&mut self, update: WidgetUpdate) {
        self.output.actions.extend(update.actions);
        if update.focus_requested {
            self.request_focus();
        }
        if update.layout_requested {
            self.request_layout();
        }
        if let Some(cursor_icon) = update.cursor_icon {
            self.set_cursor_icon(cursor_icon);
        }
        if let Some(text) = update.clipboard_text {
            if update.clipboard_intents.is_empty() {
                self.set_clipboard_text(text);
            } else {
                self.output.clipboard_text = Some(text);
            }
        }
        self.output
            .clipboard_intents
            .extend(update.clipboard_intents);
    }

    pub(crate) fn finish(self) -> (bool, EventOutput) {
        (self.propagation_stopped, self.output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_is_attributed_to_current_target_and_keeps_strongest_invalidation() {
        let root = WidgetId::from_u128(1);
        let target = WidgetId::from_u128(2);
        let path = [root, target];
        let mut ctx = EventContext::new(UiEventPhase::Bubble, target, root, &path);

        ctx.emit_action_value(UiActionKind::Custom, UiActionValue::Text("saved".into()));
        ctx.request_paint();
        ctx.request_layout();
        ctx.request_paint();
        ctx.request_focus();
        ctx.capture_pointer();
        ctx.set_cursor_icon(CursorIcon::Default);
        ctx.set_clipboard_text("clipboard");
        ctx.stop_propagation();

        let (stopped, output) = ctx.finish();
        assert!(stopped);
        assert_eq!(output.actions[0].source, root);
        assert_eq!(output.focus_request, Some(root));
        assert_eq!(
            output.pointer_capture,
            Some(PointerCaptureRequest::Capture(root))
        );
        assert_eq!(output.invalidation, WidgetInvalidation::Layout);
        assert_eq!(output.cursor_icon, Some(CursorIcon::Default));
        assert_eq!(output.clipboard_text.as_deref(), Some("clipboard"));
    }

    #[test]
    fn later_focus_and_capture_requests_replace_earlier_requests() {
        let root = WidgetId::from_u128(1);
        let target = WidgetId::from_u128(2);
        let path = [root, target];
        let mut ctx = EventContext::new(UiEventPhase::Target, target, target, &path);

        ctx.request_focus_for(root);
        ctx.request_focus_for(target);
        ctx.capture_pointer();
        ctx.release_pointer();

        let (_, output) = ctx.finish();
        assert_eq!(output.focus_request, Some(target));
        assert_eq!(output.pointer_capture, Some(PointerCaptureRequest::Release));
    }
}

#[cfg(test)]
mod activation_tests {
    use super::*;
    #[test]
    fn preserving_activation_blocks_only_implicit_self_focus() {
        let target = WidgetId::from_u128(1);
        let other = WidgetId::from_u128(2);
        let path = [target];
        let mut ctx = EventContext::new(UiEventPhase::Target, target, target, &path);
        ctx.set_activation_context(true, true);
        assert!(!ctx.is_focused());
        assert!(ctx.is_semantic_activation());
        ctx.request_focus();
        assert_eq!(ctx.output.focus_request, None);
        ctx.request_focus_for(other);
        assert_eq!(ctx.output.focus_request, Some(other));
    }
}
