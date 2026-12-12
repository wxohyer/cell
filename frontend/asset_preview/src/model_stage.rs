//! Disposable surfaces for the model tab. Both renderers consume the same geometry recipe.
use crate::material_preview::geometry::{PreviewGeometry, version};
use cell_3d::{
    projection::{Versioned, WorldBounds},
    render_recipe::{StagePreset, StageRecipe, generate_stage_geometry, stage_part_transform},
};
use cell_3d_tools::{ImportControl, PreviewGeometryLimits, encode_preview_geometry};
use math::{Color32, color::linear_f32_from_gamma_u8};

pub(crate) const STAGE_COUNT: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageField {
    Width,
    Depth,
    Height,
    Diameter,
    Radius,
    WallHeight,
    WallDistance,
    Rotation,
    StepInset,
    SweepRadius,
    RingDiameter,
    Thickness,
    ArchWidth,
    ArchHeight,
}

impl StageField {
    pub(crate) fn spec(self) -> (&'static str, (f32, f32), f32) {
        use StageField::*;
        match self {
            Width => ("宽度", (1., 12.), 0.05),
            Depth => ("深度", (1., 12.), 0.05),
            Height => ("台高", (0.04, 0.5), 0.01),
            Diameter => ("台面直径", (0.4, 3.), 0.01),
            Radius => ("圆角半径", (0.01, 0.4), 0.01),
            WallHeight => ("墙高", (1.5, 5.), 0.05),
            WallDistance => ("墙距", (0.9, 3.), 0.05),
            Rotation => ("旋转（°）", (-180., 180.), 1.),
            StepInset => ("每级退距", (0.05, 0.45), 0.01),
            SweepRadius => ("弧面半径", (0.1, 1.2), 0.01),
            RingDiameter => ("光环直径", (1.2, 3.), 0.05),
            Thickness => ("厚度", (0.03, 0.22), 0.01),
            ArchWidth => ("拱门宽度", (1.3, 3.), 0.05),
            ArchHeight => ("拱门高度", (1.4, 3.), 0.05),
        }
    }
}

