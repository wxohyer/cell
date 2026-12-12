//! Immutable, CPU-only path tracing scene input. No project writes, window, or GPU ownership.
use cell_3d::asset::{
    DecodedPrimitive, DecodedTextureMip, Sampler, TextureTransform, TextureUsage,
    VerifiedTextureMips,
};
use std::sync::Arc;

pub type TraceResult<T> = Result<T, String>;
pub type Matrix4 = [[f64; 4]; 4]; // Column-major affine matrix.
pub const IDENTITY: Matrix4 = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];

/// Sampled PBR texture slot indices inside `TraceMaterial` (13 sampled roles; AO is ray-traced).
pub const TRACE_MATERIAL_TEXTURE_SLOTS: usize = 13;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TraceProjection {
    Perspective,
    Orthographic { half_height: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceCamera {
    pub position: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    /// Vertical field of view in degrees.
    pub fov_y: f32,
    pub projection: TraceProjection,
    /// None follows the render target. Source cameras may retain an authored aspect.
    pub aspect_ratio: Option<f32>,
    /// Camera-space clip planes, applied only to primary visibility.
    pub near: f32,
    pub far: Option<f32>,
}

impl Default for TraceCamera {
    fn default() -> Self {
        Self {
            position: [0., 1.3, 4.5],
            target: [0., 1., 0.],
            up: [0., 1., 0.],
            fov_y: 45.,
            projection: TraceProjection::Perspective,
            aspect_ratio: None,
            near: 0.,
            far: None,
        }
    }
}

impl TraceCamera {
    /// Host target preserving an authored aspect, with a bounded longest edge.
    pub fn output_extent(&self, edge: u32) -> (u32, u32) {
        match self.aspect_ratio.filter(|v| v.is_finite() && *v > 0.) {
            Some(aspect) if aspect >= 1. => (edge, ((edge as f32 / aspect).round() as u32).max(1)),
            Some(aspect) => (((edge as f32 * aspect).round() as u32).max(1), edge),
            None => (edge, edge),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TraceMesh<G = DecodedPrimitive> {
    pub name: String,
    pub geometry: G,
}

#[derive(Clone, Debug)]
pub struct TraceInstance {
    pub mesh: usize,
    pub material: usize,
    pub world: Matrix4,
}

#[derive(Clone, Debug)]
pub enum TraceTexture {
    /// Owned consecutive source levels, validated as authored RGBA8.
    Authored { mips: Vec<DecodedTextureMip> },
    /// Zero-copy shared verified mip chain from the resource cache / snapshot.
    Shared { mips: Arc<VerifiedTextureMips> },
}

impl TraceTexture {
    pub fn top_mip(&self) -> Option<&DecodedTextureMip> {
        match self {
            Self::Authored { mips } => mips.first(),
            Self::Shared { mips } => mips.first().map(|m| m.as_ref()),
        }
    }

    pub fn mip_count(&self) -> usize {
        match self {
            Self::Authored { mips } => mips.len(),
            Self::Shared { mips } => mips.len(),
        }
    }

    pub fn mip_at(&self, index: usize) -> Option<&DecodedTextureMip> {
        match self {
            Self::Authored { mips } => mips.get(index),
            Self::Shared { mips } => mips.get(index).map(|m| m.as_ref()),
        }
    }

    pub fn authored_mips(&self) -> Option<&[DecodedTextureMip]> {
        match self {
            Self::Authored { mips } => Some(mips.as_slice()),
            Self::Shared { .. } => None,
        }
    }

    pub fn authored_mips_mut(&mut self) -> Option<&mut Vec<DecodedTextureMip>> {
        match self {
            Self::Authored { mips } => Some(mips),
            Self::Shared { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TraceTextureBinding {
    pub texture: usize,
    pub uv_set: u8,
    pub transform: TextureTransform,
    pub sampler: Sampler,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TraceMaterial {
    pub name: String,
    /// Linear factors, multiplied by linear vertex colors and decoded texture colors.
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub normal_scale: f32,
    pub double_sided: bool,
    pub unlit: bool,
    pub alpha_cutoff: Option<f32>,
    /// Stochastic alpha coverage, never dielectric transmission. Mutually exclusive with Mask.
    pub alpha_blend: bool,
    /// BaseColor, MetallicRoughness, Normal, Emissive.
    pub maps: [Option<TraceTextureBinding>; 4],
    /// Complete immutable author factors.
    pub extensions: cell_3d::asset::PbrExtensions,
    /// SpecularWeight (linear A), SpecularColor (sRGB RGB).
    pub specular_maps: [Option<TraceTextureBinding>; 2],
    /// Transmission, Clearcoat, ClearcoatRoughness, ClearcoatNormal, SheenColor, SheenRoughness, Anisotropy.
    pub extension_maps: [Option<TraceTextureBinding>; 7],
}

impl Default for TraceMaterial {
    fn default() -> Self {
        Self {
            name: "PBR".into(),
            base_color: [0.7, 0.7, 0.7, 1.],
            metallic: 0.,
            roughness: 0.5,
            emissive: [0.; 3],
            normal_scale: 1.,
            double_sided: false,
            unlit: false,
            alpha_cutoff: None,
            alpha_blend: false,
            maps: std::array::from_fn(|_| None),
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
            specular_maps: std::array::from_fn(|_| None),
            extension_maps: std::array::from_fn(|_| None),
        }
    }
}

impl TraceMaterial {
    pub fn slot_for_usage(usage: TextureUsage) -> Option<usize> {
        match usage {
            TextureUsage::BaseColor => Some(0),
            TextureUsage::MetallicRoughness => Some(1),
            TextureUsage::Normal => Some(2),
            TextureUsage::Emissive => Some(3),
            TextureUsage::SpecularWeight => Some(4),
            TextureUsage::SpecularColor => Some(5),
            TextureUsage::Transmission => Some(6),
            TextureUsage::Clearcoat => Some(7),
            TextureUsage::ClearcoatRoughness => Some(8),
            TextureUsage::ClearcoatNormal => Some(9),
            TextureUsage::SheenColor => Some(10),
            TextureUsage::SheenRoughness => Some(11),
            TextureUsage::Anisotropy => Some(12),
            TextureUsage::Occlusion | TextureUsage::MatCap => None,
        }
    }

    /// A single surface frame serves the base normal, anisotropy and coat layers.
    pub(super) fn tangent_uv(&self) -> u8 {
        self.binding_at(2)
            .or_else(|| self.binding_at(12))
            .or_else(|| self.binding_at(9))
            .map_or(0, |binding| binding.uv_set)
    }

    pub fn binding_at(&self, slot: usize) -> Option<&TraceTextureBinding> {
        match slot {
            0..=3 => self.maps[slot].as_ref(),
            4..=5 => self.specular_maps[slot - 4].as_ref(),
            6..=12 => self.extension_maps[slot - 6].as_ref(),
            _ => None,
        }
    }

    pub fn set_binding(&mut self, slot: usize, binding: Option<TraceTextureBinding>) {
        match slot {
            0..=3 => self.maps[slot] = binding,
            4..=5 => self.specular_maps[slot - 4] = binding,
            6..=12 => self.extension_maps[slot - 6] = binding,
            _ => {}
        }
    }

    /// All 13 logical sampled roles (`0..13`).
    pub fn texture_bindings(&self) -> impl Iterator<Item = (usize, &TraceTextureBinding)> {
        self.maps
            .iter()
            .chain(self.specular_maps.iter())
            .chain(self.extension_maps.iter())
            .enumerate()
            .filter_map(|(role, binding)| binding.as_ref().map(|binding| (role, binding)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TraceLight {
    Point {
        position: [f32; 3],
        intensity: [f32; 3],
        range: Option<f32>,
    },
    Directional {
        direction: [f32; 3],
        radiance: [f32; 3],
    },
    Spot {
        position: [f32; 3],
        direction: [f32; 3],
        intensity: [f32; 3],
        range: Option<f32>,
        inner_angle: f32,
        outer_angle: f32,
    },
    /// Parallelogram: corner + u*s + v*t (s, t in 0..1), emitting on cross(u, v) side.
    Rectangle {
        corner: [f32; 3],
        u: [f32; 3],
        v: [f32; 3],
        radiance: [f32; 3],
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct TraceEnvironment {
    pub width: u32,
    pub height: u32,
    /// Row-major linear equirectangular HDR, top row at +Y.
    pub pixels: Vec<[f32; 3]>,
    pub intensity: f32,
    pub rotation: f32,
}

impl Default for TraceEnvironment {
    fn default() -> Self {
        Self {
            width: 1,
            height: 1,
            pixels: vec![[0.04; 3]],
            intensity: 1.,
            rotation: 0.,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TraceScene<G = DecodedPrimitive> {
    pub name: String,
    pub meshes: Vec<TraceMesh<G>>,
    pub instances: Vec<TraceInstance>,
    pub materials: Vec<TraceMaterial>,
    pub textures: Vec<TraceTexture>,
    pub lights: Vec<TraceLight>,
    pub environment: TraceEnvironment,
    pub default_camera: TraceCamera,
    pub diagnostics: Vec<String>,
}

impl<G> Default for TraceScene<G> {
    fn default() -> Self {
        Self {
            name: String::new(),
            meshes: Vec::new(),
            instances: Vec::new(),
            materials: Vec::new(),
            textures: Vec::new(),
            lights: Vec::new(),
            environment: TraceEnvironment::default(),
            default_camera: TraceCamera::default(),
            diagnostics: Vec::new(),
        }
    }
}
