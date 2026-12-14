use super::*;
use cell_3d::effects::{FluidDraw, FluidPreset, TICK_RATE};
use cell_fluid::{Rect, Scene, Simulation, WIDTH};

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
    pub error: Option<cell_fluid::Error>,
}

impl Layer {
    pub fn target(&self) -> u64 {
        target(&self.draw)
    }

    fn reusable(&self, (id, draw): Request<'_>) -> bool {
        self.instance == id
            && self.draw.system == draw.system
            && self.draw.definition == draw.definition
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
        let sim = Arc::make_mut(&mut self.sim);
        while step < target {
            if period > 0 && step >= prewarm {
                let tick = (step - prewarm) * TICKS_PER_STEP;
                let pulse = (tick + TICKS_PER_STEP) / period;
                if pulse > tick / period {
                    let x = if pulse.is_multiple_of(2) { 2.5 } else { 5.5 };
                    sim.disturb(x, 4., 0.9, 1.8)?;
                }
            }
            sim.step()?;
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
impl Pool {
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
            let mut layers = Vec::with_capacity(requests.len());
            for &(instance, draw) in requests {
                let (sim, error) = if let Some(old) =
                    self.accepted.iter().find(|l| l.reusable((instance, draw)))
                {
                    (old.sim.clone(), old.error)
                } else {
                    (Arc::new(build(draw).map_err(|e| e.to_string())?), None)
                };
                let mut layer = Layer {
                    instance,
                    draw: draw.clone(),
                    sim,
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
