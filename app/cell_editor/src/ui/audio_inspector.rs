//! Inspect one authorized sound asset and audition its decoded clip through the editor audio device.
use super::{CellEditor, InspectorOwner};
use crate::audio_preview::AssetVersion;
use cell_audio::AudioClip;
use cell_project::{
    ProjectResourceBlobRequest, ProjectSessionErrorCode, ProjectSessionHandle,
    ProjectSessionPortError,
    task_host::{ProjectTaskDispatch, ProjectTaskHost},
};
use cell_storage::OperationContext;
use eui::{Button, UiAction, UiActionKind, UiValue};
use eui_components::ProjectExplorerItemKind;
use std::sync::Arc;

const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ATTEMPTS: u8 = 3;

struct AudioDetails {
    name: String,
    path: String,
    encoded_bytes: usize,
    clip: Arc<AudioClip>,
}

#[derive(Default)]
pub(super) struct AudioInspector {
    scope: Option<AssetVersion>,
    requested: Option<AssetVersion>,
    attempts: u8,
    result: Option<Result<AudioDetails, String>>,
    tasks: ProjectTaskHost<Result<AudioDetails, ProjectSessionPortError>>,
}

impl AudioInspector {
    fn load(&mut self, controller: &super::ProjectController, scope: Option<AssetVersion>) {
        if self.scope != scope {
            self.requested = None;
            self.scope = scope;
            self.result = None;
            self.attempts = 0;
        }
        if let Some(reply) = self.tasks.poll() {
            let requested = self.requested.take();
            if requested.is_some() && requested == scope {
                match reply {
                    Err(error) => self.result = Some(Err(error.to_string())),
                    Ok(Err(error))
                        if error.code() == ProjectSessionErrorCode::Busy
                            && self.attempts < MAX_ATTEMPTS => {}
                    Ok(result) => self.result = Some(result.map_err(|error| error.to_string())),
                }
            }
        }
        let Some(scope) = scope else {
            return;
        };
        if self.result.is_none()
            && !self.tasks.is_pending()
            && !controller.has_pending_operation()
            && let Some(session) = controller.audio_asset_session(scope)
        {
            match self.tasks.dispatch(move || read_audio(session, scope)) {
                Ok(ProjectTaskDispatch::Pending) => {
                    self.requested = Some(scope);
                    self.attempts += 1;
                }
                Ok(ProjectTaskDispatch::Busy) => {}
                Err(error) => self.result = Some(Err(error.to_string())),
            }
        }
    }

    pub(super) fn set_completion_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }

    pub(super) fn needs_frame(&self) -> bool {
        self.tasks.is_pending() || (self.scope.is_some() && self.result.is_none())
    }
}

fn invalid(message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::InvalidRequest,
        "audio inspector",
        message,
    )
}

async fn read_audio(
    session: ProjectSessionHandle,
    key: AssetVersion,
) -> Result<AudioDetails, ProjectSessionPortError> {
    let entry = session
        .read_asset_metadata(key.project, key.asset, key.revision)
        .await?;
    if entry.asset != key.asset || entry.kind != db::AssetKind::Audio {
        return Err(invalid("声音资源身份无效"));
    }
    let revision = entry
        .saved_revision
        .ok_or_else(|| invalid("声音资源没有可用版本"))?;
    let blob = session
        .read_resource_blob(
            ProjectResourceBlobRequest {
                project: key.project,
                asset: key.asset,
                revision,
                role: "content".into(),
                max_bytes: MAX_SOURCE_BYTES,
                expected_project_revision: Some(key.revision),
            },
            OperationContext::default().with_budget(MAX_SOURCE_BYTES),
        )
        .await?;
    if blob.project != key.project
        || blob.asset != key.asset
        || blob.revision != revision
        || blob.project_revision != key.revision
        || blob.role != "content"
    {
        return Err(invalid("声音资源已变化"));
    }
    let encoded_bytes = blob.bytes.len();
    Ok(AudioDetails {
        name: entry.display_name,
        path: entry.relative_path.as_str().to_owned(),
        encoded_bytes,
        clip: cell_audio::decode_clip(Arc::from(blob.bytes)).map_err(invalid)?,
    })
}

impl CellEditor {
    pub(super) fn audio_asset_version(&self) -> Option<AssetVersion> {
        let InspectorOwner::Project(entry) = &self.inspector_owner else {
            return None;
        };
        if entry.source_id != "project"
            || !self.project_controller.model().items.iter().any(|item| {
                item.key == entry.entry_key && item.kind == ProjectExplorerItemKind::Audio
            })
        {
            return None;
        }
        self.project_controller
            .audio_asset_version(entry.entry_key.parse().ok()?)
    }

