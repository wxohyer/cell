//! Fair admission for cooperating finite offscreen GPU batches, independent of UI presentation.
//! This is not preemption or a GPU-time guarantee. A submitted permit lasts until its receipt.
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};
type Wake = Arc<dyn Fn() + Send + Sync>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuWorkPriority {
    Interactive,
    Thumbnail,
    Background,
}
impl GpuWorkPriority {
    fn index(self) -> usize {
        match self {
            Self::Interactive => 0,
            Self::Thumbnail => 1,
            Self::Background => 2,
        }
    }
    /// Host dispatch quantum in pixels; integrator cost still depends on scene/bounce complexity.
    pub fn pixel_quantum(self) -> u32 {
        match self {
            Self::Interactive => 262_144,
            Self::Thumbnail => 65_536,
            Self::Background => 131_072,
        }
    }
}
const TURNS: [usize; 6] = [0, 0, 0, 0, 1, 2];
#[derive(Default)]
struct State {
    next_id: u64,
    queues: [VecDeque<u64>; 3],
    clients: BTreeMap<u64, Option<Wake>>,
    cursor: usize,
    active: Option<u64>,
}
impl State {
    fn next(&self) -> Option<(usize, usize, u64)> {
        if self.active.is_some() {
            return None;
        }
        (0..TURNS.len()).find_map(|offset| {
            let turn = (self.cursor + offset) % TURNS.len();
            let class = TURNS[turn];
            self.queues[class]
                .front()
                .copied()
                .map(|id| (turn, class, id))
        })
    }
    fn next_wake(&self) -> Option<Wake> {
        self.next()
            .and_then(|(_, _, id)| self.clients.get(&id).cloned().flatten())
    }
    fn withdraw(&mut self, id: u64) {
        for queue in &mut self.queues {
            queue.retain(|queued| *queued != id);
        }
    }
}
#[derive(Default)]
pub struct GpuWorkScheduler {
    state: Mutex<State>,
}
impl GpuWorkScheduler {
    /// One scheduler per DeviceResources, obtained with `domain.shared(GpuWorkScheduler::default)`.
    pub fn register(self: &Arc<Self>, priority: GpuWorkPriority) -> GpuWorkClient {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.next_id = state
            .next_id
            .checked_add(1)
            .expect("GPU work identity exhausted");
        let id = state.next_id;
        state.clients.insert(id, None);
        GpuWorkClient {
            scheduler: self.clone(),
            id,
            priority,
        }
    }
}
pub struct GpuWorkClient {
    scheduler: Arc<GpuWorkScheduler>,
    id: u64,
    priority: GpuWorkPriority,
}
impl GpuWorkClient {
    pub fn set_waker(&self, wake: Option<Wake>) {
        let old = {
            let mut state = self
                .scheduler
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state
                .clients
                .get_mut(&self.id)
                .and_then(|slot| std::mem::replace(slot, wake))
        };
        // Closure destruction may drop another client/permit and re-enter this scheduler.
        drop(old);
    }
    pub fn priority(&self) -> GpuWorkPriority {
        self.priority
    }
    /// Enqueue once and acquire only at the next fair turn. Never blocks or submits.
    pub fn try_acquire(&self) -> Option<GpuWorkPermit> {
        let (permit, wake) = {
            let mut state = self
                .scheduler
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if state.active == Some(self.id) {
                return None;
            }
            if !state.queues.iter().any(|queue| queue.contains(&self.id)) {
                state.queues[self.priority.index()].push_back(self.id);
            }
            if let Some((turn, class, id)) = state.next().filter(|(_, _, id)| *id == self.id) {
                state.queues[class].pop_front();
                state.cursor = (turn + 1) % TURNS.len();
                state.active = Some(id);
                (
                    Some(GpuWorkPermit {
                        scheduler: self.scheduler.clone(),
                        id,
                    }),
                    None,
                )
            } else {
                (None, state.next_wake())
            }
        };
        if let Some(wake) = wake {
            wake();
        }
        permit
    }
    /// Paused/cancelled clients withdraw a queued request; submitted work retains its permit.
    pub fn withdraw(&self) {
        let wake = {
            let mut state = self
                .scheduler
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.withdraw(self.id);
            state.next_wake()
        };
        if let Some(wake) = wake {
            wake();
        }
    }
}
impl Drop for GpuWorkClient {
    fn drop(&mut self) {
        let (removed, wake) = {
            let mut state = self
                .scheduler
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state.withdraw(self.id);
            let removed = state.clients.remove(&self.id);
            (removed, state.next_wake())
        };
        drop(removed);
        if let Some(wake) = wake {
            wake();
        }
    }
}
/// Move into the actual submission/map receipt callback. Dropping an abandoned encoder releases it.
pub struct GpuWorkPermit {
    scheduler: Arc<GpuWorkScheduler>,
    id: u64,
}
impl Drop for GpuWorkPermit {
    fn drop(&mut self) {
        let wake = {
            let mut state = self
                .scheduler
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if state.active == Some(self.id) {
                state.active = None;
            }
            state.next_wake()
        };
        if let Some(wake) = wake {
            wake();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[test]
    fn one_active_batch_and_dropped_client_cannot_block_followers() {
        let scheduler = Arc::new(GpuWorkScheduler::default());
        let a = scheduler.register(GpuWorkPriority::Interactive);
        let b = scheduler.register(GpuWorkPriority::Thumbnail);
        let c = scheduler.register(GpuWorkPriority::Background);
        let active = a.try_acquire().unwrap();
        assert!(b.try_acquire().is_none());
        assert!(c.try_acquire().is_none());
        drop(b);
        drop(active);
        assert!(c.try_acquire().is_some());
    }
    #[test]
    fn weighted_round_robin_keeps_every_waiting_class_moving() {
        let scheduler = Arc::new(GpuWorkScheduler::default());
        let clients = [
            GpuWorkPriority::Interactive,
            GpuWorkPriority::Thumbnail,
            GpuWorkPriority::Background,
        ]
        .map(|p| scheduler.register(p));
        let active = clients[0].try_acquire().unwrap();
        assert!(clients[1].try_acquire().is_none());
        assert!(clients[2].try_acquire().is_none());
        drop(active);
        let mut served = [0; 3];
        for _ in 0..24 {
            let mut selected = None;
            for (index, client) in clients.iter().enumerate() {
                if let Some(permit) = client.try_acquire() {
                    served[index] += 1;
                    selected = Some(permit);
                    break;
                }
            }
            // Re-enqueue the served class while another receipt is active.
            for client in &clients {
                assert!(client.try_acquire().is_none());
            }
            drop(selected.expect("one fair turn available"));
        }
        assert_eq!(served, [16, 4, 4]);
    }
    #[test]
    fn release_wakes_next_waiter_outside_the_lock_and_withdraw_clears_it() {
        let scheduler = Arc::new(GpuWorkScheduler::default());
        let a = scheduler.register(GpuWorkPriority::Interactive);
        let b = scheduler.register(GpuWorkPriority::Thumbnail);
        let count = Arc::new(AtomicUsize::new(0));
        let counter = count.clone();
        let inspect = scheduler.clone();
        b.set_waker(Some(Arc::new(move || {
            let _lock = inspect.state.lock().unwrap();
            counter.fetch_add(1, Ordering::Relaxed);
        })));
        let active = a.try_acquire().unwrap();
        assert!(b.try_acquire().is_none());
        drop(active);
        assert_eq!(count.load(Ordering::Relaxed), 1);
        b.withdraw();
        assert!(a.try_acquire().is_some());
    }
    #[test]
    fn replacing_and_removing_wakers_can_drop_another_client_without_lock_reentry() {
        let scheduler = Arc::new(GpuWorkScheduler::default());
        let owner = scheduler.register(GpuWorkPriority::Interactive);
        let other = scheduler.register(GpuWorkPriority::Background);
        owner.set_waker(Some(Arc::new(move || {
            let _ = &other;
        })));
        owner.set_waker(None);
        let other = scheduler.register(GpuWorkPriority::Background);
        owner.set_waker(Some(Arc::new(move || {
            let _ = &other;
        })));
        drop(owner);
        assert!(scheduler.state.lock().unwrap().clients.is_empty());
    }
}
