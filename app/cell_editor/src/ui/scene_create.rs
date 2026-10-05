//! Scene create-menu authorization. The menu owns view state; Project Command owns edits.
use super::*;
use cell_3d::{
    document::{SceneCamera, SceneTransform},
    light::{AreaLight, PunctualLight},
};
use scene_editor::SceneEditRequest;
use scene_editor_frontend::scene_create_menu::{SceneCreateKind, SceneCreateMenu};

#[derive(Clone, Copy)]
pub(super) struct Lease {
    project: db::ProjectId,
    asset: db::AssetId,
    revision: cell_project::ProjectRevision,
    author_revision: u64,
    viewport: WidgetId,
    menu: WidgetId,
    bounds: math::Rect,
    transform: SceneTransform,
}

impl CellEditor {
    pub(super) fn cancel_scene_create(&mut self) {
        if let Some(lease) = self.scene_create_lease.take() {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(lease.menu, |widget| {
                    if let Some(menu) = widget.as_any_mut().downcast_mut::<SceneCreateMenu>() {
                        menu.close();
                    }
                });
        }
    }

    pub(super) fn retire_scene_create_if_stale(&mut self) {
        let Some(lease) = self.scene_create_lease else {
            return;
        };
        let current = self.project_controller.scene_snapshot();
        let valid = current.is_some_and(|snapshot| {
            snapshot.project == lease.project
                && snapshot.scene_asset == lease.asset
                && snapshot.project_revision == lease.revision
                && snapshot.author_revision == lease.author_revision
        }) && self
            .editor_documents
            .active_scene_ids()
            .is_some_and(|ids| ids.viewport == lease.viewport && ids.create_menu == lease.menu)
            && self.project_controller.active_scene_asset() == Some(lease.asset)
            && self.project_controller.can_modify_project()
            && !self.project_controller.has_pending_operation();
        if !valid {
            self.cancel_scene_create();
        }
    }

    pub(super) fn scene_create_action(&mut self, action: &eui::UiAction) -> bool {
        let ids = self.editor_documents.active_scene_ids();
        if let Some((ids, position)) = ids.and_then(|ids| {
            eui_components::ImageViewport::context_position_from_ui(action, ids.viewport)
                .map(|point| (ids, point))
        }) {
            self.cancel_scene_create();
            let Some(snapshot) = self.project_controller.scene_snapshot() else {
                return true;
            };
            if self.project_controller.active_scene_asset() != Some(snapshot.scene_asset)
                || self.project_controller.has_pending_operation()
                || !self.project_controller.can_modify_project()
                || self.preview_error.is_some()
            {
                return true;
            }
            let Some(bounds) = self
                .declarative
                .runtime()
                .scene()
                .with_widget(ids.viewport, |widget| widget.bounds())
            else {
                return true;
            };
            let Ok(transform) = self
                .editor_documents
                .active_scene_creation_transform(&self.declarative, position)
            else {
                return true;
            };
            let lease = Lease {
                project: snapshot.project,
                asset: snapshot.scene_asset,
                revision: snapshot.project_revision,
                author_revision: snapshot.author_revision,
                viewport: ids.viewport,
                menu: ids.create_menu,
                bounds,
                transform,
            };
            let opened = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(ids.create_menu, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<SceneCreateMenu>()
                        .expect("SceneCreateMenu factory")
                        .open(bounds.min + position, bounds, true);
                })
                .is_some();
            self.scene_create_lease = opened.then_some(lease);
            return true;
        }

        let Some(lease) = self.scene_create_lease else {
            return false;
        };
        let menu_action = self
            .declarative
            .runtime()
            .scene()
            .with_widget(lease.menu, |widget| {
                let menu = widget.as_any().downcast_ref::<SceneCreateMenu>()?;
                Some((menu.kind_for_action(action), menu.is_dismissal(action)))
            })
            .flatten();
        let Some((kind, dismissed)) = menu_action else {
            return false;
        };
        if !dismissed && kind.is_none() {
            return false;
        }
        self.scene_create_lease = None;
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(lease.menu, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<SceneCreateMenu>()
                    .expect("SceneCreateMenu factory")
                    .close();
            });
        let Some(kind) = kind else {
            return true;
        };
        let current = self.project_controller.scene_snapshot();
        let valid = current.is_some_and(|snapshot| {
            snapshot.project == lease.project
                && snapshot.scene_asset == lease.asset
                && snapshot.project_revision == lease.revision
                && snapshot.author_revision == lease.author_revision
        }) && self.project_controller.active_scene_asset() == Some(lease.asset)
            && self
                .editor_documents
                .active_scene_ids()
                .is_some_and(|ids| ids.viewport == lease.viewport && ids.create_menu == lease.menu)
            && self
                .declarative
                .runtime()
                .scene()
                .with_widget(lease.viewport, |widget| widget.bounds() == lease.bounds)
                .unwrap_or(false)
            && !self.project_controller.has_pending_operation()
            && self.project_controller.can_modify_project()
            && self.preview_error.is_none();
        if !valid {
            self.apply_project_outcome(crate::scene_ui::status("场景或视口已改变，请重新创建"));
            return true;
        }
        let (request, label) = create_request(kind, None, lease.transform);
        self.inspector_owner = InspectorOwner::Editor;
        let outcome = self
            .project_controller
            .scene_submit_edit(request, label, true);
        self.apply_project_outcome(outcome);
        true
    }
}

