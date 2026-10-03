use super::*;
use cell_3d::{
    light::{PointLight, PunctualLight},
    projection::{ProjectedCamera, ProjectedLight},
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[test]
fn unpublished_component_candidate_changes_only_matching_preview_projection() {
    let mut ids = SequenceIdGenerator::new(7);
    let project = ids.generate();
    let asset = ids.generate();
    let component = ids.generate();
    let entity = ids.generate();
    let other_component = ids.generate();
    let base = SceneProjection {
        lights: vec![ProjectedLight {
            id: ProjectedLightId::Author(ProjectedComponentId::Author(component)),
            light: PunctualLight::Point {
                color_linear: [1.; 3],
                intensity_candela: 100.,
                range_meters: Some(10.),
            },
            world: math::core::Affine3d::IDENTITY,
        }],
        cameras: vec![ProjectedCamera {
            component: ProjectedComponentId::Author(other_component),
            entity: ProjectedEntityId::Author(entity),
            projection: cell_3d::document::CameraProjection::Perspective,
            field_of_view: 60.,
            orthographic_height: 10.,
            near: 0.1,
            far: 100.,
            world: math::core::Affine3d::IDENTITY,
        }],
        ..Default::default()
    };
    let preview = ParameterPreview {
        project,
        asset,
        project_revision: cell_project::ProjectRevision::new(1),
        author_revision: 1,
        entity,
        component,
        kind: SceneComponentKind::PointLight(PointLight {
            color_linear: [0.5, 1., 1.],
            intensity_candela: 125.,
            range_meters: Some(10.),
        }),
    };
    let candidate = projected_parameter_candidate(&base, Some(&preview));
    assert_eq!(base.lights[0].light.intensity(), 100.);
    assert_eq!(candidate.lights[0].light.intensity(), 125.);
    assert_eq!(candidate.cameras, base.cameras);
}
