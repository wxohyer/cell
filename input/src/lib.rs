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
mod trigger;
mod ui;

pub use action::{
    ActionId, ActionKind, ActionPhase, ActionValue, InputActionSnapshot, TriggerState,
};
pub use config::{
    ActionConfig, BindingConfig, ContextConfig, InputConfig, InputConfigError,
    ModifierFilterConfig, TriggerConfig,
};
pub use context::InputContext;
pub use event::{InputEvent, ModifierKey, ScrollUnit};
pub use manager::{FileDrop, InputFrame, InputManager, TabletTouchProfile};
#[cfg(feature = "ecs")]
pub use plugin::UiInputPlugin;
use std::sync::atomic::{AtomicBool, Ordering};

static MACOS_HOST: AtomicBool = AtomicBool::new(cfg!(target_os = "macos"));

/// 返回当前宿主操作系统是否为 macOS。
///
/// Native 平台默认为编译目标判定；Web (`wasm32`) 宿主在启动时通过浏览器 UA/platform 注入。
pub fn is_macos_host() -> bool {
    MACOS_HOST.load(Ordering::Relaxed)
}

/// 由平台宿主（例如 Web 浏览器入口）在初始化时设置当前操作系统是否为 macOS。
pub fn set_macos_host(is_macos: bool) {
    MACOS_HOST.store(is_macos, Ordering::Relaxed);
}

static TABLET_TOUCH_HOST: AtomicBool = AtomicBool::new(false);

/// 返回当前宿主是否归类为平板触屏设备（三星 Android、苹果 iPadOS、华为 HarmonyOS 及通用触控平板）。
pub fn is_tablet_touch_host() -> bool {
    TABLET_TOUCH_HOST.load(Ordering::Relaxed)
}

/// 由平台宿主在初始化时设置当前是否运行在平板触屏环境。
pub fn set_tablet_touch_host(is_tablet_touch: bool) {
    TABLET_TOUCH_HOST.store(is_tablet_touch, Ordering::Relaxed);
}

pub use ui::{
    UiFocusNavigation, UiGesture, UiGesturePhase, UiImePreedit, UiInputCollector, UiInputCommand,
    UiInputEvent, UiInputEventKind, UiInputFrame, UiInputKey, UiKeyBinding, UiKeyStroke, UiKeypadKey,
    UiModifiers, UiPointerButton, UiPointerId, UiPointerMeta, UiPointerSource,
};
