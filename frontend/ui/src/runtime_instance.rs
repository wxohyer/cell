//! 共享 Player UI 驱动的兼容入口：重导出运行类型，并绑定作者侧资源引用类型。
//! 正式运行实现位于 `cell_player::ui`，此处不复制实例或输入驱动逻辑。
pub use cell_player::ui::runtime_instance::{
    MAX_RUNTIME_STATE_BYTES, MAX_RUNTIME_VALUE_BYTES, RuntimeInputGate, RuntimeInputLease,
    RuntimeUiAutomationAction, RuntimeUiAutomationActionKind, RuntimeUiAutomationNode,
    RuntimeUiAutomationObservation, RuntimeUiAutomationTarget, RuntimeUiEvent, RuntimeUiEventKind,
    RuntimeUiFrame, RuntimeUiState,
};
/// 绑定作者侧资源引用类型的共享 Player UI 实例；运行状态与输入驱动仍由 Player 实现。
pub type RuntimeUiInstance =
    cell_player::ui::runtime_instance::RuntimeUiInstance<cell_project::ProjectDomainAssetReference>;
#[cfg(test)]
use crate::prepared_scene::{PreparedUiDocument, PreparedUiScene};
#[cfg(test)]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
#[cfg(test)]
use eui::{Theme, UiEventKind, UiInput, UiScene, UiValue, WidgetFactoryRegistry};
#[cfg(test)]
use math::Vec2;
#[cfg(test)]
use ui_editor::UiNodeId;
#[cfg(test)]
mod resource_tests;
#[cfg(test)]
mod tests;
