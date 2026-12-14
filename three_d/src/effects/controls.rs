//! Owner-local playback controls. No author mutation and no particle state in the VM.
use super::*;
use crate::{
    asset::{AssetError, AssetResult, require},
    runtime::TimeSample,
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

// 16 fractional bits, so a whole 60 s emitter window at 4096/s fits well
// within both u64 and the exact integer range of f64.
const ONE: u64 = 1 << 16;
const PERIOD: u64 = TICK_RATE as u64 * ONE;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectControls {
    pub stopped: bool,
    anchors: BTreeMap<LocalId, EffectTransform>,
    pub(super) sizes: BTreeMap<LocalId, f64>,
    pub(super) tints: BTreeMap<LocalId, [f32; 4]>,
    pub(super) emitters: BTreeMap<LocalId, Arc<EmissionHistory>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Knot {
    tick: i64,
    enabled: bool,
    rate: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct EmissionHistory {
    changes: VecDeque<Knot>,
    // Conservative admission: never spend a still-alive emitter's capacity twice.
    peak: u32,
}

impl EffectControls {
    /// Relative to the bound Scene anchor, or replaces its standalone preview transform.
    pub fn set_anchor(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        transform: EffectTransform,
    ) -> AssetResult<()> {
        require(
            asset.anchors.iter().any(|a| &a.id == id),
            "unknown effect anchor",
        )?;
        transform.validate()?;
        self.anchors.insert(id.clone(), transform);
        Ok(())
    }

    /// Post-multiply lifetime curves for all current and future particles.
    pub fn set_emitter_size(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        multiplier: f64,
    ) -> AssetResult<()> {
        require(
            asset.emitters().any(|e| &e.id == id) && (0.0..=16.0).contains(&multiplier),
            "effect emitter size multiplier",
        )?;
        self.sizes.insert(id.clone(), multiplier);
        Ok(())
    }

    pub fn set_emitter_tint(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        tint: [f32; 4],
    ) -> AssetResult<()> {
        require(
            asset.emitters().any(|e| &e.id == id) && tint.iter().all(|v| (0.0..=1.0).contains(v)),
            "effect emitter linear tint",
        )?;
        self.tints.insert(id.clone(), tint);
        Ok(())
    }

    /// Resolve one typed VM write at the first 120 Hz tick not preceding the
    /// command. The last write at that tick wins. The immutable definition and
    /// earlier particle IDs/birth times are not rewritten.
    pub fn set_emission(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        time: TimeSample,
        enabled: bool,
        rate: f64,
    ) -> AssetResult<()> {
        require(
            rate.is_finite() && (0.0..=4096.0).contains(&rate),
            "effect emission rate",
        )?;
        require((0.0..=1e12).contains(&time.ticks()), "effect control time")?;
        let emitter = asset
            .emitters()
            .find(|e| &e.id == id)
            .ok_or(AssetError::Invalid("unknown effect emitter"))?;
        let tick = time.ticks().ceil() as i64;
        let rate = (rate * ONE as f64).round() as u64;
        let history = self.emitters.get(id);
        let previous = history
            .and_then(|h| h.changes.back())
            .copied()
            .unwrap_or(Knot {
                tick: 0,
                enabled: true,
                rate: u64::from(emitter.rate_per_second) * ONE,
            });
        require(
            tick >= previous.tick,
            "effect controls require monotonic time",
        )?;
        if previous.enabled == enabled && previous.rate == rate {
            return Ok(());
        }
        let peak = rate.div_ceil(ONE) as u32;
        if peak > history.map_or(emitter.rate_per_second, |h| h.peak) {
            let mut total = 0;
            for e in asset.emitters() {
                let highest = self
                    .emitters
                    .get(&e.id)
                    .map_or(e.rate_per_second, |h| h.peak)
                    .max(if &e.id == id { peak } else { 0 });
                total += validate::particle_bound_at_rate(
                    e,
                    asset.duration_ticks,
                    asset.play_mode,
                    highest,
                );
            }
            if total > MAX_PARTICLES {
                return Err(AssetError::Budget);
            }
        }
        let h = Arc::make_mut(self.emitters.entry(id.clone()).or_default());
        h.peak = h.peak.max(emitter.rate_per_second).max(peak);
        let next = Knot {
            tick,
            enabled,
            rate,
        };
        if h.changes.back().is_some_and(|k| k.tick == tick) {
            h.changes.pop_back();
        }
        // Preserve the carry-in value for the preceding cycle. Life <= one
        // cycle; retaining more cannot affect any future birth or draw.
        let duration = i64::from(asset.duration_ticks.max(1));
        let keep = (tick.div_euclid(duration) - 1) * duration;
        while h.changes.get(1).is_some_and(|k| k.tick <= keep) {
            h.changes.pop_front();
        }
        h.changes.push_back(next);
        Ok(())
    }

    pub(super) fn bind(
        &self,
        asset: &EffectAsset,
        instance: &EffectInstance,
    ) -> AssetResult<EffectInstance> {
        let mut bound = instance.clone();
        bound.enabled &= !self.stopped;
        if self.anchors.is_empty() {
            return Ok(bound);
        }
        if instance.anchors.is_empty() {
            for a in &asset.anchors {
                bound
                    .anchors
                    .insert(a.id.clone(), a.preview_transform.matrix());
            }
        }
        for (id, transform) in &self.anchors {
            let anchor = bound
                .anchors
                .get_mut(id)
                .ok_or(AssetError::Invalid("missing controlled anchor"))?;
            *anchor = if instance.anchors.is_empty() {
                transform.matrix()
            } else {
                matrix_mul(*anchor, transform.matrix())
            };
        }
        Ok(bound)
    }
}

impl EmissionHistory {
    fn at(&self, e: &Emitter, tick: i64) -> Knot {
        // Tick zero also defines the implicit pre-roll of a periodic effect.
        let index = self.changes.partition_point(|k| k.tick <= tick.max(0));
        if index == 0 {
            Knot {
                tick: 0,
                enabled: true,
                rate: u64::from(e.rate_per_second) * ONE,
            }
        } else {
            self.changes[index - 1]
        }
    }

    pub(super) fn enabled_at(&self, e: &Emitter, tick: i64) -> bool {
        self.at(e, tick).enabled
    }

    pub(super) fn births(
        &self,
        e: &Emitter,
        cycle_start: i64,
        local: f64,
        mut emit: impl FnMut(u32, f64),
    ) -> AssetResult<()> {
        let mut a = i64::from(e.window[0]);
        let end = i64::from(e.window[1]);
        let mut state = self.at(e, cycle_start + a);
        let mut phase = 0_u64;
        let first = self.changes.partition_point(|k| k.tick <= cycle_start + a);
        let mut knots = self.changes.range(first..);
        let mut candidates = 0_u64;
        while a < end && a as f64 <= local {
            let next = knots.next();
            let b = next.map_or(end, |k| (k.tick - cycle_start).min(end));
            if state.enabled && state.rate > 0 {
                let after = phase + (b - a) as u64 * state.rate;
                let upto = |t: f64| {
                    (((phase as f64 + (t - a as f64) * state.rate as f64) / PERIOD as f64).floor()
                        + 1.)
                        .max(0.) as u64
                };
                let lo = phase
                    .div_ceil(PERIOD)
                    .max(upto(local - f64::from(e.lifetime_ticks[1])));
                let hi = after.div_ceil(PERIOD).min(upto(local));
                candidates += hi.saturating_sub(lo);
                if candidates > MAX_PARTICLES as u64 {
                    return Err(AssetError::Budget);
                }
                for index in lo..hi {
                    let age = ((local - a as f64) * state.rate as f64
                        - (index * PERIOD - phase) as f64)
                        / state.rate as f64;
                    emit(index as u32, age);
                }
                phase = after;
            }
            a = b;
            if let Some(k) = next {
                state = *k;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::ops::ParticlePreset;

    fn sample(t: f64) -> TimeSample {
        TimeSample::from_ticks(t, 1).unwrap()
    }
    fn periodic() -> EffectAsset {
        let mut asset = ParticlePreset::Fountain.build("FX bridge");
        asset.play_mode = PlayMode::Periodic;
        asset.duration_ticks = 120;
        asset.systems[0]
            .particles_mut()
            .unwrap()
            .emitters
            .truncate(1);
        let e = asset.emitter_mut(0).unwrap();
        e.rate_per_second = 12;
        e.window = [0, 120];
        e.lifetime_ticks = [30, 30];
        e.bursts = vec![Burst { tick: 25, count: 2 }];
        asset
    }

    #[test]
    fn controls_preserve_birth_identity_through_rate_stop_reenable_and_wrap() {
        let a = periodic();
        let p = a.compile().unwrap();
        let id = &a.emitter(0).unwrap().id;
        let instance = EffectInstance::default();
        let mut controls = EffectControls::default();
        let draw = |t, c: &EffectControls| {
            p.evaluate_controlled(sample(t), &instance, c)
                .unwrap()
                .particles
        };
        let baseline = |t| p.evaluate(sample(t), &instance).unwrap().particles;
        assert_eq!(draw(10., &controls), baseline(10.));
        controls
            .set_emission(&a, id, sample(15.), true, 24.)
            .unwrap();
        assert_eq!(draw(14., &controls), baseline(14.));
        let original = baseline(20.);
        let faster = draw(20., &controls);
        assert_eq!(faster.len(), 3);
        assert_eq!(&faster[..2], &original[..2]);
        assert_eq!(faster[2].id.index, 2);
        assert_ne!(faster[2].position, original[2].position);
        controls
            .set_emission(&a, id, sample(21.), false, 24.)
            .unwrap();
        assert_eq!(draw(25., &controls).len(), 3); // queued authored burst gated
        assert!(draw(51., &controls).is_empty());
        controls
            .set_emission(&a, id, sample(110.), true, 24.)
            .unwrap();
        let before = draw(119., &controls);
        assert!(!before.is_empty());
        controls
            .set_emission(&a, id, sample(120.), false, 24.)
            .unwrap();
        let after = draw(121., &controls);
        assert_eq!(
            after.iter().map(|p| &p.id).collect::<Vec<_>>(),
            before.iter().map(|p| &p.id).collect::<Vec<_>>()
        );
        assert!(draw(150., &controls).is_empty());
        assert_eq!(draw(25., &EffectControls::default()), baseline(25.)); // second instance
    }

    #[test]
    fn controls_are_bounded_coalesced_and_reject_invalid_values_atomically() {
        let a = periodic();
        let id = &a.emitter(0).unwrap().id;
        let mut c = EffectControls::default();
        for tick in 0..5000 {
            c.set_emission(&a, id, sample(tick as f64), true, 13.)
                .unwrap();
            c.set_emission(&a, id, sample(tick as f64), false, 14.)
                .unwrap();
        }
        assert!(c.emitters[id].changes.len() <= 241);
        let snapshot = c.clone();
        for rate in [f64::NAN, f64::INFINITY, -1., 4097.] {
            assert!(c.set_emission(&a, id, sample(5001.), true, rate).is_err());
        }
        assert!(c.set_emission(&a, id, sample(10.), true, 1.).is_err());
        assert_eq!(c, snapshot);
        let mut a = periodic();
        a.emitter_mut(0).unwrap().lifetime_ticks = [120; 2];
        assert!(matches!(
            c.set_emission(&a, id, sample(5001.), true, 4096.),
            Err(AssetError::Budget)
        ));
        assert_eq!(c, snapshot);
    }

    #[test]
    fn appearance_uses_live_post_multipliers_without_touching_birth_history() {
        let a = periodic();
        let p = a.compile().unwrap();
        let mut c = EffectControls::default();
        let id = &a.emitter(0).unwrap().id;
        let instance = EffectInstance::default();
        let base = p.evaluate(sample(25.), &instance).unwrap();
        c.set_emitter_size(&a, id, 3.).unwrap();
        c.set_emitter_tint(&a, id, [0.5, 0.25, 1., 0.1]).unwrap();
        assert!(c.set_emitter_size(&a, id, 16.1).is_err());
        assert!(c.set_emitter_tint(&a, id, [0., 0., f32::NAN, 1.]).is_err());
        let changed = p.evaluate_controlled(sample(25.), &instance, &c).unwrap();
        assert_eq!(changed.particles.len(), base.particles.len());
        for (draw, old) in changed.particles.iter().zip(base.particles) {
            assert_eq!(draw.id, old.id);
            assert_eq!(draw.position, old.position);
            assert_eq!(draw.size, old.size * 3.);
            assert_eq!(
                draw.color,
                std::array::from_fn(|i| old.color[i] * [0.5, 0.25, 1., 0.1][i])
            );
        }
    }

    #[test]
    fn zero_tick_disables_preroll_and_anchor_overrides_follow_instance_space() {
        let a = periodic();
        let p = a.compile().unwrap();
        let mut c = EffectControls::default();
        let e = a.emitter(0).unwrap();
        c.set_emission(&a, &e.id, sample(0.), false, 12.).unwrap();
        let instance = EffectInstance::default();
        assert!(
            p.evaluate_controlled(sample(0.), &instance, &c)
                .unwrap()
                .particles
                .is_empty()
        );
        c.set_emission(&a, &e.id, sample(0.), true, 12.).unwrap();
        let base = p.evaluate(sample(5.), &instance).unwrap();
        assert_eq!(
            p.evaluate_controlled(sample(5.), &instance, &c).unwrap(),
            base
        );
        let mut moved = a
            .anchors
            .iter()
            .find(|a| a.id == e.anchor)
            .unwrap()
            .preview_transform
            .clone();
        moved.translation[0] += 7.;
        c.set_anchor(&a, &e.anchor, moved).unwrap();
        let frame = p.evaluate_controlled(sample(5.), &instance, &c).unwrap();
        assert!((frame.particles[0].position[0] - base.particles[0].position[0] - 7.).abs() < 1e-8);
        assert_eq!(p.evaluate(sample(5.), &instance).unwrap(), base);
    }
}
