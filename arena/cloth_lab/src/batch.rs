//! Parallel CPU reference workloads with deterministic, independent instances.
//! No simulation is split across threads. The only synchronization is a batch
//! barrier: positions can be read after the step, in original input order.

use std::{
    sync::mpsc::{self, Receiver, SyncSender},
    thread::{self, JoinHandle},
};

use crate::sim::Simulation;

const MAX_INSTANCES: usize = 64;
const MAX_WORKERS: usize = 8;

enum Command {
    Step {
        sims: Vec<Simulation>,
        dt: f32,
    },
    #[cfg(test)]
    PanicOnNextStep,
}

struct Worker {
    send: Option<SyncSender<Command>>,
    received: Receiver<Vec<Simulation>>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    fn start(index: usize) -> Result<Self, String> {
        // One command and one completed chunk may be outstanding. A worker
        // can always report its chunk while the owner waits on another worker.
        let (send, inbox) = mpsc::sync_channel(1);
        let (done, received) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name(format!("cloth-batch-{index}"))
            .spawn(move || {
                #[cfg(test)]
                let mut panic_on_step = false;
                for command in inbox {
                    match command {
                        Command::Step { mut sims, dt } => {
                            #[cfg(test)]
                            assert!(!panic_on_step, "simulated batch worker failure");
                            for sim in &mut sims {
                                sim.step(dt);
                            }
                            if done.send(sims).is_err() {
                                break;
                            }
                        }
                        #[cfg(test)]
                        Command::PanicOnNextStep => panic_on_step = true,
                    }
                }
            })
            .map_err(|e| format!("could not start cloth worker {index}: {e}"))?;
        Ok(Self {
            send: Some(send),
            received,
            thread: Some(thread),
        })
    }
}

/// Ordered collection of independently stepped simulations.
///
/// Groups and their storage are reused between ticks; only Vec handles move
/// through the channels. If a worker disconnects or panics, the batch is
/// unusable and no incomplete result is published. Create a fresh batch to
/// retry. Invalid caller time is rejected without changing the last batch.
pub struct Batch {
    groups: Vec<Option<Vec<Simulation>>>,
    pool: Vec<Worker>,
    effective_workers: usize,
    failure: Option<String>,
}

impl Batch {
    /// Use one ordinary serial path or a bounded, persistent thread pool.
    /// Requests above the number of simulations are reduced to that number.
    pub fn new(sims: Vec<Simulation>, workers: usize) -> Result<Self, String> {
        if !(1..=MAX_INSTANCES).contains(&sims.len()) {
            return Err(format!("batch needs 1..={MAX_INSTANCES} simulations"));
        }
        if !(1..=MAX_WORKERS).contains(&workers) {
            return Err(format!("batch needs 1..={MAX_WORKERS} requested workers"));
        }
        let effective_workers = workers.min(sims.len());
        if effective_workers == 1 {
            return Ok(Self {
                groups: vec![Some(sims)],
                pool: Vec::new(),
                effective_workers,
                failure: None,
            });
        }
        let (quotient, remainder) = (
            sims.len() / effective_workers,
            sims.len() % effective_workers,
        );
        let mut sims = sims.into_iter();
        let groups = (0..effective_workers)
            .map(|i| {
                let len = quotient + usize::from(i < remainder);
                Some(sims.by_ref().take(len).collect())
            })
            .collect();

        let mut result = Self {
            groups,
            pool: Vec::with_capacity(effective_workers),
            effective_workers,
            failure: None,
        };
        for index in 0..effective_workers {
            // Drop shuts down any threads successfully started before a
            // subsequent OS thread-spawn error.
            result.pool.push(Worker::start(index)?);
        }
        Ok(result)
    }

    /// Number of workers used by a healthy batch, including the serial path.
    pub fn workers(&self) -> usize {
        self.effective_workers
    }

    /// Iterate the last fully published batch, or no states after worker failure.
    pub fn sims(&self) -> impl Iterator<Item = &Simulation> {
        self.groups.iter().filter_map(Option::as_deref).flatten()
    }

    /// Step every instance with the same dt, then wait for the entire batch.
    pub fn step(&mut self, dt: f32) -> Result<(), String> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        // Use the same interval as Simulation::step, but report invalid times
        // here so a caller doesn't interpret a silent no-op as a measurement.
        if !(1e-6..=0.1).contains(&dt) {
            return Err("batch timestep must be finite and in 1e-6..=0.1 seconds".into());
        }
        if self.effective_workers == 1 {
            let group = self.groups[0]
                .as_mut()
                .expect("serial group is always present");
            for sim in group {
                sim.step(dt);
            }
            return Ok(());
        }

