//! Author settings and the shared, device-independent geometry for a spatial UI surface.

use crate::{
    asset::{AssetRef, Bounds, LocalId},
    document::SceneDocumentError,
    picking::{PickRay, normalize, ray_triangle},
};
pub use cell_ui::UiNodeId;
use math::core::Affine3d;
use serde::{Deserialize, Serialize};

pub const MAX_UI_SURFACES: usize = 128;
pub const MAX_ARC_SEGMENTS: u16 = 256;

pub fn ui_asset_kind() -> db::AssetKind {
    db::AssetKind::Custom("ui".into())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiSurface {
    /// An unbound component can be authored before selecting a UI asset.
    pub source: Option<AssetRef>,
    /// None displays the complete UI asset.
    pub node: Option<UiNodeId>,
    pub instance: UiSurfaceInstance,
    pub shape: UiSurfaceShape,
    pub logical_size: [u32; 2],
    /// Width along the surface, in meters. Height follows the logical aspect ratio.
    pub world_width: f64,
    pub pixels_per_logical_unit: u8,
    pub interactive: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum UiSurfaceInstance {
    #[default]
    Independent,
    /// Matching keys reference the same instance within a running scene.
    Shared { key: LocalId },
}

/// Target PBR material channel when mapping an offscreen UI surface onto a 3D model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiMaterialSlot {
    BaseColor,
    #[default]
    Emissive,
    BaseColorAndEmissive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum UiSurfaceShape {
    #[default]
    Plane,
    /// Symmetric cylindrical arc, in radians, sampled into exactly this many strips.
    Arc { angle_radians: f64, segments: u16 },
    /// Map the offscreen UI texture onto this entity's 3D model material slot via mesh UVs.
    ModelMaterial {
        #[serde(default)]
        slot: UiMaterialSlot,
        /// Optional primitive index within the entity's model (`None` applies to all primitives).
        #[serde(default)]
        primitive_index: Option<u32>,
    },
}

impl Default for UiSurface {
    fn default() -> Self {
        Self {
            source: None,
            node: None,
            instance: UiSurfaceInstance::Independent,
            shape: UiSurfaceShape::Plane,
            logical_size: [640, 360],
            world_width: 1.6,
            pixels_per_logical_unit: 1,
            interactive: true,
        }
    }
}

impl UiSurface {
    /// Returns true when this UI surface is mapped onto a 3D model's material slot rather than
    /// generating a standalone plane/arc quad.
    pub fn is_model_material(&self) -> bool {
        matches!(self.shape, UiSurfaceShape::ModelMaterial { .. })
    }

    pub fn model_material_binding(&self) -> Option<(UiMaterialSlot, Option<u32>)> {
        match self.shape {
            UiSurfaceShape::ModelMaterial {
                slot,
                primitive_index,
            } => Some((slot, primitive_index)),
            UiSurfaceShape::Plane | UiSurfaceShape::Arc { .. } => None,
        }
    }

    pub fn remap_copied_node(&mut self, destination: db::AssetId) {
        if let Some(node) = &mut self.node {
            *node = cell_ui::copied_node_id(destination.into_raw(), *node);
        }
    }

    pub fn validate(&self) -> Result<(), SceneDocumentError> {
        let [width, height] = self.logical_size;
        let scale = u32::from(self.pixels_per_logical_unit);
        if !(1..=4).contains(&scale)
            || !(1..=4096 / scale).contains(&width)
            || !(1..=4096 / scale).contains(&height)
            || width * height * scale * scale > 8 * 1024 * 1024
            || !(0.001..=100_000.).contains(&self.world_width)
            || (self.source.is_none() && self.node.is_some())
        {
            return Err(SceneDocumentError::InvalidUiSurface);
        }
        if let UiSurfaceShape::Arc {
            angle_radians,
            segments,
        } = self.shape
            && (!(0.01..=std::f64::consts::PI).contains(&angle_radians)
                || !(2..=MAX_ARC_SEGMENTS).contains(&segments))
        {
            return Err(SceneDocumentError::InvalidUiSurface);
        }
        Ok(())
    }

    pub fn geometry(&self) -> Result<UiSurfaceGeometry, SceneDocumentError> {
        self.validate()?;
        if self.is_model_material() {
            return Err(SceneDocumentError::InvalidUiSurface);
        }
        let world_height = self.world_height();
        let intervals = match self.shape {
            UiSurfaceShape::Plane => 1,
            UiSurfaceShape::Arc { segments, .. } => u32::from(segments),
            UiSurfaceShape::ModelMaterial { .. } => unreachable!(),
        };
        let mut positions = Vec::with_capacity(2 * (intervals as usize + 1));
        let mut uvs = Vec::with_capacity(positions.capacity());
        let mut indices = Vec::with_capacity(6 * intervals as usize);
        for column in 0..=intervals {
            let u = f64::from(column) / f64::from(intervals);
            let [x, z] = self.column(u);
            positions.extend([
                [x as f32, (world_height * 0.5) as f32, z as f32],
                [x as f32, (-world_height * 0.5) as f32, z as f32],
            ]);
            uvs.extend([[u as f32, 0.], [u as f32, 1.]]);
            if column < intervals {
                let left = column * 2;
                indices.extend([left, left + 1, left + 2, left + 2, left + 1, left + 3]);
            }
        }
        Ok(UiSurfaceGeometry {
            positions,
            uvs,
            indices,
            shape: self.shape,
            world_width: self.world_width,
            world_height,
        })
    }

    pub(crate) fn local_bounds(&self) -> Bounds {
        if self.is_model_material() {
            return Bounds {
                min: [0., 0., 0.],
                max: [0., 0., 0.],
            };
        }
        let [x, z] = self.column(1.).map(|v| f64::from(v as f32));
        let height = f64::from((self.world_height() * 0.5) as f32);
        Bounds {
            min: [-x, -height, 0.],
            max: [x, height, z],
        }
    }

    fn world_height(&self) -> f64 {
        let [width, height] = self.logical_size.map(f64::from);
        self.world_width * height / width
    }

    fn column(&self, u: f64) -> [f64; 2] {
        match self.shape {
            UiSurfaceShape::Plane => [(u - 0.5) * self.world_width, 0.],
            UiSurfaceShape::Arc { angle_radians, .. } => {
                let theta = (u - 0.5) * angle_radians;
                let radius = self.world_width / angle_radians;
                let half_sine = (theta * 0.5).sin();
                [radius * theta.sin(), 2. * radius * half_sine * half_sine]
            }
            UiSurfaceShape::ModelMaterial { .. } => [0., 0.],
        }
    }
}

/// One immutable mesh for both rasterization and input. Winding faces local +Z
/// and UV (0, 0) maps to the top left. The final positions use the GPU's f32
/// precision so barycentric projection uses the same triangles as rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct UiSurfaceGeometry {
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    shape: UiSurfaceShape,
    world_width: f64,
    world_height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiSurfaceHit {
    pub distance: f64,
    pub uv: [f64; 2],
    pub world_position: [f64; 3],
    pub triangle_index: u32,
    pub barycentric: [f64; 3],
}

impl UiSurfaceGeometry {
    pub fn hit(&self, world: Affine3d, ray: PickRay) -> Option<UiSurfaceHit> {
        self.hit_where(world, ray, |_| true)
    }

    pub(crate) fn hit_where(
        &self,
        world: Affine3d,
        ray: PickRay,
        accepts: impl Fn([f64; 3]) -> bool,
    ) -> Option<UiSurfaceHit> {
        let (origin, direction) = local_ray(world, ray)?;
        let flipped = world.determinant().is_sign_negative();
        let mut nearest = None::<UiSurfaceHit>;
        for (index, triangle) in self.indices.as_chunks::<3>().0.iter().enumerate() {
            let [a, b, c] = triangle.map(|i| self.positions[i as usize].map(f64::from));
            let Some((distance, u, v, front)) = ray_triangle(origin, direction, a, b, c) else {
                continue;
            };
            if front == flipped || nearest.is_some_and(|hit| hit.distance <= distance) {
                continue;
            }
            let barycentric = [1. - u - v, u, v];
            let world_position = world.transform_point(interpolate([a, b, c], barycentric));
            if !world_position.iter().all(|value| value.is_finite()) || !accepts(world_position) {
                continue;
            }
            let uvs = triangle.map(|i| self.uvs[i as usize].map(f64::from));
            nearest = Some(UiSurfaceHit {
                distance,
                uv: interpolate(uvs, barycentric).map(|coordinate| coordinate.clamp(0., 1.)),
                world_position,
                triangle_index: index as u32,
                barycentric,
            });
        }
        nearest
    }

    /// Invert a texture coordinate through the same mesh triangle used in hit testing.
    pub fn world_at_uv(&self, world: Affine3d, [u, v]: [f64; 2]) -> Option<[f64; 3]> {
        if !(0. ..=1.).contains(&u) || !(0. ..=1.).contains(&v) || world.try_inverse().is_none() {
            return None;
        }
        let column = self
            .uvs
            .as_chunks::<2>()
            .0
            .partition_point(|pair| f64::from(pair[0][0]) <= u)
            .saturating_sub(1)
            .min(self.uvs.len() / 2 - 2);
        let left = f64::from(self.uvs[column * 2][0]);
        let right = f64::from(self.uvs[(column + 1) * 2][0]);
        let fraction = (u - left) / (right - left);
        let (triangle, weights) = if fraction + v <= 1. {
            (column * 2, [1. - fraction - v, v, fraction])
        } else {
            (column * 2 + 1, [1. - v, 1. - fraction, fraction + v - 1.])
        };
        let positions = self.indices.as_chunks::<3>().0[triangle]
            .map(|i| self.positions[i as usize].map(f64::from));
        let point = world.transform_point(interpolate(positions, weights));
        point.iter().all(|v| v.is_finite()).then_some(point)
    }

    /// Captured motion may extend beyond the finite surface. For an arc use
    /// the continuation of the cylinder and unwrap azimuth near the previous u.
    /// A caller keeps the previous pointer position when the ray misses.
    pub fn captured_uv(&self, world: Affine3d, ray: PickRay, previous_u: f64) -> Option<[f64; 2]> {
        if let Some(hit) = self.hit(world, ray) {
            return Some(hit.uv);
        }
        let ([x, y, z], [dx, dy, dz]) = local_ray(world, ray)?;
        let (t, u) = match self.shape {
            UiSurfaceShape::Plane => {
                if dz.abs() <= 1e-12 * dx.hypot(dy) {
                    return None;
                }
                let t = -z / dz;
                (t, 0.5 + (x + t * dx) / self.world_width)
            }
            UiSurfaceShape::Arc { angle_radians, .. } => {
                let radius = self.world_width / angle_radians;
                let a = dx * dx + dz * dz;
                let b = x * dx + (z - radius) * dz;
                let c = x * x + (z - radius) * (z - radius) - radius * radius;
                let discriminant = b * b - a * c;
                if !previous_u.is_finite() || a <= 0. || discriminant <= 1e-12 * a * radius * radius
                {
                    return None;
                }
                // Front of the curved surface faces inward. Take the exit
                // along the ray, as for an in-bounds front-face intersection.
                let t = (-b + discriminant.sqrt()) / a;
                let theta = (x + t * dx).atan2(radius - z - t * dz);
                let previous_theta = (previous_u - 0.5) * angle_radians;
                let turn = ((previous_theta - theta) / std::f64::consts::TAU).round();
                let u = 0.5 + (theta + turn * std::f64::consts::TAU) / angle_radians;
                (t, u)
            }
            UiSurfaceShape::ModelMaterial { .. } => return None,
        };
        let v = 0.5 - (y + t * dy) / self.world_height;
        (t >= 0. && u.is_finite() && v.is_finite()).then_some([u, v])
    }
}

fn local_ray(world: Affine3d, ray: PickRay) -> Option<([f64; 3], [f64; 3])> {
    let inverse = world.try_inverse()?;
    // Subtract in world coordinates before transforming to retain precision for
    // the common case of a ray and a panel far from the scene origin.
    let origin = std::array::from_fn(|i| ray.origin[i] - world.columns()[3][i]);
    let origin = inverse.transform_vector(origin);
    let direction = inverse.transform_vector(normalize(ray.direction).ok()?);
    origin
        .iter()
        .chain(&direction)
        .all(|v| v.is_finite())
        .then_some((origin, direction))
}

fn interpolate<const N: usize>(values: [[f64; N]; 3], weights: [f64; 3]) -> [f64; N] {
    std::array::from_fn(|axis| (0..3).map(|i| values[i][axis] * weights[i]).sum())
}

#[cfg(test)]
mod tests;
