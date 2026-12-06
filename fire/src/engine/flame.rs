use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};

pub const MAX_FLAME_KNOTS: usize = 8;
pub const FLAME_CHANNELS: [&str; 3] = ["smoke", "heat", "expansion"];

pub struct FlameSettings<'a> {
    pub lifespan: f32,
    pub smoke_rate: f32,
    pub heat_rate: f32,
    pub expansion_rate: f32,
    pub ramps: [&'a [[f32; 2]]; 3],
}

impl Default for FlameSettings<'_> {
    fn default() -> Self {
        Self {
            lifespan: 1.2,
            smoke_rate: 2.0,
            heat_rate: 4.0,
            expansion_rate: 1.0,
            ramps: [
                &[[0.0, 0.0], [0.2, 1.0], [0.5, 0.0], [1.0, 0.0]],
                &[[0.0, 0.0], [0.2, 1.0], [1.0, 1.0]],
                &[[0.0, 0.0], [0.5, 0.0], [0.75, 1.0], [1.0, 1.0]],
            ],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct FlameUniform {
    pub rates: [f32; 4],
    pub extra: [f32; 4],
    pub counts: [u32; 4],
}

pub struct PackedFlameStep {
    pub uniform: FlameUniform,
    pub ramps: [[f32; 2]; MAX_FLAME_KNOTS * 3],
}

/// 校验实际上传的 f32，并按 WGSL 的布局打包参数和响应曲线。
pub fn pack_flame_step(settings: &FlameSettings<'_>, dt: f32) -> Result<PackedFlameStep> {
    let life = settings.lifespan;
    ensure!(
        dt.is_finite() && dt > 0.0 && life.is_finite() && life > 0.0 && (dt / life).is_finite(),
        "无效的火焰步长或寿命"
    );
    let [smoke, heat, expansion] = [
        settings.smoke_rate,
        settings.heat_rate,
        settings.expansion_rate,
    ];
    ensure!(smoke >= 0.0 && heat >= 0.0, "烟量和热量速率必须非负");
    for rate in [smoke, heat, expansion] {
        ensure!(
            rate.is_finite() && (rate * life).is_finite(),
            "火焰产出必须为有限值"
        );
    }
    let mut packed = PackedFlameStep {
        uniform: FlameUniform {
            rates: [dt, life, smoke, heat],
            extra: [expansion, 0.0, 0.0, 0.0],
            counts: [0; 4],
        },
        ramps: [[0.0; 2]; MAX_FLAME_KNOTS * 3],
    };
    for (index, knots) in settings.ramps.iter().enumerate() {
        let channel = FLAME_CHANNELS[index];
        ensure!(
            (2..=MAX_FLAME_KNOTS).contains(&knots.len()),
            "{channel} 曲线长度无效"
        );
        ensure!(
            knots[0][0] == 0.0 && knots[knots.len() - 1][0] == 1.0,
            "{channel} 曲线必须覆盖完整寿命"
        );
        let mut previous = -1.0;
        for &[x, y] in *knots {
            ensure!(
                (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) && x > previous,
                "{channel} 曲线节点无效"
            );
            previous = x;
        }
        let start = index * MAX_FLAME_KNOTS;
        packed.ramps[start..start + knots.len()].copy_from_slice(knots);
        packed.uniform.counts[index] = knots.len() as u32;
    }
    Ok(packed)
}
