use crate::playground::RenderMode;

/// Playground 渲染选项 Uniform，驱动 shader 的渲染模式。
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct RenderOptionsUniform {
    /// 当前渲染模式的枚举值。
    pub render_mode: u32,
    /// 保留字段，保证 16 字节对齐。
    pub _padding0: [u32; 3],
    /// 额外保留空间，便于未来扩展。
    pub _padding1: [u32; 4],
}

impl RenderOptionsUniform {
    /// 根据渲染模式快速创建一个 Uniform。
    pub fn from_mode(mode: RenderMode) -> Self {
        Self {
            render_mode: mode as u32,
            _padding0: [0; 3],
            _padding1: [0; 4],
        }
    }
}
