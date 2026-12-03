//! Pure render parameters, deterministic presets and stable project recipe data.
//! No project I/O, source locator, GPU or UI ownership.
use serde::{Deserialize, Serialize};

mod catcher;
mod geometry;
pub use catcher::ShadowCatcher;
mod grounded;
pub use grounded::GroundedBackground;
mod asset;
mod parameters;
pub use asset::*;
pub use geometry::{
    StageGeometryEstimate, estimate_stage_geometry, generate_stage_geometry, stage_part_transform,
};
pub use parameters::*;

macro_rules! preset_enum {
    ($name:ident { $($variant:ident => ($key:literal, $label:literal)),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $key)] $variant),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub fn key(self) -> &'static str { match self { $(Self::$variant => $key),+ } }
            pub fn label(self) -> &'static str { match self { $(Self::$variant => $label),+ } }
            pub fn from_key(key: &str) -> Option<Self> { Self::ALL.iter().copied().find(|v| v.key() == key) }
        }
    };
}
preset_enum!(StudioPreset {
    Softbox => ("softbox", "经典三点柔光"),
    Clamshell => ("clamshell", "蝶形美妆光"),
    Product => ("product", "双条产品高光"),
    HighKey => ("highKey", "高调商业光"),
    Dramatic => ("dramatic", "低调轮廓光"),
    Rembrandt => ("rembrandt", "伦勃朗侧光"),
    Split => ("split", "分割侧光"),
    Daylight => ("daylight", "柔和日光"),
});
preset_enum!(StagePreset {
    Cyclorama => ("cyclorama", "无缝影棚"),
    ArchNiche => ("arch-niche", "拱形壁龛"),
    CornerStudio => ("corner-studio", "转角影棚"),
    HaloStage => ("halo-stage", "光环展台"),
    RoundPedestal => ("round-pedestal", "圆形展台"),
    SquarePedestal => ("square-pedestal", "方形展台"),
    TieredPedestal => ("tiered-pedestal", "双层圆台"),
    SteppedPedestal => ("stepped-pedestal", "阶梯展台"),
});

