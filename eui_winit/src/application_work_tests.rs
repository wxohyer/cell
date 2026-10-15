//! Deterministic proxy-drain regression; no window, GPU, sleeps or guessed duration.
use super::*;
use std::sync::mpsc;

fn notified_window(event: HostUserEvent) -> Option<winit::window::WindowId> {
    match event {
        HostUserEvent::ApplicationWork(window) => Some(window),
        #[cfg(target_os = "macos")]
        _ => None,
    }
}

struct SelfWakingApp {
    sender: mpsc::Sender<HostUserEvent>,
    owner: winit::window::WindowId,
    calls: usize,
}
impl EuiApplication for SelfWakingApp {
    fn init() -> Self {
        panic!("test constructs its exact proxy")
    }
    fn runtime(&self) -> &UiRuntime {
        panic!("background work must not draw")
    }
    fn runtime_mut(&mut self) -> &mut UiRuntime {
        panic!("background work must not draw")
    }
    fn process_frame(&mut self, _: UiFrame, _: Vec2) -> FrameOutput {
        panic!("no input/layout pass")
    }
    fn service_host_work(&mut self) -> bool {
        self.calls += 1;
        self.sender
            .send(HostUserEvent::ApplicationWork(self.owner))
            .unwrap();
        false
    }
}
#[test]
fn application_work_self_continuation_returns_to_platform_between_batches() {
    use winit::event_loop::ControlFlow;
    for web_prefetch in [false, true] {
        let owner = winit::window::WindowId::from(401);
        let (sender, receiver) = mpsc::channel();
        let mut app = SelfWakingApp {
            sender: sender.clone(),
            owner,
            calls: 0,
        };
        let mut pending = PendingApplicationWork::default();
        sender.send(HostUserEvent::ApplicationWork(owner)).unwrap();
        for turn in 0..4 {
            // NewEvents resets only the per-turn take guard, never queued work.
            pending.begin_turn();
            let mut drained = 0;
            for event in receiver.try_iter().take(64) {
                if let Some(notified) = notified_window(event) {
                    drained += 1;
                    assert!(!pending.notify(owner, notified));
                }
            }
            assert!(
                drained <= 1,
                "self continuation monopolized one OS proxy drain"
            );
            assert_eq!(app.calls, turn, "UserEvent delivery may only mark work");
            // Exactly the production AboutToWait ordering: snapshot all first.
            let ready = pending.take();
            assert_eq!(ready, vec![owner]);
            for notified in ready {
                assert!(!application_work_requires_frame(&mut app, owner, notified));
            }
            assert_eq!(app.calls, turn + 1);
            if web_prefetch {
                // Locked winit Web calls its ordinary AboutToWait flow setter,
                // then prefetches self-sent UserEvents, then apply_control_flow.
                let mut flow = ControlFlow::Wait;
                assert_eq!(flow, ControlFlow::Wait);
                for event in receiver.try_iter().take(64) {
                    if let Some(notified) = notified_window(event) {
                        assert!(pending.notify(owner, notified));
                        flow = deferred_application_work_flow();
                    }
                }
                assert!(
                    matches!(flow, ControlFlow::WaitUntil(_)),
                    "late work must override idle Wait for a new platform turn"
                );
            }
            assert!(
                pending.take().is_empty(),
                "a reentrant AboutToWait cannot service twice in one turn"
            );
            assert_eq!(app.calls, turn + 1);
        }
    }
}

#[test]
fn application_work_snapshots_all_windows_before_callbacks_and_forgets_closed_owners() {
    let a = winit::window::WindowId::from(501);
    let b = winit::window::WindowId::from(502);
    let foreign = winit::window::WindowId::from(503);
    let (sender, receiver) = mpsc::channel();
    let mut apps = [
        SelfWakingApp {
            sender: sender.clone(),
            owner: a,
            calls: 0,
        },
        SelfWakingApp {
            sender: sender.clone(),
            owner: b,
            calls: 0,
        },
    ];
    let mut pending = PendingApplicationWork::default();
    assert!(!pending.notify(a, foreign));
    for _ in 0..20 {
        pending.notify(a, a);
        pending.notify(b, b);
    }
    let ready = pending.take();
    assert_eq!(ready.len(), 2);
    for notified in ready {
        let app = apps.iter_mut().find(|app| app.owner == notified).unwrap();
        assert!(!application_work_requires_frame(app, notified, notified));
        // Even callbacks delivered while the snapshot is being serviced may
        // only populate the next turn, never extend this ready vector.
        for event in receiver.try_iter() {
            if let Some(owner) = notified_window(event) {
                assert!(pending.notify(owner, owner));
            }
        }
    }
    assert_eq!([apps[0].calls, apps[1].calls], [1, 1]);
    assert!(pending.take().is_empty());
    pending.forget(b);
    pending.begin_turn();
    assert_eq!(pending.take(), vec![a]);
    pending.forget(a);
    pending.begin_turn();
    assert!(pending.take().is_empty());
}