    pub(super) fn sync_effect_audio(&mut self) {
        self.sync_effect_logic_preview();
        if let Some(effect) = self.editor_documents.active_effect_mut() {
            effect.set_soundtrack_cursor(None);
        }
        let track = self.editor_documents.active_effect().and_then(|effect| {
            if self.application_run_ui.running() || !self.editor_area_visible() {
                return None;
            }
            let asset = effect.particle_preview_asset()?;
            let audio = asset.preview_audio?;
            let scope = self.project_controller.audio_asset_version(audio.asset)?;
            let seconds = effect.particle_phase() * f64::from(asset.duration_ticks)
                / f64::from(asset.tick_rate);
            let state = self
                .particle_workbench
                .logic
                .audio_at(seconds, asset.tick_rate)
                .unwrap_or_default();
            let playing = state.playing
                && effect.is_playing()
                && self.declarative.runtime().scene().is_window_focused()
                && (self.audio_preview.playing_effect(effect.viewport)
                    || (!self.particle_workbench.logic.tasks.is_pending()
                        && effect.soundtrack_ready()));
            let loop_duration = effect
                .particle_toolbar_state()
                .looping
                .then_some(f64::from(asset.duration_ticks) / f64::from(asset.tick_rate));
            // Only a one-to-one, zero-offset cue may drive the visual clock.
            // Seeking a soundtrack must never seek the effect itself.
            let clock = loop_duration.filter(|_| (state.position_seconds - seconds).abs() < 1e-5);
            Some((scope, effect.viewport, state, playing, clock))
        });
        let scope = track.map(|t| t.0);
        let changed = self.effect_audio.scope != scope;
        let loading = changed || self.effect_audio.result.is_none();
        if self.audio_preview.auditioning_effect()
            && (changed
                || track.is_none()
                || self
                    .editor_documents
                    .active_effect()
                    .is_some_and(|view| view.is_playing())
                || !self.declarative.runtime().scene().is_window_focused())
        {
            self.audio_preview.stop(&self.audio_device);
        }
        if changed || !track.is_some_and(|t| t.3) {
            self.audio_preview.stop_effect(&self.audio_device);
        }
        self.effect_audio.load(&self.project_controller, scope);
        if loading && let Some(Err(error)) = &self.effect_audio.result {
            self.set_status_left(format!("特效音轨读取失败：{error}"));
        }
        let Some((scope, viewport, state, true, loop_duration)) = track else {
            return;
        };
        let Some(Ok(info)) = &self.effect_audio.result else {
            return;
        };
        let controller = &self.project_controller;
        match self.audio_preview.sync_effect(
            &self.audio_device,
            viewport,
            state,
            loop_duration,
            &info.clip,
            || {
                controller
                    .audio_asset_session(scope)
                    .ok_or("特效音轨来源已变化")?
                    .authorize_asset_views(scope.project, &[scope.asset], scope.revision)
                    .map_err(|error| error.to_string())
            },
        ) {
            Ok(cursor) => {
                if let Some(effect) = self.editor_documents.active_effect_mut() {
                    effect.set_soundtrack_cursor(cursor);
                }
            }
            Err(error) => self.set_status_left(format!("特效音轨播放失败：{error}")),
        }
    }

