//! Foreground Max pacing. Wait for one real frame fence off the event loop,
//! never for the tail of the queue. The normal host poll remains the fallback.
use crate::app::HostUserEvent;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use winit::event_loop::EventLoopProxy;

struct Wait {
    index: wgpu::SubmissionIndex,
    armed: Weak<AtomicBool>,
}

#[derive(Default)]
pub(super) struct Completion {
    frames: VecDeque<(wgpu::SubmissionIndex, Arc<AtomicBool>)>,
    sender: Option<mpsc::SyncSender<Wait>>,
    armed: Option<Arc<AtomicBool>>,
}

impl Completion {
    pub fn record(&mut self, queue: &wgpu::Queue, index: wgpu::SubmissionIndex) {
        self.prune();
        let done = Arc::new(AtomicBool::new(false));
        self.frames.push_back((index, done.clone()));
        queue.on_submitted_work_done(move || done.store(true, Ordering::Release));
    }

    fn prune(&mut self) {
        while self
            .frames
            .front()
            .is_some_and(|(_, done)| done.load(Ordering::Acquire))
        {
            self.frames.pop_front();
        }
    }

    pub fn cancel(&mut self) {
        self.armed = None;
        self.prune();
    }

    pub fn arm(&mut self, device: &wgpu::Device, proxy: &EventLoopProxy<HostUserEvent>) -> bool {
        self.prune();
        let Some((index, _)) = self.frames.front() else {
            return false;
        };
        if self
            .armed
            .as_ref()
            .is_some_and(|armed| armed.load(Ordering::Acquire))
        {
            return true;
        }
        if self.sender.is_none() {
            let (tx, rx) = mpsc::sync_channel::<Wait>(1);
            let device = device.clone();
            let proxy = proxy.clone();
            let worker = std::thread::Builder::new()
                .name("cell-frame-fence".into())
                .spawn(move || {
                    for wait in rx {
                        if wait.armed.strong_count() == 0 {
                            continue;
                        }
                        let completed = device
                            .poll(wgpu::PollType::Wait {
                                submission_index: Some(wait.index),
                                timeout: Some(Duration::from_millis(12)),
                            })
                            .is_ok();
                        if let Some(armed) = wait.armed.upgrade() {
                            armed.store(false, Ordering::Release);
                            if completed {
                                let _ = proxy.send_event(HostUserEvent::GpuProgress);
                            }
                        }
                    }
                });
            if worker.is_err() {
                return false;
            }
            self.sender = Some(tx);
        }
        let armed = Arc::new(AtomicBool::new(true));
        if self
            .sender
            .as_ref()
            .unwrap()
            .try_send(Wait {
                index: index.clone(),
                armed: Arc::downgrade(&armed),
            })
            .is_err()
        {
            return false;
        }
        self.armed = Some(armed);
        true
    }
}
