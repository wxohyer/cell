/// 渲染模式枚举，控制模型的渲染方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderMode {
    /// 正常带光照渲染。
    Lit,
    /// 线框模式，用于调试网格结构。
    Wireframe,
    /// 纯白色着色，方便检查光照以外的影响。
    White,
}

impl RenderMode {
    /// 获取下一个渲染模式，方便在 UI 中循环切换。
    pub fn next(self) -> Self {
        match self {
            Self::Lit => Self::Wireframe,
            Self::Wireframe => Self::White,
            Self::White => Self::Lit,
        }
    }
}
