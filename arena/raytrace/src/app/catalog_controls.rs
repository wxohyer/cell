//! Read-only discovery cannot block the UI thread or publish cancelled candidates.
use super::*;

pub(super) struct CatalogWork {
    receiver: Receiver<Result<AssetCatalog, String>>,
    pub(super) cancel: Arc<AtomicBool>,
    source_generation: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn empty(root: &str) -> AssetCatalog {
        AssetCatalog {
            root: root.into(),
            models: vec![],
            environments: vec![],
            unavailable_models: vec![],
            counts: Default::default(),
            diagnostics: vec![],
        }
    }
    fn app() -> RaytraceApp {
        RaytraceApp::with_catalog(empty("old-directory"), false)
    }
    fn publish(app: &mut RaytraceApp, result: Result<AssetCatalog, String>) {
        let (send, receiver) = mpsc::channel();
        send.send(result).unwrap();
        app.catalog_work = Some(CatalogWork {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
            source_generation: app.generation,
        });
    }
    #[test]
    fn blocked_scanner_does_not_block_pump_cancel_or_duplicate_start_and_late_success_is_discarded()
    {
        let mut app = app();
        let (entered, started) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (finished, woke) = mpsc::channel();
        app.wake = Some(Arc::new(move || {
            let _ = finished.send(());
        }));
        app.spawn_catalog(move |_| {
            entered.send(()).unwrap();
            gate.recv_timeout(Duration::from_secs(2)).unwrap();
            Ok(empty("late-directory"))
        });
        started.recv_timeout(Duration::from_secs(1)).unwrap();
        let cancel = app.catalog_work.as_ref().unwrap().cancel.clone();
        app.spawn_catalog(|_| panic!("a second worker must never start"));
        app.pump_catalog();
        assert!(app.catalog_work.is_some());
        app.cancel_catalog();
        assert!(cancel.load(Ordering::Acquire));
        release.send(()).unwrap();
        woke.recv_timeout(Duration::from_secs(1)).unwrap();
        app.pump_catalog();
        assert!(app.catalog_work.is_none());
        assert_eq!(app.catalog.root, PathBuf::from("old-directory"));
        assert!(
            matches!(app.ui.view_model().get("lab.catalog"), Some(UiValue::Text(v)) if v.contains("已取消"))
        );
    }
    #[test]
    fn failures_and_disconnect_keep_directory_selection_and_preview() {
        let mut app = app();
        app.selected_model = "cornell".into();
        let camera = app.camera;
        let settings = app.settings;
        publish(&mut app, Err("fixture filesystem error".into()));
        app.pump_catalog();
        assert!(
            matches!(app.ui.view_model().get("lab.catalog"), Some(UiValue::Text(v)) if v.contains("fixture filesystem error"))
        );
        let (send, receiver) = mpsc::channel();
        drop(send);
        app.catalog_work = Some(CatalogWork {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
            source_generation: app.generation,
        });
        app.pump_catalog();
        assert!(
            matches!(app.ui.view_model().get("lab.catalog"), Some(UiValue::Text(v)) if v.contains("worker 已退出"))
        );
        assert_eq!(app.catalog.root, PathBuf::from("old-directory"));
        assert_eq!(app.selected_model, "cornell");
        assert_eq!(app.camera, camera);
        assert_eq!(app.settings, settings);
        assert!(!app.fatal);
        assert!(app.next_source.is_none());
    }
    fn candidate() -> AssetCatalog {
        let mut c = empty("new-directory");
        c.models.push(catalog::AssetEntry {
            key: "models/nasa-m2020/Perseverance.glb".into(),
            label: "Rover".into(),
            path: "fixture.glb".into(),
            byte_len: 32,
        });
        c
    }
    #[test]
    fn success_applies_defaults_only_while_source_selection_is_untouched() {
        let mut app = app();
        publish(&mut app, Ok(candidate()));
        app.pump_catalog();
        assert!(app.selected_model.ends_with("/Perseverance.glb"));
        assert!(app.loading.is_some());
        assert_eq!(app.generation, 1);
        assert_eq!(app.catalog.root, PathBuf::from("new-directory"));
        let mut app = self::app();
        publish(&mut app, Ok(candidate()));
        app.selected_model = "cornell".into();
        app.generation += 1;
        let generation = app.generation;
        app.pump_catalog();
        assert_eq!(app.selected_model, "cornell");
        assert_eq!(app.generation, generation);
        assert!(app.next_source.is_none());
        assert_eq!(app.catalog.models.len(), 1);
    }
    #[test]
    fn drop_cancels_without_joining_a_blocked_filesystem_worker() {
        let mut app = app();
        let (entered, started) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        app.spawn_catalog(move |cancel| {
            entered.send(()).unwrap();
            gate.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(cancel.load(Ordering::Acquire));
            Ok(empty("discarded"))
        });
        started.recv_timeout(Duration::from_secs(1)).unwrap();
        let cancel = app.catalog_work.as_ref().unwrap().cancel.clone();
        drop(app);
        assert!(cancel.load(Ordering::Acquire));
        release.send(()).unwrap();
    }
    #[test]
    fn pre_cancelled_discovery_rejects_before_touching_missing_paths() {
        let cancel = AtomicBool::new(true);
        assert!(
            AssetCatalog::scan_with_cancel("/not-a-real-path", &cancel)
                .unwrap_err()
                .contains("已取消")
        );
        assert!(
            empty("fixture")
                .append_downloaded_environments_with_cancel(
                    std::path::Path::new("/not-a-real-path"),
                    &cancel,
                )
                .unwrap_err()
                .contains("已取消")
        );
    }
}

