//! Disposable shared camera input state. Camera rules remain in Player.
use cell_player::{
    application_runtime_host::ApplicationRuntimeHost,
    scene::{camera_input::CameraInputAdapter, execution::SceneRenderSource},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CameraLease {
    owner: blueprint::OwnerHandle,
    run: cell_player::scene::execution::SceneRunId,
    camera: cell_3d::document::SceneComponentId,
    source: Option<cell_resources::scene::SceneSourceIdentity>,
    mode: cell_3d::camera_controller::CameraControllerKind,
}

#[derive(Default)]
pub(super) struct CameraNavigation {
    adapter: CameraInputAdapter,
    lease: Option<CameraLease>,
    focused: bool,
    intents: Vec<math::camera_navigation::NavigationIntent>,
}

impl CameraNavigation {
    pub(super) fn clear(&mut self) {
        self.adapter.clear();
        self.lease = None;
        self.focused = false;
        self.intents.clear();
    }

    /// Owner/source/camera/mode changes retire input, never the runtime pose.
    pub(super) fn synchronize(&mut self, host: &mut ApplicationRuntimeHost, running: bool) {
        let current = running
            .then(|| {
                let owner = host.scene_host.active_scene()?;
                let mode = host.scene_host.camera_controller_kind()?;
                let source = host.scene_host.render_source(owner).ok()?;
                let snapshot = source.render_snapshot()?;
                Some(CameraLease {
                    owner,
                    run: snapshot.run,
                    camera: snapshot.source.scene.main_camera?,
                    source: snapshot.source.source_identity,
                    mode,
                })
            })
            .flatten();
        if current != self.lease {
            self.adapter.clear();
            self.focused = false;
            self.intents.clear();
            host.scene_host.cancel_camera_navigation();
            self.lease = current;
        }
    }

    pub(super) fn capturing(&self) -> bool {
        self.adapter.capturing()
    }

    pub(super) fn focused(&self) -> bool {
        self.focused
    }

    pub(super) fn synchronize_input_gate(&mut self, window_focused: bool, ui_keyboard_owned: bool) {
        if self.lease.is_some()
            && (self.focused || self.adapter.capturing())
            && (!window_focused || ui_keyboard_owned)
        {
            self.adapter.clear();
            self.focused = false;
            self.intents
                .push(math::camera_navigation::NavigationIntent::Cancel);
        }
    }

    /// Only semantic events produced by the canonical Input boundary enter here.
    /// Return whether UI dispatch is consumed and whether its old focus retires.
    pub(super) fn event(
        &mut self,
        event: &eui::UiEventKind,
        bounds: math::Rect,
        window_focused: bool,
        blocked: bool,
    ) -> (bool, bool) {
        let Some(lease) = self.lease else {
            return (false, false);
        };
        if !window_focused
            || (blocked
                && !matches!(
                    event,
                    eui::UiEventKind::Pointer(_) | eui::UiEventKind::Wheel(_)
                ))
        {
            self.adapter.clear();
            self.focused = false;
            self.intents
                .push(math::camera_navigation::NavigationIntent::Cancel);
            return (false, false);
        }
        let cancel = matches!(event,eui::UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out)
            || matches!(event, eui::UiEventKind::Ime(_))
            || matches!(event,eui::UiEventKind::Pointer(p) if p.kind == eui::PointerEventKind::Cancel);
        let pointer_down =
            matches!(event,eui::UiEventKind::Pointer(p) if p.kind == eui::PointerEventKind::Down);
        if cancel || (pointer_down && blocked) {
            self.focused = false;
        }
        let (consumed, intents) = self.adapter.event(
            event,
            lease.mode,
            bounds,
            window_focused && self.focused,
            blocked,
        );
        self.intents.extend(intents);
        let blur = consumed && pointer_down;
        if blur {
            self.focused = true;
        }
        (consumed, blur)
    }

    pub(super) fn take_intents(&mut self) -> Vec<math::camera_navigation::NavigationIntent> {
        std::mem::take(&mut self.intents)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::super::*;
    use cell_player::scene::execution::SceneRenderSource;

    fn camera(app: &PlayerShell) -> cell_3d::projection::ProjectedCamera {
        let host = app.host.as_ref().unwrap();
        let source = host
            .scene_host
            .render_source(host.scene_host.active_scene().unwrap())
            .unwrap();
        source.render_snapshot().unwrap().projection.cameras[0].clone()
    }

    fn text_input(tree: &eui::SemanticsNode) -> Option<&eui::SemanticsNode> {
        if tree.semantics.role == eui::SemanticsRole::TextInput {
            return Some(tree);
        }
        tree.children.iter().find_map(text_input)
    }

    #[test]
    fn ax_focus_at_the_same_index_retires_camera_capture_before_pointer_motion() {
        let path = PathBuf::from(
            "/Volumes/App/codex/cell-player/p4/runtime-faults/native-camera-ax-focus.cellapp",
        );
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            crate::package::tests::native_camera_with_ui_fixture(),
        )
        .unwrap();
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        let resource = package
            .resources
            .values()
            .find(|resource| resource.record.kind == "ui")
            .unwrap()
            .source
            .unwrap();
        let mut app = PlayerShell::init();
        app.install_package(&path, package).unwrap();
        // Trusted runtime initialization uses the public sole preparation/mount
        // path for the actual released UI, without an author compiler or fake Host.
        let (run, host) = (app.run.as_mut().unwrap(), app.host.as_mut().unwrap());
        let parent = run.application_owner();
        let owner = host
            .prepare_instance(run.session_mut(), parent, resource, Default::default())
            .unwrap();
        host.mount_prepared(run.session_mut(), owner, "main")
            .unwrap();
        host.synchronize_ui_owners().unwrap();
        let size = Vec2::new(640., 360.);
        focus_window_for_test(&mut app, size);
        assert!(
            app.host
                .as_ref()
                .unwrap()
                .scene(owner)
                .unwrap()
                .focused_widget()
                .is_none()
        );
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        let mut collector = input::UiInputCollector::default();
        collector.pointer_moved(Vec2::new(320., 180.));
        collector.primary_pressed();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        assert!(app.navigation.capturing());
        let before = camera(&app);
        // Merely crossing an unfocused UI control does not steal a real drag.
        collector.pointer_moved(Vec2::new(20., 20.));
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        let crossed = camera(&app);
        assert_ne!(crossed.world, before.world);
        assert!(app.navigation.capturing());
        app.perform_accessibility_action_after_input(
            eui::SemanticsActionRequest {
                target,
                action: eui::SemanticsAction::Focus,
            },
            0,
        );
        collector.pointer_moved(Vec2::new(30., 25.));
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        assert_eq!(
            camera(&app),
            crossed,
            "same-index AX focus must cancel capture before the move, not after changing the camera pose"
        );
        assert!(!app.navigation.capturing());
        assert!(!app.navigation.focused());
        collector.primary_released();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        // A genuinely new background press can explicitly take scene focus again.
        collector.pointer_moved(Vec2::new(440., 240.));
        collector.primary_pressed();
        collector.pointer_moved(Vec2::new(470., 255.));
        collector.primary_released();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        assert_ne!(camera(&app).world, crossed.world);
        app.stop();
    }

    #[test]
    fn released_scene_without_ui_navigates_and_pause_or_blur_cannot_replay_a_drag() {
        let path =
            PathBuf::from("/Volumes/App/codex/cell-player/p4/runtime-faults/native-camera.cellapp");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, crate::package::tests::native_camera_fixture()).unwrap();
        let mut app = PlayerShell::init();
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        let size = Vec2::new(640., 360.);
        focus_window_for_test(&mut app, size);
        assert!(
            app.host.as_ref().unwrap().renderables().is_empty(),
            "test must exercise the no-UI global input path"
        );
        let initial = camera(&app);
        let mut collector = input::UiInputCollector::default();
        collector.pointer_moved(Vec2::new(300., 180.));
        collector.scroll(Vec2::new(0., 1.));
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        let zoomed = camera(&app);
        assert_ne!(
            zoomed.world, initial.world,
            "real runtime camera must receive zoom intent"
        );
        collector.primary_pressed();
        collector.pointer_moved(Vec2::new(370., 205.));
        collector.primary_released();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        let orbited = camera(&app);
        assert_ne!(
            orbited.world, zoomed.world,
            "ordered down/move/up must orbit exactly through the shared adapter"
        );
        collector.primary_pressed();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        app.handle_native_menu_command("pause");
        collector.pointer_moved(Vec2::new(480., 260.));
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        app.handle_native_menu_command("resume");
        collector.pointer_moved(Vec2::new(520., 290.));
        collector.primary_released();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        assert_eq!(
            camera(&app),
            orbited,
            "old capture must not restart on resume"
        );
        collector.primary_pressed();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        collector.focus_lost();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        collector.pointer_moved(Vec2::new(580., 315.));
        collector.primary_released();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        assert_eq!(
            camera(&app),
            orbited,
            "blur must retire captured camera input without changing its pose"
        );
        collector.focus_gained();
        collector.primary_pressed();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        collector.preedit_text("输入", Some((0, 6)));
        collector.pointer_moved(Vec2::new(410., 220.));
        collector.primary_released();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        assert_eq!(
            camera(&app),
            orbited,
            "IME cancels navigation before following events in the same canonical batch"
        );
        app.stop();
    }
}
