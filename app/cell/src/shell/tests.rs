//! PlayerShell 核心流程、服务、非阻塞打开与暂停输入单元测试。

use super::*;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    fn artifact(fault: bool, label: &str) -> PathBuf {
        let directory = PathBuf::from("/Volumes/App/codex/cell-player/p4/runtime-faults");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join(format!(
            "{label}-{}.cellapp",
            if fault { "fault" } else { "normal" }
        ));
        std::fs::write(&path, crate::package::tests::native_runtime_fixture(fault)).unwrap();
        path
    }
    #[test]
    fn published_blueprint_input_waits_for_focus_and_preserves_same_frame_edges() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("published-player-input.cellapp");
        std::fs::write(
            &path,
            crate::package::tests::native_blueprint_input_fixture(),
        )
        .unwrap();
        let loaded = package::open_file(&path, "", &capabilities()).unwrap();
        let mut app = PlayerShell::init();
        app.install_package(&path, loaded).unwrap();
        let size = Vec2::new(640., 480.);
        let mut collector = input::UiInputCollector::default();
        let key = input::UiInputKey::Character("k".into());
        let deliver = |app: &mut PlayerShell, collector: &mut input::UiInputCollector| {
            app.update(&collector.next_frame_with_delta(None, 0.), size);
            app.run.as_ref().unwrap().observe()
        };
        collector.focus_lost();
        collector.key_input(key.clone(), true, false);
        collector.key_input(key.clone(), false, false);
        let idle = deliver(&mut app, &mut collector);
        assert_eq!(idle.state, cell_runtime::RunState::Running);
        assert_eq!(idle.queued_events, 0);

        collector.focus_gained();
        collector.key_input(key.clone(), true, false);
        collector.key_input(key.clone(), true, true);
        collector.key_input(key.clone(), false, false);
        assert_eq!(deliver(&mut app, &mut collector).queued_events, 2);
        assert_eq!(deliver(&mut app, &mut collector).queued_events, 0);
        assert_eq!(
            app.run.as_mut().unwrap().session_mut().take_completed().len(),
            2
        );

        collector.key_input(key.clone(), true, false);
        assert_eq!(deliver(&mut app, &mut collector).queued_events, 1);
        collector.focus_lost();
        collector.focus_gained();
        collector.key_input(key.clone(), true, true);
        collector.key_input(key, false, false);
        assert_eq!(deliver(&mut app, &mut collector).queued_events, 0);
        app.run.as_mut().unwrap().session_mut().take_completed();

        collector.pointer_moved(Vec2::new(320., 240.));
        collector.middle_button(false);
        assert_eq!(deliver(&mut app, &mut collector).queued_events, 0);
        collector.middle_button(true);
        collector.pointer_moved(Vec2::new(-1., 240.));
        collector.middle_button(false);
        assert_eq!(deliver(&mut app, &mut collector).queued_events, 1);
        assert_eq!(deliver(&mut app, &mut collector).queued_events, 0);
        assert_eq!(
            app.run.as_mut().unwrap().session_mut().take_completed().len(),
            1
        );
        assert!(app.error.is_none());
    }

    #[test]
    fn published_blueprint_input_matches_exact_modifiers_at_each_edge() {
        use input::UiModifiers;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("published-modified-input.cellapp");
        std::fs::write(
            &path,
            crate::package::tests::native_blueprint_input_fixture(),
        )
        .unwrap();
        let loaded = package::open_file(&path, "", &capabilities()).unwrap();
        let mut app = PlayerShell::init();
        app.install_package(&path, loaded).unwrap();
        let mut collector = input::UiInputCollector::default();
        collector.focus_gained();
        let size = Vec2::new(640., 480.);
        let mut deliver = |input: &mut input::UiInputCollector, expected| {
            app.update(&input.next_frame_with_delta(None, 0.), size);
            assert_eq!(app.run.as_ref().unwrap().observe().queued_events, expected);
            app.update(&input.next_frame_with_delta(None, 0.), size);
            assert_eq!(
                app.run
                    .as_mut()
                    .unwrap()
                    .session_mut()
                    .take_completed()
                    .len(),
                expected
            );
            assert!(app.error.is_none());
        };
        let key = input::UiInputKey::Character("K".into());
        let bare = UiModifiers::default();
        let shift = UiModifiers {
            shift: true,
            ..bare
        };
        let command_shift = UiModifiers {
            command: true,
            ..shift
        };
        let control = UiModifiers {
            control: true,
            ..bare
        };
        let control_alt = UiModifiers {
            alt: true,
            ..control
        };
        for modifiers in [
            shift,
            UiModifiers {
                command: true,
                ..bare
            },
            UiModifiers {
                shift: true,
                ..control
            },
            UiModifiers {
                alt: true,
                ..command_shift
            },
        ] {
            collector.modifiers_input(modifiers);
            collector.key_input(key.clone(), true, false);
            collector.key_input(key.clone(), false, false);
            deliver(&mut collector, 0);
        }

        collector.modifiers_input(command_shift);
        collector.key_input(key.clone(), true, false);
        collector.key_input(key.clone(), true, true);
        collector.key_input(key.clone(), false, false);
        deliver(&mut collector, 2);

        collector.key_input(key.clone(), true, false);
        collector.modifiers_input(bare);
        collector.key_input(key.clone(), true, true);
        collector.key_input(key.clone(), false, false);
        deliver(&mut collector, 1);

        collector.modifiers_input(command_shift);
        collector.key_input(key.clone(), true, true);
        collector.key_input(key.clone(), false, false);
        deliver(&mut collector, 0);
        collector.key_input(key.clone(), true, false);
        collector.key_input(key, false, false);
        deliver(&mut collector, 2);

        collector.pointer_moved(Vec2::new(320., 240.));
        collector.modifiers_input(control);
        collector.middle_button(true);
        collector.modifiers_input(control_alt);
        collector.middle_button(false);
        deliver(&mut collector, 0);

        collector.middle_button(true);
        collector.modifiers_input(bare);
        collector.middle_button(false);
        deliver(&mut collector, 0);

        let right = input::UiPointerButton::Secondary;
        collector.pointer_button(right, true, true);
        collector.secondary_released();
        deliver(&mut collector, 0);
        collector.secondary_pressed();
        collector.pointer_button(right, false, true);
        collector.secondary_released();
        deliver(&mut collector, 1);
        collector.secondary_pressed();
        collector.secondary_released();
        deliver(&mut collector, 2);

        collector.modifiers_input(control_alt);
        collector.middle_button(true);
        collector.pointer_moved(Vec2::new(-1., 240.));
        collector.middle_button(false);
        deliver(&mut collector, 1);
    }

    #[test]
    fn font_failure_stops_real_run_revokes_installation_and_offers_only_one_input_free_status() {
        let path = artifact(false, "font-failure");
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        let mut app = PlayerShell::init();
        app.install_package(&path, package).unwrap();
        let input = app.host.as_ref().unwrap().prepared_input().clone();
        let installation = input.installation.as_ref().unwrap().clone();
        assert!(installation.is_active());
        app.ui_preparation_failed(eui::FontLoadError::AtlasCapacity);
        assert!(app.run.is_none());
        assert!(app.host.is_none());
        assert!(!installation.is_active());
        assert!(app.error.as_ref().unwrap().contains("字体准备失败"));
        let status = app
            .ui_preparation_recovery_frame(Vec2::new(640., 480.))
            .unwrap();
        assert!(!status.mesh.glyphs.is_empty());
        assert!(app.runtime.font_atlas().borrow().last_error().is_none());
        assert!(
            app.ui_preparation_recovery_frame(Vec2::new(640., 480.))
                .is_none()
        );
        app.suspended_ui_window_focus(false);
        assert_eq!(app.last_window_focus, Some(false));
        assert!(
            app.run.is_none(),
            "status recovery never revives the failed Run"
        );
    }

    #[test]
    fn stop_and_error_queue_scene_image_retirement_without_a_gpu_frame_or_active_host() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let wakes = Arc::new(AtomicUsize::new(0));
        let observed = wakes.clone();
        let mut app = PlayerShell::init();
        app.set_host_waker(Arc::new(move || {
            observed.fetch_add(1, Ordering::SeqCst);
        }));
        let old = app.image.id();
        // Pure lifecycle fixture: the encoder's only input is its actual registry lookup.
        // Real registry/physical-pin behavior is covered by the explicit GPU regression.
        app.image.observe_registered(true);
        app.stop();
        assert!(app.host.is_none());
        assert!(app.run.is_none());
        assert_ne!(app.image.id(), old);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        app.stop();
        assert_eq!(
            wakes.load(Ordering::SeqCst),
            1,
            "repeated Stop adds no retirement work"
        );
        let mut retired = Vec::new();
        app.image.drain(|id| retired.push(id));
        assert_eq!(retired, vec![old]);
        let failed = app.image.id();
        app.image.observe_registered(true);
        app.fail("producer failed after target registration");
        assert!(app.error.as_ref().unwrap().contains("producer failed"));
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
        let mut retired = Vec::new();
        app.image.drain(|id| retired.push(id));
        assert_eq!(retired, vec![failed]);
        assert_ne!(app.image.id(), failed);
    }

    #[test]
    fn real_vm_fault_is_visible_in_native_feedback_without_changing_instance_fault_policy() {
        let path = artifact(true, "gui");
        let mut app = PlayerShell::init();
        let loaded = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, loaded).unwrap();
        app.frame_driver.begin_frame();
        app.advance(Duration::from_millis(16), true);
        app.frame_driver.end_frame();
        assert!(
            app.error.is_none(),
            "an instance fault must not turn into a global Native fail/stop"
        );
        assert!(app.run.is_some());
        assert!(
            app.diagnostics
                .lines
                .iter()
                .any(|line| line.contains("division by zero"))
        );
        assert!(app.check_execution().is_err());
        let watermark = app.diagnostics.watermark;
        let lines = app.diagnostics.lines.clone();
        app.advance(Duration::from_millis(16), true);
        assert_eq!(app.diagnostics.watermark, watermark);
        assert_eq!(app.diagnostics.lines, lines);
        app.size = Vec2::new(640., 360.);
        let frame = app
            .runtime
            .update_with_input(app.size, &input::UiInputFrame::default());
        let shown = app.compose(frame, None);
        assert!(
            !shown.mesh.glyphs.is_empty(),
            "runtime diagnostics must contribute a visible Native frame"
        );
        assert_eq!(
            app.accessibility_tree().unwrap().semantics.role,
            eui::SemanticsRole::Alert
        );
        app.stop();
        assert_eq!(app.diagnostics.watermark, 0);
        assert!(app.diagnostics.lines.is_empty());
        let normal = artifact(false, "gui");
        let loaded = package::open_file(&normal, "", &capabilities()).unwrap();
        app.install_package(&normal, loaded).unwrap();
        app.advance(Duration::from_millis(16), true);
        assert!(app.check_execution().is_ok());
        assert!(app.diagnostics.lines.is_empty());
        // Supplementary presentation-window check. The actual fault evidence
        // above comes from the loader/VM; diagnostic presence alone is not an
        // uncaught fault (captured business failures have no TickReport faults).
        let mut observation = app.run.as_ref().unwrap().observe();
        observation.diagnostics_total = 100;
        observation.diagnostics = (0..100)
            .map(|i| cell_runtime::RuntimeError::host_failure(format!("diagnostic {i}")))
            .collect();
        let mut feedback = DiagnosticFeedback::default();
        assert_eq!(feedback.collect(&observation, None).len(), 8);
        assert_eq!(feedback.lines.len(), 8);
        assert!(feedback.failure().is_none());
        assert!(feedback.collect(&observation, None).is_empty());
        app.stop();
    }
    #[test]
    fn headless_real_release_vm_fault_returns_error_and_normal_output_remains_success() {
        let fault = artifact(true, "headless");
        let normal = artifact(false, "headless");
        let error = run_headless(&fault, String::new(), 2).unwrap_err();
        assert!(error.contains("division by zero"));
        assert!(error.contains("未捕获故障"));
        run_headless(&normal, String::new(), 2).unwrap();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod service_tests {
    use super::*;
    #[test]
    fn real_builtin_finishes_from_distinct_idle_host_turns_without_drawing_or_clock_advance() {
        const ROUNDS: i64 = 100_000;
        let directory = PathBuf::from("/Volumes/App/codex/cell-player/p4/runtime-faults");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("native-idle-builtin.cellapp");
        std::fs::write(
            &path,
            crate::package::tests::native_builtin_service_fixture(ROUNDS),
        )
        .unwrap();
        let mut app = PlayerShell::init();
        let (send, recv) = std::sync::mpsc::channel();
        app.set_host_waker(Arc::new(move || {
            let _ = send.send(());
        }));
        let loaded = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, loaded).unwrap();
        app.frame_driver.begin_frame();
        app.advance(Duration::ZERO, true);
        app.frame_driver.end_frame();
        assert!(app.host.as_ref().unwrap().has_pending_builtins());
        let initial_time = app.run.as_ref().unwrap().observe().active_time;
        // A real next Host notification may arrive after the previous 2ms soft
        // allowance expired. Do not refresh that allowance within one UI frame.
        std::thread::sleep(Duration::from_millis(4));
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut turns = 0;
        let mut completed = 0;
        while app.host.as_ref().unwrap().has_pending_builtins()
            || app.run.as_ref().unwrap().observe().tasks > 0
        {
            assert!(
                Instant::now() < deadline,
                "real builtin did not complete from idle Host notifications"
            );
            recv.recv_timeout(Duration::from_secs(5))
                .expect("builtin must issue a genuine Host notification");
            app.service_host_work();
            turns += 1;
            assert!(!app.frame_driver.in_frame());
            app.check_execution().unwrap();
            let run = app.run.as_ref().unwrap().observe();
            let progress = app
                .host
                .as_ref()
                .unwrap()
                .diagnostic_snapshot(run.run, run.state);
            completed = completed.max(
                progress
                    .rows
                    .iter()
                    .map(|row| row.completed)
                    .max()
                    .unwrap_or(0),
            );
            assert_eq!(run.active_time, initial_time);
        }
        assert!(turns > 1);
        assert_eq!(completed, ROUNDS as u64);
        // A service callback that occurs inside a normal frame must continue
        // using that frame's original epoch rather than obtaining fresh quota.
        app.frame_driver.begin_frame();
        let epoch = app.frame_driver.work_epoch();
        app.service_host_work();
        assert!(app.frame_driver.in_frame());
        assert_eq!(app.frame_driver.work_epoch(), epoch);
        app.frame_driver.end_frame();
        app.stop();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod nonblocking_open_tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };

    #[derive(Default)]
    struct ChoiceState {
        value: Option<Option<PathBuf>>,
        waker: Option<Waker>,
    }
    struct ChoiceFuture {
        state: Arc<Mutex<ChoiceState>>,
        polls: Arc<AtomicUsize>,
    }
    struct ChoiceCompletion(Arc<Mutex<ChoiceState>>);
    impl Future for ChoiceFuture {
        type Output = Option<PathBuf>;
        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            self.polls.fetch_add(1, Ordering::SeqCst);
            let mut state = self.state.lock().unwrap();
            if let Some(value) = state.value.take() {
                Poll::Ready(value)
            } else {
                state.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
    impl ChoiceCompletion {
        fn finish(&self, choice: Option<PathBuf>) {
            let waker = {
                let mut state = self.0.lock().unwrap();
                state.value = Some(choice);
                state.waker.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }
    fn choice() -> (Pin<Box<ChoiceFuture>>, ChoiceCompletion, Arc<AtomicUsize>) {
        let state = Arc::new(Mutex::new(ChoiceState::default()));
        let polls = Arc::new(AtomicUsize::new(0));
        (
            Box::pin(ChoiceFuture {
                state: state.clone(),
                polls: polls.clone(),
            }),
            ChoiceCompletion(state),
            polls,
        )
    }
    fn wake() -> (eui_winit::HostWaker, mpsc::Receiver<()>) {
        let (send, receive) = mpsc::channel();
        (
            Arc::new(move || {
                let _ = send.send(());
            }),
            receive,
        )
    }
    struct Package {
        directory: PathBuf,
        path: PathBuf,
    }
    impl Package {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let directory = std::env::temp_dir().join(format!(
                "cell-open-dialog-{}-{stamp}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&directory).unwrap();
            let path = directory.join("Published.cellapp");
            std::fs::write(&path, crate::package::tests::native_text_input_fixture()).unwrap();
            Self { directory, path }
        }
    }
    impl Drop for Package {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }
    fn installed(path: &Path) -> PlayerShell {
        let mut app = PlayerShell::init();
        let package = package::open_file(path, "", &capabilities()).unwrap();
        app.install_package(path, package).unwrap();
        app
    }
    fn finish_loading(app: &mut PlayerShell) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.run.is_none() {
            app.update(&Default::default(), Vec2::new(640., 360.));
            assert!(app.error.is_none(), "{:?}", app.error);
            assert!(
                Instant::now() < deadline,
                "original loader did not install selected package"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn cancel_keeps_the_live_run_and_only_one_chooser_is_polled() {
        let package = Package::new();
        let mut app = installed(&package.path);
        let run = app.run.as_ref().unwrap().observe().run;
        let generation = app.loading.generation();
        let (wake, notified) = wake();
        app.set_host_waker(wake.clone());
        let (first, complete, polls) = choice();
        assert!(app.begin_open_dialog(first, wake.clone()));
        assert_eq!(
            polls.load(Ordering::SeqCst),
            1,
            "register notification before returning"
        );
        let (second, _, second_polls) = choice();
        assert!(!app.begin_open_dialog(second, wake));
        assert_eq!(second_polls.load(Ordering::SeqCst), 0);
        complete.finish(None);
        notified.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(
            app.pending_open_dialog.is_some(),
            "callback does not touch App"
        );
        assert!(app.service_host_work());
        assert!(app.pending_open_dialog.is_none());
        assert_eq!(app.run.as_ref().unwrap().observe().run, run);
        assert_eq!(app.loading.generation(), generation);
        app.pick_and_open(); // No weak parent: rejects before invoking any real rfd.
        assert!(app.pending_open_dialog.is_none());
        assert_eq!(app.run.as_ref().unwrap().observe().run, run);
        app.stop();
    }

    #[test]
    fn selected_path_is_consumed_by_a_host_service_turn_and_uses_the_original_loader() {
        let package = Package::new();
        let mut app = PlayerShell::init();
        let (wake, notified) = wake();
        let (future, complete, _) = choice();
        app.begin_open_dialog(future, wake);
        complete.finish(Some(package.path.clone()));
        notified.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(!app.loading_pending);
        assert!(app.service_host_work());
        assert!(app.loading_pending);
        finish_loading(&mut app);
        assert_eq!(
            app.run.as_ref().unwrap().observe().state,
            cell_runtime::RunState::Running
        );
        app.stop();
    }

    #[test]
    fn stop_and_programmatic_open_revoke_old_picker_results_without_reopening_them() {
        let package = Package::new();
        let mut app = PlayerShell::init();
        let (wake, notified) = wake();
        let (future, complete, _) = choice();
        app.begin_open_dialog(future, wake.clone());
        app.stop();
        let retired_generation = app.loading.generation();
        complete.finish(Some(package.directory.join("MustNotOpen.cellapp")));
        notified.recv_timeout(Duration::from_secs(1)).unwrap();
        app.service_host_work();
        assert!(!app.loading_pending);
        assert_eq!(app.loading.generation(), retired_generation);
        assert!(app.error.is_none());
        let (future, complete, _) = choice();
        app.begin_open_dialog(future, wake);
        app.open(&package.path).unwrap();
        let selected_generation = app.loading.generation();
        complete.finish(Some(package.directory.join("StaleSelection.cellapp")));
        notified.recv_timeout(Duration::from_secs(1)).unwrap();
        app.service_host_work();
        assert_eq!(app.loading.generation(), selected_generation);
        finish_loading(&mut app);
        app.stop();
    }

    #[test]
    fn fault_retirement_prevents_late_selection_from_clearing_the_failure() {
        let mut app = PlayerShell::init();
        let (wake, notified) = wake();
        let (future, complete, _) = choice();
        app.begin_open_dialog(future, wake);
        app.fail("controlled runtime fault");
        complete.finish(Some(PathBuf::from("MustNotOpen.cellapp")));
        notified.recv_timeout(Duration::from_secs(1)).unwrap();
        app.service_host_work();
        assert_eq!(app.error.as_deref(), Some("controlled runtime fault"));
        assert!(!app.loading_pending);
    }

    #[test]
    fn close_and_drop_allow_a_late_callback_that_only_sends_the_host_notification() {
        let mut app = PlayerShell::init();
        let (wake, notified) = wake();
        let (future, complete, _) = choice();
        app.begin_open_dialog(future, wake);
        assert!(app.can_close_host_window());
        drop(app);
        complete.finish(Some(PathBuf::from("CannotResurrectApp.cellapp")));
        notified.recv_timeout(Duration::from_secs(1)).unwrap();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod paused_input_tests {
    use super::*;
    fn text_input(tree: &eui::SemanticsNode) -> Option<&eui::SemanticsNode> {
        if tree.semantics.role == eui::SemanticsRole::TextInput {
            return Some(tree);
        }
        tree.children.iter().find_map(text_input)
    }
    fn value(app: &PlayerShell) -> String {
        text_input(&app.accessibility_tree().unwrap())
            .unwrap()
            .semantics
            .value
            .clone()
            .unwrap()
    }
    fn set(app: &mut PlayerShell, target: eui::WidgetId, value: &str) {
        app.perform_accessibility_action_after_input(
            eui::SemanticsActionRequest {
                target,
                action: eui::SemanticsAction::SetValue(value.into()),
            },
            0,
        );
    }
    #[test]
    fn initial_platform_focus_sample_reaches_loading_host_without_refocusing_after_stop() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "cell-native-initial-focus-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("initial-focus-input.cellapp");
        std::fs::write(&path, crate::package::tests::native_text_input_fixture()).unwrap();
        let mut app = PlayerShell::init();
        let size = Vec2::new(640., 360.);
        let mut platform_input = input::InputManager::new();
        assert!(platform_input.seed_window_focus(true));
        app.update(platform_input.next_frame().ui(), size);
        assert_eq!(app.last_window_focus, Some(true));
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        app.update(&input::UiInputFrame::default(), size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "seeded platform fact");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "seeded platform fact");
        platform_input.observe_window_focus(false);
        app.update(platform_input.next_frame().ui(), size);
        app.stop();
        assert!(
            !platform_input.seed_window_focus(true),
            "Stop cannot turn a stale sample into activation"
        );
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        app.update(&input::UiInputFrame::default(), size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "must remain blocked");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "initial");
        app.stop();
        drop(app);
        std::fs::remove_dir_all(directory).unwrap();
    }
    #[test]
    fn focus_lost_without_a_host_is_inherited_by_new_and_replacement_hosts() {
        let path = PathBuf::from(
            "/Volumes/App/codex/cell-player/p4/runtime-faults/native-initial-window-focus.cellapp",
        );
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, crate::package::tests::native_text_input_fixture()).unwrap();
        let mut app = PlayerShell::init();
        let size = Vec2::new(640., 360.);
        let mut collector = input::UiInputCollector::default();
        assert!(app.host.is_none());
        assert_eq!(app.last_window_focus, None);
        collector.focus_lost();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        assert_eq!(app.last_window_focus, Some(false));
        for _ in 0..2 {
            let package = package::open_file(&path, "", &capabilities()).unwrap();
            app.install_package(&path, package).unwrap();
            app.update(&input::UiInputFrame::default(), size);
            assert_eq!(
                app.run.as_ref().unwrap().observe().state,
                cell_runtime::RunState::Running
            );
            let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
            set(&mut app, target, "must not invent focus during install");
            app.update(&input::UiInputFrame::default(), size);
            assert_eq!(value(&app), "initial");
            assert!(app.clipboard_context().is_none());
            app.stop();
            assert_eq!(
                app.last_window_focus,
                Some(false),
                "Stop must not discard the observed OS fact"
            );
        }
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        collector.focus_gained();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "real gain permits new input");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "real gain permits new input");
        assert_eq!(app.last_window_focus, Some(true));
        collector.focus_lost();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        app.stop();
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        app.update(&input::UiInputFrame::default(), size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "old active host focus must not revive");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "initial");
        app.stop();
    }
    #[test]
    fn paused_window_focus_loss_retires_ax_until_a_real_focus_gain() {
        let path = PathBuf::from(
            "/Volumes/App/codex/cell-player/p4/runtime-faults/native-paused-window-focus.cellapp",
        );
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, crate::package::tests::native_text_input_fixture()).unwrap();
        let mut app = PlayerShell::init();
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        let size = Vec2::new(640., 360.);
        focus_window_for_test(&mut app, size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "before pause");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "before pause");
        app.handle_native_menu_command("pause");
        let mut collector = input::UiInputCollector::default();
        collector.focus_lost();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        app.handle_native_menu_command("resume");
        set(&mut app, target, "unfocused must reject");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(
            value(&app),
            "before pause",
            "Resume must not invent an OS focus gain or replay the rejected AX value"
        );
        assert!(app.clipboard_context().is_none());
        collector.focus_gained();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "fresh after focus gain");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "fresh after focus gain");
        app.stop();
    }

    #[test]
    fn real_native_ui_pause_retires_queued_and_paused_ax_actions_instead_of_replaying_on_resume() {
        let path = PathBuf::from(
            "/Volumes/App/codex/cell-player/p4/runtime-faults/native-paused-input.cellapp",
        );
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, crate::package::tests::native_text_input_fixture()).unwrap();
        let mut app = PlayerShell::init();
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        let size = Vec2::new(640., 360.);
        focus_window_for_test(&mut app, size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        assert_eq!(value(&app), "initial");
        set(&mut app, target, "running");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "running");
        set(&mut app, target, "queued before pause");
        app.handle_native_menu_command("pause");
        assert_eq!(
            app.run.as_ref().unwrap().observe().state,
            cell_runtime::RunState::Paused
        );
        set(&mut app, target, "paused must reject");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "running");
        assert!(app.clipboard_context().is_none());
        app.handle_native_menu_command("resume");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(
            value(&app),
            "running",
            "resume with no new input must not replay stale AX requests"
        );
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "fresh after resume");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "fresh after resume");
        app.stop();
    }
}
