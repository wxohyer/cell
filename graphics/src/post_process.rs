//! CPU 侧全屏后处理效果描述（类 Unity URP Post-Processing Volume / Stack 数据层）。
//!
//! 纯 CPU 数据结构，不持有任何 GPU 纹理或管线资源；由控件在 `Renderer` 绘制阶段提交，
//! 随 `UiMesh` 传递至渲染后端，由全局全屏后处理管线按需执行。

use math::Vec2;

/// 单个全屏液化「向前推」笔刷参数（屏幕逻辑坐标，4 个可控参数）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UiLiquifyBrush {
    /// 笔刷中心位置（屏幕逻辑坐标 px）。
    pub pos: Vec2,
    /// 笔刷半径（屏幕逻辑像素 px）。
    pub radius: f32,
    /// 笔刷推动方向（单位向量）。
    pub dir: Vec2,
    /// 笔刷压力（最大推挤位移幅度，屏幕逻辑像素 px）。
    pub pressure: f32,
}

impl UiLiquifyBrush {
    pub fn new(pos: Vec2, radius: f32, dir: Vec2, pressure: f32) -> Self {
        Self {
            pos,
            radius,
            dir,
            pressure,
        }
    }

    pub fn is_effective(&self) -> bool {
        self.pos.x.is_finite()
            && self.pos.y.is_finite()
            && self.dir.x.is_finite()
            && self.dir.y.is_finite()
            && self.radius.is_finite()
            && self.pressure.is_finite()
            && self.radius > 1e-3
            && self.pressure > 1e-3
            && self.dir.length_squared() > 1e-6
    }
}

/// 单个径向鼓胀笔刷。通过从中心向内的逆向采样将画面向外推开。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiLiquifyBulgeBrush {
    /// 笔刷中心（屏幕逻辑坐标）。
    pub pos: Vec2,
    /// 笔刷半径（屏幕逻辑像素）。
    pub radius: f32,
    /// 归一化压力，范围 0 到 1。
    pub pressure: f32,
    /// 单次形变系数，范围 0 到 1。
    pub coefficient: f32,
    /// 对同一帧采样坐标应用形变的次数。
    pub iterations: u32,
}

impl UiLiquifyBulgeBrush {
    pub const MAX_ITERATIONS: u32 = 32;

    pub fn is_effective(&self) -> bool {
        self.pos.x.is_finite()
            && self.pos.y.is_finite()
            && self.radius.is_finite()
            && self.radius > 1e-3
            && self.pressure > 0.0
            && self.pressure <= 1.0
            && self.coefficient > 0.0
            && self.coefficient <= 1.0
            && (1..=Self::MAX_ITERATIONS).contains(&self.iterations)
    }
}

/// 全屏液化后处理效果配置。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiLiquifyEffect {
    /// 本帧叠加的所有液化笔刷。
    pub brushes: Vec<UiLiquifyBrush>,
    /// 逐像素位移平滑饱和上限（屏幕逻辑像素 px），防止多笔刷夹击过度压扁。
    pub max_warp: f32,
}

impl UiLiquifyEffect {
    pub fn is_empty(&self) -> bool {
        self.brushes.is_empty()
    }
}

/// 可扩展的全屏后处理效果条目（对应 Unity Post-Processing Stack 中的单个 Effect）。
#[derive(Clone, Debug, PartialEq)]
pub enum UiPostProcessEffect {
    /// 屏幕空间像素级液化（Photoshop 向前推）效果。
    Liquify(UiLiquifyEffect),
    /// 屏幕空间径向鼓胀笔刷。
    LiquifyBulge(Vec<UiLiquifyBulgeBrush>),
}

impl UiPostProcessEffect {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Liquify(effect) => effect.is_empty(),
            Self::LiquifyBulge(brushes) => brushes.is_empty(),
        }
    }
}

/// 单帧全屏后处理效果栈。
///
/// 栈为空时渲染后端走零开销直出路径，不分配任何全屏离屏 RT。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiPostProcessStack {
    pub effects: Vec<UiPostProcessEffect>,
}

impl UiPostProcessStack {
    pub fn is_empty(&self) -> bool {
        self.effects.iter().all(UiPostProcessEffect::is_empty)
    }

    pub fn clear(&mut self) {
        self.effects.clear();
    }

    /// 追加一个后处理效果；若与栈中已有同类可合并效果（如 `Liquify`）匹配则自动合批。
    pub fn push_effect(&mut self, effect: UiPostProcessEffect) {
        if effect.is_empty() {
            return;
        }
        match effect {
            UiPostProcessEffect::Liquify(incoming) => {
                if let Some(UiPostProcessEffect::Liquify(existing)) = self
                    .effects
                    .iter_mut()
                    .find(|e| matches!(e, UiPostProcessEffect::Liquify(_)))
                {
                    existing.brushes.extend(incoming.brushes);
                    if incoming.max_warp.is_finite() && incoming.max_warp > 0.0 {
                        existing.max_warp = if existing.max_warp > 0.0 {
                            existing.max_warp.max(incoming.max_warp)
                        } else {
                            incoming.max_warp
                        };
                    }
                } else {
                    self.effects.push(UiPostProcessEffect::Liquify(incoming));
                }
            }
            UiPostProcessEffect::LiquifyBulge(incoming) => {
                if let Some(UiPostProcessEffect::LiquifyBulge(existing)) = self
                    .effects
                    .iter_mut()
                    .find(|e| matches!(e, UiPostProcessEffect::LiquifyBulge(_)))
                {
                    existing.extend(incoming);
                } else {
                    self.effects
                        .push(UiPostProcessEffect::LiquifyBulge(incoming));
                }
            }
        }
    }

    /// 向全局液化后处理效果追加单个 4 参笔刷。
    pub fn push_liquify_brush(&mut self, brush: UiLiquifyBrush, max_warp: f32) {
        if !brush.is_effective() {
            return;
        }
        self.push_effect(UiPostProcessEffect::Liquify(UiLiquifyEffect {
            brushes: vec![brush],
            max_warp: if max_warp.is_finite() && max_warp > 0.0 {
                max_warp
            } else {
                brush.pressure
            },
        }));
    }

    pub fn push_liquify_bulge(&mut self, brush: UiLiquifyBulgeBrush) {
        if brush.is_effective() {
            self.push_effect(UiPostProcessEffect::LiquifyBulge(vec![brush]));
        }
    }

    /// 合并另一网格中的后处理效果。
    pub fn merge(&mut self, other: &Self) {
        for effect in &other.effects {
            self.push_effect(effect.clone());
        }
    }
}
