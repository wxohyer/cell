//! Matched Sewn workloads for the visual stress comparison. Timing excludes
//! the renderer and parity checks. Both paths publish the same fixed tick.
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use crate::{
    batch::Batch,
    clock::STEP_SECONDS,
    sim::{Fabric, Preset, Simulation},
};

const SAMPLE_LIMIT: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StressConfig {
    pub instances: usize,
    pub workers: usize,
}

impl Default for StressConfig {
    fn default() -> Self {
        Self {
            instances: 4,
            workers: 4,
        }
    }
}

impl StressConfig {
    pub fn validate(self) -> Result<Self, String> {
        if !matches!(self.instances, 1 | 4 | 16) {
            return Err("stress instances per side must be 1, 4 or 16".into());
        }
        if !matches!(self.workers, 1 | 2 | 4 | 8) {
            return Err("stress workers must be 1, 2, 4 or 8".into());
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StressTiming {
    pub samples: usize,
    pub serial_p95_ms: f64,
    pub pool_p95_ms: f64,
}

pub struct StressComparison {
    config: StressConfig,
    serial: Batch,
    pool: Batch,
    ticks: u64,
    serial_times: VecDeque<Duration>,
    pool_times: VecDeque<Duration>,
    failure: Option<String>,
}

impl StressComparison {
    pub fn new(config: StressConfig) -> Result<Self, String> {
        let config = config.validate()?;
        let scenes = || {
            (0..config.instances)
                .map(|i| {
                    Simulation::with_fabric(
                        Preset::Sewn,
                        if i % 2 == 0 {
                            Fabric::Satin
                        } else {
                            Fabric::Cotton
                        },
                    )
                })
                .collect()
        };
        Ok(Self {
            config,
            serial: Batch::new(scenes(), 1)?,
            pool: Batch::new(scenes(), config.workers)?,
            ticks: 0,
            serial_times: VecDeque::with_capacity(SAMPLE_LIMIT),
            pool_times: VecDeque::with_capacity(SAMPLE_LIMIT),
            failure: None,
        })
    }

    pub fn config(&self) -> StressConfig {
        self.config
    }

    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    pub fn workers(&self) -> usize {
        self.pool.workers()
    }

    /// No partially compared geometry escapes after a failure.
    pub fn sims(&self, side: usize) -> impl Iterator<Item = &Simulation> {
        let batch = if side == 0 { &self.serial } else { &self.pool };
        batch.sims().filter(|_| self.failure.is_none())
    }

    pub fn step(&mut self) -> Result<(), String> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        if let Err(error) = self.step_inner() {
            self.failure = Some(error.clone());
            return Err(error);
        }
        Ok(())
    }

    fn step_inner(&mut self) -> Result<(), String> {
        fn timed(batch: &mut Batch) -> Result<Duration, String> {
            let start = Instant::now();
            batch.step(STEP_SECONDS)?;
            Ok(start.elapsed())
        }
        // Alternate who runs first to reduce systematic cache/scheduling
        // advantage. The paths never contend with each other on purpose.
        let (serial, pool) = if self.ticks.is_multiple_of(2) {
            let serial = timed(&mut self.serial)?;
            (serial, timed(&mut self.pool)?)
        } else {
            let pool = timed(&mut self.pool)?;
            (timed(&mut self.serial)?, pool)
        };
        let mut checked = 0;
        for (i, (left, right)) in self.serial.sims().zip(self.pool.sims()).enumerate() {
            let (a, b) = (left.self_contact_metrics(), right.self_contact_metrics());
            if !same_positions(&left.positions, &right.positions)
                || a != b
                || a.2 != 0
                || left.rollbacks() != 0
                || right.rollbacks() != 0
                || left.fabric() != right.fabric()
                || left.capsule_pose() != right.capsule_pose()
            {
                return Err(format!(
                    "stress parity or validity failed on tick {}, instance {}",
                    self.ticks + 1,
                    i + 1
                ));
            }
            checked += 1;
        }
        if checked != self.config.instances {
            return Err("stress batch did not publish every instance".into());
        }
        self.ticks += 1;
        for (samples, value) in [
            (&mut self.serial_times, serial),
            (&mut self.pool_times, pool),
        ] {
            if samples.len() == SAMPLE_LIMIT {
                samples.pop_front();
            }
            samples.push_back(value);
        }
        Ok(())
    }

    pub fn timing(&self) -> StressTiming {
        fn p95(values: &VecDeque<Duration>) -> f64 {
            if values.is_empty() {
                return 0.0;
            }
            let mut sorted: Vec<_> = values.iter().copied().collect();
            sorted.sort_unstable();
            sorted[(sorted.len() * 95).div_ceil(100) - 1].as_secs_f64() * 1e3
        }
        StressTiming {
            samples: self.serial_times.len(),
            serial_p95_ms: p95(&self.serial_times),
            pool_p95_ms: p95(&self.pool_times),
        }
    }

    pub fn print_summary(&self) {
        let t = self.timing();
        let contacts: u64 = self.sims(0).map(|s| s.self_contact_metrics().1).sum();
        println!(
            "stress=sewn instances_per_side={} workers_requested={} workers_used={} ticks={} samples={} serial_p95_cpu_tick_ms={:.4} pool_p95_cpu_tick_ms={:.4} contact_projections={contacts} parity=exact",
            self.config.instances,
            self.config.workers,
            self.workers(),
            self.ticks(),
            t.samples,
            t.serial_p95_ms,
            t.pool_p95_ms,
        );
    }
}

fn same_positions(left: &[glam::Vec3], right: &[glam::Vec3]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(a, b)| {
            a.is_finite() && a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matched_visual_stress_runs_to_capsule_contact_without_divergence() {
        let config = StressConfig {
            instances: 4,
            workers: 2,
        };
        let mut stress = StressComparison::new(config).unwrap();
        for _ in 0..65 {
            stress.step().unwrap();
        }
        assert_eq!(stress.ticks(), 65);
        assert_eq!(stress.workers(), 2);
        assert_eq!(stress.timing().samples, 65);
        assert!(stress.sims(0).any(|s| s.self_contact_metrics().1 > 0));
        assert!(stress.sims(1).any(|s| s.fabric() == Fabric::Cotton));
        assert_ne!(
            stress.sims(0).next().unwrap().positions,
            StressComparison::new(config)
                .unwrap()
                .sims(0)
                .next()
                .unwrap()
                .positions
        );
    }

    #[test]
    fn invalid_configuration_and_worker_caps() {
        assert!(
            StressComparison::new(StressConfig {
                instances: 3,
                workers: 2
            })
            .is_err()
        );
        assert!(
            StressComparison::new(StressConfig {
                instances: 1,
                workers: 3
            })
            .is_err()
        );
        assert_eq!(
            StressComparison::new(StressConfig {
                instances: 1,
                workers: 8
            })
            .unwrap()
            .workers(),
            1
        );
    }
}
