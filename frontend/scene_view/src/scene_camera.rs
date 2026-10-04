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

/// Resolve the fixed main-camera identity against the current runtime projection.
/// Runtime activity overrides belong to the projection, not the frozen author state.
pub fn resolve_main_camera<'a>(
    scene: &cell_3d::document::SceneDocument,
    projection: &'a cell_3d::projection::SceneProjection,
) -> Result<Option<&'a ProjectedCamera>, String> {
    if scene.schema_version < cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION {
        return Ok(None);
    }
    let main = scene.main_camera.ok_or("请先设置主相机")?;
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
        let mut scene = SceneDocument::new_parametric("Camera eligibility");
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
