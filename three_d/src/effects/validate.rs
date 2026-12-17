use super::*;
use crate::asset::{AssetError, AssetResult, require};
use std::collections::BTreeSet;
fn range(v: f64, min: f64, max: f64) -> bool {
    v.is_finite() && v >= min && v <= max
}
fn ids<'a>(values: impl Iterator<Item = &'a LocalId>) -> AssetResult<()> {
    let mut ids = BTreeSet::new();
    for id in values {
        require(ids.insert(id), "duplicate effect local identity")?;
    }
    Ok(())
}
fn curve<T>(keys: &[CurveKey<T>], valid: impl Fn(&T) -> bool) -> AssetResult<()> {
    require((2..=16).contains(&keys.len()), "effect curve key count")?;
    require(
        keys[0].u == 0. && keys[keys.len() - 1].u == 1.,
        "effect curve endpoints",
    )?;
    for (i, k) in keys.iter().enumerate() {
        require(
            range(k.u, 0., 1.) && valid(&k.value) && (i == 0 || k.u > keys[i - 1].u),
            "effect curve value/order",
        )?;
    }
    Ok(())
}
impl EffectTransform {
    pub fn validate(&self) -> AssetResult<()> {
        require(
            self.translation.iter().all(|v| range(*v, -10000., 10000.))
                && self
                    .scale
                    .iter()
                    .all(|v| range(*v, f64::MIN_POSITIVE, 100.)),
            "effect transform range",
        )?;
        require(
            self.rotation.iter().all(|v| v.is_finite())
                && (self.rotation.iter().map(|v| v * v).sum::<f64>() - 1.).abs() <= 1e-6,
            "effect unit quaternion",
        )
    }
}
impl EffectAsset {
    fn path_draw_count(&self) -> usize {
        self.paths
            .iter()
            .filter(|p| p.render.is_some())
            .map(|p| p.segments.len() * PATH_RENDER_STEPS + 1)
            .sum()
    }
    /// Conservative simultaneous birth bound used by asset validation and Scene admission.
    pub fn max_particle_candidates(&self) -> AssetResult<usize> {
        self.validate()?;
        Ok(self
            .emitters()
            .map(|e| particle_bound(e, self.duration_ticks, self.play_mode))
            .sum::<usize>()
            + self.path_draw_count())
    }
    pub fn validate_committed(&self) -> AssetResult<()> {
        self.validate()?;
        require(
            self.resources.iter().all(|r| {
                matches!(
                    r.source,
                    EffectResourceSource::Asset(_) | EffectResourceSource::Builtin { .. }
                )
            }),
            "unresolved effect resource alias",
        )
    }
    pub fn validate(&self) -> AssetResult<()> {
        require(crate::asset::text_valid(&self.name, 128), "effect name")?;
        if self.profile != "teaching_v1" || self.tick_rate != 120 {
            return Err(AssetError::Unsupported);
        }
        require((1..=7200).contains(&self.duration_ticks), "effect duration")?;
        if self.resources.len() > 32
            || self.sounds.len() + usize::from(self.preview_audio.is_some()) > MAX_EFFECT_SOUNDS
            || !(1..=8).contains(&self.anchors.len())
            || self.paths.len() > 8
            || self.colliders.len() > MAX_EFFECT_COLLIDERS
            || self.systems.len() > MAX_EFFECT_SYSTEMS
            || self.fire_count() > MAX_FIRE_SYSTEMS
            || self.fluid_count() > MAX_FLUID_SYSTEMS
            || self.emitter_count() > MAX_EFFECT_EMITTERS
            || self.surfaces.len() > 4
            || self.volumes.len() > MAX_VOLUMES
        {
            return Err(AssetError::Budget);
        }
        require(
            self.wind
                .0
                .iter()
                .all(|value| (-25.0..=25.0).contains(value)),
            "effect wind",
        )?;
        ids(self.systems.iter().map(|s| &s.id))?;
        self.validate_forces()?;
        ids(self.colliders.iter().map(|object| &object.id))?;
        let mut collider_names = BTreeSet::new();
        for object in &self.colliders {
            require(
                crate::asset::text_valid(&object.name, 128)
                    && collider_names.insert(object.name.trim()),
                "独立碰撞体名称无效或重复",
            )?;
            let FireObjectKind::Collider(collider) = &object.kind else {
                return Err(AssetError::Invalid("碰撞体资源类型不匹配"));
            };
            collider.validate()?;
        }
        for system in &self.systems {
            require(
                crate::asset::text_valid(&system.name, 128),
                "effect system name",
            )?;
            if let Some(fluid) = system.fluid() {
                let anchor = self
                    .anchors
                    .iter()
                    .find(|a| a.id == fluid.anchor)
                    .ok_or(AssetError::Invalid("fluid anchor"))?;
                FluidDraw::validate_anchor(anchor.preview_transform.matrix())?;
                fluid.validate()?;
            }
            if let Some(fire) = system.fire() {
                self.anchor(&fire.anchor)?;
                fire.validate()?;
                if let Some(ramp) = fire.color_ramp {
                    self.window(ramp.window)?;
                }
                for object in &fire.objects {
                    if let FireObjectKind::Emitter(e) = &object.kind
                        && let Some(w) = e.emission_window
                    {
                        self.window(w)?;
                    }
                    if let Some(motion) = &object.motion {
                        self.window(motion.window)?;
                        require(
                            self.paths.iter().any(|p| p.id == motion.path),
                            "missing fire motion path",
                        )?;
                    }
                }
                if let Some(projected) = self.fire_with_forces(&system.id, fire) {
                    projected.validate()?;
                }
            }
        }
        ids(self.resources.iter().map(|v| &v.id))?;
        ids(self.anchors.iter().map(|v| &v.id))?;
        ids(self.paths.iter().map(|v| &v.id))?;
        ids(self.emitters().map(|v| &v.id))?;
        self.validate_collider_bindings()?;
        for object in &self.colliders {
            object.validate_motion()?;
            if let Some(motion) = &object.motion {
                self.window(motion.window)?;
                require(
                    self.paths.iter().any(|p| p.id == motion.path),
                    "missing collider motion path",
                )?;
                require(
                    !self.collider_bindings.iter().any(|b| {
                        b.collider == object.id
                            && b.emitters
                                .iter()
                                .any(|e| matches!(e, ForceEmitter::Particle(_)))
                    }),
                    "运动碰撞体仅支持烟火发射器",
                )?;
            }
        }
        require(
            self.force_fields.iter().all(|f| f.object.motion.is_none()),
            "unexpected fire path",
        )?;
        self.validate_collision_groups()?;
        ids(self.surfaces.iter().map(|v| &v.id))?;
        ids(self.volumes.iter().map(|v| &v.id))?;
        for name in self
            .resources
            .iter()
            .map(|r| &r.display_name)
            .chain(self.anchors.iter().map(|a| &a.display_name))
            .chain(self.paths.iter().map(|p| &p.display_name))
            .chain(self.emitters().map(|e| &e.display_name))
            .chain(self.surfaces.iter().map(|s| &s.display_name))
            .chain(self.volumes.iter().map(|v| &v.display_name))
            .flatten()
        {
            require(crate::asset::text_valid(name, 128), "特效对象名称无效")?;
        }
        require(
            (0.0..=1.0).contains(&self.audio_volume),
            "effect audio volume must be between zero and one",
        )?;
        ids(self.sounds.iter().map(|sound| &sound.id))?;
        for sound in &self.sounds {
            let id = sound.id.as_str();
            require(
                !matches!(id, DEFAULT_SOUND_ID | "." | "..") && !id.contains('/'),
                "invalid or reserved effect sound ID",
            )?;
            require(
                crate::asset::text_valid(&sound.name, 128),
                "effect sound name",
            )?;
            require(
                (0.0..=1.0).contains(&sound.volume),
                "effect sound volume must be between zero and one",
            )?;
        }
        for r in &self.resources {
            if let Some(animation) = r.preview_animation {
                require(
                    r.kind == ResourceKind::Model
                        && matches!(r.source, EffectResourceSource::Asset(_))
                        && animation.revision.is_some(),
                    "effect preview animation requires an asset model and an exact clip revision",
                )?;
            }
            if let Some(pose) = r.preview_transform {
                require(
                    r.kind == ResourceKind::Model,
                    "effect model preview placement",
                )?;
                pose.validate()?;
            }
            match &r.source {
                EffectResourceSource::Alias { alias } => {
                    require(
                        crate::asset::text_valid(alias, 128),
                        "effect resource alias",
                    )?;
                }
                EffectResourceSource::Builtin { builtin } => {
                    require(
                        r.kind == ResourceKind::Texture && is_builtin_texture(builtin),
                        "effect builtin resource",
                    )?;
                }
                EffectResourceSource::Asset(_) => {}
            }
        }
        for a in &self.anchors {
            a.preview_transform.validate()?;
        }
        let mut points = 0;
        for p in &self.paths {
            p.transform.validate()?;
            if let Some(curve) = &p.curve {
                let cached = ops::scene_path_segments(curve)
                    .map_err(|_| AssetError::Invalid("invalid native effect curve"))?;
                require(
                    cached.len() == p.segments.len()
                        && cached
                            .iter()
                            .flatten()
                            .zip(p.segments.iter().flatten())
                            .all(|(a, b)| super::evaluate::distance(*a, *b) <= 1e-9),
                    "stale effect path cache",
                )?;
            }
            require((1..=16).contains(&p.segments.len()), "effect path segments")?;
            if let Some(render) = &p.render {
                self.resource(&render.texture, ResourceKind::Texture)?;
                require(range(render.width, 0.001, 100.), "path render width")?;
            }
            points += p.segments.len() * 4;
            for (i, s) in p.segments.iter().enumerate() {
                require(
                    s.iter().flatten().all(|v| range(*v, -10000., 10000.)),
                    "effect path position",
                )?;
                if i > 0 {
                    require(
                        super::evaluate::distance(p.segments[i - 1][3], s[0]) <= 1e-7,
                        "discontinuous effect path",
                    )?;
                }
                super::evaluate::validate_segment(s)?;
            }
        }
        if points > 256 {
            return Err(AssetError::Budget);
        }
        let mut candidates = self.path_draw_count();
        for e in self.emitters() {
            self.anchor(&e.anchor)?;
            e.transform.validate()?;
            self.window(e.window)?;
            require(
                range(e.collision.restitution, 0., 1.) && range(e.collision.friction, 0., 1.),
                "particle collision restitution and friction must be in [0, 1]",
            )?;
            require(
                e.rate_per_second <= 4096 && e.bursts.len() <= 16,
                "effect emission range",
            )?;
            require(
                e.lifetime_ticks[0] >= 1
                    && e.lifetime_ticks[0] <= e.lifetime_ticks[1]
                    && e.lifetime_ticks[1] <= 3600.min(self.duration_ticks),
                "effect lifetime",
            )?;
            // A dormant emitter can receive runtime bursts. Its frozen asset has
            // no author attachment, so admission cannot depend on a graph binding.
            for (i, b) in e.bursts.iter().enumerate() {
                require(
                    b.tick >= e.window[0]
                        && b.tick < e.window[1]
                        && (1..=4096).contains(&b.count)
                        && (i == 0 || b.tick > e.bursts[i - 1].tick),
                    "effect burst",
                )?;
            }
            candidates += particle_bound(e, self.duration_ticks, self.play_mode);
            if self.play_mode == PlayMode::Once {
                let n =
                    ((e.window[1] - e.window[0]) as u64 * e.rate_per_second as u64).div_ceil(120);
                if n > 0 {
                    let last = e.window[0] as u64 * e.rate_per_second as u64 + (n - 1) * 120;
                    require(
                        last + e.lifetime_ticks[1] as u64 * e.rate_per_second as u64
                            <= self.duration_ticks as u64 * e.rate_per_second as u64,
                        "once effect truncates particles",
                    )?;
                }
                for b in &e.bursts {
                    require(
                        b.tick + e.lifetime_ticks[1] <= self.duration_ticks,
                        "once effect truncates burst",
                    )?;
                }
            }
            match &e.motion {
                Motion::Path { path, radius } => {
                    require(
                        self.paths.iter().any(|p| &p.id == path),
                        "missing effect path",
                    )?;
                    require(range(*radius, 0., 1.), "effect path radius")?;
                }
                Motion::Ballistic {
                    speed,
                    cone_degrees,
                    acceleration,
                } => require(
                    range(speed[0], 0., 100.)
                        && range(speed[1], speed[0], 100.)
                        && range(*cone_degrees, 0., 180.)
                        && acceleration.iter().all(|v| range(*v, -100., 100.)),
                    "effect ballistic range",
                )?,
            }
            self.output(&e.output)?;
            curve(&e.size_over_life, |v| range(*v, 0., 10.))?;
            curve(&e.color_over_life, |v| v.iter().all(|v| range(*v, 0., 1.)))?;
        }
        if candidates > MAX_PARTICLES {
            return Err(AssetError::Budget);
        }
        for s in &self.surfaces {
            self.anchor(&s.anchor)?;
            s.transform.validate()?;
            self.window(s.window)?;
            self.output(&s.output)?;
            curve(&s.color_over_phase, |v| v.iter().all(|v| range(*v, 0., 1.)))?;
            curve(&s.scale_over_phase, |v| {
                v.iter().all(|v| range(*v, 0., 100.))
            })?;
            match &s.geometry {
                SurfaceGeometry::Quad { size } => require(
                    size.iter().all(|v| range(*v, f64::MIN_POSITIVE, 10.)),
                    "effect quad size",
                )?,
                SurfaceGeometry::CylinderShell {
                    radius,
                    height,
                    segments,
                    ..
                } => require(
                    range(*radius, f64::MIN_POSITIVE, 10.)
                        && range(*height, f64::MIN_POSITIVE, 10.)
                        && (8..=64).contains(segments),
                    "effect cylinder geometry",
                )?,
                SurfaceGeometry::ModelPrimitive { model, .. } => {
                    self.resource(model, ResourceKind::Model)?
                }
            }
        }
        super::volume_validate::validate_volumes(self)?;
        if let Some(m) = &self.metadata {
            for s in [
                &m.description,
                &m.source_tool,
                &m.source_version,
                &m.source_asset_label,
                &m.bake_view,
                &m.license_note,
            ]
            .into_iter()
            .flatten()
            {
                require(s.len() <= 2048 && !s.contains('\0'), "effect metadata text")?;
            }
            if serde_json::to_vec(m)?.len() > 8192 {
                return Err(AssetError::Budget);
            }
        }
        self.validate_behavior()?;
        Ok(())
    }
    fn anchor(&self, id: &LocalId) -> AssetResult<()> {
        require(
            self.anchors.iter().any(|a| &a.id == id),
            "missing effect anchor",
        )
    }
    fn resource(&self, id: &LocalId, kind: ResourceKind) -> AssetResult<()> {
        require(
            self.resources.iter().any(|r| &r.id == id && r.kind == kind),
            "missing/wrong effect resource",
        )
    }
    fn window(&self, w: [u32; 2]) -> AssetResult<()> {
        require(
            w[0] < w[1] && w[1] <= self.duration_ticks,
            "effect emission window",
        )
    }
    fn output(&self, o: &EffectOutput) -> AssetResult<()> {
        self.resource(&o.texture, ResourceKind::Texture)?;
        require(range(o.intensity, 0., 16.), "effect intensity")?;
        if let Some(uv) = o.uv {
            require(
                uv.scale.iter().all(|v| range(*v, f64::MIN_POSITIVE, 64.))
                    && uv.offset.iter().all(|v| range(*v, -64., 64.))
                    && uv.scroll_per_second.iter().all(|v| range(*v, -64., 64.))
                    && range(uv.rotation_degrees, -360., 360.)
                    && range(uv.rotation_speed_degrees, -3600., 3600.),
                "effect UV range",
            )?;
        }
        if let Some(f) = o.flipbook {
            require(
                (1..=32).contains(&f.columns)
                    && (1..=32).contains(&f.rows)
                    && f.frame_count > 0
                    && f.first_frame <= 1024
                    && f.frame_count <= 1024
                    && f.first_frame + f.frame_count <= f.columns * f.rows
                    && f.padding_pixels <= 16,
                "effect flipbook range",
            )?;
            if let FlipbookSampling::Fps { fps, .. } = f.sampling {
                require((1..=120).contains(&fps), "effect flipbook fps")?;
            }
        }
        Ok(())
    }
}
impl Flipbook {
    pub fn validate_dimensions(&self, width: u32, height: u32) -> AssetResult<()> {
        require(
            self.columns > 0
                && self.rows > 0
                && width.is_multiple_of(self.columns)
                && height.is_multiple_of(self.rows)
                && width / self.columns > 2 * self.padding_pixels
                && height / self.rows > 2 * self.padding_pixels,
            "effect atlas dimensions/padding",
        )
    }
}

