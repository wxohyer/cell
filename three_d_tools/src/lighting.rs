use crate::{
    ImportError, ImportResult,
    geometry::Selection,
    source::{IdentityTable, Parsed},
};
use cell_3d::light::{
    MAX_PUNCTUAL_LIGHTS, ModelLight, ModelLightBinding, ModelLighting, PunctualLight,
};
use std::collections::BTreeSet;

pub(crate) fn selected(parsed: &Parsed, selection: &Selection) -> BTreeSet<usize> {
    selection
        .nodes
        .iter()
        .filter_map(|(index, _)| {
            parsed
                .document
                .nodes()
                .nth(*index)?
                .light()
                .map(|l| l.index())
        })
        .collect()
}
pub(crate) fn convert(
    parsed: &Parsed,
    selection: &Selection,
    table: &IdentityTable,
) -> ImportResult<Option<ModelLighting>> {
    let selected = selected(parsed, selection);
    if selected.is_empty() {
        return Ok(None);
    }
    if selected.len() > MAX_PUNCTUAL_LIGHTS {
        return Err(ImportError::Budget("punctual light definitions"));
    }
    let mut lighting = ModelLighting::default();
    for source in parsed
        .document
        .lights()
        .into_iter()
        .flatten()
        .filter(|l| selected.contains(&l.index()))
    {
        let color_linear = source.color().map(f64::from);
        let intensity = f64::from(source.intensity());
        let light = match source.kind() {
            gltf::khr_lights_punctual::Kind::Directional => PunctualLight::Directional {
                color_linear,
                illuminance_lux: intensity,
            },
            gltf::khr_lights_punctual::Kind::Point => PunctualLight::Point {
                color_linear,
                intensity_candela: intensity,
                range_meters: source.range().map(f64::from),
            },
            gltf::khr_lights_punctual::Kind::Spot {
                inner_cone_angle,
                outer_cone_angle,
            } => PunctualLight::Spot {
                color_linear,
                intensity_candela: intensity,
                range_meters: source.range().map(f64::from),
                inner_cone_angle_rad: f64::from(inner_cone_angle),
                outer_cone_angle_rad: f64::from(outer_cone_angle),
            },
        };
        light.validate()?;
        lighting.lights.push(ModelLight {
            id: table.local(&format!("light/{}", source.index()))?,
            name: crate::transform::name(source.name(), &format!("Light {}", source.index() + 1)),
            light,
        });
    }
    for (index, _) in &selection.nodes {
        if let Some(source) = parsed.document.nodes().nth(*index).unwrap().light() {
            lighting.bindings.push(ModelLightBinding {
                node: table.local(&format!("node/{index}"))?,
                light: table.local(&format!("light/{}", source.index()))?,
            });
        }
    }
    Ok(Some(lighting))
}
