use super::{pointer_event::PointerEvent, widget_id::WidgetId};

/// UI 事件类型的统一枚举。
#[derive(Clone, Copy, Debug)]
pub enum UiEventKind {
    Pointer(PointerEvent),
}

/// UI 事件对象，记录事件类型与目标控件。
#[derive(Clone, Copy, Debug)]
pub struct UiEvent {
    pub kind: UiEventKind,
    pub target: WidgetId,
}
