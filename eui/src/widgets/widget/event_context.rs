use super::{event_phase::UiEventPhase, widget_id::WidgetId};

/// 事件上下文，用于在事件回调中获取状态并控制传播。
pub struct EventContext<'a> {
    phase: UiEventPhase,
    target: WidgetId,
    current: WidgetId,
    path: &'a [WidgetId],
    propagation_stopped: bool,
}

impl<'a> EventContext<'a> {
    /// 创建新的事件上下文对象。
    pub fn new(
        phase: UiEventPhase,
        target: WidgetId,
        current: WidgetId,
        path: &'a [WidgetId],
    ) -> Self {
        Self {
            phase,
            target,
            current,
            path,
            propagation_stopped: false,
        }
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

    /// 在当前阶段阻止事件继续传播。
    pub fn stop_propagation(&mut self) {
        self.propagation_stopped = true;
    }

    /// 是否已经请求停止传播。
    pub fn is_propagation_stopped(&self) -> bool {
        self.propagation_stopped
    }
}
