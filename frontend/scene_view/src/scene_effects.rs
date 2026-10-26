//! 唯一共享 Scene 帧采样器的兼容入口；正式实现位于 Player。
pub use cell_player::scene::scene_effects::*;
#[cfg(test)]
#[path = "scene_effects_tests.rs"]
pub(crate) mod tests;
