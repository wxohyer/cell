use super::fields::Tracer;
use super::*;
use cell_3d::effects::{FluidDraw, FluidPreset, TICK_RATE};
use cell_fluid::{Rect, Scene, Simulation, WIDTH};
use std::sync::atomic::{AtomicU64, Ordering};

const STEPS_PER_PRESENT: u64 = 4;
const TICKS_PER_STEP: u64 = TICK_RATE as u64 / 60;

pub(super) type Request<'a> = (u64, &'a FluidDraw);

pub(super) fn requests<'a>(inputs: &[EffectRenderInput<'a>]) -> Result<Vec<Request<'a>>, String> {
    let mut result = Vec::<Request>::new();
    for input in inputs {
        for draw in &input.frame.fluid {
            if result.len() >= MAX_SCENE_FLUID_SYSTEMS {
                return Err("场景液体实例超过预算".into());
            }
            if result
                .iter()
                .any(|(instance, o)| *instance == input.instance_id && o.system == draw.system)
            {
                return Err("场景液体身份重复".into());
            }
            draw.definition.validate().map_err(|e| e.to_string())?;
            FluidDraw::validate_anchor(draw.local_to_world).map_err(|e| e.to_string())?;
            if !(0.0..=f64::from(u32::MAX)).contains(&draw.phase_ticks)
                || !draw
                    .local_wind
                    .0
                    .iter()
                    .chain(&draw.tint)
                    .all(|v| v.is_finite())
            {
                return Err("液体参数无效".into());
            }
            result.push((input.instance_id, draw));
        }
    }
    Ok(result)
}

fn target(draw: &FluidDraw) -> u64 {
    (draw.phase_ticks / TICKS_PER_STEP as f64 + 1e-9).floor() as u64
        + u64::from(draw.definition.prewarm_steps)
}

fn build(draw: &FluidDraw) -> Result<Simulation, cell_fluid::Error> {
    let def = &draw.definition;
    let scene = match def.preset {
        FluidPreset::Baffle => Scene::Baffle,
        FluidPreset::Dam => Scene::Dam,
        FluidPreset::Still => Scene::Still,
        FluidPreset::Ripples => Scene::Ripples,
        FluidPreset::Inlet => Scene::Inlet,
    };
    let edge = |sign: f32| {
        std::array::from_fn(|i| {
            (WIDTH * 0.5 + def.baffle_center[i] + sign * def.baffle_size[i] * 0.5).clamp(0., WIDTH)
        })
    };
    let wall = def.baffle_enabled.then(|| Rect {
        min: edge(-1.),
        max: edge(1.),
    });
    let mut sim = Simulation::with_depth(
        def.resolution as usize,
        scene,
        def.initial_depth,
        wall.as_slice(),
    )?;
    sim.controls.inflow = def.inflow;
    sim.controls.outflow = def.outflow;
    sim.controls.damping = def.damping;
    sim.controls.force =
        std::array::from_fn(|i| (def.force[i] + draw.local_wind.0[i * 2]).clamp(-8., 8.));
    Ok(sim)
}

pub(super) struct Layer {
    pub instance: u64,
    pub draw: FluidDraw,
    pub sim: Arc<Simulation>,
    pub generation: u64,
    tracers: Arc<Vec<Tracer>>,
    pub error: Option<cell_fluid::Error>,
}

impl Layer {
    pub fn target(&self) -> u64 {
        target(&self.draw)
    }

