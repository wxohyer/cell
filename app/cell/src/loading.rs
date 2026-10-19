//! A bounded single CPU worker and generation-fenced candidate handoff.
//! Cancellation leaves the active worker's owned memory alive until it returns.
use cell_storage::{CancellationToken, OperationContext};
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, mpsc},
    thread,
};
pub struct LoadJob {
    pub generation: u64,
    pub path: PathBuf,
    pub profile: String,
    pub context: OperationContext,
}
struct State {
    generation: u64,
    disposed: bool,
    pending: Option<LoadJob>,
    active: Option<(u64, CancellationToken)>,
}
pub struct Completed<T> {
    pub generation: u64,
    pub result: Result<T, String>,
}
pub struct LoadingController<T> {
    state: Arc<(Mutex<State>, Condvar)>,
    receiver: mpsc::Receiver<Completed<T>>,
}
impl<T: Send + 'static> LoadingController<T> {
    pub fn new(
        prepare: impl Fn(LoadJob) -> Result<T, String> + Send + 'static,
        wake: Arc<Mutex<Option<eui_winit::HostWaker>>>,
    ) -> Self {
        let state = Arc::new((
            Mutex::new(State {
                generation: 0,
                disposed: false,
                pending: None,
                active: None,
            }),
            Condvar::new(),
        ));
        let (sender, receiver) = mpsc::channel();
        let worker = state.clone();
        thread::spawn(move || {
            loop {
                let job = {
                    let (lock, condition) = &*worker;
                    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while state.pending.is_none() && !state.disposed {
                        state = condition.wait(state).unwrap_or_else(|e| e.into_inner());
                    }
                    if state.disposed {
                        break;
                    }
                    let job = state
                        .pending
                        .take()
                        .expect("a signaled worker owns exactly one pending job");
                    state.active = Some((job.generation, job.context.cancellation.clone()));
                    job
                };
                let generation = job.generation;
                let cancellation = job.context.cancellation.clone();
                let result = prepare(job);
                let mut state = worker.0.lock().unwrap_or_else(|e| e.into_inner());
                if state
                    .active
                    .as_ref()
                    .is_some_and(|active| active.0 == generation)
                {
                    state.active = None;
                }
                if !state.disposed && state.generation == generation && !cancellation.is_cancelled()
                {
                    // Sending and replacing the current generation share this lock:
                    // schedule drains an already sent old candidate before new work starts.
                    let _ = sender.send(Completed { generation, result });
                    if let Some(wake) = wake.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                        wake();
                    }
                }
                // Obsolete decoded candidates drop here before the next job can start.
            }
        });
        Self { state, receiver }
    }
    pub fn generation(&self) -> u64 {
        self.state
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .generation
    }
    pub fn schedule(&mut self, path: PathBuf, profile: String) -> Result<u64, String> {
        let mut state = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        if state.disposed {
            return Err("运行器加载服务已销毁".into());
        }
        state.generation = state.generation.checked_add(1).ok_or("加载代次已耗尽")?;
        if let Some((_, token)) = &state.active {
            token.cancel();
        }
        if let Some(job) = state.pending.take() {
            job.context.cancellation.cancel();
        }
        let drain_metrics = log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
            .then(std::time::Instant::now);
        while self.receiver.try_recv().is_ok() {}
        let drain_elapsed = if log::log_enabled!(target: "cell_load_metrics", log::Level::Debug) {
            drain_metrics.map(|started| started.elapsed().as_micros())
        } else {
            None
        };
        let generation = state.generation;
        state.pending = Some(LoadJob {
            generation,
            path,
            profile,
            context: OperationContext::default(),
        });
        self.state.1.notify_one();
        drop(state);
        if let Some(elapsed_us) = drain_elapsed
            && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
        {
            log::debug!(target: "cell_load_metrics", "event=queued_candidate_drain operation=schedule generation={} elapsed_us={} scope=drain_including_actual_drop", generation, elapsed_us);
        }
        Ok(generation)
    }
    pub fn cancel(&mut self) {
        let mut state = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        state.generation = state.generation.saturating_add(1);
        if let Some((_, token)) = &state.active {
            token.cancel();
        }
        if let Some(job) = state.pending.take() {
            job.context.cancellation.cancel();
        }
        let drain_metrics = log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
            .then(std::time::Instant::now);
        while self.receiver.try_recv().is_ok() {}
        let drain_elapsed = if log::log_enabled!(target: "cell_load_metrics", log::Level::Debug) {
            drain_metrics.map(|started| started.elapsed().as_micros())
        } else {
            None
        };
        drop(state);
        if let Some(elapsed_us) = drain_elapsed
            && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
        {
            log::debug!(target: "cell_load_metrics", "event=queued_candidate_drain operation=cancel elapsed_us={} scope=drain_including_actual_drop", elapsed_us);
        }
    }
    pub fn take_current(&mut self) -> Option<Completed<T>> {
        let state = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        while let Ok(result) = self.receiver.try_recv() {
            if result.generation == state.generation && !state.disposed {
                return Some(result);
            }
        }
        None
    }
}
impl<T> Drop for LoadingController<T> {
    fn drop(&mut self) {
        let mut state = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        state.disposed = true;
        if let Some((_, token)) = &state.active {
            token.cancel();
        }
        if let Some(job) = state.pending.take() {
            job.context.cancellation.cancel();
        }
        self.state.1.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};
    struct Ticket(Arc<AtomicUsize>);
    impl Drop for Ticket {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    fn receive<T: Send + 'static>(controller: &mut LoadingController<T>) -> Completed<T> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(result) = controller.take_current() {
                return result;
            }
            assert!(Instant::now() < deadline, "worker did not finish");
            thread::sleep(Duration::from_millis(1));
        }
    }
    #[test]
    fn replacement_cancels_old_work_without_releasing_its_live_memory_or_installing_it() {
        let live = Arc::new(AtomicUsize::new(0));
        let task_live = live.clone();
        let (entered_tx, entered) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut controller = LoadingController::new(
            move |job| {
                assert_eq!(task_live.fetch_add(1, Ordering::SeqCst), 0);
                let ticket = Ticket(task_live.clone());
                entered_tx.send(job.generation).unwrap();
                gate.recv().unwrap();
                Ok((job.generation, ticket))
            },
            Arc::new(Mutex::new(None)),
        );
        let a = controller
            .schedule("a.cellapp".into(), "native".into())
            .unwrap();
        assert_eq!(entered.recv_timeout(Duration::from_secs(2)).unwrap(), a);
        let b = controller
            .schedule("b.cellapp".into(), "native".into())
            .unwrap();
        assert_eq!(
            live.load(Ordering::SeqCst),
            1,
            "cancel cannot return a worker's owned allocation early"
        );
        release.send(()).unwrap();
        assert_eq!(entered.recv_timeout(Duration::from_secs(2)).unwrap(), b);
        release.send(()).unwrap();
        let completed = receive(&mut controller);
        assert_eq!(completed.generation, b);
        let (generation, ticket) = completed.result.unwrap();
        assert_eq!(generation, b);
        drop(ticket);
        assert_eq!(live.load(Ordering::SeqCst), 0);
    }
    #[test]
    fn cancelled_and_failed_candidates_cannot_revive_a_previous_generation() {
        let (entered_tx, entered) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut controller = LoadingController::<()>::new(
            move |job| {
                entered_tx.send(job.generation).unwrap();
                gate.recv().unwrap();
                Err("bad release candidate".into())
            },
            Arc::new(Mutex::new(None)),
        );
        controller
            .schedule("a.cellapp".into(), "native".into())
            .unwrap();
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        controller.cancel();
        release.send(()).unwrap();
        let b = controller
            .schedule("b.cellapp".into(), "native".into())
            .unwrap();
        assert_eq!(entered.recv_timeout(Duration::from_secs(2)).unwrap(), b);
        release.send(()).unwrap();
        let failed = receive(&mut controller);
        assert_eq!(failed.generation, b);
        assert_eq!(failed.result.unwrap_err(), "bad release candidate");
        controller.cancel();
        assert!(controller.take_current().is_none());
    }
}
