//! Only completed presentations drive the fixed-step simulation.
use cell_fluid::{Scene, Simulation};
use web_time::Instant;

pub struct Trial {
    pub sim: Simulation,
    pub playing: bool,
    pub repeat: bool,
    pub pending: bool,
    // Never charge a pause, a scene replacement or a hidden window as catch-up.
    accrued: f64,
    fresh: bool,
    repeated_at: Option<u64>,
    times: [f64; 120],
    measured: usize,
}

impl Trial {
    pub fn new(n: usize, scene: Scene) -> Result<Self, cell_fluid::Error> {
        Ok(Self {
            sim: Simulation::new(n, scene)?,
            playing: true,
            repeat: scene == Scene::Ripples,
            pending: false,
            accrued: 0.,
            fresh: true,
            repeated_at: None,
            times: [0.; 120],
            measured: 0,
        })
    }

    pub fn restart(&mut self, n: usize, scene: Scene) -> Result<(), cell_fluid::Error> {
        let mut next = Self::new(n, scene)?;
        if scene == self.sim.scene() {
            next.sim.controls = self.sim.controls;
            next.repeat = self.repeat;
        }
        next.playing = self.playing;
        *self = next;
        Ok(())
    }

    pub fn play(&mut self, enabled: bool) {
        self.playing = enabled;
        self.pending = false;
        self.fresh = true;
        self.accrued = 0.;
    }

    pub fn single(&mut self) {
        self.play(false);
        self.pending = true;
    }

    pub fn pulse(&mut self, [x, z]: [f32; 2]) -> Result<(), cell_fluid::Error> {
        self.sim.disturb(x, z, 0.9, 1.8)?;
        if !self.playing {
            self.single();
        }
        Ok(())
    }

    pub fn presented(&mut self, elapsed_ms: f64) -> Result<u32, cell_fluid::Error> {
        let steps = if self.pending {
            self.pending = false;
            1
        } else if !self.playing || std::mem::take(&mut self.fresh) {
            0
        } else {
            self.accrued += (elapsed_ms * 0.060).clamp(0., 2.);
            let steps = self.accrued.floor() as u32;
            self.accrued -= f64::from(steps);
            steps
        };
        for _ in 0..steps {
            let start = Instant::now();
            let step = self.sim.stats().step;
            if self.repeat
                && step != 0
                && step.is_multiple_of(120)
                && self.repeated_at != Some(step)
            {
                let x = if (step / 120).is_multiple_of(2) {
                    2.5
                } else {
                    5.5
                };
                self.sim.disturb(x, 4., 0.9, 1.8)?;
                self.repeated_at = Some(step);
            }
            self.sim.step()?;
            self.times[self.measured % self.times.len()] = start.elapsed().as_secs_f64() * 1e3;
            self.measured += 1;
        }
        Ok(steps)
    }

    pub fn p95(&self) -> Option<f64> {
        let n = self.measured.min(self.times.len());
        if n == 0 {
            return None;
        }
        let mut samples = self.times;
        samples[..n].sort_unstable_by(f64::total_cmp);
        Some(samples[(95 * n).div_ceil(100) - 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_is_bounded_and_single_step_never_catches_up() {
        let mut t = Trial::new(64, Scene::Still).unwrap();
        for elapsed in [900., 8., 9., 1000.] {
            t.presented(elapsed).unwrap();
        }
        assert_eq!(t.sim.stats().step, 3);
        t.single();
        assert_eq!(t.presented(500.).unwrap(), 1);
        assert_eq!(t.presented(500.).unwrap(), 0);
        t.pulse([4., 4.]).unwrap();
        t.presented(100.).unwrap();
        assert!(t.sim.stats().max_speed > 0.);
        assert!(!t.playing);
        t.play(true);
        assert_eq!(t.presented(3000.).unwrap(), 0);
    }

    #[test]
    fn restart_replays_inputs_but_switching_scenes_restores_defaults() {
        let mut t = Trial::new(64, Scene::Ripples).unwrap();
        t.sim.controls.damping = 0.5;
        let run = |t: &mut Trial| {
            for _ in 0..135 {
                t.presented(1000. / 60.).unwrap();
            }
            t.sim.cells().to_vec()
        };
        let cells = run(&mut t);
        t.restart(64, Scene::Ripples).unwrap();
        assert!(t.p95().is_none());
        assert_eq!(run(&mut t), cells);
        t.restart(128, Scene::Inlet).unwrap();
        assert!(!t.repeat);
        assert_eq!(t.sim.stats().volume, 0.);
        assert!(t.sim.controls.inflow > 0.);
    }
}
