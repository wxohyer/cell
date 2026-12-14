use super::*;
use cell_id::SequenceIdGenerator;
use cell_player::runtime_scene_host::test_support::append_prefab_projection_for_test as append_prefab_projection;

#[test]
fn combining_runtime_prefab_rejects_total_light_budget_before_mutating_projection() {
    use cell_3d::{
        light::{AreaLight, PunctualLight},
        projection::{
            ProjectedAreaLight, ProjectedComponentId, ProjectedEntityId, ProjectedLight,
            ProjectedLightId, SceneProjection,
        },
    };
    use cell_id::IdGeneratorExt;
    let mut ids = SequenceIdGenerator::new(77);
    let mut output = SceneProjection {
        lights: (0..30)
            .map(|_| ProjectedLight {
                id: ProjectedLightId::Author(ProjectedComponentId::Author(ids.generate())),
                light: PunctualLight::Point {
                    color_linear: [1.; 3],
                    intensity_candela: 1.,
                    range_meters: None,
                },
                world: math::core::Affine3d::IDENTITY,
            })
            .collect(),
        ..Default::default()
    };
    let source = SceneProjection {
        area_lights: (0..3)
            .map(|_| ProjectedAreaLight {
                component: ProjectedComponentId::Author(ids.generate()),
                entity: ProjectedEntityId::Author(ids.generate()),
                light: AreaLight {
                    color_linear: [1.; 3],
                    luminous_flux_lm: 1.,
                    width_meters: 1.,
                    height_meters: 1.,
                },
                world: math::core::Affine3d::IDENTITY,
            })
            .collect(),
        ..Default::default()
    };
    let before = output.clone();
    assert_eq!(
        append_prefab_projection(&mut output, &source, ids.generate()),
        Err(RuntimeSceneHostError::Budget)
    );
    assert_eq!(output, before);
}
