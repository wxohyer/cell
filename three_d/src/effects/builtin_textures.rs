//! 内置确定性程序化粒子贴图库（零外部文件依赖，64x64 RGBA8）。
use crate::asset::DecodedTextureMip;

pub const BUILTIN_SOFT_CIRCLE_TEXTURE: &str = "soft_circle";
pub const BUILTIN_HARD_CIRCLE_TEXTURE: &str = "hard_circle";
pub const BUILTIN_SPARK_STREAK_TEXTURE: &str = "spark_streak";
pub const BUILTIN_STAR_GLOW_TEXTURE: &str = "star_glow";
pub const BUILTIN_RING_WAVE_TEXTURE: &str = "ring_wave";
pub const BUILTIN_SMOKE_PUFF_TEXTURE: &str = "smoke_puff";
pub const BUILTIN_TEXTURE_SIZE: u32 = 64;

/// 所有内置程序化粒子贴图的 `(标识, 显示名称)` 列表。
pub const BUILTIN_TEXTURES: &[(&str, &str)] = &[
    (BUILTIN_SOFT_CIRCLE_TEXTURE, "柔光圆点 (Soft Circle)"),
    (BUILTIN_HARD_CIRCLE_TEXTURE, "锐利圆点 (Hard Circle)"),
    (BUILTIN_SPARK_STREAK_TEXTURE, "火花拖尾 (Spark Streak)"),
    (BUILTIN_STAR_GLOW_TEXTURE, "四芒星光 (Star Glow)"),
    (BUILTIN_RING_WAVE_TEXTURE, "冲击光环 (Ring Wave)"),
    (BUILTIN_SMOKE_PUFF_TEXTURE, "柔和烟团 (Smoke Puff)"),
];

/// 检查名称是否为受支持的内置程序化粒子贴图。
pub fn is_builtin_texture(name: &str) -> bool {
    BUILTIN_TEXTURES.iter().any(|(id, _)| *id == name)
}

/// 生成内置程序化粒子纹理（确定性 RGBA8，零外部依赖）。
pub fn decode_builtin_texture(name: &str) -> Option<DecodedTextureMip> {
    if !is_builtin_texture(name) {
        return None;
    }
    let size = BUILTIN_TEXTURE_SIZE;
    let mut bytes = Vec::with_capacity((size * size * 4) as usize);
    let half = (size as f32 - 1.0) * 0.5;

    for y in 0..size {
        let dy = (y as f32 - half) / half;
        for x in 0..size {
            let dx = (x as f32 - half) / half;
            let alpha = match name {
                BUILTIN_SOFT_CIRCLE_TEXTURE => eval_soft_circle(dx, dy),
                BUILTIN_HARD_CIRCLE_TEXTURE => eval_hard_circle(dx, dy),
                BUILTIN_SPARK_STREAK_TEXTURE => eval_spark_streak(dx, dy),
                BUILTIN_STAR_GLOW_TEXTURE => eval_star_glow(dx, dy),
                BUILTIN_RING_WAVE_TEXTURE => eval_ring_wave(dx, dy),
                BUILTIN_SMOKE_PUFF_TEXTURE => eval_smoke_puff(dx, dy),
                _ => 0.0,
            }
            .clamp(0.0, 1.0);
            bytes.extend_from_slice(&[255, 255, 255, (alpha * 255.0).round() as u8]);
        }
    }
    Some(DecodedTextureMip::new_rgba8(size, size, bytes))
}

fn eval_soft_circle(dx: f32, dy: f32) -> f32 {
    let r2 = dx * dx + dy * dy;
    if r2 >= 1.0 {
        0.0
    } else {
        let falloff = 1.0 - r2;
        falloff * falloff
    }
}

fn eval_hard_circle(dx: f32, dy: f32) -> f32 {
    let r = (dx * dx + dy * dy).sqrt();
    if r >= 0.92 {
        0.0
    } else if r <= 0.72 {
        1.0
    } else {
        let t = (0.92 - r) / 0.20;
        t * t * (3.0 - 2.0 * t)
    }
}

fn eval_spark_streak(dx: f32, dy: f32) -> f32 {
    // 沿 X 轴拉长的亮核高光条，边缘平滑衰减到 0
    let sx = dx / 0.95;
    let sy = dy / 0.28;
    let r2 = sx * sx + sy * sy;
    if r2 >= 1.0 {
        return 0.0;
    }
    let body = (1.0 - r2).powf(2.2);
    let core_r2 = (dx / 0.35).powi(2) + (dy / 0.16).powi(2);
    let core = if core_r2 < 1.0 {
        (1.0 - core_r2).powi(2) * 0.65
    } else {
        0.0
    };
    (body + core).min(1.0)
}

fn eval_star_glow(dx: f32, dy: f32) -> f32 {
    let r = (dx * dx + dy * dy).sqrt();
    if r >= 1.0 {
        return 0.0;
    }
    let edge = (1.0 - r).powi(2);
    let core = (1.0 - (r / 0.45).min(1.0)).powi(2);
    let ax = dx.abs();
    let ay = dy.abs();
    let cross_x = (1.0 - (ay / 0.14).min(1.0)).powi(2) * (1.0 - ax).max(0.0);
    let cross_y = (1.0 - (ax / 0.14).min(1.0)).powi(2) * (1.0 - ay).max(0.0);
    let rays = (cross_x + cross_y) * edge;
    (core * 0.95 + rays * 0.85).min(1.0)
}

fn eval_ring_wave(dx: f32, dy: f32) -> f32 {
    let r = (dx * dx + dy * dy).sqrt();
    if r >= 0.98 {
        return 0.0;
    }
    let center = 0.72;
    let half_width = 0.22;
    let dist = (r - center).abs();
    if dist >= half_width {
        0.0
    } else {
        let t = 1.0 - dist / half_width;
        t * t * (3.0 - 2.0 * t)
    }
}

fn eval_smoke_puff(dx: f32, dy: f32) -> f32 {
    let r = (dx * dx + dy * dy).sqrt();
    if r >= 1.0 {
        return 0.0;
    }
    // 确定性多瓣叠加，模拟柔和膨胀的烟雾团（边缘严格归零）
    let lobes = [
        (0.0_f32, 0.0_f32, 0.78_f32, 0.65_f32),
        (-0.24, 0.16, 0.56, 0.45),
        (0.26, 0.12, 0.54, 0.45),
        (-0.14, -0.22, 0.52, 0.40),
        (0.18, -0.20, 0.50, 0.38),
    ];
    let mut accum = 0.0_f32;
    for (cx, cy, rad, weight) in lobes {
        let lx = (dx - cx) / rad;
        let ly = (dy - cy) / rad;
        let d2 = lx * lx + ly * ly;
        if d2 < 1.0 {
            let f = 1.0 - d2;
            accum += f * f * weight;
        }
    }
    let boundary = (1.0 - r * r).powi(2);
    (accum * boundary).min(1.0)
}