    pub fn tracer_positions(&self) -> impl Iterator<Item = [f32; 3]> + '_ {
        self.tracers.iter().filter_map(|t| t.position(&self.sim))
    }

    fn reusable(&self, (id, draw): Request<'_>) -> bool {
        self.instance == id
            && self.draw.system == draw.system
            && (Arc::ptr_eq(&self.draw.definition, &draw.definition) || {
                // Appearance does not belong to the solver's replay key.
                let mut previous = (*self.draw.definition).clone();
                previous.surface = draw.definition.surface;
                previous == *draw.definition
            })
            && self.draw.local_wind == draw.local_wind
            && self.draw.seed == draw.seed
            && self.draw.cycle == draw.cycle
            && self.sim.stats().step <= target(draw)
    }

    fn advance(&mut self) -> Result<(), cell_fluid::Error> {
        let mut step = self.sim.stats().step;
        let target = self.target().min(step + STEPS_PER_PRESENT);
        if step >= target || self.error.is_some() {
            return Ok(());
        }
        let def = &self.draw.definition;
        let period = u64::from(def.pulse_interval_ticks);
        let prewarm = u64::from(def.prewarm_steps);
        while step < target {
            // Predict marker motion from completed step n. Publish it only if
            // the water step also succeeds. The candidate owns both states.
            let mut markers = self.tracers.as_ref().clone();
            let feedback = if markers.is_empty() {
                Vec::new()
            } else {
                ShallowWaterField::new(self)
                    .and_then(|field| field.transport(&mut markers, self.draw.seed, def.feedback))
                    .map_err(|_| cell_fluid::Error::InvalidState)?
            };
            let sim = Arc::make_mut(&mut self.sim);
            if period > 0 && step >= prewarm {
                let tick = (step - prewarm) * TICKS_PER_STEP;
                let pulse = (tick + TICKS_PER_STEP) / period;
                if pulse > tick / period {
                    let x = if pulse.is_multiple_of(2) { 2.5 } else { 5.5 };
                    sim.disturb(x, 4., 0.9, 1.8)?;
                }
            }
            sim.step_with_feedback(&feedback)?;
            if !markers.is_empty() {
                *Arc::make_mut(&mut self.tracers) = markers;
            }
            step += 1;
        }
        Ok(())
    }
}

pub(super) struct Batch {
    pub ticket: Arc<()>,
    pub layers: Vec<Layer>,
}

#[derive(Default)]
pub(super) struct Pool {
    pub accepted: Vec<Layer>,
    candidate: Option<Batch>,
}
// All sources from the same mounted instance share a generation so that
// matching completed steps may be bound together. A replacement renderer
// cannot accidentally reuse a stamp from another view or an earlier run.
fn new_generation() -> Result<u64, String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |g| g.checked_add(1))
        .map_err(|_| "浅水场代次已耗尽".to_owned())
}

impl Pool {
    fn retained_generation(&self, requests: &[Request<'_>], id: u64) -> Option<u64> {
        let mut previous = self.accepted.iter().filter(|l| l.instance == id);
        let generation = previous.clone().next()?.generation;
        let sources = requests.iter().filter(|(i, _)| *i == id);
        if previous.clone().count() != sources.clone().count() {
            return None;
        }
        previous
            .all(|old| {
                sources.clone().any(|&r| {
                    old.reusable(r)
                        && r.1.local_to_world == old.draw.local_to_world
                        && r.1.phase_ticks >= old.draw.phase_ticks
                })
            })
            .then_some(generation)
    }

    pub fn stage(&mut self, requests: &[Request<'_>]) -> Result<&Batch, String> {
        // Stereo eyes prepare identical snapshots. Re-encoding a dropped frame
        // also reuses the same candidate without applying its impulses twice.
        if self.candidate.as_ref().is_none_or(|b| {
            b.layers.len() != requests.len()
                || !b
                    .layers
                    .iter()
                    .zip(requests)
                    .all(|(l, (i, d))| l.instance == *i && l.draw == **d)
        }) {
            self.candidate = None;
            let mut layers = Vec::<Layer>::with_capacity(requests.len());
            for &(instance, draw) in requests {
                let generation = match layers.iter().find(|l| l.instance == instance) {
                    Some(l) => l.generation,
                    None => match self.retained_generation(requests, instance) {
                        Some(g) => g,
                        None => new_generation()?,
                    },
                };
                let (sim, tracers, error) = if let Some(old) =
                    self.accepted.iter().find(|l| l.reusable((instance, draw)))
                {
                    (old.sim.clone(), old.tracers.clone(), old.error)
                } else {
                    let sim = Arc::new(build(draw).map_err(|e| e.to_string())?);
                    let tracers = (0..draw.definition.tracer_count)
                        .map(|id| Tracer::spawn(&sim, draw.seed, id))
                        .collect();
                    (sim, Arc::new(tracers), None)
                };
                let mut layer = Layer {
                    instance,
                    draw: draw.clone(),
                    generation,
                    sim,
                    tracers,
                    error,
                };
                if let Err(e) = layer.advance() {
                    layer.error = Some(e);
                }
                layers.push(layer);
            }
            self.candidate = Some(Batch {
                ticket: Arc::new(()),
                layers,
            });
        }
        Ok(self.candidate.as_ref().unwrap())
    }
    pub fn accept(&mut self, ticket: &Arc<()>) {
        if self
            .candidate
            .as_ref()
            .is_some_and(|b| Arc::ptr_eq(&b.ticket, ticket))
        {
            self.accepted = self.candidate.take().unwrap().layers;
        }
    }
}
