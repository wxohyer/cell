//! Each solver owns an independent displacement history. GPU work starts only
//! after a presentation receipt. The next draw consumes the latest complete
//! displacement sample before billboard preparation, depth sorting and batching.
use super::{FIXED_DT, FireDraw, FirePreview, FireRun, SceneFireRenderer, TICK_RATE, same_field};
use crate::effects::{EffectRenderInput, EffectRenderResources};
use cell_3d::{
    asset::LocalId,
    effects::{EffectFrame, ParticleDraw, ParticleId},
    projection::WorldBounds,
};
use cell_fire::engine::sparse_fluid::particle_advection::{
    MAX_PROBES, ParticleAdvection, ParticleProbe,
};
use math::core::Affine3d;
use std::{borrow::Cow, collections::BTreeMap, sync::Arc};

/// Instance, fire system and seed live on the parent layer. A particle birth
/// also needs the particle system, emitter, birth cycle, kind and index.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Birth(LocalId, ParticleId);

struct LiveParticle {
    id: Birth,
    track: usize,
    age: f64,
}

#[derive(Default)]
pub(super) struct ParticleFlow {
    live: Vec<LiveParticle>,
    state: Option<State>,
}

struct State {
    gpu: ParticleAdvection,
    // Dense slot assignments change as earlier births die or controls change.
    slots: Arc<BTreeMap<Birth, u32>>,
    captured: Option<Arc<BTreeMap<Birth, u32>>>,
    visible: BTreeMap<Birth, [f32; 4]>,
    changed: bool,
}

fn step_interval(age: f64, target_ticks: f64, step: u32) -> Option<(f64, f32)> {
    // Subtract in the field's unwrapped time domain. Birth age is already local.
    let remaining_ticks = target_ticks - f64::from(step) * (FIXED_DT * f64::from(TICK_RATE));
    let end = age - remaining_ticks / f64::from(TICK_RATE);
    // A birth part-way through the step only spends its own lifetime in the field.
    (end > 1e-10).then_some(((end - FIXED_DT).max(0.), end.min(FIXED_DT) as f32))
}

fn linear(matrix: Affine3d) -> [[f32; 3]; 3] {
    std::array::from_fn(|i| matrix.columns()[i].map(|x| x as f32))
}

impl ParticleFlow {
    pub(super) fn stage(&mut self, draw: &FireDraw, particles: &[ParticleDraw]) {
        self.live.clear();
        if particles.len() > MAX_PROBES {
            return;
        }
        for particle in particles {
            let Some((index, track)) = draw
                .particle_tracks
                .iter()
                .enumerate()
                .find(|(_, track)| track.emitter == particle.id.emitter)
            else {
                continue;
            };
            self.live.push(LiveParticle {
                id: Birth(track.system.clone(), particle.id.clone()),
                track: index,
                age: particle.output.time_seconds,
            });
        }
    }

    pub(super) fn reset_history(&mut self) {
        self.state = None;
    }

    pub(super) fn pending(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|s| s.captured.is_some() || s.changed)
    }

    pub(super) fn step(
        &mut self,
        gpu: &FirePreview,
        draw: &FireDraw,
        target_ticks: f64,
        step: u32,
    ) {
        if self.live.is_empty() {
            self.reset_history();
            return;
        }
        let world = Affine3d::from_columns(draw.local_to_world.map(|[x, y, z, _]| [x, y, z]));
        let (Some(solver), Some(local)) = (gpu.solver(), world.try_inverse()) else {
            self.reset_history();
            return;
        };
        let mut probes = Vec::with_capacity(self.live.len());
        let mut slots = BTreeMap::new();
        for birth in &self.live {
            let Some((age, seconds)) = step_interval(birth.age, target_ticks, step) else {
                continue;
            };
            let Some(base) = draw.particle_tracks[birth.track].position_at(&birth.id.1, age) else {
                continue;
            };
            let previous = self
                .state
                .as_ref()
                .and_then(|s| s.slots.get(&birth.id))
                .copied()
                .unwrap_or(u32::MAX);
            slots.insert(birth.id.clone(), probes.len() as u32);
            probes.push(ParticleProbe {
                local_metres: local.transform_point(base).map(|x| x as f32),
                previous,
                seconds,
                padding: [0; 3],
            });
        }
        if probes.is_empty() {
            self.reset_history();
            return;
        }
        let state = self.state.get_or_insert_with(|| State {
            gpu: ParticleAdvection::new(solver),
            slots: Arc::default(),
            captured: None,
            visible: BTreeMap::new(),
            changed: false,
        });
        if let Err(error) = state
            .gpu
            .step(solver, &probes, linear(local), linear(world))
        {
            // A bad sample must not disable the fluid or disturb analytic particles.
            log::warn!("粒子随流失效，恢复解析轨迹。{error}");
            self.reset_history();
            return;
        }
        state.slots = Arc::new(slots);
        state.changed = true;
    }

    /// A paused final step can finish while an older sample is still mapped.
    /// Let the next successful presentation schedule the last copy in that case.
    pub(super) fn capture(&mut self, gpu: &FirePreview) -> bool {
        if self.live.is_empty() {
            self.reset_history();
        } else if let (Some(state), Some(solver)) = (&mut self.state, gpu.solver())
            && state.changed
            && state.gpu.capture(solver)
        {
            state.captured = Some(state.slots.clone());
            state.changed = false;
        }
        self.pending()
    }

    fn poll(&mut self) {
        let Some(state) = &mut self.state else { return };
        let values = match state.gpu.try_result() {
            Ok(Some(values)) => values,
            Ok(None) => return,
            Err(error) => {
                log::warn!("粒子随流回读失效，恢复解析轨迹。{error}");
                self.reset_history();
                return;
            }
        };
        let Some(slots) = state.captured.take() else {
            return;
        };
        state.visible.clear();
        for (id, &slot) in slots.iter() {
            if let Some(value) = values.get(slot as usize)
                && value.iter().all(|v| v.is_finite())
            {
                state.visible.insert(id.clone(), *value);
            }
        }
    }
}