// IDs 0..=2 predate the additional studio sets. Do not derive them from card order.
pub(crate) fn fields(index: usize) -> &'static [StageField] {
    use StageField::*;
    match index {
        0 => &[Diameter, Height],
        1 => &[Width, Depth, Rotation],
        2 => &[WallHeight, SweepRadius, Rotation],
        3 => &[WallDistance, WallHeight, Rotation],
        4 => &[Width, Depth, Height, Radius, Rotation],
        5 => &[Diameter, Height, StepInset],
        6 => &[Width, Height, StepInset, Radius, Rotation],
        7 => &[Diameter, Height, RingDiameter, Thickness, Rotation],
        8 => &[ArchWidth, ArchHeight, Thickness, WallDistance, Rotation],
        _ => &[],
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct StageParameters([Option<f32>; StageField::ArchHeight as usize + 1]);

impl StageParameters {
    pub(crate) fn with(mut self, field: StageField, value: f32) -> Self {
        self.0[field as usize] = Some(value);
        self
    }

    pub(crate) fn get(self, index: usize, field: StageField, footprint: f32) -> f32 {
        use StageField::*;
        self.0[field as usize].unwrap_or_else(|| match field {
            Width | Depth if index == 1 => 12.,
            Width if index == 6 => 1.2,
            Width | Depth => 1.5,
            Height if index == 0 => (footprint * 0.075).max(0.04),
            Height if index == 5 => 0.2,
            Height if index == 6 => 0.3,
            Height => 0.12,
            Diameter if index == 0 => footprint,
            Diameter => 1.4,
            Radius => 0.06,
            WallHeight => 3.,
            WallDistance => 1.35,
            Rotation if index == 3 => -10.,
            Rotation => 0.,
            StepInset if index == 5 => 0.3,
            StepInset => 0.25,
            SweepRadius => 0.8,
            RingDiameter => 1.5,
            Thickness if index == 8 => 0.16,
            Thickness => 0.08,
            ArchWidth => 1.8,
            ArchHeight => 2.,
        })
    }
}

pub(crate) fn round_footprint(bounds: Option<WorldBounds>) -> f32 {
    let Some(bounds) = bounds else { return 1.5 };
    let [width, height, depth] = std::array::from_fn(|i| bounds.max[i] - bounds.min[i]);
    let extent = width.max(height).max(depth).max(0.01);
    (1.18 * width.hypot(depth) / extent).max(0.42) as f32
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct StageSurface {
    pub index: usize,
    pub color: Color32,
    pub parameters: StageParameters,
}

impl StageSurface {
    pub fn geometry(self, bounds: WorldBounds) -> Result<Vec<PreviewGeometry>, String> {
        let recipe = self.recipe(Some(bounds));
        recipe.validate()?;
        recipe
            .parts
            .iter()
            .filter(|part| part.visible)
            .map(|part| {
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
            })
            .collect()
    }

    pub fn recipe(self, bounds: Option<WorldBounds>) -> StageRecipe {
        use StageField::*;
        use StagePreset::*;
        let footprint = round_footprint(bounds);
        let get = |field| f64::from(self.parameters.get(self.index, field, footprint));
        let mut recipe = match self.index {
            1 => StageRecipe::flat_floor(),
            2 => StageRecipe::from_preset(Cyclorama),
            3 => StageRecipe::from_preset(CornerStudio),
            4 => StageRecipe::from_preset(SquarePedestal),
            5 => StageRecipe::from_preset(TieredPedestal),
            6 => StageRecipe::from_preset(SteppedPedestal),
            7 => StageRecipe::from_preset(HaloStage),
            8 => StageRecipe::from_preset(ArchNiche),
            _ => StageRecipe::from_preset(RoundPedestal),
        };
        recipe.rotation_y_degrees = get(Rotation);
        let parts = &mut recipe.parts;
        match recipe.preset {
            None => parts[0].size = [get(Width), 0.01, get(Depth)],
            Some(Cyclorama) => {
                parts[0].size = [32., get(WallHeight), 5.];
                parts[0].radius = get(SweepRadius);
            }
            Some(CornerStudio) => {
                let (d, h) = (get(WallDistance), get(WallHeight));
                // Join the two inner wall faces exactly; extend the floor to both open sides.
                let span = 6. + d;
                parts[0].size = [12., 0.01, 12.];
                parts[1].size = [span + 0.08, h, 0.08];
                parts[1].position = [(6. - d - 0.08) * 0.5, h * 0.5, -d - 0.04];
                parts[2].size = [span, h, 0.08];
                parts[2].position = [-d - 0.04, h * 0.5, (6. - d) * 0.5];
            }
            Some(ArchNiche) => {
                let (w, h, t, d) = (
                    get(ArchWidth),
                    get(ArchHeight),
                    get(Thickness),
                    get(WallDistance),
                );
                parts[0].size = [12., 0.01, 12.];
                parts[1].size = [12., h + 1., 0.08];
                parts[1].position = [0., (h + 1.) * 0.5, -d - t - 0.04];
                parts[2].size = [w, h, t];
                parts[2].position = [0., h * 0.5, -d];
                parts[2].radius = t;
            }
            Some(HaloStage) => {
                let (d, h, r, t) = (
                    get(Diameter),
                    get(Height),
                    get(RingDiameter),
                    get(Thickness),
                );
                parts[0].position[1] = -h;
                parts[1].size = [d, h, d];
                parts[1].position[1] = -h * 0.5;
                parts[2].size = [r, r, t];
                parts[2].radius = t * 0.5;
                parts[2].position = [0., (r + t) * 0.5 - h, -(d * 0.5 + t * 0.5 + 0.15)];
            }
            Some(preset) => {
                // The supporting top always stays at y = 0 as tiers grow downwards.
                let round = matches!(preset, RoundPedestal | TieredPedestal);
                let w = get(if round { Diameter } else { Width });
                let depth = if preset == SquarePedestal {
                    get(Depth)
                } else {
                    w
                };
                let count = parts.len();
                let rise = get(Height) / count as f64;
                for (i, part) in parts.iter_mut().rev().enumerate() {
                    let extra = 2. * i as f64 * get(StepInset);
                    part.size = [w + extra, rise, depth + extra];
                    part.position[1] = -(i as f64 + 0.5) * rise;
                    if !round {
                        part.radius = get(Radius);
                    }
                }
            }
        }
        for surface in parts {
            surface.color = linear_surface_color(self.color);
            surface.roughness = SURFACE_ROUGHNESS;
        }
        recipe
    }
}

pub(crate) const SURFACE_ROUGHNESS: f32 = 0.78;

pub(crate) fn linear_surface_color(color: Color32) -> [f32; 3] {
    [color.r(), color.g(), color.b()].map(linear_f32_from_gamma_u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_controls::{ModelControlAction::*, ModelControlState};

    #[test]
    fn every_preset_builds_at_default_and_extreme_dimensions() {
        let bounds = WorldBounds {
            min: [-1., 0., -1.],
            max: [1., 3., 1.],
        };
        let mut state = ModelControlState::default();
        state.round_footprint = round_footprint(Some(bounds));
        for (index, count) in [1, 1, 1, 3, 1, 2, 3, 3, 3].into_iter().enumerate() {
            assert!(state.apply_stage(Stage(index)));
            for end in [None, Some(false), Some(true)] {
                for &field in fields(index) {
                    let (_, (lo, hi), _) = field.spec();
                    assert!((lo..=hi).contains(&state.stage_parameter(field).unwrap()));
                    if let Some(upper) = end {
                        assert!(
                            state.apply_stage(StageParameter(field, if upper { hi } else { lo }))
                        );
                    }
                }
                let surface = state.stage_surface();
                let recipe = surface.recipe(Some(bounds));
                assert_eq!(surface.geometry(bounds).unwrap().len(), count);
                for part in &recipe.parts {
                    assert_eq!(part.color, linear_surface_color(state.stage_color));
                }
                if matches!(index, 0 | 4 | 5 | 6) {
                    let mut top = 0.;
                    for part in recipe.parts.iter().rev() {
                        assert!((part.position[1] + part.size[1] * 0.5 - top).abs() < 1e-8);
                        top -= part.size[1];
                    }
                }
            }
        }
    }

    #[test]
    fn shape_overrides_survive_switches_and_reset_independently_from_tint() {
        use StageField::*;
        let mut state = ModelControlState::default();
        let tint = Color32::from_rgb(117, 155, 147);
        assert!(state.apply_stage(StageColor(tint)));
        assert!(state.apply_stage(Stage(3)));
        let original = state.stage_parameter(WallDistance);
        assert!(state.apply_stage(StageParameter(WallDistance, 2.)));
        assert!(state.apply_stage(Stage(8)));
        assert!(state.apply_stage(StageParameter(WallDistance, 1.)));
        assert!(state.apply_stage(Stage(3)));
        assert!(!state.apply_stage(Stage(STAGE_COUNT)));
        assert!(!state.apply_stage(StageParameter(ArchWidth, 1.5)));
        assert!(!state.apply_stage(StageParameter(WallDistance, f32::NAN)));
        assert!(!state.apply_stage(StageParameter(WallDistance, 3.1)));
        assert_eq!(state.stage_parameter(WallDistance), Some(2.));
        assert!(state.apply_stage(ResetStage));
        assert_eq!(state.stage_parameter(WallDistance), original);
        assert_eq!(state.stage_color, tint);
        assert!(state.apply_stage(Stage(8)));
        assert_eq!(state.stage_parameter(WallDistance), Some(1.));
    }
}
