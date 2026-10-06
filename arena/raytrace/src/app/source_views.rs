use super::RaytraceApp;
use eui_winit::EuiApplication;
impl RaytraceApp {
    pub(super) fn rollback_source_choices(&mut self) {
        self.pending_model = None;
        self.requested_model = None;
        if let Some(applied) = self.applied_choices.clone() {
            self.loaded_model = applied.model.clone();
            self.selected_model = applied.model;
            self.selected_environment = applied.environment;
            self.stage = applied.stage;
            self.selected_scene = applied.selected_scene;
        } else {
            self.selected_scene = None;
        }
        self.scene_choices = self
            .source_views
            .as_ref()
            .map(|s| crate::source_camera::SceneChoices::Applied(s.clone()))
            .unwrap_or_default();
        if !self.stage.is_no_stage() && self.settings.shadow_catcher.is_some() {
            self.settings.shadow_catcher = None;
            self.reset_job();
        }
        self.populate_catalog();
        self.sync_view_controls();
        self.sync_source_views();
    }

    pub(super) fn sync_source_views(&mut self) {
        let mut scenes = vec![eui::SelectOption::new("default", "源文件默认场景")];
        scenes.extend(
            self.scene_choices
                .iter()
                .map(|s| eui::SelectOption::new(s.index.to_string(), s.name.clone())),
        );
        self.select(
            "source-scene",
            Some(scenes),
            &self
                .selected_scene
                .map(|i| i.to_string())
                .unwrap_or("default".into()),
        );
        if let Some(id) = self.ui.output().id("source-scene") {
            let enabled = self.pending_model.is_some()
                || (self.loaded_model == self.selected_model && self.frozen_model.is_some());
            self.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(select) = w.as_any_mut().downcast_mut::<eui::Select>() {
                        select.set_enabled(enabled);
                    }
                });
        }
        let mut cameras = vec![
            eui::SelectOption::new("fit", "适应模型"),
            eui::SelectOption::new("custom", "自定义视角"),
        ];
        if let Some(views) = &self.source_views {
            cameras.extend(views.cameras.iter().map(|c| {
                eui::SelectOption::new(c.key.clone(), c.name.clone())
                    .with_disabled(c.pose.is_none())
            }));
        }
        let key = self.selected_camera.clone();
        self.select("source-camera", Some(cameras), &key);
        self.set_text(
            "lab.camera",
            match self.camera.projection {
                crate::input::TraceProjection::Perspective => format!(
                    "透视 · {:.1}° · near {}",
                    self.camera.fov_y, self.camera.near
                ),
                crate::input::TraceProjection::Orthographic { half_height } => format!(
                    "正交 · 高度 {:.3} · near {}",
                    half_height * 2.,
                    self.camera.near
                ),
            },
        );
        if let Some(id) = self.ui.output().id("fov") {
            let enabled = self.camera.projection == crate::input::TraceProjection::Perspective;
            self.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(slider) = w.as_any_mut().downcast_mut::<eui::InputNumber>() {
                        slider.set_enabled(enabled);
                    }
                });
        }
    }
    pub(super) fn activate_source_camera(&mut self, key: &str) {
        let Some(prepared) = &self.prepared else {
            return;
        };
        let camera = if key == "fit" {
            Ok(prepared.default_camera())
        } else if key == "custom" {
            Ok(self.camera)
        } else {
            self.source_views
                .as_ref()
                .and_then(|s| s.cameras.iter().find(|c| c.key == key))
                .ok_or_else(|| "源相机不属于当前冻结导入".to_string())
                .and_then(|camera| crate::loader::source_trace_camera(camera, prepared.origin()))
        };
        match camera {
            Ok(camera) => {
                self.camera = camera;
                self.selected_camera = key.into();
                self.last_navigation = None;
                self.sync_view_controls();
                self.sync_source_views();
                self.reset_job();
            }
            Err(error) => {
                self.status(error);
                self.sync_source_views();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{AppliedChoices, ModelSource};
    use super::*;
    use crate::{
        catalog::AssetCatalog,
        loader::FrozenModel,
        source_camera::{SourceSceneChoice, SourceViewMetadata},
    };
    use std::{path::PathBuf, sync::Arc};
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
    fn candidate(label: &str) -> Arc<FrozenModel> {
        Arc::new(FrozenModel {
            path: PathBuf::from(label),
            receipt: crate::asset_prep::PreparationReceipt::fixture(label.as_bytes()),
            bytes: Arc::new(label.as_bytes().to_vec()),
            diagnostics: vec![],
        })
    }
    #[test]
    fn pending_scene_and_preset_do_not_reuse_an_unrelated_candidate() {
        let mut app = app();
        let frozen = candidate("applied");
        app.base = Some(Arc::new(crate::samples::cornell_box()));
        app.loaded_model = "custom".into();
        app.selected_model = "custom".into();
        app.frozen_model = Some(frozen.clone());
        app.source_views = Some(Arc::new(SourceViewMetadata {
            prepared_digest: db::BlobId::for_bytes(b"applied"),
            import_snapshot_digest: db::BlobId::for_bytes(b"applied"),
            selected_scene: 0,
            scenes: vec![],
            cameras: vec![],
        }));
        app.selected_scene = Some(1);
        assert!(
            matches!(app.model_source().unwrap(), ModelSource::Frozen(model) if Arc::ptr_eq(&model,&frozen))
        );
        app.pending_model = Some(candidate("unapplied"));
        app.preset("cornell");
        assert!(app.pending_model.is_none());
        assert_eq!(app.selected_scene, None);
        assert!(matches!(app.model_source().unwrap(), ModelSource::Cornell));
        app.execute("cancel");
    }
    #[test]
    fn cancelling_a_finished_ambiguous_candidate_restores_applied_scene_labels() {
        let mut app = app();
        app.applied_choices = Some(AppliedChoices {
            model: "custom".into(),
            environment: "original".into(),
            stage: Default::default(),
            selected_scene: Some(0),
        });
        app.source_views = Some(Arc::new(SourceViewMetadata {
            prepared_digest: db::BlobId::for_bytes(b"a"),
            import_snapshot_digest: db::BlobId::for_bytes(b"a"),
            selected_scene: 0,
            scenes: vec![SourceSceneChoice {
                index: 0,
                name: "Applied scene".into(),
            }],
            cameras: vec![],
        }));
        app.frozen_model = Some(candidate("applied"));
        let base = Arc::new(crate::samples::cornell_box());
        app.base = Some(base.clone());
        app.loaded_model.clear();
        app.pending_model = Some(candidate("unapplied"));
        app.requested_model = Some(ModelSource::Frozen(candidate("unapplied")));
        app.selected_model = "new model".into();
        app.selected_scene = Some(2);
        app.scene_choices =
            crate::source_camera::SceneChoices::Pending(Arc::new(vec![SourceSceneChoice {
                index: 2,
                name: "Foreign scene".into(),
            }]));
        app.execute("cancel");
        assert_eq!(app.selected_model, "custom");
        assert_eq!(app.loaded_model, "custom");
        assert!(
            matches!(app.model_source().unwrap(), ModelSource::Existing(model) if Arc::ptr_eq(&model,&base))
        );
        assert_eq!(app.selected_scene, Some(0));
        assert_eq!(app.scene_choices.len(), 1);
        assert_eq!(app.scene_choices[0].name, "Applied scene");
        assert!(app.pending_model.is_none());
    }
    #[test]
    fn orthographic_zoom_and_top_camera_pan_change_the_visible_projection() {
        let mut app = app();
        app.camera = crate::input::TraceCamera {
            position: [0., 3., 0.],
            target: [0.; 3],
            up: [0., 0., -1.],
            projection: crate::input::TraceProjection::Orthographic { half_height: 2. },
            ..Default::default()
        };
        app.navigate(eui_components::ViewportIntent::Pan(math::Vec2::new(
            10., 20.,
        )));
        assert_ne!(app.camera.target, [0.; 3]);
        let pose = app.camera.position;
        app.navigate(eui_components::ViewportIntent::Zoom(math::Vec2::new(
            0., 100.,
        )));
        assert_eq!(app.camera.position, pose);
        assert!(
            matches!(app.camera.projection,crate::input::TraceProjection::Orthographic { half_height } if half_height<2.)
        );
    }
    #[test]
    fn source_fov_outside_the_old_slider_range_is_displayed_without_clamping() {
        let mut app = app();
        let id = app.ui.output().id("fov").unwrap();
        for fov in [3., 120.25] {
            app.camera.fov_y = fov;
            app.sync_view_controls();
            assert_eq!(
                app.runtime().scene().with_widget(id, |w| w
                    .as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .value()),
                Some(fov as f64)
            );
        }
    }
}
