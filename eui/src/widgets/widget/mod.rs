//! 基础控件接口与事件系统的拆分模块。

pub mod event_context;
pub mod event_phase;
pub mod interaction;
pub mod pointer_event;
pub mod pointer_state;
pub mod text_edit_state;
pub mod text_measure;
pub mod ui_event;
pub mod widget_id;
pub mod widget_trait;

pub use event_context::EventContext;
pub use event_phase::UiEventPhase;
pub use interaction::WidgetInteraction;
pub use pointer_event::{PointerEvent, PointerEventKind};
pub use pointer_state::PointerState;
pub use text_edit_state::TextEditState;
pub use text_measure::estimate_text_size;
pub use ui_event::{UiEvent, UiEventKind};
pub use widget_id::WidgetId;
pub use widget_trait::{Widget, WidgetRef};