pub(super) fn create_request(
    kind: SceneCreateKind,
    parent: Option<cell_3d::document::SceneEntityId>,
    transform: SceneTransform,
) -> (SceneEditRequest, &'static str) {
    use cell_3d::audio::AudioPreset;
    use cell_3d::parametric::{CurvePreset, ParametricMeshKind};
    let audio = match kind {
        SceneCreateKind::SpatialAudio => Some((AudioPreset::SpatialEffect, "空间音效")),
        SceneCreateKind::AmbientAudio => Some((AudioPreset::Ambient, "环境声音")),
        SceneCreateKind::MusicAudio => Some((AudioPreset::Music, "背景音乐")),
        SceneCreateKind::NarrationAudio => Some((AudioPreset::Narration, "解说声音")),
        _ => None,
    };
    if let Some((preset, name)) = audio {
        return (
            SceneEditRequest::CreateAudioSource {
                parent,
                name: name.into(),
                source: preset.source(),
                transform,
            },
            "创建声音源",
        );
    }
    let mesh = match kind {
        SceneCreateKind::Plane => Some(ParametricMeshKind::Plane),
        SceneCreateKind::Cube => Some(ParametricMeshKind::Cube),
        SceneCreateKind::Circle => Some(ParametricMeshKind::Circle),
        SceneCreateKind::UvSphere => Some(ParametricMeshKind::UvSphere),
        SceneCreateKind::Cylinder => Some(ParametricMeshKind::Cylinder),
        SceneCreateKind::Cone => Some(ParametricMeshKind::Cone),
        SceneCreateKind::Torus => Some(ParametricMeshKind::Torus),
        SceneCreateKind::Grid => Some(ParametricMeshKind::Grid),
        _ => None,
    };
    if let Some(mesh) = mesh {
        return (
            SceneEditRequest::CreateParametricMesh {
                parent,
                name: kind.name().into(),
                mesh: mesh.default_mesh(),
                transform,
            },
            kind.command_label(),
        );
    }
    let curve = match kind {
        SceneCreateKind::BezierCurve => Some(CurvePreset::BezierCurve),
        SceneCreateKind::BezierCircle => Some(CurvePreset::BezierCircle),
        SceneCreateKind::NurbsCurve => Some(CurvePreset::NurbsCurve),
        SceneCreateKind::NurbsCircle => Some(CurvePreset::NurbsCircle),
        _ => None,
    };
    if let Some(curve) = curve {
        return (
            SceneEditRequest::CreateCurve {
                parent,
                name: kind.name().into(),
                curve: curve.default_curve(&mut cell_id::SystemIdGenerator),
                transform,
            },
            kind.command_label(),
        );
    }
    let color_linear = [1.0, 1.0, 1.0];
    match kind {
        SceneCreateKind::Point => (
            SceneEditRequest::CreateLightAt {
                parent,
                name: "点光源".into(),
                light: PunctualLight::Point {
                    color_linear,
                    intensity_candela: 100.0,
                    range_meters: Some(10.0),
                },
                transform,
            },
            "创建点光源",
        ),
        SceneCreateKind::Sun => (
            SceneEditRequest::CreateLightAt {
                parent,
                name: "太阳光".into(),
                light: PunctualLight::Directional {
                    color_linear,
                    illuminance_lux: 3.0,
                },
                transform,
            },
            "创建太阳光",
        ),
        SceneCreateKind::Spot => (
            SceneEditRequest::CreateLightAt {
                parent,
                name: "聚光灯".into(),
                light: PunctualLight::Spot {
                    color_linear,
                    intensity_candela: 1000.0,
                    range_meters: Some(20.0),
                    inner_cone_angle_rad: 15.0_f64.to_radians(),
                    outer_cone_angle_rad: 22.5_f64.to_radians(),
                },
                transform,
            },
            "创建聚光灯",
        ),
        SceneCreateKind::Area => (
            SceneEditRequest::CreateAreaLight {
                parent,
                name: "面光源".into(),
                light: AreaLight {
                    color_linear,
                    luminous_flux_lm: 500.0,
                    width_meters: 2.0,
                    height_meters: 1.0,
                },
                transform,
            },
            "创建面光源",
        ),
        kind @ (SceneCreateKind::OrbitCamera
        | SceneCreateKind::PlanarMoveCamera
        | SceneCreateKind::FlyCamera) => {
            use cell_3d::camera_controller::CameraControllerKind;
            let controller = match kind {
                SceneCreateKind::OrbitCamera => CameraControllerKind::Orbit,
                SceneCreateKind::PlanarMoveCamera => CameraControllerKind::PlanarMove,
                _ => CameraControllerKind::Fly,
            };
            (
                SceneEditRequest::CreateControlledCamera {
                    parent,
                    name: kind.name().into(),
                    camera: SceneCamera::perspective_default(),
                    controller: controller.default_config(),
                    transform,
                },
                kind.command_label(),
            )
        }
        SceneCreateKind::SpatialAudio
        | SceneCreateKind::AmbientAudio
        | SceneCreateKind::MusicAudio
        | SceneCreateKind::NarrationAudio => unreachable!("audio presets handled above"),
        SceneCreateKind::Camera => (
            SceneEditRequest::CreateCamera {
                parent,
                name: "相机".into(),
                camera: SceneCamera::perspective_default(),
                transform,
            },
            "创建相机",
        ),
        _ => unreachable!("parametric creation choices were handled above"),
    }
}
