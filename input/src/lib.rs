//! Cell 的语义化输入封装。
//!
//! 输入事件先被映射为业务 Action，再按优先级 Context 生成不可变的逐帧快照。
//! 核心接入方式见 crate 根目录的 `README.md`。

mod action;
mod binding;
mod config;
mod context;
mod event;
mod manager;
#[cfg(feature = "ecs")]
mod plugin;
mod ui;

pub use action::{ActionId, ActionKind, ActionPhase, ActionValue, InputActionSnapshot};
pub use config::{ActionConfig, BindingConfig, ContextConfig, InputConfig, InputConfigError};
pub use context::InputContext;
pub use event::InputEvent;
pub use manager::{InputFrame, InputManager};
#[cfg(feature = "ecs")]
pub use plugin::UiInputPlugin;
pub use ui::UiInputFrame;
