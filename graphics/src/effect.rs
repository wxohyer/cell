//! CPU 侧表面视觉特效参数表与模式常量。
//!
//! 顶点 `data[0]` 仅携带参数表索引，避免膨胀全部普通 UI 顶点的 72B 布局；
//! GPU 侧打包为 `Rgba32Float` 数据纹理并通过 `textureLoad` 读取，兼容 Desktop、WebGPU 与 WebGL2。

use math::{CornerRadii, Rect, Vec2};

/// 4 角独立圆角解析填充。
/// 与连续负向区间 `SDF_FUSION_MODE - softness`（`[-8196.0, -4.0001]`）严格 disjoint。
pub const EFFECT_ROUNDED_FILL_MODE: f32 = -10000.0;
/// 4 角独立圆角解析描边。
pub const EFFECT_ROUNDED_STROKE_MODE: f32 = -10001.0;
/// 4 角独立圆角解析外阴影（支持 `show_behind = false` 透明区内部挖空）。
pub const EFFECT_DROP_SHADOW_MODE: f32 = -10002.0;
/// 4 角独立圆角解析内阴影。
pub const EFFECT_INNER_SHADOW_MODE: f32 = -10003.0;
/// 4 角圆角裁剪程序化噪点（Mono / Duo / MultiColor）。
pub const EFFECT_NOISE_MODE: f32 = -10004.0;
/// 4 角圆角裁剪程序化纹理（Paper / Linen / Dots）。
pub const EFFECT_TEXTURE_MODE: f32 = -10005.0;
/// 背景模糊采样 quad（Uniform / Progressive + Saturation）。
pub const EFFECT_BACKDROP_BLUR_MODE: f32 = -10006.0;
/// 液态玻璃折射 + 色散 + 磨砂 + 菲涅尔高光采样 quad。
pub const EFFECT_GLASS_MODE: f32 = -10007.0;

/// 单帧最大表面特效参数槽位硬预算（16384 × 64B = 1 MiB）。
pub const MAX_EFFECT_PARAMS: usize = 16_384;
/// 单帧最大局部离屏滤波层数量。
pub const MAX_FILTER_LAYERS: usize = 16;
/// 单帧最大背景快照抓取次数。
pub const MAX_BACKDROP_SNAPSHOTS: usize = 8;

/// 判断顶点模式是否通过 `data[0]` 引用 `UiMesh::effect_params`。
#[inline]
pub fn is_effect_param_mode(mode: f32) -> bool {
    mode <= -9999.5 && mode >= -10007.5
}

/// 判断顶点模式是否需要采样背景缓冲金字塔（Phase 3）。
#[inline]
pub fn is_backdrop_mode(mode: f32) -> bool {
    mode <= -10005.5 && mode >= -10007.5
}

/// 图层/背景模糊模式描述（CPU 纯数据）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UiFilterBlur {
    Uniform {
        radius: f32,
    },
    Progressive {
        start: f32,
        end: f32,
        angle_deg: f32,
    },
}

impl UiFilterBlur {
    pub fn max_radius(self) -> f32 {
        match self {
            Self::Uniform { radius } => radius.max(0.0),
            Self::Progressive { start, end, .. } => start.max(end).max(0.0),
        }
    }

    pub fn is_effective(self) -> bool {
        self.max_radius() > 0.25
    }
}

/// 一段需要离屏渲染并执行 Dual Kawase 模糊的子树范围（Phase 2 `LayerBlur`）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiFilterLayer {
    /// 宿主包围盒（UI 逻辑坐标）。
    pub bounds: Rect,
    pub blur: UiFilterBlur,
    /// 模糊扩散外扩边距（逻辑像素）。
    pub padding: f32,
}

impl UiFilterLayer {
    pub fn new(bounds: Rect, blur: UiFilterBlur) -> Self {
        let padding = (blur.max_radius() * 1.5).ceil().clamp(0.0, 128.0);
        Self {
            bounds,
            blur,
            padding,
        }
    }

    pub fn expanded_bounds(self) -> Rect {
        Rect::from_min_max(
            self.bounds.min - Vec2::splat(self.padding),
            self.bounds.max + Vec2::splat(self.padding),
        )
    }

    pub fn translate(mut self, delta: Vec2) -> Self {
        self.bounds = Rect::from_min_max(self.bounds.min + delta, self.bounds.max + delta);
        self
    }

    pub fn scale_xy_translate(mut self, delta: Vec2, scale: Vec2) -> Self {
        self.bounds = Rect::from_min_max(
            Vec2::new(
                self.bounds.min.x * scale.x + delta.x,
                self.bounds.min.y * scale.y + delta.y,
            ),
            Vec2::new(
                self.bounds.max.x * scale.x + delta.x,
                self.bounds.max.y * scale.y + delta.y,
            ),
        );
        self.padding *= (scale.x * scale.y).sqrt();
        self
    }
}

/// 一处背景快照抓取请求（Phase 3 `BackgroundBlur` / `Glass`）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiBackdropRequest {
    /// 快照分组 ID（`0` 为独立；同组 ID 可在渲染器内自动合并为单次快照）。
    pub group_id: u32,
    /// 需要拷贝并模糊的屏幕逻辑区域（已包含 blur 外扩）。
    pub bounds: Rect,
    /// 该组内所需最大模糊半径（逻辑像素）。
    pub max_blur_px: f32,
    /// 若组内存在 `Glass`（需要低磨砂清晰折射），保留清晰源图采样。
    pub need_sharp_src: bool,
}

