//! Turn one projected author Camera into the renderer's rebased, right-handed view.
use cell_3d::{document::CameraProjection, projection::ProjectedCamera};
use math::{Vec2, Vec4, core::Mat4};
use render::three_d::{OrbitCamera, StaticCamera};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewCameraPose {
    pub scene: StaticCamera,
    pub eye: [f64; 3],
    pub right: [f64; 3],
    pub up: [f64; 3],
}

/// Complete disposable observation state captured from an actually displayed editor frame.
/// Intentionally has no serialization implementation and no place in author documents.
/// ```compile_fail
/// let snapshot = scene_view::scene_camera::EditorViewSnapshot::from_observer(
///     render::three_d::OrbitCamera::default(), math::Vec2::splat(512.)).unwrap();
/// serde_json::to_string(&snapshot).unwrap();
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorViewSnapshot {
    observer: OrbitCamera,
    navigation_reference: OrbitCamera,
    pub logical_size: Vec2,
    pub observing_camera: Option<cell_3d::document::SceneComponentId>,
}
impl EditorViewSnapshot {
    /// Explicit seed for headless callers. GUI callers use ScenePreview::capture_editor_view.
    pub fn from_observer(observer: OrbitCamera, logical_size: Vec2) -> Result<Self, String> {
        observer.camera(logical_size).map_err(|e| e.to_string())?;
        let observer = observer.frozen_for_run(0.).map_err(|e| e.to_string())?;
        Ok(Self {
            observer,
            navigation_reference: observer,
            logical_size,
            observing_camera: None,
        })
    }
    pub fn observer(self) -> OrbitCamera {
        self.observer
    }
    pub fn navigation_reference(self) -> OrbitCamera {
        self.navigation_reference
    }
    pub(crate) fn from_presented(
        observer: OrbitCamera,
        observing_camera: Option<cell_3d::document::SceneComponentId>,
        projection: &cell_3d::projection::SceneProjection,
        logical_size: Vec2,
        minimum_far: f64,
    ) -> Result<Self, String> {
        let Some(id) = observing_camera else {
            // Freeze the actual clip volume used by the displayed guides too.
            observer
                .camera_with_minimum_far(logical_size, minimum_far)
                .map_err(|e| e.to_string())?;
            let frozen = observer
                .frozen_for_run(minimum_far)
                .map_err(|e| e.to_string())?;
            return Ok(Self {
                observer: frozen,
                navigation_reference: frozen,
                logical_size,
                observing_camera: None,
            });
        };
        let camera = projection
            .cameras
            .iter()
            .find(|c| c.component == cell_3d::projection::ProjectedComponentId::Author(id))
            .ok_or("编辑观察相机不在已呈现场景中")?;
        let pose = authored_pose(camera, logical_size)?;
        let navigation_reference = observer
            .frozen_for_run(minimum_far)
            .map_err(|e| e.to_string())?;
        let observer = OrbitCamera::from_view_pose(
            pose.eye,
            render::three_d::CameraBasis {
                right: pose.right,
                up: pose.up,
                back: pose.scene.forward.map(|v| -v),
            },
            observer.distance(),
            match camera.projection {
                CameraProjection::Perspective => render::three_d::CameraProjection::Perspective,
                CameraProjection::Orthographic => render::three_d::CameraProjection::Orthographic,
            },
            camera.field_of_view.to_radians(),
            camera.orthographic_height,
            [camera.near, camera.far],
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            observer,
            navigation_reference,
            logical_size,
            observing_camera: Some(id),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunCameraPlan {
    Authored(cell_3d::document::SceneComponentId),
    EditorFallback(Box<EditorViewSnapshot>),
}
impl RunCameraPlan {
    pub fn from_source(
        scene: &cell_3d::document::SceneDocument,
        projection: &cell_3d::projection::SceneProjection,
        editor_view: Option<EditorViewSnapshot>,
    ) -> Result<Self, String> {
        if resolve_source_main_camera(scene, projection)?.is_some() {
            Ok(Self::Authored(scene.main_camera.expect("validated main")))
        } else {
            editor_view
                .map(|snapshot| Self::EditorFallback(Box::new(snapshot)))
                .ok_or_else(|| "场景未设置主相机，且没有可用的编辑视角快照".into())
        }
    }
    pub fn resolve_pose(
        &self,
        scene: &cell_3d::document::SceneDocument,
        projection: &cell_3d::projection::SceneProjection,
        observer: OrbitCamera,
        viewport: Vec2,
    ) -> Result<ViewCameraPose, String> {
        match self {
            Self::Authored(id) if scene.main_camera == Some(*id) => authored_pose(
                resolve_main_camera(scene, projection)?.ok_or("运行主相机计划失效")?,
                viewport,
            ),
            Self::EditorFallback(_) if scene.main_camera.is_none() => {
                orbit_pose(observer, viewport, 0.)
            }
            _ => Err("运行相机计划与冻结场景不匹配".into()),
        }
    }
}

/// Resolve the fixed main-camera identity against the current runtime projection.
/// Runtime activity overrides belong to the projection, not the frozen author state.
pub fn resolve_main_camera<'a>(
    scene: &cell_3d::document::SceneDocument,
    projection: &'a cell_3d::projection::SceneProjection,
) -> Result<Option<&'a ProjectedCamera>, String> {
    let Some(main) = scene.main_camera else {
        return Ok(None);
    };
    let component = scene
        .components
        .get(&main)
        .filter(|component| {
            matches!(
                component.kind,
                cell_3d::document::SceneComponentKind::Camera { .. }
            )
        })
        .ok_or("主相机已禁用或不在当前场景中")?;
    let camera = projection
        .cameras
        .iter()
        .find(|camera| {
            camera.component == cell_3d::projection::ProjectedComponentId::Author(main)
                && camera.entity == cell_3d::projection::ProjectedEntityId::Author(component.entity)
        })
        .ok_or("主相机已禁用或不在当前场景中")?;
    authored_pose(camera, Vec2::splat(1.))?;
    Ok(Some(camera))
}

/// Check initial author eligibility before freezing/installing a scene preview.
pub fn resolve_source_main_camera<'a>(
    scene: &cell_3d::document::SceneDocument,
    projection: &'a cell_3d::projection::SceneProjection,
) -> Result<Option<&'a ProjectedCamera>, String> {
    let Some(camera) = resolve_main_camera(scene, projection)? else {
        return Ok(None);
    };
    let cell_3d::projection::ProjectedEntityId::Author(entity) = camera.entity else {
        return Err("主相机已禁用或不在当前场景中".into());
    };
    // Metadata can arrive before its new render projection. Eligibility follows
    // the author document, so a stale camera cache cannot resurrect an inactive owner.
    let mut current = Some(entity);
    for _ in 0..scene.entities.len() {
        let Some(id) = current else { break };
        let entity = scene
            .entities
            .get(&id)
            .filter(|entity| entity.active)
            .ok_or("主相机已禁用或不在当前场景中")?;
        current = entity.parent;
    }
    if current.is_some() {
        return Err("主相机层级无效".into());
    }
    Ok(Some(camera))
}

