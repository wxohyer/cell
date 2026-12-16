use super::*;
use crate::asset::{AssetError, AssetResult, require, text_valid};
use std::collections::{BTreeMap, BTreeSet};

fn vector(value: [f32; 3], min: f32, max: f32) -> bool {
    value.into_iter().all(|v| (min..=max).contains(&v))
}

fn direction(value: [f32; 3]) -> bool {
    vector(value, -100.0, 100.0) && value.into_iter().map(|v| v * v).sum::<f32>() > 0.0
}

fn pose(position: [f32; 3], rotation: [f32; 3]) -> AssetResult<()> {
    require(
        vector(position, -100.0, 100.0) && vector(rotation, -360.0, 360.0),
        "烟火对象位置或旋转越界",
    )
}

impl FireSimulationDefinition {
    pub fn validate(&self) -> AssetResult<()> {
        if let Some(cue) = &self.cue {
            require(
                cue.duration_ticks > 0 && text_valid(&cue.label, 128),
                "invalid fire cue",
            )?;
        }
        require(
            self.stages.len() <= 32 && (self.stages.is_empty() || self.color_ramp.is_none()),
            "invalid fire stage track",
        )?;
        let mut last = 0;
        for s in &self.stages {
            require(
                s.tick > last
                    && s.tick <= 7200
                    && vector(s.color, 0., 1.)
                    && vector(s.smoke_color, 0., 1.)
                    && (0.01..=5.).contains(&s.lifespan)
                    && [
                        s.brightness,
                        s.cooling,
                        s.expansion_rate,
                        s.smoke_rate,
                        s.density,
                        s.dissipation,
                        s.intensity,
                    ]
                    .into_iter()
                    .all(|v| (0. ..=20.).contains(&v)),
                "invalid fire stage",
            )?;
            last = s.tick;
        }
        if let Some(ramp) = self.color_ramp {
            require(
                ramp.window[0] < ramp.window[1]
                    && vector(ramp.color, 0., 1.)
                    && (0.0..=10.).contains(&ramp.brightness),
                "invalid fire color ramp",
            )?;
        }
        if self.objects.len() > MAX_FIRE_OBJECTS
            || !(4096..=262_144).contains(&self.grid.max_voxels)
        {
            return Err(AssetError::Budget);
        }
        if self.grid.brick_size == FireBrickSize::ThirtyTwo && self.grid.max_voxels < 32_u32.pow(3)
        {
            return Err(AssetError::Budget);
        }
        require(
            (0.005..=4.0).contains(&self.grid.voxel_size)
                && (0.0..=1.0).contains(&self.grid.cutoff),
            "烟火体素尺寸或截止值越界",
        )?;
        require(
            (8..=1024).contains(&self.rendering.ray_steps),
            "烟火光线步数越界",
        )?;
        require(
            (0.01..=5.0).contains(&self.flame.lifespan)
                && (800.0..=10000.0).contains(&self.flame.temperature)
                && (0.0..=5.0).contains(&self.flame.soot_glow)
                && vector(self.flame.color, 0.0, 1.0),
            "火焰参数越界",
        )?;
        require(
            (-0.9..=0.9).contains(&self.smoke.scattering) && vector(self.smoke.color, 0.0, 1.0),
            "烟雾散射或颜色越界",
        )?;
        require(
            (0.0..=100.0).contains(&self.fuel.ignition_heat)
                && (0.0..=100.0).contains(&self.fuel.burn_rate),
            "燃料参数越界",
        )?;
        for (value, error) in [
            (self.flame.heat_rate, "热量生成速率越界"),
            (self.flame.smoke_rate, "烟雾生成速率越界"),
            (self.flame.expansion_rate, "火焰膨胀率越界"),
            (self.flame.cooling, "火焰冷却率越界"),
            (self.flame.brightness, "火焰亮度越界"),
            (self.flame.opacity, "火焰消光越界"),
            (self.smoke.dissipation, "烟雾消散率越界"),
            (self.smoke.density, "烟雾密度越界"),
            (self.smoke.shadow_density, "烟雾阴影密度越界"),
            (self.motion.buoyancy, "浮力越界"),
            (self.motion.smoke_weight, "烟雾重量越界"),
            (self.motion.damping, "速度阻尼越界"),
            (self.motion.vorticity, "涡量约束越界"),
            (self.lighting.intensity, "场景照明强度越界"),
        ] {
            require((0.0..=20.0).contains(&value), error)?;
        }
        self.validate_objects()
    }

    fn validate_objects(&self) -> AssetResult<()> {
        let mut ids = BTreeSet::new();
        let mut emitters = BTreeMap::new();
        let mut samples = 0;
        for object in &self.objects {
            require(ids.insert(&object.id), "烟火对象身份重复")?;
            require(text_valid(&object.name, 128), "烟火对象名无效")?;
            object.validate_motion()?;
            match &object.kind {
                FireObjectKind::Emitter(emitter) => {
                    emitter.validate()?;
                    if let Some([a, b]) = emitter.emission_window {
                        require(
                            !emitter.burst_mode && object.motion.is_none() && a < b,
                            "invalid stationary fire window",
                        )?;
                    }
                    if !emitter.burst_mode {
                        let cost = if object.enabled {
                            let mut largest = *emitter;
                            if let Some(motion) = &object.motion {
                                largest.radius *= motion.end_scale.max(1.);
                            }
                            largest.sample_bound(self.grid.voxel_size)
                        } else {
                            0
                        };
                        emitters.insert(&object.id, cost);
                        samples += cost;
                    }
                }
                FireObjectKind::Collider(collider) => collider.validate()?,
                FireObjectKind::Force(force) => force.field.validate()?,
            }
        }
        for object in &self.objects {
            let FireObjectKind::Force(FireForce {
                targets: Some(targets),
                ..
            }) = &object.kind
            else {
                continue;
            };
            if targets.len() > MAX_FIRE_OBJECTS {
                return Err(AssetError::Budget);
            }
            let mut unique = BTreeSet::new();
            for id in targets {
                require(unique.insert(id), "烟火力场目标重复")?;
                let cost = emitters
                    .get(id)
                    .ok_or(AssetError::Invalid("烟火力场必须引用同一模拟的持续发射器"))?;
                if object.enabled {
                    samples += cost;
                }
            }
        }
        // 每个表面样本向八个相邻格点分配覆盖，局部力场会再次访问目标表面。
        if samples * 8 > 2_000_000 {
            return Err(AssetError::Budget);
        }
        Ok(())
    }
}

