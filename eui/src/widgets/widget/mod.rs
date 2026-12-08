//! 所有 EUI 节点共享的 Widget 接口、标识、指针状态和事件类型。
//!
//! 布局容器和具体控件都依赖这里的最小抽象，因此它是两类模块之间的连接层。

pub mod capabilities;
pub mod event_context;
pub mod event_phase;
pub mod interaction;
pub mod pointer_event;
pub mod pointer_state;
pub mod runtime_update;
pub mod state;
pub mod text_edit_state;
pub mod text_measure;
pub mod ui_event;
pub mod widget_id;
pub mod widget_trait;

pub use capabilities::{
    BoundedSemanticsWidget, ClipboardWidget, OverlayWidget, WidgetExt, WidgetPolicy, WidgetSurface,
};
pub use event_context::{EventContext, PointerCaptureRequest};
pub use event_phase::UiEventPhase;
pub use interaction::EventState;
pub use pointer_event::{PointerButton, PointerEvent, PointerEventKind};
pub use pointer_state::PointerState;
pub use runtime_update::WidgetUpdate;
pub use state::{
    ActivationFocusPolicy, CheckedState, FocusPolicy, LayoutParticipation, SemanticsNode,
    SemanticsRole, WidgetSemantics, WidgetState, WidgetVisibility,
};
pub use text_edit_state::TextEditState;
pub(crate) use text_measure::{
    active_font_measurement_stamp, editing_text_layout_with_request, font_measurement_stamp,
    with_font_measurement_context, with_font_measurement_service_context,
};
pub use text_measure::{
    estimate_text_size, estimate_text_size_with_font, estimate_text_size_with_options,
};
pub use ui_event::{
    UiCommand, UiCommandEvent, UiEvent, UiEventKind, UiFocusEvent, UiFocusEventKind, UiImeEvent,
    UiKey, UiKeyEvent, UiTextEvent, UiWheelEvent,
};
pub use widget_id::WidgetId;
pub use widget_trait::{
    HitTestBehavior, LayoutConstraints, Widget, WidgetInvalidation, WidgetRef,
    dispatch_event_state,
};
