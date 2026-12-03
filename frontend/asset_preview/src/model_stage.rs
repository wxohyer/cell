//! Disposable surfaces for the model tab. Both renderers consume the same geometry recipe.
use crate::material_preview::geometry::{PreviewGeometry, version};
use cell_3d::{
    projection::{Versioned, WorldBounds},
    render_recipe::{StagePreset, StageRecipe, generate_stage_geometry, stage_part_transform},
};
use cell_3d_tools::{ImportControl, PreviewGeometryLimits, encode_preview_geometry};
use math::{Color32, color::linear_f32_from_gamma_u8};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct StageSurface {
    pub index: usize,
    pub color: Color32,
}

impl StageSurface {
    pub fn geometry(self, bounds: WorldBounds) -> Result<PreviewGeometry, String> {
        let recipe = stage_recipe(self.index, self.color, Some(bounds));
        let part = &recipe.parts[0];
        let mesh = generate_stage_geometry(part, &|| false).map_err(|e| e.to_string())?;
        let mut packed = encode_preview_geometry(
            &mesh,
            part.kind.key(),
            PreviewGeometryLimits::default(),
            &ImportControl::default(),
        )
        .map_err(|e| e.to_string())?;
        packed.model.nodes[0].transform =
            stage_part_transform(&recipe, part, bounds.min, bounds.max);
        let id = packed.model.meshes[0].primitives[0].id.clone();
        Ok(PreviewGeometry {
            model: Versioned {
                version: version(),
                document: packed.model,
            },
            bytes: packed.bytes.into(),
            verified: [(id, packed.verified)].into(),
        })
    }
}

pub(crate) fn stage_recipe(
    index: usize,
    color: Color32,
    bounds: Option<WorldBounds>,
) -> StageRecipe {
    let mut recipe = match index {
        1 => {
            let mut recipe = StageRecipe::flat_floor();
            recipe.parts[0].size = [12., 0.01, 12.];
            recipe
        }
        2 => {
            let mut recipe = StageRecipe::from_preset(StagePreset::Cyclorama);
            // A broad sweep keeps the side of the backdrop outside a three-quarter product shot.
            recipe.parts[0].size[0] = 32.;
            recipe
        }
        _ => {
            let mut recipe = StageRecipe::from_preset(StagePreset::RoundPedestal);
            if let Some(bounds) = bounds {
                let [width, height, depth] = std::array::from_fn(|i| bounds.max[i] - bounds.min[i]);
                let extent = width.max(height).max(depth).max(0.01);
                // Enclose all four footprint corners, leaving a narrow rim even on tall subjects.
                let diameter = (1.18 * width.hypot(depth) / extent).max(0.42);
                let thickness = diameter * 0.075;
                recipe.parts[0].size = [diameter, thickness, diameter];
                recipe.parts[0].position[1] = -0.5 * thickness;
            }
            recipe
        }
    };
    let surface = &mut recipe.parts[0];
    surface.color = linear_surface_color(color);
    surface.roughness = SURFACE_ROUGHNESS;
    recipe
}

pub(crate) const SURFACE_ROUGHNESS: f32 = 0.78;

pub(crate) fn linear_surface_color(color: Color32) -> [f32; 3] {
    [color.r(), color.g(), color.b()].map(linear_f32_from_gamma_u8)
}
