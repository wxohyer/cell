//! Only presented samples can anchor interpolation. Keep at most one pending
//! endpoint when a long interval spans multiple solver submissions.
use super::{FIXED_DT, FireDraw, FireTarget, TICK_RATE};
use cell_3d::effects::FirePathSampler;

struct Endpoint {
    step: u32,
    cycle_start: u32,
    sampler: FirePathSampler,
}

#[derive(Default)]
pub(super) struct ProgressHistory {
    start: Option<Endpoint>,
    pending: Option<Endpoint>,
}

fn cycle_start(draw: &FireDraw, target: &FireTarget) -> u32 {
    // The first solver interval whose left endpoint belongs to this cycle.
    ((target.ticks - draw.phase_ticks).round() / (f64::from(TICK_RATE) * FIXED_DT)).ceil() as u32
}

impl ProgressHistory {
    pub(super) fn record(&mut self, draw: &FireDraw, target: &FireTarget, completed: u32) {
        if !draw.path_sampler.has_progress_overrides() {
            *self = Self::default();
            return;
        }
        let endpoint = || Endpoint {
            step: target.step,
            cycle_start: cycle_start(draw, target),
            sampler: draw.path_sampler.clone(),
        };
        if completed == target.step {
            self.start = Some(endpoint());
            self.pending = None;
            return;
        }
        if self.pending.as_ref().is_some_and(|p| p.step <= completed) {
            self.start = self.pending.take();
        }
        if self.pending.as_ref().is_none_or(|p| target.step <= p.step) {
            self.pending = Some(endpoint());
        }
    }

    /// Sample at the left edge of each solver interval. Never interpolate a
    /// loop reset backwards along the path, or blend an override into Clear.
    pub(super) fn interval<'a>(
        &'a self,
        draw: &'a FireDraw,
        target: &FireTarget,
        step: u32,
    ) -> (&'a FirePathSampler, Option<(&'a FirePathSampler, f64)>) {
        let current = &draw.path_sampler;
        if !current.has_progress_overrides() {
            return (current, None);
        }
        let mut start = self.start.as_ref();
        let (mut end_step, mut end_cycle, mut sampler) =
            (target.step, cycle_start(draw, target), current);
        if let Some(p) = self.pending.as_ref().filter(|p| p.step < target.step) {
            if step < p.step {
                (end_step, end_cycle, sampler) = (p.step, p.cycle_start, &p.sampler);
            } else {
                start = Some(p);
            }
        }
        let Some(a) = start.filter(|a| a.step <= step && step < end_step) else {
            return (sampler, None);
        };
        if a.cycle_start != end_cycle {
            return (
                if step < end_cycle {
                    &a.sampler
                } else {
                    sampler
                },
                None,
            );
        }
        let alpha = f64::from(step - a.step) / f64::from(end_step - a.step);
        (sampler, Some((&a.sampler, alpha)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FireRun, build_scene_with_paths, same_field};
    use super::*;
    use cell_3d::{
        effects::{EffectControls, FireObjectKind, FirePathMotion, FireShape, ops},
        runtime::TimeSample,
    };

    fn source() -> impl Fn(u32, Option<f32>) -> FireDraw {
        let mut asset = ops::ParticlePreset::Fountain.build("path");
        let path = ops::add_scene_path(&mut asset, false).unwrap();
        let system = ops::add_system(&mut asset, ops::SystemTemplate::FireSimulation).unwrap();
        let system_id = asset.systems[system].id.clone();
        let obj = &mut asset.systems[system].fire_mut().unwrap().objects[0];
        let FireObjectKind::Emitter(em) = &mut obj.kind else {
            panic!()
        };
        em.shape = FireShape::Sphere;
        em.radius = 0.3;
        obj.motion = Some(FirePathMotion {
            path: asset.paths[path].id.clone(),
            window: [0, asset.duration_ticks],
            progress: vec![0., 1.],
            end_scale: 0.5,
            initial_trail: None,
        });
        let object_id = obj.id.clone();
        let program = asset.compile().unwrap();
        move |step, progress| {
            let mut c = EffectControls::default();
            if let Some(u) = progress {
                c.set_fire_emitter_path_progress(&asset, &system_id, &object_id, u)
                    .unwrap();
            }
            program
                .evaluate_controlled(
                    TimeSample::from_ticks(f64::from(step) * 2., 0).unwrap(),
                    &Default::default(),
                    &c,
                )
                .unwrap()
                .fire
                .remove(0)
        }
    }

    #[test]
    fn path_progress_reuses_field_and_samples_each_left_edge_across_submissions() {
        let draw = source();
        let a = draw(0, Some(0.));
        let b = draw(6, Some(0.75));
        let c = draw(8, Some(0.25));
        assert!(same_field(&a, &b));
        let mut other = b.clone();
        other.path_sampler = FirePathSampler::default();
        assert!(!same_field(&a, &other));
        let run = FireRun::start(&a);
        let (mut scene, paths) =
            build_scene_with_paths(&a.definition, a.seed, true, a.local_wind, &a.path_sampler)
                .unwrap();
        let (id, handle) = &paths.moving[0];
        let mut history = ProgressHistory::default();
        history.record(&a, &run.target(&a, 0).unwrap(), 0);
        for (from, to, next) in [(0, 3, &b), (3, 6, &c), (6, 8, &c)] {
            let target = run.target(next, from).unwrap();
            for step in from..to {
                let (sampler, previous) = history.interval(next, &target, step);
                let elapsed = u64::from(step);
                paths
                    .configure_between(&mut scene, sampler, Some(elapsed), true, previous)
                    .unwrap();
                let source = scene.emitter_preview(*handle).unwrap();
                let u = if step <= 6 { step as f32 / 8. } else { 0.5 };
                let (position, radius, active) = draw(step, Some(u))
                    .path_sampler
                    .sample(id, elapsed)
                    .unwrap();
                assert_eq!(
                    (
                        source.position,
                        source.options.radius,
                        source.options.active
                    ),
                    (position, radius, active)
                );
            }
            history.record(next, &target, to);
        }
    }

    #[test]
    fn path_progress_respects_paused_edits_clear_and_loop_seams() {
        let draw = source();
        let a = draw(0, Some(0.));
        let run = FireRun::start(&a);
        let last = a.duration_ticks / 2 - 1;
        let mut history = ProgressHistory::default();
        for value in [0.5, 1.] {
            let edit = draw(last, Some(value));
            history.record(&edit, &run.target(&edit, last).unwrap(), last);
        }
        let new = draw(last + 2, Some(0.));
        let target = run.target(&new, last).unwrap();
        let (old, previous) = history.interval(&new, &target, last);
        assert!(previous.is_none());
        assert_eq!(old, &draw(last, Some(1.)).path_sampler);
        let (start, previous) = history.interval(&new, &target, last + 1);
        assert!(previous.is_none());
        assert_eq!(start, &new.path_sampler);
        let clear = draw(last + 2, None);
        assert!(history.interval(&clear, &target, last).1.is_none());
        history.record(&clear, &target, last + 2);
        assert!(history.start.is_none() && history.pending.is_none());
    }
}