/// Temporary per-view draw projection. Authoring data and the accepted source
/// frame remain immutable. Pure particle and non-contributing frames are borrowed.
pub struct ParticleProjection<'a> {
    frames: Vec<(u64, Cow<'a, EffectFrame>, &'a EffectRenderResources)>,
}

impl ParticleProjection<'_> {
    pub fn inputs(&self) -> Vec<EffectRenderInput<'_>> {
        self.frames
            .iter()
            .map(|(instance_id, frame, resources)| EffectRenderInput {
                instance_id: *instance_id,
                frame,
                resources,
            })
            .collect()
    }

    /// Preserve the existing mesh, volume and program bounds. Include shifted
    /// billboards with their circumradius, independently of camera orientation.
    pub fn extend_bounds(&self, mut bounds: Option<WorldBounds>) -> Option<WorldBounds> {
        for (_, frame, _) in &self.frames {
            if let Cow::Owned(frame) = frame {
                for particle in &frame.particles {
                    let p = particle.position;
                    let b = bounds.get_or_insert(WorldBounds { min: p, max: p });
                    let radius = particle.size.abs() * std::f64::consts::FRAC_1_SQRT_2;
                    for (i, x) in p.into_iter().enumerate() {
                        b.min[i] = b.min[i].min(x - radius);
                        b.max[i] = b.max[i].max(x + radius);
                    }
                }
            }
        }
        bounds
    }
}

struct SampledField<'a> {
    instance: u64,
    draw: &'a FireDraw,
    run: FireRun,
    step: u32,
    offsets: &'a BTreeMap<Birth, [f32; 4]>,
}

fn project<'a>(
    inputs: &[EffectRenderInput<'a>],
    fields: &[SampledField<'_>],
    weight: f32,
) -> ParticleProjection<'a> {
    let weight = if weight.is_finite() {
        f64::from(weight.clamp(0., 1.))
    } else {
        0.
    };
    let mut frames = Vec::with_capacity(inputs.len());
    for input in inputs {
        let mut frame = Cow::Borrowed(input.frame);
        if weight > 0. && !input.frame.particles.is_empty() {
            for field in fields {
                if field.instance != input.instance_id || field.offsets.is_empty() {
                    continue;
                }
                let Some(draw) = input.frame.fire.iter().find(|draw| {
                    field.draw.system == draw.system
                        && field.draw.seed == draw.seed
                        && field.run.target(draw, field.step).is_some()
                        && same_field(field.draw, draw)
                }) else {
                    continue;
                };
                for (i, p) in input.frame.particles.iter().enumerate() {
                    let Some(track) = draw
                        .particle_tracks
                        .iter()
                        .find(|t| t.emitter == p.id.emitter)
                    else {
                        continue;
                    };
                    let key = Birth(track.system.clone(), p.id.clone());
                    if let Some(delta) = field.offsets.get(&key)
                        && delta[..3] != [0.; 3]
                    {
                        let target = &mut frame.to_mut().particles[i].position;
                        for (axis, x) in target.iter_mut().enumerate() {
                            *x += weight * f64::from(delta[axis]);
                        }
                    }
                }
            }
        }
        frames.push((input.instance_id, frame, input.resources));
    }
    ParticleProjection { frames }
}

impl SceneFireRenderer {
    /// Apply completed per-system world-space drifts to the current analytic
    /// particles. Weight is a display blend so toggling it also works when paused.
    pub fn particle_projection<'a>(
        &mut self,
        inputs: &[EffectRenderInput<'a>],
        weight: f32,
    ) -> ParticleProjection<'a> {
        for layer in &mut self.layers {
            layer.flow.poll();
        }
        // Camera distance may reorder layers. Reduce in stable system order.
        let mut fields: Vec<_> = self
            .layers
            .iter()
            .filter_map(|layer| {
                Some(SampledField {
                    instance: layer.instance,
                    draw: &layer.draw,
                    run: layer.run?,
                    step: layer.step,
                    offsets: &layer.flow.state.as_ref()?.visible,
                })
            })
            .collect();
        fields.sort_by(|a, b| a.draw.system.cmp(&b.draw.system));
        project(inputs, &fields, weight)
    }
}

#[cfg(test)]
mod tests;
