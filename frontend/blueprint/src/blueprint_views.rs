//! 蓝图视图控制器门面：定义 BlueprintViews 句柄并拆分调试同步、检查器、交互回执与画布导航子模块。

//! 蓝图视图协调器（BlueprintViews）：连接宿主状态、属性检查器、导航与画布 Widget。
use super::*;

#[derive(Clone, Default)]
pub struct BlueprintViews {
    pub(super) state: Rc<RefCell<State>>,
}

#[path = "blueprint_views/debug_and_sync.rs"]
mod debug_and_sync;
#[path = "blueprint_views/inspector.rs"]
mod inspector;
pub(super) use inspector::input_device_icon;
#[path = "blueprint_views/interaction_and_receipts.rs"]
mod interaction_and_receipts;
#[path = "blueprint_views/navigation_and_actions.rs"]
mod navigation_and_actions;