pub fn orbit_pose(
    orbit: OrbitCamera,
    viewport: Vec2,
    minimum_far: f64,
) -> Result<ViewCameraPose, String> {
    let scene = orbit
        .camera_with_minimum_far(viewport, minimum_far)
        .map_err(|error| error.to_string())?;
    let basis = orbit.basis();
    let eye = std::array::from_fn(|axis| orbit.focus()[axis] + basis.back[axis] * orbit.distance());
    Ok(ViewCameraPose {
        scene,
        eye,
        right: basis.right,
        up: basis.up,
    })
}

pub fn authored_camera(camera: &ProjectedCamera, viewport: Vec2) -> Result<StaticCamera, String> {
    authored_pose(camera, viewport).map(|pose| pose.scene)
}

pub fn authored_pose(camera: &ProjectedCamera, viewport: Vec2) -> Result<ViewCameraPose, String> {
    let width = f64::from(viewport.x);
    let height = f64::from(viewport.y);
    if !width.is_finite() || !height.is_finite() || width < 1. || height < 1. {
        return Err("相机目标尺寸无效".into());
    }
    let aspect = width / height;
    let world = camera.world;
    let eye = world.columns()[3];
    let mut forward = world.transform_vector([0., 0., -1.]);
    let mut up = world.transform_vector([0., 1., 0.]);
    normalize(&mut forward)?;
    normalize(&mut up)?;
    let mut right = cross(forward, up);
    normalize(&mut right)?;
    up = cross(right, forward);
    normalize(&mut up)?;
    if !world.is_finite() || !eye.iter().all(|v| v.is_finite()) {
        return Err("相机世界变换无效".into());
    }
    let back = forward.map(|v| -v);
    let view = Mat4::from_cols(
        Vec4::new(right[0] as f32, up[0] as f32, back[0] as f32, 0.),
        Vec4::new(right[1] as f32, up[1] as f32, back[1] as f32, 0.),
        Vec4::new(right[2] as f32, up[2] as f32, back[2] as f32, 0.),
        Vec4::new(0., 0., 0., 1.),
    );
    let near = camera.near as f32;
    let far = camera.far as f32;
    let projection = match camera.projection {
        CameraProjection::Perspective => Mat4::perspective_rh(
            camera.field_of_view.to_radians() as f32,
            aspect as f32,
            near,
            far,
        ),
        CameraProjection::Orthographic => {
            let half = (camera.orthographic_height * 0.5) as f32;
            Mat4::orthographic_rh(
                -half * aspect as f32,
                half * aspect as f32,
                -half,
                half,
                near,
                far,
            )
        }
    };
    let matrix = projection.mul_mat4(&view);
    if !matrix.is_finite() || !near.is_finite() || !far.is_finite() || near <= 0. || far <= near {
        return Err("相机投影参数不可表示".into());
    }
    Ok(ViewCameraPose {
        scene: StaticCamera {
            view_projection: matrix.to_cols_array_2d(),
            origin: eye,
            forward,
        },
        eye,
        right,
        up,
    })
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn normalize(v: &mut [f64; 3]) -> Result<(), String> {
    let length = v[0].hypot(v[1]).hypot(v[2]);
    if !length.is_finite() || length <= 1e-12 {
        return Err("相机方向退化".into());
    }
    for value in v {
        *value /= length;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::projection::{ProjectedComponentId, ProjectedEntityId};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn identity_camera_uses_authored_fov_and_orthographic_height() {
        let mut ids = SequenceIdGenerator::new(1);
        let mut c = ProjectedCamera {
            component: ProjectedComponentId::Author(ids.generate()),
            entity: ProjectedEntityId::Author(ids.generate()),
            projection: CameraProjection::Perspective,
            field_of_view: 60.,
            orthographic_height: 10.,
            near: 0.1,
            far: 100.,
            world: math::core::Affine3d::IDENTITY,
        };
        let perspective = authored_camera(&c, Vec2::new(200., 100.)).unwrap();
        c.projection = CameraProjection::Orthographic;
        let orthographic = authored_camera(&c, Vec2::new(200., 100.)).unwrap();
        assert_ne!(perspective.view_projection, orthographic.view_projection);
        assert_eq!(perspective.origin, [0.; 3]);
        assert_eq!(perspective.forward, [0., 0., -1.]);
        let ndc_x = |camera: StaticCamera, point: [f32; 3]| {
            let matrix = camera.view_projection;
            let clip_x = matrix[0][0] * point[0]
                + matrix[1][0] * point[1]
                + matrix[2][0] * point[2]
                + matrix[3][0];
            let clip_w = matrix[0][3] * point[0]
                + matrix[1][3] * point[1]
                + matrix[2][3] * point[2]
                + matrix[3][3];
            clip_x / clip_w
        };
        assert!((ndc_x(perspective, [1., 0., -1.]) - 0.8660254).abs() < 1e-5);
        assert!((ndc_x(orthographic, [1., 0., -1.]) - 0.1).abs() < 1e-5);
        let authored_pose = authored_pose(&c, Vec2::new(200., 100.)).unwrap();
        assert_eq!(authored_pose.eye, [0.; 3]);
        assert_eq!(authored_pose.right, [1., 0., 0.]);
        assert_eq!(authored_pose.up, [0., 1., 0.]);
        let orbit_pose = orbit_pose(OrbitCamera::default(), Vec2::new(200., 100.), 0.).unwrap();
        assert_ne!(orbit_pose.eye, orbit_pose.scene.origin);
    }
    #[test]
    fn author_camera_ignores_entity_scale_but_preserves_roll_and_world_position() {
        let mut ids = SequenceIdGenerator::new(20);
        let rotation = [
            0.,
            0.,
            std::f64::consts::FRAC_1_SQRT_2,
            std::f64::consts::FRAC_1_SQRT_2,
        ];
        let mut projected = ProjectedCamera {
            component: ProjectedComponentId::Author(ids.generate()),
            entity: ProjectedEntityId::Author(ids.generate()),
            projection: CameraProjection::Perspective,
            field_of_view: 60.,
            orthographic_height: 10.,
            near: 0.1,
            far: 100.,
            world: math::core::Affine3d::from_scale_rotation_translation(
                [1.; 3],
                rotation,
                [10., 20., 30.],
            ),
        };
        let unit = authored_pose(&projected, Vec2::new(200., 100.)).unwrap();
        projected.world = math::core::Affine3d::from_scale_rotation_translation(
            [2., 3., 4.],
            rotation,
            [10., 20., 30.],
        );
        let scaled = authored_pose(&projected, Vec2::new(200., 100.)).unwrap();
        assert_eq!(scaled.eye, [10., 20., 30.]);
        assert!(scaled.up[0] < -0.999);
        for (a, b) in unit
            .scene
            .view_projection
            .iter()
            .flatten()
            .zip(scaled.scene.view_projection.iter().flatten())
        {
            assert!((a - b).abs() < 1e-5);
        }
    }
}

#[cfg(test)]
mod eligibility_tests {
    use super::*;
    use cell_3d::{document::*, projection::*};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn author_guard_rejects_disabled_ancestor_even_with_cached_camera_but_runtime_overrides_remain_valid()
     {
        let mut ids = SequenceIdGenerator::new(22001);
        let mut scene = SceneDocument::new("Camera eligibility");
        let parent = scene.create_entity(&mut ids, None, "Parent").unwrap();
        let entity = scene
            .create_entity(&mut ids, Some(parent), "Camera")
            .unwrap();
        let component = scene
            .add_component(
                &mut ids,
                entity,
                SceneCamera::perspective_default().into_component(),
            )
            .unwrap();
        scene.set_main_camera(Some(component)).unwrap();
        let mut projection = SceneProjection {
            cameras: vec![ProjectedCamera {
                component: ProjectedComponentId::Author(component),
                entity: ProjectedEntityId::Author(entity),
                projection: CameraProjection::Perspective,
                field_of_view: 60.,
                orthographic_height: 10.,
                near: 0.1,
                far: 100.,
                world: math::core::Affine3d::IDENTITY,
            }],
            ..Default::default()
        };
        assert!(
            resolve_source_main_camera(&scene, &projection)
                .unwrap()
                .is_some()
        );
        scene.entities.get_mut(&parent).unwrap().active = false;
        assert_eq!(
            resolve_source_main_camera(&scene, &projection).unwrap_err(),
            "主相机已禁用或不在当前场景中"
        );
        // Runtime can intentionally override that frozen author activity via SceneSetActive.
        assert!(resolve_main_camera(&scene, &projection).unwrap().is_some());
        projection.cameras[0].entity = ProjectedEntityId::Author(ids.generate());
        assert!(resolve_main_camera(&scene, &projection).is_err());
    }
}

#[cfg(test)]
mod fallback_tests {
    use super::*;
    use cell_3d::{document::*, projection::*};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    fn ndc(pose: ViewCameraPose, world: [f64; 3]) -> [f64; 3] {
        let p: [f64; 4] = [
            world[0] - pose.scene.origin[0],
            world[1] - pose.scene.origin[1],
            world[2] - pose.scene.origin[2],
            1.,
        ];
        let clip: [f64; 4] = std::array::from_fn(|r| {
            (0..4)
                .map(|i| pose.scene.view_projection[i][r] as f64 * p[i])
                .sum()
        });
        [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]]
    }
    #[test]
    fn ordinary_editor_snapshot_retains_standard_view_pivot_bounds_and_discards_inertia() {
        let size = Vec2::new(800., 600.);
        let mut observer = OrbitCamera::default();
        observer
            .fit(
                Some(WorldBounds {
                    min: [900., 0., -4.],
                    max: [1100., 20., 4.],
                }),
                size,
            )
            .unwrap();
        observer.set_standard_view(render::three_d::StandardView::Top);
        let before = observer.camera_with_minimum_far(size, 1234.).unwrap();
        let seed = EditorViewSnapshot::from_presented(
            observer,
            None,
            &SceneProjection::default(),
            size,
            1234.,
        )
        .unwrap();
        assert_eq!(seed.observer().focus(), observer.focus());
        assert_eq!(seed.observer().distance(), observer.distance());
        assert_eq!(seed.observer().standard_view(), observer.standard_view());
        assert_eq!(seed.observer().camera(size).unwrap(), before);
        assert_eq!(seed.navigation_reference(), seed.observer());
    }
    #[test]
    fn observed_rolled_optics_have_identical_first_frame_and_navigable_seed() {
        let mut ids = SequenceIdGenerator::new(94001);
        let id = ids.generate();
        let mut camera = ProjectedCamera {
            component: ProjectedComponentId::Author(id),
            entity: ProjectedEntityId::Author(ids.generate()),
            projection: CameraProjection::Perspective,
            field_of_view: 73.,
            orthographic_height: 17.,
            near: 0.7,
            far: 731.,
            world: math::core::Affine3d::from_scale_rotation_translation(
                [2., 3., 4.],
                [
                    0.,
                    0.,
                    std::f64::consts::FRAC_1_SQRT_2,
                    std::f64::consts::FRAC_1_SQRT_2,
                ],
                [1e9, 12., 45.],
            ),
        };
        for projection in [
            CameraProjection::Perspective,
            CameraProjection::Orthographic,
        ] {
            camera.projection = projection;
            let scene_projection = SceneProjection {
                cameras: vec![camera.clone()],
                ..Default::default()
            };
            let size = Vec2::new(1200., 800.);
            let authored = authored_pose(&camera, size).unwrap();
            let seed = EditorViewSnapshot::from_presented(
                OrbitCamera::default(),
                Some(id),
                &scene_projection,
                size,
                1e4,
            )
            .unwrap();
            assert_eq!(seed.observing_camera, Some(id));
            assert!((seed.observer().field_of_view() - 73f64.to_radians()).abs() < 1e-12);
            assert_eq!(seed.observer().clip_range(0.), (0.7, 731.));
            if projection == CameraProjection::Orthographic {
                assert!((seed.observer().visible_height() - 17.).abs() < 1e-10);
            }
            let actual = orbit_pose(seed.observer(), size, 0.).unwrap();
            assert_eq!(actual.eye, authored.eye);
            assert_eq!(actual.right, authored.right);
            assert_eq!(actual.up, authored.up);
            for p in [[1e9, 12., 40.], [1e9 + 2., 13., 24.]] {
                for (a, b) in ndc(authored, p).iter().zip(ndc(actual, p)) {
                    assert!((a - b).abs() < 2e-6, "{a} != {b}");
                }
            }
            let mut observer = seed.observer();
            observer.pan(Vec2::new(20., 10.), size).unwrap();
            observer.zoom(5.).unwrap();
            assert_ne!(observer.focus(), seed.observer().focus());
            let before = observer.basis();
            observer.rotate(Vec2::new(12., 3.)).unwrap();
            assert_ne!(observer.basis(), before);
            assert_eq!(observer.projection(), seed.observer().projection());
        }
    }
    #[test]
    fn no_main_uses_explicit_editor_seed_even_with_ordinary_cameras_and_rejects_mismatch() {
        let mut ids = SequenceIdGenerator::new(96001);
        let mut scene = SceneDocument::new("Fallback");
        let size = Vec2::splat(512.);
        let seed = EditorViewSnapshot::from_observer(OrbitCamera::default(), size).unwrap();
        assert_eq!(
            RunCameraPlan::from_source(&scene, &SceneProjection::default(), Some(seed)).unwrap(),
            RunCameraPlan::EditorFallback(Box::new(seed))
        );
        assert!(RunCameraPlan::from_source(&scene, &SceneProjection::default(), None).is_err());
        let e = scene
            .create_entity(&mut ids, None, "Ordinary Camera")
            .unwrap();
        let c = scene
            .add_component(
                &mut ids,
                e,
                SceneCamera::perspective_default().into_component(),
            )
            .unwrap();
        let projection = SceneProjection {
            cameras: vec![ProjectedCamera {
                component: ProjectedComponentId::Author(c),
                entity: ProjectedEntityId::Author(e),
                projection: CameraProjection::Perspective,
                field_of_view: 60.,
                orthographic_height: 10.,
                near: 0.1,
                far: 100.,
                world: math::core::Affine3d::IDENTITY,
            }],
            ..Default::default()
        };
        let plan = RunCameraPlan::from_source(&scene, &projection, Some(seed)).unwrap();
        assert_eq!(plan, RunCameraPlan::EditorFallback(Box::new(seed)));
        scene.set_main_camera(Some(c)).unwrap();
        assert_eq!(
            RunCameraPlan::from_source(&scene, &projection, Some(seed)).unwrap(),
            RunCameraPlan::Authored(c)
        );
        assert!(
            plan.resolve_pose(&scene, &projection, seed.observer(), size)
                .is_err()
        );
        assert!(
            RunCameraPlan::from_source(&scene, &SceneProjection::default(), Some(seed)).is_err()
        );
        scene.entities.get_mut(&e).unwrap().active = false;
        assert!(RunCameraPlan::from_source(&scene, &projection, Some(seed)).is_err());
    }
}