        if let Err(error) = self.dispatch_and_collect(dt) {
            self.groups.iter_mut().for_each(|group| *group = None);
            self.shutdown();
            self.failure = Some(error.clone());
            return Err(error);
        }
        Ok(())
    }

    fn dispatch_and_collect(&mut self, dt: f32) -> Result<(), String> {
        for (index, (worker, group)) in self.pool.iter().zip(&mut self.groups).enumerate() {
            let sims = group.take().expect("all chunks present before dispatch");
            worker
                .send
                .as_ref()
                .ok_or_else(|| format!("cloth worker {index} is closed"))?
                .send(Command::Step { sims, dt })
                .map_err(|_| {
                    format!("cloth worker {index} disconnected before accepting a step")
                })?;
        }
        for (index, (worker, group)) in self.pool.iter().zip(&mut self.groups).enumerate() {
            // These updates are not observable through &self while the batch
            // is exclusively borrowed. On receive failure the caller clears
            // every slot, including already returned chunks.
            *group = Some(worker.received.recv().map_err(|_| {
                format!("cloth worker {index} failed to complete a step (panic or disconnect)")
            })?);
        }
        Ok(())
    }

    fn shutdown(&mut self) {
        // Close every inbox first. No worker blocks reporting more than one
        // chunk, and no join waits on a different still-open request channel.
        for worker in &mut self.pool {
            worker.send.take();
        }
        for worker in &mut self.pool {
            if let Some(thread) = worker.thread.take() {
                let _ = thread.join();
            }
        }
        // Dropping the response channels also releases any completed
        // chunks not collected before a batch failure.
        self.pool.clear();
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        clock::STEP_SECONDS,
        sim::{Fabric, Preset},
    };

    fn scenes() -> Vec<Simulation> {
        vec![
            Simulation::new(Preset::Sewn),
            Simulation::with_fabric(Preset::Coupled, Fabric::Cotton),
            Simulation::new(Preset::Fold),
        ]
    }

    fn assert_exact(a: &Simulation, b: &Simulation) {
        assert_eq!(a.preset(), b.preset());
        assert_eq!(a.fabric(), b.fabric());
        assert_eq!(a.triangles, b.triangles);
        assert_eq!(a.positions.len(), b.positions.len());
        for (i, (x, y)) in a.positions.iter().zip(&b.positions).enumerate() {
            assert!(x.is_finite() && y.is_finite());
            assert_eq!(
                x.to_array().map(f32::to_bits),
                y.to_array().map(f32::to_bits)
            );
            assert_eq!(a.is_pinned(i), b.is_pinned(i));
        }
        assert_eq!(a.self_contact_metrics(), b.self_contact_metrics());
        assert_eq!(a.rollbacks(), b.rollbacks());
        assert_eq!(
            a.volume_ratio().map(f32::to_bits),
            b.volume_ratio().map(f32::to_bits)
        );
        assert_eq!(a.capsule_pose(), b.capsule_pose());
        assert_eq!(a.sewn_seam_metrics(), b.sewn_seam_metrics());
    }

    #[test]
    fn serial_and_parallel_are_exact_after_actual_contact_in_input_order() {
        let mut serial = Batch::new(scenes(), 1).unwrap();
        let mut parallel = Batch::new(scenes(), 2).unwrap();
        assert!(serial.pool.is_empty());
        assert_eq!(parallel.workers(), 2);
        assert_eq!(parallel.groups[0].as_ref().unwrap().len(), 2);
        assert_eq!(parallel.groups[1].as_ref().unwrap().len(), 1);
        let initial = scenes();
        for _ in 0..48 {
            serial.step(STEP_SECONDS).unwrap();
            parallel.step(STEP_SECONDS).unwrap();
            for ((a, b), seed) in serial.sims().zip(parallel.sims()).zip(&initial) {
                assert_exact(a, b);
                assert_eq!(a.rollbacks(), 0);
                for (i, pos) in a.positions.iter().enumerate() {
                    if a.is_pinned(i) {
                        assert_eq!(*pos, seed.positions[i]);
                    }
                }
            }
        }
        assert!(serial.sims().nth(1).unwrap().self_contact_metrics().1 > 0);
    }

    #[test]
    fn worker_count_reduces_and_recreation_replays() {
        assert!(Batch::new(Vec::new(), 1).is_err());
        assert!(Batch::new(vec![Simulation::new(Preset::Sewn)], 0).is_err());
        assert!(Batch::new(vec![Simulation::new(Preset::Sewn)], 9).is_err());
        let one = Batch::new(vec![Simulation::new(Preset::Sewn)], 8).unwrap();
        assert_eq!(one.workers(), 1);
        assert!(one.pool.is_empty());

        let mut reference = None;
        for _ in 0..3 {
            let mut batch = Batch::new(scenes(), 8).unwrap();
            assert_eq!(batch.workers(), 3);
            assert!(batch.step(f32::NAN).is_err());
            assert_eq!(batch.sims().count(), 3);
            batch.step(STEP_SECONDS).unwrap();
            let snapshot: Vec<_> = batch.sims().map(|sim| sim.positions.clone()).collect();
            if let Some(prior) = &reference {
                assert_eq!(prior, &snapshot);
            }
            reference = Some(snapshot);
        }
    }

    #[test]
    fn worker_failure_never_publishes_partial_batch_or_leaves_unjoined_threads() {
        let mut batch = Batch::new(scenes(), 2).unwrap();
        batch.step(STEP_SECONDS).unwrap();
        assert_eq!(batch.sims().count(), 3);
        batch.pool[1]
            .send
            .as_ref()
            .unwrap()
            .send(Command::PanicOnNextStep)
            .unwrap();
        let err = batch.step(STEP_SECONDS).unwrap_err();
        assert!(err.contains("worker 1"));
        assert_eq!(batch.sims().count(), 0);
        assert_eq!(batch.step(STEP_SECONDS), Err(err));
        assert!(batch.pool.is_empty());
    }
}
