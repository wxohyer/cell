//! 共享 Player 不可变 Scene 运行帧合同的兼容重导出入口。
pub use cell_player::scene::execution::*;
#[cfg(test)]
#[path = "scene_execution/tests.rs"]
mod tests;
