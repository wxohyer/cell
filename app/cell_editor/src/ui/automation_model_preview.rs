//! View-only Model Browser & Path Tracing automation observation and control.
//! All controls route through the same `ModelDocument` handlers used by the GUI sidebar
//! and never mutate Project author documents, Revision, or Undo history.
#[cfg(all(unix, not(target_arch = "wasm32")))]
use super::{CellEditor, EditorKind};
#[cfg(all(unix, not(target_arch = "wasm32")))]
use crate::automation::{
    BridgeError, Reply,
    model_preview_protocol::{
        ModelControlTab, ModelPreviewAction, ModelSkyField, ModelStageField, ModelTraceBackground,
        ModelTraceClampIndirect, ModelTraceDenoiseMode, ModelTraceDiagnostic, ModelTraceDisplay,
        ModelTraceSampling,
    },
};
#[cfg(all(unix, not(target_arch = "wasm32")))]
use asset_preview::model_controls::{ControlTab, ModelControlAction, StageField, TraceField};
#[cfg(all(unix, not(target_arch = "wasm32")))]
use asset_preview::model_lighting::{SKY_PRESET, SkyField};
#[cfg(all(unix, not(target_arch = "wasm32")))]
use serde_json::json;

#[cfg(all(unix, not(target_arch = "wasm32")))]
fn model_tab_from_control(tab: ControlTab) -> ModelControlTab {
    match tab {
        ControlTab::Ray => ModelControlTab::Ray,
        ControlTab::Light => ModelControlTab::Light,
        ControlTab::Material => ModelControlTab::Material,
        ControlTab::Stage => ModelControlTab::Stage,
        ControlTab::Camera => ModelControlTab::Camera,
        ControlTab::Animation => ModelControlTab::Animation,
    }
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
fn model_tab_into_control(tab: ModelControlTab) -> ControlTab {
    match tab {
        ModelControlTab::Ray => ControlTab::Ray,
        ModelControlTab::Light => ControlTab::Light,
        ModelControlTab::Material => ControlTab::Material,
        ModelControlTab::Stage => ControlTab::Stage,
        ModelControlTab::Camera => ControlTab::Camera,
        ModelControlTab::Animation => ControlTab::Animation,
    }
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
fn stage_field_into_control(field: ModelStageField) -> StageField {
    match field {
        ModelStageField::Width => StageField::Width,
        ModelStageField::Depth => StageField::Depth,
        ModelStageField::Height => StageField::Height,
        ModelStageField::Diameter => StageField::Diameter,
        ModelStageField::Radius => StageField::Radius,
        ModelStageField::WallHeight => StageField::WallHeight,
        ModelStageField::WallDistance => StageField::WallDistance,
        ModelStageField::Rotation => StageField::Rotation,
        ModelStageField::StepInset => StageField::StepInset,
        ModelStageField::SweepRadius => StageField::SweepRadius,
        ModelStageField::RingDiameter => StageField::RingDiameter,
        ModelStageField::Thickness => StageField::Thickness,
        ModelStageField::ArchWidth => StageField::ArchWidth,
        ModelStageField::ArchHeight => StageField::ArchHeight,
    }
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
impl CellEditor {
    pub(super) fn model_preview_observe(&mut self, expected_asset: Option<db::AssetId>) -> Reply {
        let Some((asset, EditorKind::Model)) = self.project_controller.active_document() else {
            return Err(BridgeError::unsupported("活动文档不是模型浏览器"));
        };
        if expected_asset.is_some_and(|expected| expected != asset) {
            return Err(BridgeError::new(
                "instance_changed",
                "请求的模型资产不是当前活动的模型预览文档",
            ));
        }
        let model = self
            .editor_documents
            .active_model_mut()
            .ok_or_else(|| BridgeError::unsupported("当前模型预览文档不可用"))?;
        let state = model.control_state();
        let (trace_active, trace_paused, trace_cancelled, progress, render_size, trace_status) =
            model.trace_status_snapshot();
        let (exposure, rotation_degrees, intensity) = model.lighting_values();
        let camera = model.camera_summary();
        let available_modes = model.available_viewport_modes();
        let viewport_mode = model.viewport_mode();
        let mesh_loaded = model.has_loaded_mesh();
        let ray_tracing_preference = model.trace_preference_enabled();
        #[cfg(feature = "pathtrace")]
        let final_denoise_available = asset_preview::trace_recipe_preview::model_oidn_available();
        #[cfg(not(feature = "pathtrace"))]
        let final_denoise_available = false;
        let stage_parameters: std::collections::BTreeMap<_, _> = ModelStageField::ALL
            .into_iter()
            .filter_map(|field| {
                state
                    .stage_parameter(stage_field_into_control(field))
                    .map(|value| (field, value))
            })
            .collect();
        let procedural_sky = (state.light == SKY_PRESET).then(|| {
            json!({
                "elevation": state.sky.get(SkyField::Elevation),
                "size": state.sky.get(SkyField::Size),
                "sun": state.sky.get(SkyField::Sun),
                "sky": state.sky.get(SkyField::Sky),
                "haze": state.sky.get(SkyField::Haze),
                "warmth": state.sky.get(SkyField::Warmth),
                "ground": state.sky.get(SkyField::Ground),
            })
        });

        Ok(json!({
            "observation_kind": "model_preview_view_state",
            "author_content_modified": false,
            "asset": asset,
            "mesh_loaded": mesh_loaded,
            "viewport_mode": viewport_mode,
            "available_viewport_modes": available_modes,
            "control_tab": model_tab_from_control(state.tab),
            "ray_tracing_preference": ray_tracing_preference,
            "pathtrace_compiled": cfg!(feature = "pathtrace"),
            "camera": {
                "fov": camera[0],
                "yaw": camera[1],
                "pitch": camera[2],
                "distance": camera[3],
                "height": camera[4],
            },
            "lighting": {
                "preset": state.light,
                "studio_fill": state.studio_fill,
                "exposure": exposure,
                "rotation_degrees": rotation_degrees,
                "intensity": intensity,
                "hdr_name": state.hdr_name,
                "procedural_sky": procedural_sky,
                "sky_pending": model.sky_pending(),
            },
            "stage": {
                "preset": state.stage,
                "parameters": stage_parameters,
            },
            "trace": {
                "active": trace_active,
                "paused": trace_paused,
                "cancelled": trace_cancelled,
                "status": trace_status,
                "samples_completed": progress.0,
                "samples_target": progress.1,
                "render_size": render_size,
                "final_denoise_available": final_denoise_available,
                "settings": {
                    "samples": state.trace_samples(),
                    "bounces": state.trace_bounces,
                    "scale": state.trace_scale(),
                    "batch_pixels": state.trace_batch_pixels(),
                    "display": ModelTraceDisplay::from_choice(state.trace_choice(TraceField::Display)),
                    "sampling": ModelTraceSampling::from_choice(state.trace_choice(TraceField::Sampling)),
                    "diagnostic": ModelTraceDiagnostic::from_choice(state.trace_choice(TraceField::Diagnostic)),
                    "denoise": ModelTraceDenoiseMode::from_choice(state.trace_choice(TraceField::Denoise)),
                    "final_denoise": state.trace_choice(TraceField::FinalDenoise) == 1,
                    "filter_glossy": state.trace_filter_glossy,
                    "clamp_indirect": ModelTraceClampIndirect::from_choice(state.trace_choice(TraceField::ClampIndirect)),
                    "clamp_indirect_value": state.trace_clamp_indirect(),
                    "background": ModelTraceBackground::from_choice(state.trace_choice(TraceField::Background)),
                },
            },
        }))
    }

    pub(super) fn model_preview_control(
        &mut self,
        asset: db::AssetId,
        action: ModelPreviewAction,
    ) -> Reply {
        action.validate()?;
        if self.project_controller.active_document() != Some((asset, EditorKind::Model)) {
            return Err(BridgeError::unsupported(
                "请求的模型资产不是当前活动的模型浏览器文档",
            ));
        }

        match action {
            ModelPreviewAction::SetRayTracingPreference { enabled } => {
                #[cfg(feature = "pathtrace")]
                {
                    if self
                        .project_controller
                        .set_model_preview_ray_tracing_enabled(enabled)
                    {
                        self.editor_documents.sync_model_rendering_preference(
                            &mut self.declarative,
                            &mut self.project_controller,
                        );
                    }
                    self.sync_model_controls();
                }
                #[cfg(not(feature = "pathtrace"))]
                {
                    let _ = enabled;
                    return Err(BridgeError::unsupported("当前构建未启用 pathtrace 特性"));
                }
            }
            ModelPreviewAction::SetViewportMode { mode } => {
                let model = self
                    .editor_documents
                    .active_model_mut()
                    .ok_or_else(|| BridgeError::unsupported("当前模型预览文档不可用"))?;
                model
                    .set_viewport_mode_by_key(
                        &mut self.declarative,
                        &mut self.project_controller,
                        asset,
                        mode.as_key(),
                    )
                    .map_err(|message| BridgeError::new("view_blocked", message))?;
                self.sync_model_controls();
            }
            other => {
                let control_action = match other {
                    ModelPreviewAction::SetControlTab { tab } => {
                        ModelControlAction::Tab(model_tab_into_control(tab))
                    }
                    ModelPreviewAction::SetTraceDenoise { mode } => {
                        ModelControlAction::TraceChoice(TraceField::Denoise, mode.choice_index())
                    }
                    ModelPreviewAction::SetTraceFinalDenoise { enabled } => {
                        ModelControlAction::TraceChoice(
                            TraceField::FinalDenoise,
                            usize::from(enabled),
                        )
                    }
                    ModelPreviewAction::SetTraceFilterGlossy { value } => {
                        ModelControlAction::TraceFilterGlossy(value)
                    }
                    ModelPreviewAction::SetTraceClampIndirect { mode } => {
                        ModelControlAction::TraceChoice(
                            TraceField::ClampIndirect,
                            mode.choice_index(),
                        )
                    }
                    ModelPreviewAction::SetTraceSampling { mode } => {
                        ModelControlAction::TraceChoice(TraceField::Sampling, mode.choice_index())
                    }
                    ModelPreviewAction::SetTraceSamples { samples } => {
                        let index =
                            ModelPreviewAction::samples_choice_index(samples).ok_or_else(|| {
                                BridgeError::new(
                                    "invalid_request",
                                    "samples must be one of 16, 64, 256, or 1024",
                                )
                            })?;
                        ModelControlAction::TraceChoice(TraceField::Samples, index)
                    }
                    ModelPreviewAction::SetTraceBounces { bounces } => {
                        ModelControlAction::TraceBounces(bounces)
                    }
                    ModelPreviewAction::SetTraceScale { preset } => {
                        ModelControlAction::TraceChoice(TraceField::Scale, preset.choice_index())
                    }
                    ModelPreviewAction::SetTraceBatch { preset } => {
                        ModelControlAction::TraceChoice(TraceField::Batch, preset.choice_index())
                    }
                    ModelPreviewAction::SetTraceDisplay { mode } => {
                        ModelControlAction::TraceChoice(TraceField::Display, mode.choice_index())
                    }
                    ModelPreviewAction::SetTraceDiagnostic { mode } => {
                        ModelControlAction::TraceChoice(TraceField::Diagnostic, mode.choice_index())
                    }
                    ModelPreviewAction::SetTraceBackground { mode } => {
                        ModelControlAction::TraceChoice(TraceField::Background, mode.choice_index())
                    }
                    ModelPreviewAction::TracePauseToggle => ModelControlAction::TracePause,
                    ModelPreviewAction::TraceCancel => ModelControlAction::TraceCancel,
                    ModelPreviewAction::SetExposure { value } => {
                        ModelControlAction::Exposure(value)
                    }
                    ModelPreviewAction::SetEnvironmentRotation { degrees } => {
                        ModelControlAction::Rotation(degrees)
                    }
                    ModelPreviewAction::SetEnvironmentIntensity { value } => {
                        ModelControlAction::Intensity(value)
                    }
                    ModelPreviewAction::ResetLighting => ModelControlAction::ResetLighting,
                    ModelPreviewAction::SetStudioFill { value } => {
                        ModelControlAction::StudioFill(value)
                    }
                    ModelPreviewAction::SetProceduralSky { field, value } => {
                        let field = match field {
                            ModelSkyField::Elevation => SkyField::Elevation,
                            ModelSkyField::Size => SkyField::Size,
                            ModelSkyField::Sun => SkyField::Sun,
                            ModelSkyField::Sky => SkyField::Sky,
                            ModelSkyField::Haze => SkyField::Haze,
                            ModelSkyField::Warmth => SkyField::Warmth,
                            ModelSkyField::Ground => SkyField::Ground,
                        };
                        ModelControlAction::Sky(field, value)
                    }
                    ModelPreviewAction::SetLightPreset { index } => {
                        ModelControlAction::Light(index)
                    }
                    ModelPreviewAction::SetStagePreset { index } => {
                        ModelControlAction::Stage(index)
                    }
                    ModelPreviewAction::SetStageParameter { field, value } => {
                        ModelControlAction::StageParameter(stage_field_into_control(field), value)
                    }
                    ModelPreviewAction::ResetStage {} => ModelControlAction::ResetStage,
                    ModelPreviewAction::SetCameraPreset { preset } => {
                        ModelControlAction::CameraPreset(preset.index())
                    }
                    ModelPreviewAction::ResetCamera => ModelControlAction::ResetCamera,
                    ModelPreviewAction::SetViewportMode { .. }
                    | ModelPreviewAction::SetRayTracingPreference { .. } => unreachable!(),
                };
                if !self.apply_model_control_intent(asset, control_action) {
                    return Err(BridgeError::new(
                        "view_blocked",
                        "模型预览控制动作未生效（模型尚未就绪或当前模式不支持）",
                    ));
                }
            }
        }
        self.model_preview_observe(Some(asset))
    }
}

#[cfg(all(test, unix, not(target_arch = "wasm32")))]
mod tests {
    use super::super::blueprint_tests::settle;
    use super::super::*;
    use crate::automation::ViewIntent;
    use crate::automation::model_preview_protocol::{
        ModelCameraPreset, ModelControlTab, ModelPreviewAction, ModelStageField,
        ModelTraceClampIndirect, ModelTraceDenoiseMode, ModelTraceSampling, ModelViewportMode,
    };
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use eui_winit::PlatformKind;
    use std::time::{Duration, Instant};

    const SIZE: Vec2 = Vec2::new(1440., 1000.);

    fn pump(app: &mut CellEditor) {
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
    }

    fn model_fixture() -> (tempfile::TempDir, CellEditor, db::AssetId) {
        let directory = tempfile::tempdir().unwrap();
        let project_path = directory.path().join("model-automation.cell");
        let user_state = directory.path().join("user-state");
        let asset = {
            let mut setup = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
                PlatformKind::Windows,
            ));
            setup
                .project_controller
                .set_user_state_root_for_test(user_state.clone());
            let created = setup
                .project_controller
                .create_project(ProjectSelection::NativePath(
                    project_path.to_string_lossy().into_owned(),
                ));
            settle(&mut setup, Some(created));
            let imported = setup.project_controller.scene_import_glb(
                crate::model_preview_fixtures::animated_fixture(),
                "AutomationModel.glb".into(),
            );
            settle(&mut setup, Some(imported));
            let drain_deadline = Instant::now() + Duration::from_secs(30);
            let asset = loop {
                if let Some(outcome) = setup.project_controller.poll_async() {
                    assert!(outcome.error_code.is_none(), "{outcome:?}");
                    setup.apply_project_outcome(outcome);
                }
                pump(&mut setup);
                let doc_settled = setup
                    .project_controller
                    .automation_session()
                    .and_then(|session| session.document_session().and_then(|d| d.state().ok()))
                    .is_none_or(|state| {
                        !state.save_in_flight && state.recovery_synced >= state.author
                    });
                if doc_settled
                    && !setup.project_controller.has_pending_publication()
                    && !setup.project_controller.has_pending_operation()
                    && let Ok(catalog) = setup.project_controller.current_catalog_for_test()
                    && let Some(asset) = catalog.assets.values().find_map(|record| {
                        (record.kind == db::AssetKind::Model).then_some(record.id)
                    })
                {
                    break asset;
                }
                assert!(
                    Instant::now() < drain_deadline,
                    "imported glTF model catalog did not settle"
                );
                std::thread::sleep(Duration::from_millis(1));
            };
            let needs_save = setup
                .project_controller
                .automation_session()
                .and_then(|session| session.document_session().and_then(|d| d.state().ok()))
                .is_some_and(|state| state.dirty);
            if needs_save {
                let saved = setup.project_controller.save_project();
                settle(&mut setup, Some(saved));
                while setup
                    .project_controller
                    .automation_session()
                    .and_then(|session| session.document_session().and_then(|d| d.state().ok()))
                    .is_some_and(|state| state.save_in_flight || state.dirty)
                {
                    if let Some(outcome) = setup.project_controller.poll_async() {
                        assert!(outcome.error_code.is_none(), "{outcome:?}");
                        setup.apply_project_outcome(outcome);
                    }
                    pump(&mut setup);
                    assert!(Instant::now() < drain_deadline, "save did not flush");
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            asset
        };

        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));
        app.project_controller
            .set_user_state_root_for_test(user_state);
        let opened = app.project_controller.open_project_path_with_access(
            &project_path,
            "AutomationModel",
            cell_project::ProjectAccessMode::Writable,
        );
        settle(&mut app, Some(opened));
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(outcome) = app.project_controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                app.apply_project_outcome(outcome);
            }
            pump(&mut app);
            if app.project_controller.current_catalog_for_test().is_ok() {
                break;
            }
            assert!(Instant::now() < deadline, "reopened catalog did not index");
            std::thread::sleep(Duration::from_millis(1));
        }
        app.handle_browser_action(ProjectBrowserAction::Explorer {
            source_id: "project".into(),
            action: ProjectExplorerAction::OpenPinned {
                key: asset.to_string(),
            },
        });
        loop {
            if let Some(outcome) = app.project_controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                app.apply_project_outcome(outcome);
            }
            app.refresh_scene_ui();
            pump(&mut app);
            assert!(
                app.project_controller.model_preview_error(asset).is_none(),
                "{:?}",
                app.project_controller.model_preview_error(asset)
            );
            if app.project_controller.active_document() == Some((asset, EditorKind::Model))
                && app.editor_documents.model_preview_ready(asset)
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Model fixture did not load: active={:?} data={} ready={}",
                app.project_controller.active_document(),
                app.project_controller.model_preview_data(asset).is_some(),
                app.editor_documents.model_preview_ready(asset),
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        (directory, app, asset)
    }

    #[test]
    fn stage_controls_observe_only_applicable_parameters_and_reset_without_author_writes() {
        let (_dir, mut app, asset) = model_fixture();
        let session = app.project_controller.automation_session().unwrap();
        let revision = session.current_project_revision().unwrap();
        let history = session.history_state().unwrap();
        let cursor = session.author_cursor().unwrap();
        let mut control =
            |action| app.automation_view_intent(ViewIntent::ModelPreviewControl { asset, action });
        let plane = control(ModelPreviewAction::SetStagePreset { index: 1 }).unwrap();
        assert_eq!(plane["stage"]["preset"], 1);
        assert!(plane["stage"]["parameters"].get("arch_height").is_none());
        let adjust = ModelPreviewAction::SetStageParameter {
            field: ModelStageField::ArchHeight,
            value: 2.5,
        };
        assert_eq!(control(adjust.clone()).unwrap_err().code, "view_blocked");
        let arch = control(ModelPreviewAction::SetStagePreset { index: 8 }).unwrap();
        assert_eq!(arch["stage"]["preset"], 8);
        assert!(arch["stage"]["parameters"]["arch_height"].is_number());
        let updated = control(adjust).unwrap();
        assert_eq!(updated["stage"]["parameters"]["arch_height"], 2.5);
        let reset = control(ModelPreviewAction::ResetStage {}).unwrap();
        assert_eq!(reset["stage"], arch["stage"]);
        assert_eq!(reset["author_content_modified"], false);
        assert_eq!(session.current_project_revision().unwrap(), revision);
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(session.author_cursor().unwrap(), cursor);
    }

    #[test]
    fn model_preview_observe_and_control_update_trace_denoiser_without_author_writes() {
        let (_dir, mut app, asset) = model_fixture();
        let session = app.project_controller.automation_session().unwrap();
        let revision_before = session.current_project_revision().unwrap();
        let history_before = session.history_state().unwrap();
        let cursor_before = session.author_cursor().unwrap();

        let initial = app
            .automation_view_intent(ViewIntent::ModelPreviewObserve { asset: None })
            .unwrap();
        assert_eq!(initial["observation_kind"], "model_preview_view_state");
        assert_eq!(initial["author_content_modified"], false);
        assert_eq!(initial["asset"], serde_json::json!(asset));
        assert_eq!(initial["mesh_loaded"], true);
        assert_eq!(initial["viewport_mode"], "material");
        assert_eq!(initial["trace"]["settings"]["denoise"], "standard");
        assert_eq!(initial["trace"]["settings"]["final_denoise"], true);
        assert_eq!(initial["trace"]["final_denoise_available"], false);
        assert_eq!(initial["trace"]["settings"]["sampling"], "sobol");
        assert_eq!(initial["trace"]["settings"]["clamp_indirect"], "standard");
        assert_eq!(initial["trace"]["settings"]["clamp_indirect_value"], 10.0);
        assert!(
            (initial["trace"]["settings"]["filter_glossy"]
                .as_f64()
                .unwrap()
                - 0.5)
                .abs()
                < 1e-4
        );

        // Wrong asset is rejected cleanly.
        let foreign_asset: db::AssetId = SystemIdGenerator.generate();
        assert_eq!(
            app.automation_view_intent(ViewIntent::ModelPreviewObserve {
                asset: Some(foreign_asset),
            })
            .unwrap_err()
            .code,
            "instance_changed"
        );
        assert_eq!(
            app.automation_view_intent(ViewIntent::ModelPreviewControl {
                asset: foreign_asset,
                action: ModelPreviewAction::ResetCamera,
            })
            .unwrap_err()
            .code,
            "unsupported"
        );

        // Enable ray tracing preference and switch viewport to trace mode (when pathtrace compiled).
        #[cfg(feature = "pathtrace")]
        {
            let enabled = app
                .automation_view_intent(ViewIntent::ModelPreviewControl {
                    asset,
                    action: ModelPreviewAction::SetRayTracingPreference { enabled: true },
                })
                .unwrap();
            assert_eq!(enabled["ray_tracing_preference"], true);
            assert!(
                enabled["available_viewport_modes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|m| m == "trace")
            );

            let traced = app
                .automation_view_intent(ViewIntent::ModelPreviewControl {
                    asset,
                    action: ModelPreviewAction::SetViewportMode {
                        mode: ModelViewportMode::Trace,
                    },
                })
                .unwrap();
            assert_eq!(traced["viewport_mode"], "trace");
            assert_eq!(traced["control_tab"], "ray");
            assert_eq!(traced["trace"]["active"], true);
        }

        // Control real-time GPU À-Trous denoiser and anti-noise parameters.
        let denoised = app
            .automation_view_intent(ViewIntent::ModelPreviewControl {
                asset,
                action: ModelPreviewAction::SetTraceDenoise {
                    mode: ModelTraceDenoiseMode::Strong,
                },
            })
            .unwrap();
        assert_eq!(denoised["trace"]["settings"]["denoise"], "strong");

        for enabled in [false, true] {
            let result = app
                .automation_view_intent(ViewIntent::ModelPreviewControl {
                    asset,
                    action: ModelPreviewAction::SetTraceFinalDenoise { enabled },
                })
                .unwrap();
            assert_eq!(result["trace"]["settings"]["final_denoise"], enabled);
            assert_eq!(result["trace"]["settings"]["denoise"], "strong");
            assert_eq!(result["trace"]["final_denoise_available"], false);
            assert_eq!(result["author_content_modified"], false);
        }

        let glossy = app
            .automation_view_intent(ViewIntent::ModelPreviewControl {
                asset,
                action: ModelPreviewAction::SetTraceFilterGlossy { value: 0.25 },
            })
            .unwrap();
        assert!(
            (glossy["trace"]["settings"]["filter_glossy"]
                .as_f64()
                .unwrap()
                - 0.25)
                .abs()
                < 1e-4
        );

        let clamped = app
            .automation_view_intent(ViewIntent::ModelPreviewControl {
                asset,
                action: ModelPreviewAction::SetTraceClampIndirect {
                    mode: ModelTraceClampIndirect::Strong,
                },
            })
            .unwrap();
        assert_eq!(clamped["trace"]["settings"]["clamp_indirect"], "strong");
        assert_eq!(clamped["trace"]["settings"]["clamp_indirect_value"], 5.0);

        let sampled = app
            .automation_view_intent(ViewIntent::ModelPreviewControl {
                asset,
                action: ModelPreviewAction::SetTraceSampling {
                    mode: ModelTraceSampling::Pcg,
                },
            })
            .unwrap();
        assert_eq!(sampled["trace"]["settings"]["sampling"], "pcg");

        let tab_and_cam = app
            .automation_view_intent(ViewIntent::ModelPreviewControl {
                asset,
                action: ModelPreviewAction::SetControlTab {
                    tab: ModelControlTab::Camera,
                },
            })
            .unwrap();
        assert_eq!(tab_and_cam["control_tab"], "camera");

        let preset = app
            .automation_view_intent(ViewIntent::ModelPreviewControl {
                asset,
                action: ModelPreviewAction::SetCameraPreset {
                    preset: ModelCameraPreset::ThreeQuarter,
                },
            })
            .unwrap();
        assert_eq!(preset["author_content_modified"], false);

        // Verify zero author mutations: Revision, History, and AuthorCursor remain identical.
        assert_eq!(session.current_project_revision().unwrap(), revision_before);
        assert_eq!(session.history_state().unwrap(), history_before);
        assert_eq!(session.author_cursor().unwrap(), cursor_before);
    }
}
