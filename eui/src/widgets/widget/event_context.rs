use crate::motion::MotionTheme;
use crate::widgets::{
    action::{UiAction, UiActionKind, UiActionValue},
    cursor::CursorIcon,
};

use super::{
    event_phase::UiEventPhase, runtime_update::WidgetUpdate, widget_id::WidgetId,
    widget_trait::WidgetInvalidation,
};

/// A pointer-capture change requested while handling a routed event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerCaptureRequest {
    /// Route subsequent pointer events to this widget's path.
    Capture(WidgetId),
    /// Stop routing pointer events through the current capture path.
    Release,
}

#[derive(Debug, Default)]
pub(crate) struct EventOutput {
    pub(crate) actions: Vec<UiAction>,
    pub(crate) focus_request: Option<WidgetId>,
    pub(crate) pointer_capture: Option<PointerCaptureRequest>,
    pub(crate) invalidation: WidgetInvalidation,
    pub(crate) cursor_icon: Option<CursorIcon>,
    pub(crate) clipboard_text: Option<String>,
    pub(crate) clipboard_intents: Vec<crate::ClipboardIntent>,
}

/// 事件上下文，用于在事件回调中获取状态并控制传播。
pub struct EventContext<'a> {
    phase: UiEventPhase,
    target: WidgetId,
    current: WidgetId,
    path: &'a [WidgetId],
    focused_widget: Option<WidgetId>,
    focus_visible: bool,
    motion_theme: MotionTheme,
    propagation_stopped: bool,
    preserve_activation_focus: bool,
    semantic_activation: bool,
    overlay_keyboard_target: bool,
    window_focused: bool,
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
            focused_widget,
            focus_visible,
            motion_theme,
            propagation_stopped: false,
            preserve_activation_focus: false,
            semantic_activation: false,
            overlay_keyboard_target: false,
            window_focused: true,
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

    /// This overlay owns the current keyboard stream while another widget may
    /// retain logical focus. Does not imply is_focused or focus-visible.
    pub fn owns_overlay_keyboard(&self) -> bool {
        self.overlay_keyboard_target
    }

    pub fn is_window_focused(&self) -> bool {
        self.window_focused
    }
    pub(crate) fn set_window_focused(&mut self, focused: bool) {
        self.window_focused = focused;
    }
    /// Explicit assistive activation of this target, independent of keyboard focus.
    pub fn is_semantic_activation(&self) -> bool {
        self.semantic_activation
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

    /// Read-only receipts emitted in this event callback. Composite adapters may
    /// inspect a suffix after delegating to a standard control in this same context.
    pub(crate) fn current_actions(&self) -> &[UiAction] {
        &self.output.actions
    }

    /// Emits a widget-independent action from the widget currently handling the event.
    pub fn emit_action(&mut self, kind: UiActionKind) {
        self.output.actions.push(UiAction::new(self.current, kind));
    }

    /// Emits a widget-independent action with a structured value.
    pub fn emit_action_value(&mut self, kind: UiActionKind, value: UiActionValue) {
        self.output
            .actions
            .push(UiAction::new(self.current, kind).with_value(value));
    }

    /// Requests keyboard focus for the widget currently handling the event.
    pub fn request_focus(&mut self) {
        self.request_focus_for(self.current);
    }

    /// Requests keyboard focus for a focusable widget in the active focus scope.
    pub fn request_focus_for(&mut self, widget: WidgetId) {
        if widget != self.current || !self.preserve_activation_focus {
            self.output.focus_request = Some(widget);
        }
    }

    /// Captures the pointer to the widget currently handling the event.
    pub fn capture_pointer(&mut self) {
        self.output.pointer_capture = Some(PointerCaptureRequest::Capture(self.current));
    }

    /// Releases the active pointer capture.
    pub fn release_pointer(&mut self) {
        self.output.pointer_capture = Some(PointerCaptureRequest::Release);
    }

    /// Requests repaint without invalidating layout.
    pub fn request_paint(&mut self) {
        self.output.invalidation = self.output.invalidation.max(WidgetInvalidation::Paint);
    }

    /// Requests a layout pass followed by repaint.
    pub fn request_layout(&mut self) {
        self.output.invalidation = self.output.invalidation.max(WidgetInvalidation::Layout);
    }

    /// Selects the platform cursor for this event pass.
    pub fn set_cursor_icon(&mut self, cursor_icon: CursorIcon) {
        self.output.cursor_icon = Some(cursor_icon);
    }

    /// Supplies text that the platform host should write to its clipboard.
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

    /// Merges a retained widget update into this routed event transaction.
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