    pub(super) fn sync_audio_inspector(&mut self) {
        let scope = self.audio_asset_version();
        let inspector = &mut self.audio_inspector;
        inspector.load(&self.project_controller, scope);
        let Some(scope) = scope else { return };
        let (name, details) = match &inspector.result {
            Some(Ok(info)) => {
                let meta = &info.clip.metadata;
                (
                    info.name.clone(),
                    format!(
                        "{}\n时长 {:.2} 秒 · {} Hz · {} 声道\n源文件 {:.1} KiB",
                        info.path,
                        meta.duration_seconds,
                        meta.sample_rate,
                        meta.channels,
                        info.encoded_bytes as f64 / 1024.,
                    ),
                )
            }
            Some(Err(error)) => (String::new(), format!("无法读取声音：{error}")),
            None => (String::new(), "正在读取声音…".into()),
        };
        for (key, value) in [
            ("editor.audio-name", name),
            ("editor.audio-details", details),
        ] {
            let value = UiValue::Text(value);
            if self.declarative.view_model().get(key) != Some(&value) {
                self.declarative.view_model_mut().insert(key.into(), value);
            }
        }
        let playing = self.audio_preview.asset() == Some(scope);
        let enabled =
            !self.application_run_ui.running() && matches!(&inspector.result, Some(Ok(_)));
        if let Some(id) = self.declarative.output().id("audio-asset-audition") {
            let label = if playing {
                "停止预览"
            } else {
                "播放预览"
            };
            let needs_update = self.declarative.runtime().scene().with_widget(id, |w| {
                let button = w.as_any().downcast_ref::<Button>().unwrap();
                button.is_enabled() != enabled || button.label() != label
            });
            if needs_update == Some(true) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        let button = w.as_any_mut().downcast_mut::<Button>().unwrap();
                        button.set_enabled(enabled);
                        button.set_label(label);
                    });
            }
        }
    }

    pub(super) fn handle_audio_inspector_action(&mut self, action: &UiAction) -> bool {
        if action.kind != UiActionKind::Activated
            || self.declarative.output().id("audio-asset-audition") != Some(action.source)
        {
            return false;
        }
        if let Some(scope) = self.audio_asset_version()
            && Some(scope) == self.audio_inspector.scope
            && !self.application_run_ui.running()
        {
            if self.audio_preview.asset() == Some(scope) {
                self.audio_preview.stop(&self.audio_device);
            } else if let Some(Ok(info)) = &self.audio_inspector.result {
                let result = self
                    .project_controller
                    .audio_asset_session(scope)
                    .ok_or("声音来源已变化".to_owned())
                    .and_then(|session| {
                        session
                            .authorize_asset_views(scope.project, &[scope.asset], scope.revision)
                            .map_err(|error| error.to_string())
                    })
                    .and_then(|()| {
                        self.audio_preview
                            .start_asset(&self.audio_device, scope, info.clip.clone())
                    });
                if let Err(error) = result {
                    self.show_project_message(
                        "audio-preview",
                        &error,
                        eui::MessageKind::Error,
                        false,
                    );
                    self.set_status_left(error);
                }
            }
            self.sync_audio_inspector();
        }
        true
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::command::ProjectSelection;
    use eui_components::{ProjectBrowserAction, ProjectExplorerAction};
    use eui_winit::{EuiApplication, PlatformCapabilities, PlatformKind};
    use math::Vec2;

    #[test]
    #[ignore = "requires a disposable project with a zero-time looping Blueprint cue and native sound device"]
    fn soundtrack_device_continues_through_slow_frames() {
        use crate::ui::scene_tests::particle_acceptance_tests::{pump, reopen_effect_project};
        let path = std::path::PathBuf::from(std::env::var_os("CELL_QA_EFFECT_PROJECT").unwrap());
        let id = std::env::var("CELL_QA_EFFECT_ID").unwrap().parse().unwrap();
        let mut app = reopen_effect_project(&path, id);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
        let (viewport, audio, duration, rate) = loop {
            pump(&mut app);
            let effect = app.editor_documents.active_effect().unwrap();
            if let Some(asset) = effect.particle_preview_asset()
                && let Some(state) = app.particle_workbench.logic.audio_at(0., asset.tick_rate)
            {
                assert!(
                    state.playing && state.looping,
                    "missing start cue: {state:?}"
                );
                break (
                    effect.viewport,
                    asset.preview_audio.unwrap(),
                    f64::from(asset.duration_ticks) / f64::from(asset.tick_rate),
                    asset.tick_rate,
                );
            }
            assert!(std::time::Instant::now() < deadline);
        };
        app.audio_preview.stop_effect(&app.audio_device);
        let scope = app
            .project_controller
            .audio_asset_version(audio.asset)
            .unwrap();
        let session = app.project_controller.audio_asset_session(scope).unwrap();
        let info = pollster::block_on(read_audio(session.clone(), scope)).unwrap();
        let meta = pollster::block_on(session.read_asset_metadata(
            scope.project,
            scope.asset,
            scope.revision,
        ))
        .unwrap();
        let blob = pollster::block_on(session.read_resource_blob(
            ProjectResourceBlobRequest {
                project: scope.project,
                asset: scope.asset,
                revision: meta.saved_revision.unwrap(),
                role: "content".into(),
                max_bytes: MAX_SOURCE_BYTES,
                expected_project_revision: Some(scope.revision),
            },
            OperationContext::default().with_budget(MAX_SOURCE_BYTES),
        ))
        .unwrap();
        assert!(blob.bytes.starts_with(b"RIFF"));
        if let Some(source) = std::env::var_os("CELL_QA_WAV") {
            assert!(blob.bytes == std::fs::read(source).unwrap());
        }
        eprintln!(
            "read {} source bytes, {:?}",
            blob.bytes.len(),
            info.clip.metadata
        );
        assert!((duration - info.clip.metadata.duration_seconds).abs() < 1e-6);
        let mut starts = 0;
        let mut phase = 0.;
        let mut elapsed = 0.;
        let mut wraps = 0;
        let mut first_sample = None;
        let deadline =
            std::time::Instant::now() + std::time::Duration::from_secs_f64(duration + 5.);
        let (device_seconds, wall_seconds) = loop {
            assert!(std::time::Instant::now() < deadline, "sound device stalled");
            let cursor = app
                .audio_preview
                .sync_effect(
                    &app.audio_device,
                    viewport,
                    app.particle_workbench.logic.audio_at(phase, rate).unwrap(),
                    Some(duration),
                    &info.clip,
                    || {
                        starts += 1;
                        Ok(())
                    },
                )
                .unwrap()
                .unwrap();
            if cursor < phase {
                wraps += 1;
            }
            elapsed += (cursor - phase).rem_euclid(duration);
            phase = cursor;
            // Compare matching cursor/time pairs, excluding device initialization
            // and the sleep after the last sample from the playback interval.
            if elapsed > 0. {
                let now = std::time::Instant::now();
                let (start, origin) = *first_sample.get_or_insert((now, elapsed));
                let wall = now.duration_since(start).as_secs_f64();
                if wall >= duration + 0.6 {
                    break (elapsed - origin, wall);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(127));
        };
        app.audio_preview.stop_effect(&app.audio_device);
        eprintln!(
            "device {device_seconds:.3}s, wall {wall_seconds:.3}s, starts {starts}, wraps {wraps}"
        );
        assert_eq!((starts, wraps), (1, 1));
        assert!((device_seconds - wall_seconds).abs() < 0.35);
    }

    #[test]
    fn selected_audio_asset_installs_its_declarative_inspector() {
        let root = tempfile::tempdir().unwrap();
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));
        app.project_controller
            .set_product_user_state_provider_for_test(root.path().join("user"));
        let outcome = app
            .project_controller
            .create_project(ProjectSelection::NativePath(
                root.path()
                    .join("Audio.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
        super::super::blueprint_tests::settle(&mut app, Some(outcome));
        let project = app.project_controller.current_project_id().unwrap();

        let mut bytes = b"RIFF".to_vec();
        bytes.extend(1636u32.to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(8000u32.to_le_bytes());
        bytes.extend(16000u32.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(1600u32.to_le_bytes());
        bytes.resize(1644, 0);

        let outcome = app.project_controller.import_selected_audio(
            crate::image_file_picker::SelectedImages {
                project,
                destination: cell_project::ProjectEntryRef::Project { id: project },
                files: vec![cell_project::ProjectImportFile {
                    name: "Tone.wav".into(),
                    bytes,
                }],
            },
        );
        super::super::blueprint_tests::settle(&mut app, Some(outcome));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let advance = |app: &mut CellEditor| {
            assert!(
                std::time::Instant::now() < deadline,
                "audio Inspector did not settle"
            );
            let size = Vec2::new(1440., 900.);
            let frame = app.update(&Default::default(), size);
            app.process_frame(frame, size);
            std::thread::yield_now();
        };
        let key = loop {
            if let Some(item) = app
                .project_controller
                .model()
                .items
                .iter()
                .find(|i| i.kind == ProjectExplorerItemKind::Audio)
            {
                break item.key.clone();
            }
            advance(&mut app);
        };
        app.handle_browser_action(ProjectBrowserAction::Explorer {
            source_id: "project".into(),
            action: ProjectExplorerAction::Select { key },
        });
        while app.audio_inspector.result.is_none() {
            advance(&mut app);
        }
        let result = app
            .audio_inspector
            .result
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap();
        assert_eq!(result.clip.metadata.sample_rate, 8000);
        assert_eq!(result.clip.metadata.channels, 1);
        assert_eq!(result.clip.metadata.duration_seconds, 0.1);
        let output = app.declarative.output();
        let scene = app.declarative.runtime().scene();
        assert_eq!(
            scene.with_widget(output.id("scene-properties-tabs").unwrap(), |w| {
                w.as_any()
                    .downcast_ref::<eui::TabView>()
                    .unwrap()
                    .active_key()
                    == Some("audio-asset")
            }),
            Some(true)
        );
        assert_eq!(
            scene.with_widget(output.id("audio-asset-audition").unwrap(), |w| {
                w.as_any()
                    .downcast_ref::<eui::Button>()
                    .unwrap()
                    .is_enabled()
            }),
            Some(true)
        );
        assert!(
            app.audio_preview.asset().is_none(),
            "selection must never autoplay"
        );
    }
}

impl AudioInspector {
    pub(super) fn effect_track(
        &self,
        scope: Option<AssetVersion>,
    ) -> (&str, Option<&Arc<AudioClip>>) {
        if scope.is_none() || self.scope != scope {
            return ("等待声音资源…", None);
        }
        match &self.result {
            Some(Ok(info)) => (&info.name, Some(&info.clip)),
            Some(Err(_)) => ("声音不可用", None),
            None => ("正在读取声音…", None),
        }
    }
}