impl FireEmitter {
    fn validate(&self) -> AssetResult<()> {
        pose(self.position, self.rotation)?;
        require(
            (0.01..=16.0).contains(&self.radius) && vector(self.size, 0.01, 16.0),
            "烟火发射器尺寸越界",
        )?;
        if let Some(velocity) = self.velocity {
            require(
                direction(velocity.direction) && (0.0..=50.0).contains(&velocity.speed),
                "烟火发射方向或速度无效",
            )?;
        }
        for value in [self.emission, self.burst.charge] {
            require(
                (0.0..=1.0).contains(&value.flame)
                    && vector([value.heat, value.smoke, value.fuel], 0.0, 100.0),
                "烟火发射量越界",
            )?;
        }
        require(
            (0.01..=16.0).contains(&self.burst.radius)
                && (0.0..=50.0).contains(&self.burst.outward_speed)
                && (0.01..=32.0).contains(&self.burst.variation_period)
                && (0.0..=1.0).contains(&self.burst.variation_strength),
            "烟火爆发参数越界",
        )
    }

    // 与表面采样密度一致。圆盘和圆环用解析面积保守覆盖其内接三角网格。
    fn sample_bound(&self, voxel_size: f32) -> usize {
        use std::f64::consts::PI;
        let r = f64::from(self.radius);
        let area = match self.shape {
            FireShape::Sphere => return 0,
            FireShape::Disk => PI * r * r,
            FireShape::Torus => 4.0 * PI * PI * r * (0.4 * r),
            FireShape::Box => {
                let [x, y, z] = self.size.map(f64::from);
                2.0 * (x * y + y * z + x * z)
            }
        };
        ((8.0 * area / f64::from(voxel_size).powi(2)).ceil() as usize + 1).clamp(256, 8192)
    }
}

impl FireCollider {
    pub fn validate(&self) -> AssetResult<()> {
        pose(self.position, self.rotation)?;
        require(vector(self.scale, 0.001, 1000.), "碰撞体缩放超出范围")?;
        let valid = |shape| match shape {
            FireColliderShape::Sphere { radius } => (0.01..=32.0).contains(&radius),
            FireColliderShape::Ellipsoid { radii } => vector(radii, 0.01, 32.0),
            FireColliderShape::Box { size } => vector(size, 0.01, 64.0),
        };
        require(
            valid(self.shape) && valid(self.effective_shape()),
            "碰撞体尺寸超出范围",
        )
    }
}

impl FireForceField {
    pub(in crate::effects) fn validate(self) -> AssetResult<()> {
        require(
            match self {
                Self::Wind {
                    direction: axis,
                    strength,
                } => direction(axis) && (0.0..=50.0).contains(&strength),
                Self::Turbulence { strength, scale } => {
                    (0.0..=50.0).contains(&strength) && (0.01..=32.0).contains(&scale)
                }
                Self::Vortex {
                    center,
                    axis,
                    strength,
                    radius,
                    lift,
                    inward,
                } => {
                    vector(center, -100.0, 100.0)
                        && direction(axis)
                        && (-50.0..=50.0).contains(&strength)
                        && (0.01..=32.0).contains(&radius)
                        && (-50.0..=50.0).contains(&lift)
                        && (0.0..=50.0).contains(&inward)
                }
                Self::Radial {
                    center,
                    strength,
                    radius,
                } => {
                    vector(center, -100.0, 100.0)
                        && (-50.0..=50.0).contains(&strength)
                        && (0.01..=32.0).contains(&radius)
                }
            },
            "烟火力场方向或参数越界",
        )
    }
}

impl FireObject {
    pub(in crate::effects) fn validate_motion(&self) -> AssetResult<()> {
        let Some(motion) = &self.motion else {
            return Ok(());
        };
        let valid = match &self.kind {
            FireObjectKind::Emitter(e) => {
                !e.burst_mode
                    && matches!(e.shape, FireShape::Sphere | FireShape::Disk)
                    && (0.01..=16.).contains(&(e.radius * motion.end_scale))
                    && (0.1..=2.).contains(&motion.end_scale)
                    && (motion.progress.is_empty()
                        || (motion.progress.last() == Some(&1.)
                            && motion.progress.windows(2).all(|w| w[0] <= w[1])))
            }
            FireObjectKind::Collider(_) => motion.end_scale == 1.,
            _ => false,
        };
        require(
            valid
                && motion.window[0] < motion.window[1]
                && (motion.progress.is_empty()
                    || ((2..=1024).contains(&motion.progress.len())
                        && motion.progress.first() == Some(&0.)
                        && motion.progress.iter().all(|v| (0.0..=1.).contains(v)))),
            "invalid fire path motion",
        )
    }
}
