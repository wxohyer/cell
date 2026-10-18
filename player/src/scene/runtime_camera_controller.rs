//! Atomic, disposable navigation ownership inside one RuntimeSceneState.
use super::*;
use cell_3d::camera_controller::{CameraControllerConfig, CameraControllerKind};
use math::camera_navigation::{
    CameraPose, NavigationConfig, NavigationIntent, NavigationMode, NavigationState, decompose_trs,
};
use math::core::Affine3d;

#[derive(Clone)]
pub(super) struct CameraControllerRuntime {
    camera: ProjectedComponentId,
    controller: ProjectedComponentId,
    entity: ProjectedEntityId,
    config: CameraControllerConfig,
    state: NavigationState,
    parent_world: Affine3d,
}
fn solver_config(config: &CameraControllerConfig) -> NavigationConfig {
    let mut out = NavigationConfig {
        mode: NavigationMode::Orbit,
        world_up: [0., 1., 0.],
        sensitivity_radians: 0.,
        min_pitch: 0.,
        max_pitch: 0.,
        speed: 0.,
        boost: 1.,
        smoothing: 0.,
        min_distance: 0.05,
        max_distance: 1e4,
        pan: 1.,
        zoom: 1.,
        inertia: false,
        decay: 12.,
        min_height: 0.05,
        max_height: 1e4,
    };
    match config {
        CameraControllerConfig::Orbit(v) => {
            out.sensitivity_radians = v.rotation_sensitivity_deg.to_radians();
            out.min_pitch = v.min_pitch_deg.to_radians();
            out.max_pitch = v.max_pitch_deg.to_radians();
            out.min_distance = v.min_distance;
            out.max_distance = v.max_distance;
            out.pan = v.pan_multiplier;
            out.zoom = v.zoom_multiplier;
            out.inertia = v.inertia_enabled;
            out.decay = v.inertia_decay;
            out.min_height = v.min_orthographic_height;
            out.max_height = v.max_orthographic_height;
        }
        CameraControllerConfig::PlanarMove(v) => {
            out.mode = NavigationMode::Planar;
            out.world_up = v.world_up;
            out.sensitivity_radians = v.look_sensitivity_deg.to_radians();
            out.min_pitch = v.min_pitch_deg.to_radians();
            out.max_pitch = v.max_pitch_deg.to_radians();
            out.speed = v.movement_speed;
            out.boost = v.boost_multiplier;
            out.smoothing = v.smoothing_seconds;
        }
        CameraControllerConfig::Fly(v) => {
            out.mode = NavigationMode::Fly;
            out.world_up = v.world_up;
            out.sensitivity_radians = v.look_sensitivity_deg.to_radians();
            out.min_pitch = v.min_pitch_deg.to_radians();
            out.max_pitch = v.max_pitch_deg.to_radians();
            out.speed = v.movement_speed;
            out.boost = v.boost_multiplier;
            out.smoothing = v.smoothing_seconds;
        }
    }
    out
}
impl RuntimeSceneState {
    /// Lifecycle cancellation changes only pending input, never the rendered pose/epoch.
    pub fn cancel_camera_navigation(&mut self) -> bool {
        let Some(c) = &mut self.camera_controller else {
            return false;
        };
        let before = c.state.clone();
        c.state.cancel();
        before != c.state
    }
    pub fn camera_navigation_active(&self) -> bool {
        self.clock.playing
            && self.camera_controller.as_ref().is_some_and(|c| {
                c.state.needs_step(
                    solver_config(&c.config),
                    math::camera_navigation::NAVIGATION_IDLE_EPSILON,
                )
            })
    }
    pub fn camera_controller_component(
        &self,
        camera: ProjectedComponentId,
    ) -> Option<ProjectedComponentId> {
        self.camera_controller
            .as_ref()
            .filter(|c| c.camera == camera)
            .map(|c| c.controller)
    }
    pub fn camera_controller_kind(
        &self,
        camera: ProjectedComponentId,
    ) -> Option<CameraControllerKind> {
        self.camera_controller
            .as_ref()
            .filter(|c| c.camera == camera)
            .map(|c| c.config.kind())
    }
    /// The frozen main Camera alone acquires navigation ownership. Repeated installation
    /// cannot reseed velocity, pivot or optics; no author Transform is changed here.
    pub fn install_camera_controller(
        &mut self,
        camera: ProjectedComponentId,
    ) -> Result<Option<CameraControllerKind>, String> {
        if let Some(existing) = &self.camera_controller {
            if existing.camera != camera {
                return Err("运行相机控制器已由另一相机持有".into());
            }
            return Ok(Some(existing.config.kind()));
        }
        let ProjectedComponentId::Author(id) = camera else {
            return Err("控制相机不属于当前运行来源".into());
        };
        if self.source.scene.main_camera != Some(id) {
            return Err("仅主相机可以取得运行导航控制权".into());
        }
        let component = self
            .source
            .scene
            .components
            .get(&id)
            .ok_or("运行主相机不存在")?;
        let config = self.source.scene.entities[&component.entity]
            .components
            .iter()
            .find_map(|id| {
                CameraControllerConfig::from_component(&self.source.scene.components[id].kind)
                    .map(|config| (*id, config))
            });
        let Some((controller, config)) = config.filter(|(_, c)| c.enabled()) else {
            return Ok(None);
        };
        config.validate().map_err(|e| e.to_string())?;
        let projected = self
            .projection
            .cameras
            .iter()
            .find(|c| c.component == camera)
            .ok_or("运行主相机已禁用")?;
        let entity = ProjectedEntityId::Author(component.entity);
        let cfg = solver_config(&config);
        let distance = match &config {
            CameraControllerConfig::Orbit(v) => v.focus_distance,
            _ => 10.,
        };
        let state = NavigationState::new(
            CameraPose::from_world(projected.world)?,
            distance,
            (projected.projection == CameraProjection::Orthographic)
                .then_some(projected.orthographic_height),
            projected.field_of_view.to_radians(),
            cfg.world_up,
        )?;
        let parent_world = self.camera_parent_world(entity)?;
        parent_world.try_inverse().ok_or("相机父变换不可逆")?;
        self.camera_controller = Some(CameraControllerRuntime {
            camera,
            controller: ProjectedComponentId::Author(controller),
            entity,
            config,
            state,
            parent_world,
        });
        Ok(self.camera_controller_kind(camera))
    }
    pub fn camera_intent(
        &mut self,
        camera: ProjectedComponentId,
        intent: NavigationIntent,
    ) -> Result<bool, String> {
        if self.camera_controller_kind(camera).is_none() {
            return Err("相机未取得导航控制权".into());
        }
        if matches!(intent, NavigationIntent::Cancel) {
            return Ok(self.cancel_camera_navigation());
        }
        if !self.clock.playing {
            return Ok(false);
        }
        self.transaction(|candidate| {
            candidate.resample()?;
            candidate.update_camera_controller(0., Some(intent))?;
            Ok(true)
        })
    }
    fn camera_parent_world(&self, entity: ProjectedEntityId) -> Result<Affine3d, String> {
        let projected = self
            .projection
            .entities
            .iter()
            .find(|e| e.id == entity)
            .ok_or("控制相机实体不存在")?;
        match projected.parent {
            None => Ok(Affine3d::IDENTITY),
            Some(id) => self
                .projection
                .entities
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.world)
                .ok_or_else(|| "相机父实体不存在".into()),
        }
    }
    pub(super) fn update_camera_controller(
        &mut self,
        elapsed: f64,
        intent: Option<NavigationIntent>,
    ) -> Result<(), String> {
        let Some(mut controller) = self.camera_controller.clone() else {
            return Ok(());
        };
        let projected = self
            .projection
            .cameras
            .iter()
            .find(|c| c.component == controller.camera)
            .ok_or("运行主相机已禁用")?
            .clone();
        let parent = self.camera_parent_world(controller.entity)?;
        let inverse = parent.try_inverse().ok_or("相机父变换不可逆")?;
        let delta = parent
            * controller
                .parent_world
                .try_inverse()
                .ok_or("旧相机父变换不可逆")?;
        let current_pose = CameraPose::from_world(projected.world)?;
        controller.state.rebase(current_pose, delta)?;
        let before = controller.state.clone();
        controller
            .state
            .step(solver_config(&controller.config), intent, elapsed)?;
        if controller.state.pose != before.pose {
            let old = self.get_transform(controller.entity)?;
            let next = if controller.state.pose.right == before.pose.right
                && controller.state.pose.up == before.pose.up
                && controller.state.pose.forward == before.pose.forward
            {
                SceneTransform {
                    translation: inverse.transform_point(controller.state.pose.eye),
                    ..old
                }
            } else {
                let local = inverse * controller.state.pose.world();
                let [right, up, back, translation] = local.columns();
                // Camera optical orientation follows signed Y/Z author scale too. Restore
                // those signs before recovering rotation, while keeping the exact old scale.
                let sy = old.scale[1].signum();
                let sz = old.scale[2].signum();
                let local = Affine3d::from_columns([
                    right.map(|v| v * sy * sz),
                    up.map(|v| v * sy),
                    back.map(|v| v * sz),
                    translation,
                ]);
                let (translation, rotation, _) = decompose_trs(local)?;
                SceneTransform {
                    translation,
                    rotation,
                    scale: old.scale,
                }
            };
            next.validate().map_err(|e| e.to_string())?;
            // Verify the local TRS reproduces the desired optical axes exactly, including
            // nonuniform animated parents. A lossy decomposition may never be installed.
            let world = parent
                * Affine3d::from_scale_rotation_translation(
                    next.scale,
                    next.rotation,
                    next.translation,
                );
            let actual = CameraPose::from_world(world)?;
            if [actual.right, actual.up, actual.forward]
                .iter()
                .flatten()
                .zip(
                    [
                        controller.state.pose.right,
                        controller.state.pose.up,
                        controller.state.pose.forward,
                    ]
                    .iter()
                    .flatten(),
                )
                .any(|(a, b)| (a - b).abs() > 1e-7)
            {
                return Err("相机姿态无法转换为父级下的合法TRS".into());
            }
            self.overrides.transforms.insert(controller.entity, next);
        }
        controller.parent_world = parent;
        self.camera_controller = Some(controller);
        Ok(())
    }
    pub(super) fn validate_camera_driver_projection(&self) -> Result<(), String> {
        if let Some(c) = &self.camera_controller {
            let projected = self
                .projection
                .cameras
                .iter()
                .find(|p| p.component == c.camera)
                .ok_or("运行主相机已禁用")?;
            CameraPose::from_world(projected.world)?;
            self.camera_parent_world(c.entity)?
                .try_inverse()
                .ok_or("相机父变换不可逆")?;
        }
        Ok(())
    }
    pub(super) fn apply_camera_optics(&mut self) {
        if let Some(controller) = &self.camera_controller
            && let Some(height) = controller.state.orthographic_height
            && let Some(camera) = self
                .projection
                .cameras
                .iter_mut()
                .find(|c| c.component == controller.camera)
        {
            camera.orthographic_height = height;
        }
    }
    pub(super) fn camera_owns_transform(&self, entity: ProjectedEntityId) -> bool {
        self.camera_controller
            .as_ref()
            .is_some_and(|c| c.entity == entity)
    }
    pub(super) fn cancel_camera_input(&mut self) {
        if let Some(c) = &mut self.camera_controller {
            c.state.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::SequenceIdGenerator;
    pub(super) fn camera_source(
        kind: CameraControllerKind,
        orthographic: bool,
    ) -> (
        Arc<SceneResourceSnapshot>,
        SceneEntityId,
        SceneComponentId,
        SceneEntityId,
    ) {
        let (source, _) = crate::scene::test_support::parameter_source();
        let mut source = source.as_ref().clone();
        let mut ids = SequenceIdGenerator::new(999411);
        let parent = source
            .scene
            .create_entity(&mut ids, None, "Parent")
            .unwrap();
        let entity = source
            .scene
            .create_entity(&mut ids, Some(parent), "Main camera")
            .unwrap();
        source
            .scene
            .set_transform(
                entity,
                SceneTransform {
                    translation: [0., 2., 5.],
                    rotation: math::core::quaternion_from_euler_xyz_f64([0.1, 0., 0.2]).unwrap(),
                    ..Default::default()
                },
            )
            .unwrap();
        let mut optics = SceneCamera::perspective_default();
        if orthographic {
            optics.projection = CameraProjection::Orthographic;
            optics.orthographic_height = 17.;
        }
        let camera = source
            .scene
            .add_component(&mut ids, entity, optics.into_component())
            .unwrap();
        source
            .scene
            .add_component(&mut ids, entity, kind.default_config().into_component())
            .unwrap();
        source.scene.set_main_camera(Some(camera)).unwrap();
        source.projection = project_static_scene(
            &source.scene,
            &source.resources,
            Default::default(),
            &|| false,
        )
        .unwrap();
        (Arc::new(source), entity, camera, parent)
    }
    #[test]
    fn all_modes_start_without_jump_change_runtime_pose_and_keep_author_bytes() {
        for kind in CameraControllerKind::ALL {
            let (source, entity, camera, _) = camera_source(kind, false);
            let bytes = serde_json::to_vec(&source.scene).unwrap();
            let mut runtime = RuntimeSceneState::new(source.clone()).unwrap();
            let id = ProjectedComponentId::Author(camera);
            assert_eq!(runtime.camera_controller_kind(id), Some(kind));
            let initial = runtime.projection.cameras[0].world;
            assert_eq!(initial, source.projection.cameras[0].world);
            assert_eq!(runtime.install_camera_controller(id).unwrap(), Some(kind));
            assert_eq!(runtime.projection.cameras[0].world, initial);
            runtime
                .camera_intent(
                    id,
                    if kind == CameraControllerKind::Orbit {
                        NavigationIntent::Orbit { delta: [10., 4.] }
                    } else {
                        NavigationIntent::Move {
                            axis: [1., 0., 1.],
                            boost: false,
                        }
                    },
                )
                .unwrap();
            runtime.advance(0.05).unwrap();
            assert_ne!(runtime.projection.cameras[0].world, initial);
            assert!(
                runtime
                    .set_transform(ProjectedEntityId::Author(entity), SceneTransform::default())
                    .unwrap_err()
                    .contains("控制器")
            );
            assert_eq!(serde_json::to_vec(&source.scene).unwrap(), bytes);
        }
    }
    #[test]
    fn parent_motion_carries_controller_and_singular_candidate_rolls_back_atomically() {
        let (source, _, camera, parent) = camera_source(CameraControllerKind::Orbit, false);
        let mut runtime = RuntimeSceneState::new(source).unwrap();
        let camera = ProjectedComponentId::Author(camera);
        let initial = runtime.projection.cameras[0].world.columns()[3];
        runtime
            .set_transform(
                ProjectedEntityId::Author(parent),
                SceneTransform {
                    translation: [3., 4., 5.],
                    ..Default::default()
                },
            )
            .unwrap();
        runtime.advance(0.05).unwrap();
        let eye = runtime.projection.cameras[0].world.columns()[3];
        for i in 0..3 {
            assert!((eye[i] - initial[i] - [3., 4., 5.][i]).abs() < 1e-10);
        }
        runtime
            .camera_intent(camera, NavigationIntent::GestureBegin)
            .unwrap();
        let before = runtime.projection.clone();
        let epoch = runtime.sample_epoch();
        let time = runtime.sample();
        assert!(
            runtime
                .set_transform(
                    ProjectedEntityId::Author(parent),
                    SceneTransform {
                        scale: [0., 1., 1.],
                        ..Default::default()
                    }
                )
                .is_err()
        );
        assert_eq!(runtime.projection, before);
        assert_eq!(runtime.sample_epoch(), epoch);
        assert_eq!(runtime.sample(), time);
        let state = runtime.camera_controller.as_ref().unwrap().state.clone();
        assert!(
            runtime
                .camera_intent(
                    camera,
                    NavigationIntent::Look {
                        delta: [f64::NAN, 1.]
                    }
                )
                .is_err()
        );
        assert_eq!(runtime.camera_controller.as_ref().unwrap().state, state);
        assert_eq!(runtime.sample_epoch(), epoch);
    }
    #[test]
    fn navigation_requests_frames_only_while_held_moving_or_settling() {
        for kind in CameraControllerKind::ALL {
            let (source, _, camera, _) = camera_source(kind, false);
            let mut runtime = RuntimeSceneState::new(source).unwrap();
            let id = ProjectedComponentId::Author(camera);
            assert!(!runtime.camera_navigation_active());
            runtime
                .camera_intent(
                    id,
                    if kind == CameraControllerKind::Orbit {
                        NavigationIntent::Orbit { delta: [10., 0.] }
                    } else {
                        NavigationIntent::Move {
                            axis: [1., 0., 0.],
                            boost: false,
                        }
                    },
                )
                .unwrap();
            assert!(runtime.camera_navigation_active());
            runtime.advance(1. / 60.).unwrap();
            runtime
                .camera_intent(
                    id,
                    if kind == CameraControllerKind::Orbit {
                        NavigationIntent::GestureEnd
                    } else {
                        NavigationIntent::Move {
                            axis: [0.; 3],
                            boost: false,
                        }
                    },
                )
                .unwrap();
            assert!(runtime.camera_navigation_active());
            for _ in 0..180 {
                if !runtime.camera_navigation_active() {
                    break;
                }
                runtime.advance(1. / 60.).unwrap();
            }
            assert!(
                !runtime.camera_navigation_active(),
                "inertia/smoothing must reach a finite idle threshold"
            );
            runtime
                .camera_intent(
                    id,
                    if kind == CameraControllerKind::Orbit {
                        NavigationIntent::Orbit { delta: [10., 0.] }
                    } else {
                        NavigationIntent::Move {
                            axis: [1., 0., 0.],
                            boost: false,
                        }
                    },
                )
                .unwrap();
            assert!(runtime.camera_navigation_active());
            runtime.pause();
            assert!(!runtime.camera_navigation_active());
            runtime.resume();
            assert!(!runtime.camera_navigation_active());
            runtime
                .camera_intent(
                    id,
                    NavigationIntent::Move {
                        axis: [1., 0., 0.],
                        boost: false,
                    },
                )
                .unwrap();
            runtime.camera_intent(id, NavigationIntent::Cancel).unwrap();
            assert!(!runtime.camera_navigation_active());
        }
    }

    #[test]
    fn signed_author_scale_navigates_and_nonuniform_shear_rejects_without_consuming_state() {
        let (source, entity, camera, parent) = camera_source(CameraControllerKind::Fly, false);
        let mut source = source.as_ref().clone();
        let mut local = *source.scene.transform(entity).unwrap();
        local.scale = [2., -3., -4.];
        source.scene.set_transform(entity, local).unwrap();
        source.projection = project_static_scene(
            &source.scene,
            &source.resources,
            Default::default(),
            &|| false,
        )
        .unwrap();
        let mut runtime = RuntimeSceneState::new(Arc::new(source)).unwrap();
        let id = ProjectedComponentId::Author(camera);
        runtime
            .camera_intent(id, NavigationIntent::Look { delta: [5., 3.] })
            .unwrap();
        assert_eq!(
            runtime
                .get_transform(ProjectedEntityId::Author(entity))
                .unwrap()
                .scale,
            local.scale
        );
        runtime
            .set_transform(
                ProjectedEntityId::Author(parent),
                SceneTransform {
                    scale: [2., 1., 1.],
                    ..Default::default()
                },
            )
            .unwrap();
        let pose = runtime.projection.clone();
        let epoch = runtime.sample_epoch();
        let state = runtime.camera_controller.as_ref().unwrap().state.clone();
        assert!(
            runtime
                .camera_intent(id, NavigationIntent::Look { delta: [20., 15.] })
                .is_err()
        );
        assert_eq!(runtime.projection, pose);
        assert_eq!(runtime.sample_epoch(), epoch);
        assert_eq!(runtime.camera_controller.as_ref().unwrap().state, state);
    }

    #[test]
    fn orthographic_zoom_is_transient_optics_and_pause_or_cancel_clears_movement() {
        let (source, entity, camera, _) = camera_source(CameraControllerKind::Orbit, true);
        let mut runtime = RuntimeSceneState::new(source.clone()).unwrap();
        let id = ProjectedComponentId::Author(camera);
        let before = runtime
            .get_transform(ProjectedEntityId::Author(entity))
            .unwrap();
        runtime
            .camera_intent(id, NavigationIntent::Zoom { delta: 100. })
            .unwrap();
        assert_eq!(
            runtime
                .get_transform(ProjectedEntityId::Author(entity))
                .unwrap(),
            before
        );
        assert!(runtime.projection.cameras[0].orthographic_height < 17.);
        assert_eq!(
            SceneCamera::from_component(&source.scene.components[&camera].kind)
                .unwrap()
                .orthographic_height,
            17.
        );
        let (source, _, camera, _) = camera_source(CameraControllerKind::Fly, false);
        let id = ProjectedComponentId::Author(camera);
        let mut runtime = RuntimeSceneState::new(source).unwrap();
        runtime
            .camera_intent(
                id,
                NavigationIntent::Move {
                    axis: [0., 0., 1.],
                    boost: true,
                },
            )
            .unwrap();
        runtime.advance(0.05).unwrap();
        runtime.pause();
        let pose = runtime.projection.cameras[0].world;
        let epoch = runtime.sample_epoch();
        runtime
            .camera_intent(
                id,
                NavigationIntent::Move {
                    axis: [0., 0., 1.],
                    boost: true,
                },
            )
            .unwrap();
        runtime.advance(2.).unwrap();
        assert_eq!(runtime.sample_epoch(), epoch);
        runtime.resume();
        runtime.advance(0.05).unwrap();
        assert_eq!(runtime.projection.cameras[0].world, pose);
        runtime
            .camera_intent(
                id,
                NavigationIntent::Move {
                    axis: [1., 0., 0.],
                    boost: false,
                },
            )
            .unwrap();
        runtime.advance(0.05).unwrap();
        runtime.camera_intent(id, NavigationIntent::Cancel).unwrap();
        let pose = runtime.projection.cameras[0].world;
        runtime.advance(0.05).unwrap();
        assert_eq!(runtime.projection.cameras[0].world, pose);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod gpu_tests {
    use super::*;
    use cell_graphics::paint_image::ExternalImageId;
    use render::three_d::{
        StaticSceneLimits, StaticSceneRenderer, StaticSceneView, StaticViewLimits,
    };
    #[test]
    #[ignore = "requires Metal/WebGPU device; actual camera-controller runtime pixel changes"]
    fn each_controller_changes_actual_rendered_pixels_without_author_writes() {
        let ctx = pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            eprintln!("CameraController GPU {:?}", adapter.get_info());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: wgpu::Limits::downlevel_defaults()
                        .using_resolution(adapter.limits()),
                    ..Default::default()
                })
                .await
                .unwrap();
            render::RenderContext::new(instance, device, queue, None, None)
        });
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        fn pixels(
            ctx: &render::RenderContext<'_>,
            renderer: &StaticSceneRenderer,
            view: &mut StaticSceneView,
            target: &render::ui::external_image::ExternalImageTarget,
            camera: render::three_d::StaticCamera,
        ) -> Vec<u8> {
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            let mut pins = ctx.device_resources().new_frame().unwrap();
            renderer
                .encode(view, &mut encoder, target, camera, [0., 0., 0., 1.])
                .unwrap();
            renderer.pin_frame(&mut pins).unwrap();
            view.pin_frame(&mut pins).unwrap();
            let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("camera-control actual pixels"),
                size: 256 * 256 * 4,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: target.texture(),
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(1024),
                        rows_per_image: Some(256),
                    },
                },
                wgpu::Extent3d {
                    width: 256,
                    height: 256,
                    depth_or_array_layers: 1,
                },
            );
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            ctx.device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(10)),
                })
                .unwrap();
            rx.recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
                .unwrap();
            let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
            buffer.unmap();
            bytes
        }
        for kind in CameraControllerKind::ALL {
            let (source, entity, camera, _) = tests::camera_source(kind, false);
            let mut source = source.as_ref().clone();
            source
                .scene
                .set_transform(
                    entity,
                    SceneTransform {
                        translation: [0., 2., 5.],
                        rotation: math::core::quaternion_from_euler_xyz_f64([-0.3, 0., 0.2])
                            .unwrap(),
                        ..Default::default()
                    },
                )
                .unwrap();
            let mut ids = cell_id::SequenceIdGenerator::new(887744);
            let cube = source.scene.create_entity(&mut ids, None, "Cube").unwrap();
            source
                .scene
                .add_component(
                    &mut ids,
                    cube,
                    cell_3d::parametric::ParametricMeshKind::Cube
                        .default_mesh()
                        .into_component(),
                )
                .unwrap();
            source.projection = project_static_scene(
                &source.scene,
                &source.resources,
                Default::default(),
                &|| false,
            )
            .unwrap();
            source.resources.generated = source.projection.generated.clone();
            source
                .prepared
                .prepare_generated(&source.projection)
                .unwrap();
            let source = Arc::new(source);
            let author = serde_json::to_vec(&source.scene).unwrap();
            let mut runtime = RuntimeSceneState::new(source.clone()).unwrap();
            let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
            let resources = crate::scene::render_source::SnapshotSource(&source);
            renderer.update(runtime.projection(), &resources).unwrap();
            let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
            let mut ui =
                render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
            let target = ui
                .external_images_mut()
                .create_target(
                    ExternalImageId::new(),
                    256,
                    256,
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                )
                .unwrap();
            let camera_pose = crate::scene::camera::authored_pose(
                &runtime.projection().cameras[0],
                math::Vec2::splat(256.),
            )
            .unwrap();
            let before = pixels(&ctx, &renderer, &mut view, &target, camera_pose.scene);
            let initial_lit = before
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0].max(p[1]).max(p[2]) > 50)
                .count();
            assert!(
                initial_lit > 500,
                "{kind:?} initial image visible pixels={initial_lit}"
            );
            runtime
                .camera_intent(
                    ProjectedComponentId::Author(camera),
                    if kind == CameraControllerKind::Orbit {
                        NavigationIntent::Orbit { delta: [50., 10.] }
                    } else {
                        NavigationIntent::Move {
                            axis: [1., 0., 1.],
                            boost: true,
                        }
                    },
                )
                .unwrap();
            runtime.advance(0.1).unwrap();
            renderer.update(runtime.projection(), &resources).unwrap();
            let pose = crate::scene::camera::authored_pose(
                &runtime.projection().cameras[0],
                math::Vec2::splat(256.),
            )
            .unwrap();
            let after = pixels(&ctx, &renderer, &mut view, &target, pose.scene);
            let changed = before
                .as_chunks::<4>()
                .0
                .iter()
                .zip(after.as_chunks::<4>().0)
                .filter(|(a, b)| a[..3].iter().zip(&b[..3]).any(|(a, b)| a.abs_diff(*b) > 8))
                .count();
            assert!(
                changed > 500,
                "{kind:?} must change image; changed={changed}"
            );
            assert_eq!(serde_json::to_vec(&source.scene).unwrap(), author);
            eprintln!("{kind:?}: visible initial pixels={initial_lit}, changed pixels={changed}");
        }
        ctx.device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .unwrap();
        assert!(pollster::block_on(scope.pop()).is_none());
    }
}
