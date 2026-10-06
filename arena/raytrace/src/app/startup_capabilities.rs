//! Optional native SDK discovery may block in dlopen; it never delays first UI.
use super::*;

pub(super) struct DenoiseProbe {
    receiver: Receiver<bool>,
    pub(super) cancel: Arc<AtomicBool>,
}
impl RaytraceApp {
    pub(super) fn start_denoise_probe(&mut self) {
        self.spawn_denoise_probe(crate::denoise::available);
    }
    fn spawn_denoise_probe(&mut self, probe: impl FnOnce() -> bool + Send + 'static) {
        if self.denoise_probe_started {
            return;
        }
        self.denoise_probe_started = true;
        let (send, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let wake = self.wake.clone();
        match std::thread::Builder::new()
            .name("raytrace-oidn-probe".into())
            .spawn(move || {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                let available = probe();
                if !stop.load(Ordering::Acquire) {
                    let _ = send.send(available);
                    if let Some(wake) = wake {
                        wake();
                    }
                }
            }) {
            Ok(_) => self.denoise_probe = Some(DenoiseProbe { receiver, cancel }),
            Err(_) => {} // Raw rendering remains available; an explicit request reports SDK errors.
        }
    }
    pub(super) fn pump_denoise_probe(&mut self) {
        let Some(work) = &self.denoise_probe else {
            return;
        };
        let available = match work.receiver.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => false,
        };
        let work = self
            .denoise_probe
            .take()
            .expect("current optional capability probe");
        if available && !work.cancel.load(Ordering::Acquire) && !self.denoise_touched {
            self.denoise_enabled = true;
            self.check_control("denoise", true, true);
            self.check_control("denoise-prefilter", self.denoise_prefilter, true);
            self.pending_ui = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    fn app() -> RaytraceApp {
        RaytraceApp::with_catalog(
            AssetCatalog {
                root: PathBuf::new(),
                models: vec![],
                environments: vec![],
                unavailable_models: vec![],
                counts: Default::default(),
                diagnostics: vec![],
            },
            false,
        )
    }
    #[test]
    fn host_attachment_and_empty_pump_do_not_probe_sdk_before_appkit_startup() {
        let mut app = app();
        app.set_host_waker(Arc::new(|| {}));
        assert!(!app.denoise_probe_started);
        app.pump();
        assert!(!app.denoise_probe_started);
    }
    #[test]
    fn blocked_optional_probe_keeps_raw_ui_and_late_result_preserves_user_choice() {
        let mut app = app();
        let (entered, started) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (done, woke) = mpsc::channel();
        app.wake = Some(Arc::new(move || {
            let _ = done.send(());
        }));
        app.spawn_denoise_probe(move || {
            entered.send(()).unwrap();
            gate.recv_timeout(Duration::from_secs(2)).unwrap();
            true
        });
        started.recv_timeout(Duration::from_secs(1)).unwrap();
        app.spawn_denoise_probe(|| panic!("duplicate probe"));
        app.pump_denoise_probe();
        assert!(!app.denoise_enabled);
        let settings = app.settings;
        app.navigate(ViewportIntent::Zoom(Vec2::new(0., 1.)));
        assert!(app.denoise_touched);
        release.send(()).unwrap();
        woke.recv_timeout(Duration::from_secs(1)).unwrap();
        app.pump_denoise_probe();
        assert!(!app.denoise_enabled);
        assert_eq!(app.settings, settings);
        assert_eq!(app.target_spp, 64);
    }
    #[test]
    fn available_default_enables_only_derived_processing_and_drop_cancels_probe() {
        let mut app = app();
        let settings = app.settings;
        let (send, receiver) = mpsc::channel();
        send.send(true).unwrap();
        app.denoise_probe = Some(DenoiseProbe {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        app.pump_denoise_probe();
        assert!(app.denoise_enabled);
        assert_eq!(app.settings, settings);
        assert_eq!(app.target_spp, 64);
        let (_send, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        app.denoise_probe = Some(DenoiseProbe {
            receiver,
            cancel: cancel.clone(),
        });
        drop(app);
        assert!(cancel.load(Ordering::Acquire));
    }
}