// Called only after the containing profile, windows and lifetime bounds have been validated.
fn particle_bound(e: &Emitter, duration: u32, mode: PlayMode) -> usize {
    particle_bound_at_rate(e, duration, mode, e.rate_per_second)
}
pub(super) fn particle_bound_at_rate(
    e: &Emitter,
    duration: u32,
    mode: PlayMode,
    per_second: u32,
) -> usize {
    let rate = (u64::from(per_second) * u64::from(e.lifetime_ticks[1]))
        .div_ceil(u64::from(TICK_RATE)) as usize;
    let bursts = e
        .bursts
        .iter()
        .map(|at| {
            e.bursts
                .iter()
                .filter(|birth| {
                    if mode == PlayMode::Periodic {
                        (at.tick + duration - birth.tick) % duration < e.lifetime_ticks[1]
                    } else {
                        birth.tick <= at.tick && at.tick - birth.tick < e.lifetime_ticks[1]
                    }
                })
                .map(|birth| birth.count as usize)
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0);
    rate + bursts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{effects::ops::ParticlePreset, runtime::TimeSample};

    #[test]
    fn dormant_emitter_accepts_runtime_bursts_with_the_same_stationary_appearance() {
        let mut asset = ParticlePreset::Fountain.build("runtime burst");
        let emitter = asset.emitter_mut(0).unwrap();
        emitter.rate_per_second = 0;
        emitter.bursts = vec![Burst { tick: 24, count: 1 }];
        emitter.lifetime_ticks = [19; 2];
        emitter.motion = Motion::Ballistic {
            speed: [0.; 2],
            cone_degrees: 0.,
            acceleration: [0.; 3],
        };
        let authored = asset.compile().unwrap();
        asset.emitter_mut(0).unwrap().bursts.clear();
        let dormant = asset.compile().unwrap();
        let instance = EffectInstance::default();
        let time = |tick| TimeSample::from_ticks(tick, 1).unwrap();
        assert!(
            dormant
                .evaluate(time(24.), &instance)
                .unwrap()
                .particles
                .is_empty()
        );

        let mut controls = EffectControls::default();
        controls
            .emitter_burst(&asset, &asset.emitter(0).unwrap().id, time(24.), 1)
            .unwrap();
        for tick in 23..=43 {
            let at = time(f64::from(tick));
            let expected = authored.evaluate(at, &instance).unwrap().particles;
            let actual = dormant
                .evaluate_controlled(at, &instance, &controls)
                .unwrap()
                .particles;
            assert_eq!(actual.len(), expected.len());
            for (live, reference) in actual.iter().zip(expected) {
                assert_eq!(live.position, reference.position);
                assert_eq!(live.size, reference.size);
                assert_eq!(live.color, reference.color);
                assert_eq!(live.output, reference.output);
            }
        }
        asset
            .emitter_mut(0)
            .unwrap()
            .bursts
            .push(Burst { tick: 24, count: 0 });
        assert!(asset.validate().is_err());
    }
}
