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
            self.texture_edge = applied.texture_edge;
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

    /// Camera locators are prepared-snapshot qualified. Rebind only an unchanged
    /// source/node/pose/projection; otherwise preserve the current pose as Custom.
    pub(super) fn requalify_camera_selection(
        &mut self,
        next: Option<&crate::source_camera::SourceViewMetadata>,
        frozen: Option<&crate::loader::FrozenModel>,
    ) {
        if matches!(self.selected_camera.as_str(), "fit" | "custom") {
            return;
        }
        if next.is_some_and(|views| views.cameras.iter().any(|c| c.key == self.selected_camera)) {
            return;
        }
        let replacement = (|| {
            let old_frozen = self.frozen_model.as_ref()?;
            let new_frozen = frozen?;
            if old_frozen.receipt.source_sha256 != new_frozen.receipt.source_sha256 {
                return None;
            }
            let old = self.source_views.as_ref()?;
            let next = next?;
            if old.selected_scene != next.selected_scene {
                return None;
            }
            let camera = old.cameras.iter().find(|c| c.key == self.selected_camera)?;
            next.cameras
                .iter()
                .find(|c| {
                    c.source_node == camera.source_node
                        && c.pose == camera.pose
                        && c.projection == camera.projection
                        && c.unavailable_reason.is_none()
                })
                .map(|c| c.key.clone())
        })();
        self.selected_camera = replacement.unwrap_or_else(|| "custom".into());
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
                || (self.loaded_model == self.selected_model
                    && self
                        .frozen_model
                        .as_ref()
                        .is_some_and(|m| m.receipt.texture_edge == self.texture_edge));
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
    fn texture_quality_camera_requalifies_same_source_node_and_falls_back_to_custom() {
        use crate::source_camera::{SourceCamera, SourceCameraPose, SourceProjection};
        let mut app = app();
        let old = candidate("source.glb");
        let camera = SourceCamera {
            key: "old:scene/0/node/3".into(),
            name: "Camera".into(),
            node: cell_3d::asset::LocalId::new("camera").unwrap(),
            source_node: 3,
            projection: SourceProjection::Perspective {
                yfov_radians: 1.,
                aspect_ratio: None,
                znear: 0.1,
                zfar: None,
            },
            world: math::core::Affine3d::IDENTITY,
            pose: Some(SourceCameraPose {
                position: [0., 0., 3.],
                forward: [0., 0., -1.],
                up: [0., 1., 0.],
            }),
            unavailable_reason: None,
        };
        let views = SourceViewMetadata {
            prepared_digest: old.receipt.prepared_sha256,
            import_snapshot_digest: old.receipt.prepared_sha256,
            selected_scene: 0,
            scenes: vec![],
            cameras: vec![camera.clone()],
        };
        app.frozen_model = Some(old.clone());
        app.source_views = Some(Arc::new(views.clone()));
        app.selected_camera = camera.key.clone();
        let mut next = views;
        next.cameras[0].key = "new:scene/0/node/3".into();
        app.requalify_camera_selection(Some(&next), Some(&old));
        assert_eq!(app.selected_camera, next.cameras[0].key);
        assert_eq!(app.camera, crate::input::TraceCamera::default());
        app.selected_camera = camera.key.clone();
        next.cameras[0].pose.as_mut().unwrap().position[0] = 1.;
        app.requalify_camera_selection(Some(&next), Some(&old));
        assert_eq!(app.selected_camera, "custom");
        app.selected_camera = camera.key;
        app.requalify_camera_selection(Some(&next), Some(&candidate("changed-source")));
        assert_eq!(app.selected_camera, "custom");
    }
    #[test]
    fn texture_quality_selection_reopens_source_and_cancel_or_failure_restores_applied_quality() {
        use super::super::{LoadEvent, Loading};
        use eui::{UiAction, UiActionKind, UiActionValue, UiSelectionKey};
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            mpsc,
        };
        let mut app = app();
        let frozen = candidate("applied.glb");
        let base = Arc::new(crate::samples::cornell_box());
        app.base = Some(base.clone());
        app.frozen_model = Some(frozen.clone());
        app.loaded_model = "custom".into();
        app.selected_model = "custom".into();
        app.selected_environment = "none".into();
        app.custom_model = Some(frozen.path.clone());
        app.applied_choices = Some(AppliedChoices {
            texture_edge: 512,
            model: "custom".into(),
            environment: "none".into(),
            stage: Default::default(),
            selected_scene: None,
        });
        let camera = app.camera;
        let action = |app: &RaytraceApp, edge: &str| {
            UiAction::new(
                app.ui.output().id("texture-quality").unwrap(),
                UiActionKind::SelectionChanged,
            )
            .with_value(UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(edge.into())),
                index: 0,
            })
        };
        for edge in ["1024", "2048", "0"] {
            let (_sender, receiver) = mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            app.loading = Some(Loading {
                receiver,
                cancel: cancel.clone(),
            });
            app.adjust(&action(&app, edge));
            assert_eq!(app.texture_edge, edge.parse::<u32>().unwrap());
            assert!(cancel.load(Ordering::Acquire));
            assert!(
                matches!(&app.next_source.as_ref().unwrap().model, ModelSource::File(path) if *path == frozen.path)
            );
            assert_eq!(
                app.next_source.as_ref().unwrap().texture_edge,
                app.texture_edge
            );
            assert!(Arc::ptr_eq(app.base.as_ref().unwrap(), &base));
            assert_eq!(app.camera, camera);
            app.execute("cancel");
            assert_eq!(app.texture_edge, 512);
            assert!(app.next_source.is_none());
            app.loading = None;
        }
        let (_sender, receiver) = mpsc::channel();
        app.loading = Some(Loading {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        app.adjust(&action(&app, "1024"));
        app.next_source = None;
        let (sender, receiver) = mpsc::channel();
        sender
            .send((
                app.generation,
                LoadEvent::Finished(Err("texture budget rejected".into())),
            ))
            .unwrap();
        app.loading = Some(Loading {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        app.pump_load();
        assert_eq!(app.texture_edge, 512);
        assert!(Arc::ptr_eq(app.base.as_ref().unwrap(), &base));
        assert!(Arc::ptr_eq(app.frozen_model.as_ref().unwrap(), &frozen));
        assert_eq!(app.camera, camera);
        let generation = app.generation;
        app.adjust(&action(&app, "768"));
        assert_eq!(app.generation, generation);
        assert_eq!(app.texture_edge, 512);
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
            texture_edge: app.texture_edge,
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
