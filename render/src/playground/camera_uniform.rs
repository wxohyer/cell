/// 相机 Uniform 结构体，保存视图和投影矩阵。
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CameraUniformRaw {
    /// 视图投影矩阵。
    pub view_proj: [[f32; 4]; 4],
    /// 仅视图矩阵，方便在 shader 中使用。
    pub view: [[f32; 4]; 4],
    /// 视图矩阵的逆矩阵。
    pub view_inverse: [[f32; 4]; 4],
    /// 视图投影矩阵的逆矩阵。
    pub view_proj_inverse: [[f32; 4]; 4],
    /// 相机位置，第四个分量保留。
    pub camera_position: [f32; 4],
}

impl CameraUniformRaw {
    /// 创建一个单位矩阵的相机 Uniform，适合初始化阶段使用。
    pub fn identity() -> Self {
        Self {
            view_proj: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            view: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            view_inverse: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            view_proj_inverse: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            camera_position: [0.0, 0.0, 0.0, 1.0],
        }
    }
}
