//! Fire Pro 预设的舞台类型与固定步预览动作。

use anyhow::{Result, bail};

use crate::{
    gpu::Uniform,
    library::{
        fire_simulation::{FIXED_DT, FireSimulation, SimulationBackend},
        handles::{EmitterPreview, EmitterShape, ObjectId},
        options::{Emission, Vec3},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum PresetRecipe {
    Empty,
    Campfire,
    FlamingLetters,
    Fireplace,
    IndustrialSmoke,
    MagicalFire,
    DelayedIgnition,
    Projectiles,
    Flamethrower,
    FireTornado,
    FuelFireball,
    MovingEmitter,
}

impl TryFrom<&str> for PresetRecipe {
    type Error = anyhow::Error;

    fn try_from(value: &str) -> Result<Self> {
        Ok(match value {
            "empty" => Self::Empty,
            "campfire" => Self::Campfire,
            "flaming-letters" => Self::FlamingLetters,
            "fireplace" => Self::Fireplace,
            "industrial-smoke" => Self::IndustrialSmoke,
            "magical-fire" => Self::MagicalFire,
            "delayed-ignition" => Self::DelayedIgnition,
            "projectiles" => Self::Projectiles,
            "flamethrower" => Self::Flamethrower,
            "fire-tornado" => Self::FireTornado,
            "fuel-fireball" => Self::FuelFireball,
            "moving-emitter" => Self::MovingEmitter,
            _ => bail!("未知的火焰预设场景 {value}"),
        })
    }
}

const SHOT_START: u64 = 36;
const SHOT_END: u64 = 116;

pub struct RecipeRuntime {
    recipe: PresetRecipe,
    sky: bool,
    emitter: Option<ObjectId>,
    elapsed_steps: u64,
    queued_demo_burst: bool,
    pub(crate) script: Option<Box<dyn crate::PreviewScript>>,
}

impl RecipeRuntime {
    pub fn new(recipe: PresetRecipe, sky: bool, emitter: Option<ObjectId>) -> Self {
        Self {
            recipe,
            sky,
            emitter,
            elapsed_steps: 0,
            queued_demo_burst: false,
            script: None,
        }
    }

    pub(crate) fn stage_pose(&self) -> Option<(u64, &[math::core::Mat4])> {
        self.script
            .as_ref()?
            .node_poses(self.elapsed_steps)
            .map(|poses| (self.elapsed_steps, poses))
    }

    pub(crate) fn appearance(&self, scene: &FireSimulation) -> crate::PreviewAppearance {
        self.script
            .as_ref()
            .map_or_else(crate::PreviewAppearance::default, |script| {
                script.appearance(scene, self.elapsed_steps)
            })
    }

    pub(crate) fn kind(&self) -> PresetRecipe {
        self.recipe
    }

    pub(crate) fn set_sky(&mut self, enabled: bool) {
        self.sky = enabled;
    }

    pub(crate) fn sky_enabled(&self) -> bool {
        self.sky
    }

    pub(crate) fn uses_campfire_stage(&self) -> bool {
        self.recipe == PresetRecipe::Campfire
    }

    pub(crate) fn reset(&mut self) {
        self.elapsed_steps = 0;
        self.queued_demo_burst = false;
        if let Some(script) = &mut self.script {
            script.reset();
        }
    }

    pub(crate) fn setup_stage(&self, scene: &FireSimulation, uniform: &mut Uniform) {
        // 营火的原生舞台也读取环境灯光位。
        uniform.control[3] |= u32::from(self.sky) << 8;
        if self.uses_campfire_stage() {
            return;
        }
        uniform.control[3] |= (self.recipe as u32) << 1;
        let Some(source) = self.emitter.and_then(|id| scene.emitter_preview(id)) else {
            return;
        };
        let mut position = source.position;
        let mut radius = source.options.radius;
        match self.recipe {
            PresetRecipe::MovingEmitter if !source.burst_mode => {
                position = wander(position, self.elapsed_steps);
                radius *= 0.78;
            }
            PresetRecipe::Projectiles if source.burst_mode => {
                if let Some(orb) = projectile_position(position, self.elapsed_steps) {
                    position = orb;
                    radius = 0.1;
                } else {
                    radius = 0.0;
                }
            }
            _ => {}
        }
        let [x, y, z] = position;
        uniform.eye[3] = x;
        uniform.up[3] = y;
        uniform.right[3] = z;
        uniform.forward[3] = radius;
    }

    pub(crate) fn step(
        &mut self,
        scene: &mut FireSimulation,
        solver: &mut impl SimulationBackend,
    ) -> Result<()> {
        if self.uses_campfire_stage() {
            scene.update(FIXED_DT, solver)?;
            return Ok(());
        }
        let tick = self.elapsed_steps.saturating_add(1);
        if let Some(script) = &mut self.script {
            script.step(scene, tick, &mut |scene| {
                scene.update(FIXED_DT, solver).map(|_| ())
            })?;
            self.elapsed_steps = tick;
            return Ok(());
        }
        let source = self
            .emitter
            .and_then(|id| Some((id, scene.emitter_preview(id)?)));
        if let Some((id, authored)) = source {
            if (self.recipe == PresetRecipe::FuelFireball && tick >= 24
                || self.recipe == PresetRecipe::Projectiles && tick >= SHOT_END)
                && authored.burst_mode
                && !self.queued_demo_burst
            {
                scene.trigger_emitter_burst(id)?;
                // 求解失败时触发队列仍由场景保留，无需再次入队。
                self.queued_demo_burst = true;
            }
            if self.recipe == PresetRecipe::DelayedIgnition
                && tick == 60
                && !authored.burst_mode
                && !authored.options.active
            {
                scene.emitter_mut(id).expect("预设发射器").start();
            }
            if let Some(animated) = self.animate(authored, tick) {
                scene.configure_emitter_preview(id, animated)?;
                let result = scene.update(FIXED_DT, solver);
                // 运动属于预览时钟，属性面板仍读写作者设置的基准位姿。
                scene.configure_emitter_preview(id, authored)?;
                result?;
                self.elapsed_steps = tick;
                return Ok(());
            }
        }
        scene.update(FIXED_DT, solver)?;
        self.elapsed_steps = tick;
        Ok(())
    }

    pub(crate) fn display_emitter(
        &self,
        id: ObjectId,
        emitter: EmitterPreview,
        tick: u64,
    ) -> EmitterPreview {
        if self.emitter == Some(id)
            && matches!(
                self.recipe,
                PresetRecipe::MovingEmitter | PresetRecipe::Flamethrower
            )
        {
            self.animate(emitter, tick).unwrap_or(emitter)
        } else {
            emitter
        }
    }

    fn animate(&self, mut emitter: EmitterPreview, tick: u64) -> Option<EmitterPreview> {
        match self.recipe {
            PresetRecipe::MovingEmitter if !emitter.burst_mode => {
                emitter.position = wander(emitter.position, tick);
            }
            PresetRecipe::Flamethrower if !emitter.burst_mode => {
                let yaw = (seconds(tick) * 0.85).sin() * 0.38;
                emitter.rotation[1] = (emitter.rotation[1] + yaw.to_degrees()).rem_euclid(360.0);
                emitter.position[0] += 0.39 * (yaw.cos() - 1.0);
                emitter.position[2] -= 0.39 * yaw.sin();
            }
            PresetRecipe::Projectiles if emitter.burst_mode => {
                // 演示中的光球沿预设路径移动，持续留下短焰，结束时切回作者的爆发点。
                emitter.position = projectile_position(emitter.position, tick)?;
                emitter.burst_mode = false;
                emitter.shape = EmitterShape::Sphere;
                emitter.options.active = true;
                emitter.options.radius = 0.16;
                emitter.options.velocity = None;
                emitter.options.emission = Emission {
                    flame: 0.8,
                    heat: 1.0,
                    ..Default::default()
                };
            }
            _ => return None,
        }
        Some(emitter)
    }
}

fn seconds(tick: u64) -> f32 {
    (tick as f64 * FIXED_DT) as f32
}

fn projectile_position(end: Vec3, tick: u64) -> Option<Vec3> {
    if !(SHOT_START..SHOT_END).contains(&tick) {
        return None;
    }
    let t = (tick - SHOT_START) as f32 / (SHOT_END - SHOT_START) as f32;
    let start = [-3.46, 1.05, 0.0];
    Some(std::array::from_fn(|i| start[i] + (end[i] - start[i]) * t))
}

fn wander(center: Vec3, tick: u64) -> Vec3 {
    let time = seconds(tick) / 0.7;
    let segment = time.floor() as u32;
    let t = time.fract();
    let weights = [
        (1.0 - t).powi(3),
        3.0 * t.powi(3) - 6.0 * t * t + 4.0,
        -3.0 * t.powi(3) + 3.0 * t * t + 3.0 * t + 1.0,
        t.powi(3),
    ];
    std::array::from_fn(|axis| {
        let sum = weights
            .iter()
            .enumerate()
            .fold(0.0, |sum, (offset, weight)| {
                let mut hash = segment
                    .wrapping_add(offset as u32 + 17)
                    .wrapping_mul(374761393)
                    ^ ((axis as u32 + 1).wrapping_mul(668265263));
                hash = (hash ^ (hash >> 13)).wrapping_mul(1274126177);
                let signed = (hash ^ (hash >> 16)) as f32 / u32::MAX as f32 * 2.0 - 1.0;
                sum + signed * weight / 6.0
            });
        center[axis] + sum * [1.4, 1.9, 1.4][axis]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_motion_is_bounded_and_the_orb_reaches_its_authored_destination() {
        let center = [3.1, 1.0, 0.0];
        assert!(projectile_position(center, SHOT_START - 1).is_none());
        assert_eq!(
            projectile_position(center, SHOT_START),
            Some([-3.46, 1.05, 0.0])
        );
        let last = projectile_position(center, SHOT_END - 1).unwrap();
        assert!(center[0] - last[0] < 0.1);
        assert!(projectile_position(center, SHOT_END).is_none());
        for tick in 0..360 {
            let position = wander(center, tick);
            assert!(
                position
                    .iter()
                    .zip(center)
                    .zip([1.4, 1.9, 1.4])
                    .all(|((&value, base), limit)| (value - base).abs() <= limit)
            );
        }
    }
}
