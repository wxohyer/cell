//! Bounded, deterministic quadrature of authored one-sided rectangular emitters.
use super::StaticRenderError;
use cell_3d::{
    light::{MAX_AREA_LIGHTS, MAX_PUNCTUAL_LIGHTS, PunctualLight},
    projection::{ProjectedLight, ProjectedLightId, SceneProjection},
};
use math::core::Affine3d;

pub(super) const SAMPLES_PER_AREA: usize = 16;
pub(super) const MAX_RENDER_LIGHTS: usize =
    MAX_PUNCTUAL_LIGHTS + MAX_AREA_LIGHTS * SAMPLES_PER_AREA;

pub(super) fn render_lights(
    projection: &SceneProjection,
) -> Result<Vec<ProjectedLight>, StaticRenderError> {
    if projection.lights.len() > MAX_PUNCTUAL_LIGHTS
        || projection.area_lights.len() > MAX_AREA_LIGHTS
        || projection.lights.len() + projection.area_lights.len() > MAX_PUNCTUAL_LIGHTS
    {
        return Err(StaticRenderError::Budget("lights"));
    }
    let mut lights = projection.lights.clone();
    for area in &projection.area_lights {
        area.light.validate()?;
        let columns = area.world.columns();
        let [a, b, _, _] = columns;
        let cross = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        let length = cross[0].hypot(cross[1]).hypot(cross[2]);
        let determinant = area.world.determinant();
        let world_area = area.light.width_meters * area.light.height_meters * length;
        if !area.world.is_finite()
            || !length.is_finite()
            || length <= 1e-12
            || !determinant.is_finite()
            || determinant.abs() <= 1e-15
            || !world_area.is_finite()
            || world_area <= 1e-12
        {
            return Err(StaticRenderError::NonFinite);
        }
        let normal = cross.map(|component| -component / length * determinant.signum());
        let sample_intensity =
            area.light.luminous_flux_lm / (std::f64::consts::PI * SAMPLES_PER_AREA as f64);
        for index in 0..SAMPLES_PER_AREA {
            let x = ((index % 4) as f64 + 0.5) / 4.0 - 0.5;
            let y = ((index / 4) as f64 + 0.5) / 4.0 - 0.5;
            let position = area.world.transform_point([
                x * area.light.width_meters,
                y * area.light.height_meters,
                0.0,
            ]);
            let world = Affine3d::from_columns([a, b, normal.map(|n| -n), position]);
            if !world.is_finite() {
                return Err(StaticRenderError::NonFinite);
            }
            lights.push(ProjectedLight {
                id: ProjectedLightId::AreaSample {
                    component: area.component,
                    index: index as u8,
                },
                // With inner=0 and outer=π/2, Spot's cosine-space falloff is Lambert's cosθ.
                light: PunctualLight::Spot {
                    color_linear: area.light.color_linear,
                    intensity_candela: sample_intensity,
                    range_meters: None,
                    inner_cone_angle_rad: 0.0,
                    outer_cone_angle_rad: std::f64::consts::FRAC_PI_2,
                },
                world,
            });
        }
    }
    Ok(lights)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::{
        light::AreaLight,
        projection::{ProjectedAreaLight, ProjectedComponentId, ProjectedEntityId},
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn area_sampling_preserves_flux_and_transformed_single_sided_normal() {
        let mut ids = SequenceIdGenerator::new(1);
        let area = ProjectedAreaLight {
            component: ProjectedComponentId::Author(ids.generate()),
            entity: ProjectedEntityId::Author(ids.generate()),
            light: AreaLight {
                color_linear: [1.; 3],
                luminous_flux_lm: 160.,
                width_meters: 2.,
                height_meters: 1.,
            },
            world: Affine3d::from_scale_rotation_translation(
                [-2., 3., 1.],
                [0., 0., 0., 1.],
                [4., 5., 6.],
            ),
        };
        let result = render_lights(&SceneProjection {
            area_lights: vec![area],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(result.len(), SAMPLES_PER_AREA);
        let total = result
            .iter()
            .map(|sample| sample.light.intensity())
            .sum::<f64>();
        assert!((total - 160. / std::f64::consts::PI).abs() < 1e-9);
        assert!(
            result
                .iter()
                .all(|sample| sample.world.transform_vector([0., 0., -1.])[2] < 0.)
        );
    }
    #[test]
    fn composed_author_light_budget_counts_area_as_one_light() {
        let mut ids = SequenceIdGenerator::new(40);
        let punctual = (0..30)
            .map(|_| ProjectedLight {
                id: ProjectedLightId::Author(ProjectedComponentId::Author(ids.generate())),
                light: PunctualLight::Point {
                    color_linear: [1.; 3],
                    intensity_candela: 1.,
                    range_meters: None,
                },
                world: Affine3d::IDENTITY,
            })
            .collect();
        let area_lights = (0..3)
            .map(|_| ProjectedAreaLight {
                component: ProjectedComponentId::Author(ids.generate()),
                entity: ProjectedEntityId::Author(ids.generate()),
                light: AreaLight {
                    color_linear: [1.; 3],
                    luminous_flux_lm: 1.,
                    width_meters: 1.,
                    height_meters: 1.,
                },
                world: Affine3d::IDENTITY,
            })
            .collect();
        assert!(
            render_lights(&SceneProjection {
                lights: punctual,
                area_lights,
                ..Default::default()
            })
            .is_err()
        );
    }
    #[test]
    fn sheared_world_places_rectangle_samples_without_changing_total_flux() {
        let mut ids = SequenceIdGenerator::new(90);
        let area = ProjectedAreaLight {
            component: ProjectedComponentId::Author(ids.generate()),
            entity: ProjectedEntityId::Author(ids.generate()),
            light: AreaLight {
                color_linear: [1.; 3],
                luminous_flux_lm: 32.,
                width_meters: 2.,
                height_meters: 1.,
            },
            world: Affine3d::from_columns([[2., 0., 0.], [1., 3., 0.], [0., 0., 1.], [4., 5., 6.]]),
        };
        let samples = render_lights(&SceneProjection {
            area_lights: vec![area],
            ..Default::default()
        })
        .unwrap();
        let first = samples[0].world.columns()[3];
        assert!((first[0] - 2.125).abs() < 1e-12);
        assert!((first[1] - 3.875).abs() < 1e-12);
        assert_eq!(first[2], 6.);
        assert!(
            (samples
                .iter()
                .map(|light| light.light.intensity())
                .sum::<f64>()
                - 32. / std::f64::consts::PI)
                .abs()
                < 1e-10
        );
    }
}
