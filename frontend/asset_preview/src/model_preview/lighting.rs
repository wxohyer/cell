//! Model-relative analytic studio lights. Each pane is expanded into Cell's
//! bounded area-light approximation once per rig/pose/lighting change.
use super::*;
use crate::model_lighting::studio_recipe_with_fill;
use cell_3d::render_recipe::StudioLight;
use math::camera_navigation::{add, cross, mul, normalize};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct RigKey {
    index: usize,
    bounds: WorldBounds,
    rotation: f32,
    intensity: f32,
    fill: f32,
}

impl RigKey {
    pub(super) fn new(
        index: usize,
        bounds: WorldBounds,
        environment: StudioEnvironment,
        fill: f32,
    ) -> Self {
        Self {
            index,
            fill,
            bounds,
            rotation: environment.rotation_radians,
            intensity: environment.intensity,
        }
    }

    fn prepare(self) -> Result<PreparedPreviewLights, String> {
        let recipe = studio_recipe_with_fill(self.index, self.rotation, self.intensity, self.fill)
            .ok_or("未知工作室布光")?;
        let scale = (0..3)
            .map(|i| self.bounds.max[i] - self.bounds.min[i])
            .fold(0.01f64, f64::max);
        let center = std::array::from_fn(|i| (self.bounds.min[i] + self.bounds.max[i]) * 0.5);
        let mut lights = Vec::with_capacity(recipe.lights.len());
        for light in recipe.lights {
            let StudioLight::Rectangle {
                position,
                target,
                size,
                radiance,
            } = light
            else {
                return Err("所选工作室预设包含不支持的灯型".into());
            };
            let normal = normalize(std::array::from_fn(|i| target[i] - position[i]))?;
            let up = if normal[1].abs() > 0.99 {
                [1., 0., 0.]
            } else {
                [0., 1., 0.]
            };
            let u = mul(normalize(cross(up, normal))?, size[0] * scale);
            let v = mul(normalize(cross(normal, u))?, size[1] * scale);
            let position = add(center, mul(position, scale));
            lights.push(PreviewLight::Rectangle {
                corner: add(position, mul(add(u, v), -0.5)),
                u,
                v,
                radiance: radiance.map(|value| f64::from(value * recipe.intensity)),
            });
        }
        PreparedPreviewLights::prepare(&lights).map_err(|e| e.to_string())
    }
}

pub(super) fn update_lights(
    cache: &mut Option<(RigKey, PreparedPreviewLights)>,
    view: &mut StaticSceneView,
    key: Option<RigKey>,
) -> Result<(), String> {
    if let Some(key) = key {
        if cache.as_ref().is_none_or(|(previous, _)| *previous != key) {
            *cache = Some((key, key.prepare()?));
        }
        view.set_preview_lights(cache.as_ref().map(|(_, rig)| rig.clone()));
    } else {
        *cache = None;
        view.set_transient_lights(Some(Vec::new()))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
