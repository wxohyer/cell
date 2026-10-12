//! Immutable, CPU-only tracing input. No project writes, window or GPU ownership.
use cell_3d::asset::{DecodedPrimitive, DecodedTextureMip, Sampler, TextureTransform};

pub type TraceResult<T> = Result<T, String>;
pub type Matrix4 = [[f64; 4]; 4]; // Column-major affine matrix.
pub const IDENTITY: Matrix4 = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];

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
    /// None keeps the lab's existing square output convention.
    pub fn output_extent(&self, edge: u32) -> (u32, u32) {
        match self.aspect_ratio.filter(|v| v.is_finite() && *v > 0.) {
            Some(aspect) if aspect >= 1. => (edge, ((edge as f32 / aspect).round() as u32).max(1)),
            Some(aspect) => (((edge as f32 * aspect).round() as u32).max(1), edge),
            None => (edge, edge),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TraceMesh {
    pub name: String,
    pub geometry: DecodedPrimitive,
}
#[derive(Clone, Debug)]
pub struct TraceInstance {
    pub mesh: usize,
    pub material: usize,
    pub world: Matrix4,
}
#[derive(Clone, Debug)]
pub struct TraceTexture {
    /// Exact consecutive source levels. Derived rendering mips never become author data.
    pub mips: Vec<DecodedTextureMip>,
}
#[derive(Clone, Debug)]
pub struct TraceTextureBinding {
    pub texture: usize,
    pub uv_set: u8,
    pub transform: TextureTransform,
    pub sampler: Sampler,
}
#[derive(Clone, Debug)]
pub struct TraceMaterial {
    pub name: String,
    /// Linear factors, multiplied by linear vertex colors and decoded texture colors.
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub normal_scale: f32,
    pub double_sided: bool,
    pub alpha_cutoff: Option<f32>,
    /// Stochastic alpha coverage, never dielectric transmission. Mutually exclusive with Mask.
    pub alpha_blend: bool,
    /// BaseColor, MetallicRoughness, Normal, Emissive. AO intentionally not multiplied.
    pub maps: [Option<TraceTextureBinding>; 4],
    /// Complete immutable author factors. GPU derivation/narrowing happens once in prepare.
    pub extensions: cell_3d::asset::PbrExtensions,
    /// SpecularWeight (linear A), SpecularColor (sRGB RGB), in that order.
    pub specular_maps: [Option<TraceTextureBinding>; 2],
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
            alpha_cutoff: None,
            alpha_blend: false,
            maps: std::array::from_fn(|_| None),
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
            specular_maps: std::array::from_fn(|_| None),
        }
    }
}

impl TraceMaterial {
    /// Six logical sampled roles, preserving the old four-map prefix.
    pub fn texture_bindings(&self) -> impl Iterator<Item = (usize, &TraceTextureBinding)> {
        self.maps
            .iter()
            .chain(self.specular_maps.iter())
            .enumerate()
            .filter_map(|(role, binding)| binding.as_ref().map(|binding| (role, binding)))
    }
}

#[derive(Clone, Debug)]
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
    /// Parallelogram: corner + u*s + v*t, emitting on cross(u,v) side.
    Rectangle {
        corner: [f32; 3],
        u: [f32; 3],
        v: [f32; 3],
        radiance: [f32; 3],
    },
}
#[derive(Clone, Debug)]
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
#[derive(Clone, Debug, Default)]
pub struct TraceScene {
    pub name: String,
    pub meshes: Vec<TraceMesh>,
    pub instances: Vec<TraceInstance>,
    pub materials: Vec<TraceMaterial>,
    pub textures: Vec<TraceTexture>,
    pub lights: Vec<TraceLight>,
    pub environment: TraceEnvironment,
    pub default_camera: TraceCamera,
    pub diagnostics: Vec<String>,
}