impl UiBackdropRequest {
    pub fn new(group_id: u32, bounds: Rect, max_blur_px: f32, need_sharp_src: bool) -> Self {
        Self {
            group_id,
            bounds,
            max_blur_px: max_blur_px.clamp(0.0, 100.0),
            need_sharp_src,
        }
    }

    pub fn translate(mut self, delta: Vec2) -> Self {
        self.bounds = Rect::from_min_max(self.bounds.min + delta, self.bounds.max + delta);
        self
    }

    pub fn scale_xy_translate(mut self, delta: Vec2, scale: Vec2) -> Self {
        self.bounds = Rect::from_min_max(
            Vec2::new(
                self.bounds.min.x * scale.x + delta.x,
                self.bounds.min.y * scale.y + delta.y,
            ),
            Vec2::new(
                self.bounds.max.x * scale.x + delta.x,
                self.bounds.max.y * scale.y + delta.y,
            ),
        );
        self.max_blur_px *= (scale.x * scale.y).sqrt();
        self
    }
}

/// 64B 对齐的通用表面特效参数条目（GPU 侧占用 4 个 `Rgba32Float` 纹素）。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UiEffectParam {
    /// `[half_w, half_h, aux0, aux1]`（宿主矩形半尺寸）
    pub p0: [f32; 4],
    /// `[r_tl, r_tr, r_br, r_bl]`（归一化四角圆角半径）
    pub p1: [f32; 4],
    /// `[offset_x, offset_y, flags, aux2]`（阴影偏移或附加开关）
    pub p2: [f32; 4],
    /// 预留给 Phase 2/3（Glass 光学参数、Progressive 渐进模糊参数）
    pub p3: [f32; 4],
}

impl UiEffectParam {
    /// 由宿主矩形与圆角构造基础参数条目。
    pub fn rounded_rect(rect: Rect, rounding: CornerRadii) -> Self {
        let half = rect.size() * 0.5;
        let radii = normalize_radii(half, rounding);
        Self {
            p0: [half.x, half.y, 0.0, 0.0],
            p1: radii,
            p2: [0.0; 4],
            p3: [0.0; 4],
        }
    }

    pub fn with_offset(mut self, offset: Vec2) -> Self {
        self.p2[0] = offset.x;
        self.p2[1] = offset.y;
        self
    }

    pub fn with_flags(mut self, flags: f32) -> Self {
        self.p2[2] = flags;
        self
    }

    /// 以位等价的 16 个 `f32` 表示（用于 GPU 纹理上传与哈希比较）。
    #[inline]
    pub fn to_f32_array(self) -> [f32; 16] {
        [
            self.p0[0], self.p0[1], self.p0[2], self.p0[3], self.p1[0], self.p1[1], self.p1[2],
            self.p1[3], self.p2[0], self.p2[1], self.p2[2], self.p2[3], self.p3[0], self.p3[1],
            self.p3[2], self.p3[3],
        ]
    }
}

/// 按 CSS Border Radius 规范将四角半径缩放到矩形半尺寸内，防止角弧重叠。
pub fn normalize_radii(half: Vec2, rounding: CornerRadii) -> [f32; 4] {
    let w = (half.x * 2.0).max(0.0);
    let h = (half.y * 2.0).max(0.0);
    let tl = rounding.top_left.max(0.0);
    let tr = rounding.top_right.max(0.0);
    let br = rounding.bottom_right.max(0.0);
    let bl = rounding.bottom_left.max(0.0);
    if w <= f32::EPSILON || h <= f32::EPSILON {
        return [0.0; 4];
    }
    let mut scale = 1.0_f32;
    for (sum, limit) in [(tl + tr, w), (bl + br, w), (tl + bl, h), (tr + br, h)] {
        if sum > limit && sum > f32::EPSILON {
            scale = scale.min(limit / sum);
        }
    }
    [tl * scale, tr * scale, br * scale, bl * scale]
}

/// CPU 与 WGSL 共享的 IQ 4 角圆角矩形 SDF。
/// `radii` 顺序为 `[top_left, top_right, bottom_right, bottom_left]`。
#[inline]
pub fn sd_rounded_box(p: Vec2, half: Vec2, radii: [f32; 4]) -> f32 {
    let r = if p.x > 0.0 {
        if p.y > 0.0 { radii[2] } else { radii[1] }
    } else if p.y > 0.0 {
        radii[3]
    } else {
        radii[0]
    };
    let qx = p.x.abs() - half.x + r;
    let qy = p.y.abs() - half.y + r;
    let out_dist = Vec2::new(qx.max(0.0), qy.max(0.0)).length();
    out_dist + qx.max(qy).min(0.0) - r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_modes_do_not_overlap_sdf_fusion_range() {
        for mode in [
            EFFECT_ROUNDED_FILL_MODE,
            EFFECT_ROUNDED_STROKE_MODE,
            EFFECT_DROP_SHADOW_MODE,
            EFFECT_INNER_SHADOW_MODE,
            EFFECT_NOISE_MODE,
            EFFECT_TEXTURE_MODE,
            EFFECT_BACKDROP_BLUR_MODE,
            EFFECT_GLASS_MODE,
        ] {
            assert!(is_effect_param_mode(mode), "{mode}");
        }
        for softness in [0.0001_f32, 5.5, 12.8, 40.0, 100.0, 8192.0] {
            let fusion_mode = -4.0 - softness;
            assert!(
                !is_effect_param_mode(fusion_mode),
                "fusion mode {fusion_mode} overlapped effect param range"
            );
            assert!(
                !is_backdrop_mode(fusion_mode),
                "fusion mode {fusion_mode} overlapped backdrop range"
            );
        }
    }
}