/// Coordinates and edge lengths are normalized to the frozen model's maximum extent.
/// Rectangle energy is linear radiance; directionals use linear incident radiance.
/// These are Cell lighting recipes, not unconverted Three.js photometric intensities.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StudioLight {
    Rectangle {
        position: [f64; 3],
        target: [f64; 3],
        size: [f64; 2],
        radiance: [f32; 3],
    },
    Directional {
        direction: [f64; 3],
        radiance: [f32; 3],
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudioRecipe {
    /// None means the user edited a generated light.
    #[serde(deserialize_with = "parameters::required_optional")]
    pub preset: Option<StudioPreset>,
    pub enabled: bool,
    pub include_source_lights: bool,
    pub intensity: f32,
    pub lights: Vec<StudioLight>,
}
impl StudioRecipe {
    pub fn from_preset(preset: StudioPreset) -> Self {
        let rectangle = |position, size, radiance| StudioLight::Rectangle {
            position,
            target: [0.; 3],
            size,
            radiance,
        };
        let warm = [7., 6.3, 5.6];
        let neutral = [5.; 3];
        let cool = [2., 2.8, 4.];
        let lights = match preset {
            StudioPreset::Softbox => vec![
                rectangle([1.5, 1.6, 1.7], [1.3; 2], warm),
                rectangle([-1.6, 0.8, 1.], [1.1; 2], cool),
                rectangle([0.4, 1.5, -1.6], [0.9; 2], neutral),
            ],
            StudioPreset::Clamshell => vec![
                rectangle([0., 1.5, 1.6], [1.2, 0.8], warm),
                rectangle([0., -0.6, 1.4], [1.2, 0.5], [2.; 3]),
                rectangle([0.8, 1., -1.5], [0.7, 1.2], neutral),
            ],
            StudioPreset::Product => vec![
                rectangle([-1.3, 0.8, 1.2], [0.25, 1.8], warm),
                rectangle([1.3, 0.8, 1.2], [0.25, 1.8], neutral),
                rectangle([0., 1.8, -0.5], [1.5, 0.8], [3.; 3]),
                rectangle([0., 0.6, -1.6], [0.4, 1.5], cool),
            ],
            StudioPreset::HighKey => vec![
                rectangle([1.5, 1.2, 1.5], [2.; 2], [6.; 3]),
                rectangle([-1.5, 1.2, 1.5], [2.; 2], [6.; 3]),
                rectangle([0., 2., 0.], [2.; 2], [5.; 3]),
                rectangle([0., 0.8, -1.8], [2.; 2], [4.; 3]),
            ],
            StudioPreset::Dramatic => vec![
                rectangle([1.5, 1.1, -1.2], [0.3, 1.6], [9., 7., 5.]),
                rectangle([-1.5, 0.8, -1.], [0.3, 1.4], [3., 4., 7.]),
                rectangle([0., 0.5, 1.8], [1.; 2], [0.35; 3]),
            ],
            StudioPreset::Rembrandt => vec![
                rectangle([-1.3, 1.5, 1.2], [0.8; 2], warm),
                rectangle([1.5, 0.4, 1.4], [1.4; 2], [0.8; 3]),
                rectangle([0.9, 1.3, -1.6], [0.5, 1.3], [3.; 3]),
            ],
            StudioPreset::Split => vec![
                rectangle([-1.7, 0.6, 0.], [0.7, 1.5], warm),
                rectangle([1.6, 0.5, 0.8], [1.; 2], [0.2; 3]),
                rectangle([0.5, 1.1, -1.6], [0.4, 1.5], [3.; 3]),
            ],
            StudioPreset::Daylight => vec![
                StudioLight::Directional {
                    direction: [-0.6, -1., -0.4],
                    radiance: [3., 2.7, 2.3],
                },
                rectangle([-1.4, 1., 1.2], [2.; 2], [0.7, 1., 1.5]),
                rectangle([1.2, 0.6, -1.4], [1.5; 2], [0.5; 3]),
            ],
        };
        Self {
            preset: Some(preset),
            enabled: true,
            include_source_lights: true,
            intensity: 1.,
            lights,
        }
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.lights.len() > 32
            || !self.intensity.is_finite()
            || !(0. ..=16.).contains(&self.intensity)
        {
            return Err("invalid studio budget/intensity");
        }
        for light in &self.lights {
            let radiance = match light {
                StudioLight::Rectangle {
                    position,
                    target,
                    size,
                    radiance,
                } => {
                    if position
                        .iter()
                        .chain(target)
                        .any(|v| !v.is_finite() || v.abs() > 100.)
                        || size
                            .iter()
                            .any(|v| !v.is_finite() || !(0.001..=100.).contains(v))
                        || (0..3)
                            .map(|i| (position[i] - target[i]).powi(2))
                            .sum::<f64>()
                            < 1e-12
                    {
                        return Err("invalid rectangle");
                    }
                    radiance
                }
                StudioLight::Directional {
                    direction,
                    radiance,
                } => {
                    if direction.iter().any(|v| !v.is_finite() || v.abs() > 100.)
                        || direction.iter().map(|v| v * v).sum::<f64>() < 1e-12
                    {
                        return Err("invalid direction");
                    }
                    radiance
                }
            };
            if radiance
                .iter()
                .any(|v| !v.is_finite() || !(0. ..=10000.).contains(v))
            {
                return Err("invalid light radiance");
            }
        }
        Ok(())
    }
}

preset_enum!(StagePartKind {
    Floor => ("floor", "地面"), Wall => ("wall", "背板"),
    RoundPedestal => ("round-pedestal", "圆台"), SquarePedestal => ("square-pedestal", "方台"),
    Arch => ("arch", "拱门"), Halo => ("halo", "光环"), Cyclorama => ("cyclorama", "无缝背景"),
});
impl StagePartKind {
    pub fn uses_radius(self) -> bool {
        matches!(
            self,
            Self::SquarePedestal | Self::Arch | Self::Halo | Self::Cyclorama
        )
    }
    pub fn uses_size_axis(self, axis: usize) -> bool {
        axis < 3 && !(self == Self::Floor && axis == 1)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StagePart {
    pub kind: StagePartKind,
    pub visible: bool,
    pub locked: bool,
    pub size: [f64; 3],
    pub position: [f64; 3],
    pub rotation_y_degrees: f64,
    pub radius: f64,
    pub color: [f32; 3],
    pub roughness: f32,
    pub metallic: f32,
}
impl StagePart {
    fn floor() -> Self {
        Self::new(StagePartKind::Floor, [6., 0.01, 6.], [0.; 3])
    }

    fn new(kind: StagePartKind, size: [f64; 3], position: [f64; 3]) -> Self {
        Self {
            kind,
            visible: true,
            locked: false,
            size,
            position,
            rotation_y_degrees: 0.,
            radius: 0.04,
            color: [0.18, 0.19, 0.21],
            roughness: 0.65,
            metallic: 0.,
        }
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if self
            .size
            .iter()
            .any(|v| !v.is_finite() || !(0.001..=100.).contains(v))
            || self
                .position
                .iter()
                .any(|v| !v.is_finite() || v.abs() > 100.)
            || !self.rotation_y_degrees.is_finite()
            || self.rotation_y_degrees.abs() > 36000.
            || !self.radius.is_finite()
            || !(0.001..=10.).contains(&self.radius)
            || self
                .color
                .iter()
                .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
            || !self.roughness.is_finite()
            || !(0.02..=1.).contains(&self.roughness)
            || !self.metallic.is_finite()
            || !(0. ..=1.).contains(&self.metallic)
        {
            return Err("invalid stage part");
        }
        match self.kind {
            StagePartKind::SquarePedestal if self.radius > self.size[0].min(self.size[2]) * 0.5 => {
                Err("square radius exceeds footprint")
            }
            StagePartKind::Arch | StagePartKind::Halo
                if self.radius >= self.size[0].min(self.size[1]) * 0.25 =>
            {
                Err("ring thickness exceeds aperture")
            }
            StagePartKind::Cyclorama if self.radius > self.size[1].min(self.size[2]) => {
                Err("cyclorama radius exceeds dimensions")
            }
            _ => Ok(()),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageRecipe {
    #[serde(deserialize_with = "parameters::required_optional")]
    pub preset: Option<StagePreset>,
    pub enabled: bool,
    /// True: dimensions relative to model maximum extent. False: world metres.
    pub fit_model: bool,
    pub scale: f64,
    pub offset: [f64; 3],
    pub rotation_y_degrees: f64,
    pub parts: Vec<StagePart>,
}
impl StageRecipe {
    pub fn flat_floor() -> Self {
        Self::from_parts(None, vec![StagePart::floor()])
    }

    pub fn from_preset(preset: StagePreset) -> Self {
        use StagePartKind::*;
        let p = StagePart::new;
        let floor = StagePart::floor;
        let round = |size: f64, h: f64, y: f64| p(RoundPedestal, [size, h, size], [0., y, 0.]);
        let square = |size: f64, h: f64, y: f64| p(SquarePedestal, [size, h, size], [0., y, 0.]);
        let parts = match preset {
            StagePreset::Cyclorama => {
                let mut part = p(Cyclorama, [6., 3., 5.], [0., 0., 0.]);
                part.radius = 0.8;
                vec![part]
            }
            StagePreset::ArchNiche => vec![
                floor(),
                p(Wall, [4., 3., 0.08], [0., 1.5, -1.8]),
                p(Arch, [2.4, 2.8, 0.18], [0., 1.4, -1.5]),
            ],
            StagePreset::CornerStudio => vec![floor(), p(Wall, [4., 3., 0.08], [0., 1.5, -1.8]), {
                let mut part = p(Wall, [4., 3., 0.08], [-1.8, 1.5, 0.]);
                part.rotation_y_degrees = 90.;
                part
            }],
            StagePreset::HaloStage => vec![
                {
                    let mut f = floor();
                    f.position[1] = -0.12;
                    f
                },
                round(1.5, 0.12, -0.06),
                p(Halo, [2.4, 2.4, 0.1], [0., 1.2, -1.]),
            ],
            StagePreset::RoundPedestal => vec![round(1.5, 0.12, -0.06)],
            StagePreset::SquarePedestal => vec![square(1.5, 0.12, -0.06)],
            StagePreset::TieredPedestal => vec![round(2., 0.1, -0.15), round(1.4, 0.1, -0.05)],
            StagePreset::SteppedPedestal => vec![
                square(2.2, 0.1, -0.25),
                square(1.7, 0.1, -0.15),
                square(1.2, 0.1, -0.05),
            ],
        };
        Self::from_parts(Some(preset), parts)
    }

    fn from_parts(preset: Option<StagePreset>, parts: Vec<StagePart>) -> Self {
        Self {
            preset,
            enabled: true,
            fit_model: true,
            scale: 1.,
            offset: [0.; 3],
            rotation_y_degrees: 0.,
            parts,
        }
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.parts.len() > 32
            || !self.scale.is_finite()
            || !(0.001..=100.).contains(&self.scale)
            || self.offset.iter().any(|v| !v.is_finite() || v.abs() > 100.)
            || !self.rotation_y_degrees.is_finite()
            || self.rotation_y_degrees.abs() > 36000.
        {
            return Err("invalid stage recipe");
        }
        for part in &self.parts {
            part.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_presets_validate_and_have_expected_parts() {
        for preset in StudioPreset::ALL {
            let recipe = StudioRecipe::from_preset(*preset);
            recipe.validate().unwrap();
            assert_eq!(
                recipe.lights.len(),
                match preset {
                    StudioPreset::Product | StudioPreset::HighKey => 4,
                    _ => 3,
                }
            );
        }
        for preset in StagePreset::ALL {
            let recipe = StageRecipe::from_preset(*preset);
            recipe.validate().unwrap();
            for part in &recipe.parts {
                let g = generate_stage_geometry(part, &|| false).unwrap();
                assert!(!g.indices.is_empty());
                assert!(g.positions.len() < 10000);
                assert!(g.positions.iter().flatten().all(|v| v.is_finite()));
                assert!(
                    g.normals
                        .as_ref()
                        .unwrap()
                        .iter()
                        .flatten()
                        .all(|v| v.is_finite())
                );
                assert!(g.indices.iter().all(|i| (*i as usize) < g.positions.len()));
                // The geometric winding and supplied normals agree, including the arch legs
                // and nonuniform halo/cylinder scaling. No degenerate boundary triangles.
                let normals = g.normals.as_ref().unwrap();
                for tri in g.indices.as_chunks::<3>().0 {
                    let a = g.positions[tri[0] as usize];
                    let b = g.positions[tri[1] as usize];
                    let c = g.positions[tri[2] as usize];
                    let u = std::array::from_fn::<_, 3, _>(|i| b[i] - a[i]);
                    let v = std::array::from_fn::<_, 3, _>(|i| c[i] - a[i]);
                    let n = [
                        u[1] * v[2] - u[2] * v[1],
                        u[2] * v[0] - u[0] * v[2],
                        u[0] * v[1] - u[1] * v[0],
                    ];
                    let supplied = normals[tri[0] as usize];
                    assert!(
                        (0..3)
                            .map(|i| n[i] as f64 * supplied[i] as f64)
                            .sum::<f64>()
                            > 0.,
                        "{} {:?}",
                        preset.key(),
                        part.kind
                    );
                }
            }
        }
    }
    #[test]
    fn invalid_and_cancelled_recipes_fail() {
        let mut s = StageRecipe::from_preset(StagePreset::Cyclorama);
        s.parts[0].radius = 100.;
        assert!(s.validate().is_err());
        let part = StageRecipe::from_preset(StagePreset::HaloStage)
            .parts
            .remove(2);
        assert!(generate_stage_geometry(&part, &|| true).is_err());
        let mut light = StudioRecipe::from_preset(StudioPreset::Softbox);
        light.intensity = f32::NAN;
        assert!(light.validate().is_err());
    }
    #[test]
    fn halo_depth_and_small_radius_have_the_declared_geometry_effect() {
        let mut part = StageRecipe::from_preset(StagePreset::HaloStage)
            .parts
            .remove(2);
        part.size = [100., 80., 0.02];
        part.radius = 0.001;
        let a = generate_stage_geometry(&part, &|| false).unwrap();
        part.size[2] = 0.04;
        let b = generate_stage_geometry(&part, &|| false).unwrap();
        assert_eq!(a.positions.len(), b.positions.len());
        for (a, b) in a.positions.iter().zip(&b.positions) {
            assert_eq!(a[0], b[0]);
            assert_eq!(a[1], b[1]);
            assert!((2. * a[2] - b[2]).abs() < 1e-7);
        }
        assert!(a.normals.unwrap().iter().flatten().all(|v| v.is_finite()));
    }
    #[test]
    fn stage_forecasts_cover_all_generated_counts_and_retained_allocations() {
        let retained = |g: &crate::asset::DecodedPrimitive| {
            std::mem::size_of_val(g) as u64
                + g.positions.capacity() as u64 * 12
                + g.indices.capacity() as u64 * 4
                + g.normals.as_ref().map_or(0, |v| v.capacity() as u64 * 12)
                + g.tangents.as_ref().map_or(0, |v| v.capacity() as u64 * 16)
                + g.texcoords.capacity() as u64 * std::mem::size_of::<Vec<[f32; 2]>>() as u64
                + g.texcoords
                    .iter()
                    .map(|v| v.capacity() as u64 * 8)
                    .sum::<u64>()
        };
        let mut parts: Vec<_> = StagePreset::ALL
            .iter()
            .flat_map(|p| StageRecipe::from_preset(*p).parts)
            .collect();
        let mut cove = StageRecipe::from_preset(StagePreset::Cyclorama)
            .parts
            .remove(0);
        cove.size[1] = cove.radius;
        parts.push(cove);
        let mut halo = StageRecipe::from_preset(StagePreset::HaloStage)
            .parts
            .remove(2);
        halo.size = [100., 80., 0.02];
        halo.radius = 0.001;
        parts.push(halo);
        for part in parts {
            let estimate = estimate_stage_geometry(&part).unwrap();
            let geometry = generate_stage_geometry(&part, &|| false).unwrap();
            assert_eq!(
                estimate.vertices,
                geometry.positions.len(),
                "{:?}",
                part.kind
            );
            assert_eq!(
                estimate.triangles,
                geometry.indices.len() / 3,
                "{:?}",
                part.kind
            );
            assert!(
                estimate.retained_bytes >= retained(&geometry),
                "{:?}: {estimate:?} < {}",
                part.kind,
                retained(&geometry)
            );
            assert!(estimate.peak_bytes() >= estimate.retained_bytes);
        }
        let mut invalid = StageRecipe::from_preset(StagePreset::Cyclorama)
            .parts
            .remove(0);
        invalid.size[0] = f64::INFINITY;
        assert!(estimate_stage_geometry(&invalid).is_err());
    }
}