impl RaytraceApp {
    pub(super) fn start_catalog(&mut self) {
        let root = self.catalog.root.clone();
        let cache = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/environments/polyhaven");
        self.spawn_catalog(move |cancel| {
            let mut catalog = AssetCatalog::scan_with_cancel(root, cancel)?;
            if let Err(error) = catalog.append_downloaded_environments_with_cancel(&cache, cancel) {
                if cancel.load(Ordering::Acquire) {
                    return Err(error);
                }
                catalog.diagnostics.push(error);
            }
            Ok(catalog)
        });
    }

    fn spawn_catalog(
        &mut self,
        scan: impl FnOnce(&AtomicBool) -> Result<AssetCatalog, String> + Send + 'static,
    ) {
        // A blocked filesystem call cannot be forcibly interrupted. Never start
        // another worker after logical cancellation or repeated waker attachment.
        if self.catalog_started {
            return;
        }
        self.catalog_started = true;
        let (send, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let wake = self.wake.clone();
        let result = std::thread::Builder::new()
            .name("raytrace-catalog".into())
            .spawn(move || {
                let candidate = scan(&worker_cancel);
                let _ = send.send(candidate);
                if let Some(wake) = wake {
                    wake();
                }
            });
        match result {
            Ok(_) => {
                self.catalog_work = Some(CatalogWork {
                    receiver,
                    cancel,
                    source_generation: self.generation,
                });
                self.set_text("lab.catalog", "正在发现资源 · 可使用内置场景或打开文件");
            }
            Err(error) => {
                self.set_text("lab.catalog", format!("资源发现未启动：{error}"));
            }
        }
    }

    pub(super) fn cancel_catalog(&mut self) {
        if let Some(work) = &self.catalog_work {
            work.cancel.store(true, Ordering::Release);
            self.set_text("lab.catalog", "资源发现已取消 · 保留当前目录");
        }
    }

    pub(super) fn pump_catalog(&mut self) {
        let Some(work) = &self.catalog_work else {
            return;
        };
        let result = match work.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("资源发现 worker 已退出".into()),
        };
        let work = self.catalog_work.take().expect("current discovery");
        if work.cancel.load(Ordering::Acquire) {
            return;
        }
        match result {
            Ok(catalog) => {
                let untouched = self.generation == work.source_generation
                    && self.selected_model == "materials"
                    && self.selected_environment == "original";
                let defaults = untouched.then(|| {
                    (
                        catalog
                            .models
                            .iter()
                            .find(|a| a.key.ends_with("/Perseverance.glb"))
                            .map(|a| a.key.clone()),
                        catalog
                            .environments
                            .iter()
                            .find(|a| a.key.to_lowercase().contains("aristea_wreck"))
                            .map(|a| a.key.clone()),
                    )
                });
                let warning = catalog
                    .diagnostics
                    .iter()
                    .find(|s| !s.starts_with("目录包含") && !s.starts_with("选择 GLB 后"))
                    .map(|s| s.chars().take(200).collect::<String>());
                self.set_text(
                    "lab.catalog",
                    format!(
                        "资源目录：{} 模型 · {} 环境 · {} 不可选{}",
                        catalog.models.len(),
                        catalog.environments.len(),
                        catalog.unavailable_models.len(),
                        warning.map_or(String::new(), |s| format!(" · {s}"))
                    ),
                );
                self.catalog = catalog;
                let mut changed = false;
                if let Some((model, environment)) = defaults {
                    if let Some(model) = model {
                        self.selected_model = model;
                        changed = true;
                    }
                    if let Some(environment) = environment {
                        self.selected_environment = environment;
                        changed = true;
                    }
                }
                self.populate_catalog();
                if changed {
                    self.reload_scene();
                }
            }
            Err(error) => {
                self.set_text(
                    "lab.catalog",
                    format!(
                        "资源发现失败：{} · 保留当前目录",
                        error.chars().take(200).collect::<String>()
                    ),
                );
            }
        }
    }
}
