//! Read-only screen-to-triangle picking for projected 3D scenes.
//!
//! The picker owns no selection state and never writes a Scene or Project. Hosts provide the
//! immutable decoded primitive data; callers decide what to do with the returned hit.

use crate::asset::{AssetRef, Bounds};
use crate::projection::{DrawIdentity, GeometrySourceKey, ProjectedEntityId, SceneProjection};
use math::core::Affine3d;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickCamera {
    /// Column-major WebGPU view-projection matrix. The matrix is relative to `origin`.
    pub view_projection: [[f32; 4]; 4],
    pub origin: [f64; 3],
}

impl PickCamera {
    /// Map a world point through the displayed WebGPU camera to logical pixels.
    pub fn project_point(self, world: [f64; 3], viewport: [f32; 2]) -> Option<[f32; 2]> {
        if !viewport.iter().all(|v| v.is_finite() && *v > 0.) {
            return None;
        }
        let [x, y, z] = sub(world, self.origin);
        let point = [x, y, z, 1.];
        let [x, y, z, w] = std::array::from_fn(|row| {
            (0..4)
                .map(|i| f64::from(self.view_projection[i][row]) * point[i])
                .sum::<f64>()
        });
        if w <= 0. || !(0. ..=w).contains(&z) {
            return None;
        }
        let pixel = [
            ((0.5 + x / (2. * w)) * f64::from(viewport[0])) as f32,
            ((0.5 - y / (2. * w)) * f64::from(viewport[1])) as f32,
        ];
        pixel.iter().all(|v| v.is_finite()).then_some(pixel)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickRay {
    pub origin: [f64; 3],
    pub direction: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickBackfaceMode {
    CullBackFaces,
    IncludeBackFaces,
}

#[derive(Clone, Debug)]
pub struct PickRequest {
    pub viewport: [f32; 2],
    pub screen_point: [f32; 2],
    pub camera: PickCamera,
    pub backface: PickBackfaceMode,
    pub max_hits: usize,
}

#[derive(Clone, Debug)]
pub struct PickPrimitive {
    pub positions: Arc<[[f32; 3]]>,
    pub indices: Arc<[u32]>,
    pub normals: Option<Arc<[[f32; 3]]>>,
    pub texcoords: Option<Arc<[[f32; 2]]>>,
    pub bounds: Bounds,
    triangle_bvh: TriangleBvh,
}

#[derive(Clone, Debug)]
struct TriangleBvh {
    bounds: Vec<[[f64; 3]; 2]>,
    order: Vec<usize>,
    nodes: Vec<PickBvhNode>,
}

impl PickPrimitive {
    pub fn new(
        positions: Arc<[[f32; 3]]>,
        indices: Arc<[u32]>,
        normals: Option<Arc<[[f32; 3]]>>,
        texcoords: Option<Arc<[[f32; 2]]>>,
    ) -> Result<Self, PickError> {
        Self::new_with_budget(positions, indices, normals, texcoords, 128 * 1024 * 1024)
    }

    /// Limit retained vertex payload and the conservative preallocated triangle BVH before
    /// constructing it. Input Arc payloads are already owned by the authorized source.
    pub fn new_with_budget(
        positions: Arc<[[f32; 3]]>,
        indices: Arc<[u32]>,
        normals: Option<Arc<[[f32; 3]]>>,
        texcoords: Option<Arc<[[f32; 2]]>>,
        max_bytes: u64,
    ) -> Result<Self, PickError> {
        if positions.is_empty()
            || indices.is_empty()
            || !indices.len().is_multiple_of(3)
            || normals.as_ref().is_some_and(|v| v.len() != positions.len())
            || texcoords
                .as_ref()
                .is_some_and(|v| v.len() != positions.len())
            || positions.iter().flatten().any(|value| !value.is_finite())
            || normals
                .as_ref()
                .is_some_and(|values| values.iter().flatten().any(|value| !value.is_finite()))
            || texcoords
                .as_ref()
                .is_some_and(|values| values.iter().flatten().any(|value| !value.is_finite()))
            || indices
                .iter()
                .any(|index| *index as usize >= positions.len())
        {
            return Err(PickError::InvalidGeometry);
        }
        let triangles = indices.len() / 3;
        let node_capacity = bvh_capacity(triangles)?;
        let bytes = byte_sum(&[
            (positions.len(), 12),
            (indices.len(), 4),
            (normals.as_ref().map_or(0, |v| v.len()), 12),
            (texcoords.as_ref().map_or(0, |v| v.len()), 8),
            (triangles, std::mem::size_of::<[[f64; 3]; 2]>()),
            (triangles, std::mem::size_of::<usize>()),
            (node_capacity, std::mem::size_of::<PickBvhNode>()),
        ])?;
        if bytes > max_bytes {
            return Err(PickError::Budget);
        }
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for position in positions.iter() {
            for axis in 0..3 {
                let value = f64::from(position[axis]);
                min[axis] = min[axis].min(value);
                max[axis] = max[axis].max(value);
            }
        }
        let triangle_bounds: Vec<_> = indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|triangle| {
                let mut min = [f64::INFINITY; 3];
                let mut max = [f64::NEG_INFINITY; 3];
                for index in triangle {
                    let position = positions[*index as usize].map(f64::from);
                    for axis in 0..3 {
                        min[axis] = min[axis].min(position[axis]);
                        max[axis] = max[axis].max(position[axis]);
                    }
                }
                [min, max]
            })
            .collect();
        let mut triangle_order: Vec<_> = (0..triangle_bounds.len()).collect();
        let mut triangle_nodes = Vec::with_capacity(node_capacity);
        let triangle_len = triangle_order.len();
        build_generic_bvh(
            &triangle_bounds,
            &mut triangle_order,
            &mut triangle_nodes,
            0,
            triangle_len,
        );
        Ok(Self {
            positions,
            indices,
            normals,
            texcoords,
            bounds: Bounds { min, max },
            triangle_bvh: TriangleBvh {
                bounds: triangle_bounds,
                order: triangle_order,
                nodes: triangle_nodes,
            },
        })
    }
}

impl PickPrimitive {
    pub fn retained_bytes(&self) -> Result<u64, PickError> {
        byte_sum(&[
            (self.positions.len(), 12),
            (self.indices.len(), 4),
            (self.normals.as_ref().map_or(0, |v| v.len()), 12),
            (self.texcoords.as_ref().map_or(0, |v| v.len()), 8),
            (
                self.triangle_bvh.bounds.capacity(),
                std::mem::size_of::<[[f64; 3]; 2]>(),
            ),
            (
                self.triangle_bvh.order.capacity(),
                std::mem::size_of::<usize>(),
            ),
            (
                self.triangle_bvh.nodes.capacity(),
                std::mem::size_of::<PickBvhNode>(),
            ),
        ])
    }
}
fn byte_sum(parts: &[(usize, usize)]) -> Result<u64, PickError> {
    parts.iter().try_fold(0u64, |sum, (count, size)| {
        (*count as u64)
            .checked_mul(*size as u64)
            .and_then(|n| sum.checked_add(n))
            .ok_or(PickError::Budget)
    })
}
fn bvh_capacity(count: usize) -> Result<usize, PickError> {
    if count == 0 {
        return Ok(0);
    }
    count
        .div_ceil(8)
        .checked_next_power_of_two()
        .and_then(|n| n.checked_mul(2))
        .and_then(|n| n.checked_sub(1))
        .ok_or(PickError::Budget)
}
pub trait PickGeometrySource {
    fn primitive(&self, key: &GeometrySourceKey) -> Result<Arc<PickPrimitive>, PickError>;
    /// Sources which decode on demand should enforce this limit before allocating their BVH.
    /// The compatibility default checks already-created immutable geometry.
    fn primitive_with_budget(
        &self,
        key: &GeometrySourceKey,
        max_bytes: u64,
    ) -> Result<Arc<PickPrimitive>, PickError> {
        let primitive = self.primitive(key)?;
        if primitive.retained_bytes()? > max_bytes {
            return Err(PickError::Budget);
        }
        Ok(primitive)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PickHit {
    pub draw: DrawIdentity,
    pub entity: ProjectedEntityId,
    pub primitive: GeometrySourceKey,
    pub triangle_index: u32,
    pub distance: f64,
    pub world_position: [f64; 3],
    pub local_position: [f64; 3],
    pub barycentric: [f64; 3],
    pub normal: Option<[f64; 3]>,
    pub uv: Option<[f64; 2]>,
    pub material: Option<AssetRef>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickResult {
    pub hits: Vec<PickHit>,
}

impl PickResult {
    pub fn nearest(&self) -> Option<&PickHit> {
        self.hits.first()
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum PickError {
    #[error("invalid pick viewport or screen point")]
    InvalidScreenPoint,
    #[error("pick camera matrix is not invertible")]
    NonInvertibleCamera,
    #[error("pick ray is not finite or has zero length")]
    InvalidRay,
    #[error("invalid pick geometry")]
    InvalidGeometry,
    #[error("pick primitive is missing")]
    MissingPrimitive,
    #[error("pick resource or result budget exceeded")]
    Budget,
}

#[derive(Clone, Copy, Debug)]
pub struct PickLimits {
    pub max_primitives: usize,
    pub max_geometry_bytes: u64,
    pub max_scene_draws: usize,
    pub max_scene_index_bytes: u64,
    /// Conservative old + candidate retained payloads; shared references may be charged twice.
    pub max_prepare_bytes: u64,
}
impl Default for PickLimits {
    fn default() -> Self {
        Self {
            max_primitives: 16_384,
            max_geometry_bytes: 256 * 1024 * 1024,
            max_scene_draws: 200_000,
            max_scene_index_bytes: 128 * 1024 * 1024,
            max_prepare_bytes: 768 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PickStats {
    pub cached_primitives: usize,
    pub geometry_bytes: u64,
    pub scene_index_bytes: u64,
}
#[derive(Default)]
pub struct PickService {
    cache: BTreeMap<GeometrySourceKey, Arc<PickPrimitive>>,
    scene_index: Option<ScenePickIndex>,
    limits: PickLimits,
    stats: PickStats,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ScenePickKey {
    draw: DrawIdentity,
    geometry: GeometrySourceKey,
    world: [[u64; 3]; 4],
}

#[derive(Clone)]
struct ScenePickEntry {
    draw_index: usize,
    bounds: [[f64; 3]; 2],
    primitive: Arc<PickPrimitive>,
}

struct ScenePickIndex {
    signature: Vec<ScenePickKey>,
    topology: Vec<(DrawIdentity, GeometrySourceKey)>,
    entries: Vec<ScenePickEntry>,
    order: Vec<usize>,
    nodes: Vec<PickBvhNode>,
}

#[derive(Clone, Debug)]
struct PickBvhNode {
    bounds: [[f64; 3]; 2],
    children: Option<(usize, usize)>,
    start: usize,
    count: usize,
}

impl PickService {
    pub fn with_limits(limits: PickLimits) -> Self {
        Self {
            limits,
            ..Default::default()
        }
    }
    pub fn stats(&self) -> PickStats {
        self.stats
    }
    /// Called when the host accepts a new author projection, even if no hover/render follows.
    /// This does not load geometry or authorize an old hit against the new author state.
    pub fn retain_for_projection(&mut self, projection: &SceneProjection) {
        if projection.draws.len() > self.limits.max_scene_draws {
            self.clear();
            return;
        }
        let keys: BTreeSet<_> = projection.draws.iter().map(|d| &d.geometry).collect();
        self.cache.retain(|k, _| keys.contains(k));
        if self.scene_index.as_ref().is_some_and(|i| {
            i.topology.len() != projection.draws.len()
                || !i
                    .topology
                    .iter()
                    .zip(&projection.draws)
                    .all(|((id, key), d)| *id == d.id && *key == d.geometry)
        }) {
            self.scene_index = None;
            self.stats.scene_index_bytes = 0;
        }
        self.stats.cached_primitives = self.cache.len();
        self.stats.geometry_bytes = self
            .cache
            .values()
            .map(|p| p.retained_bytes().expect("admitted immutable primitive"))
            .sum();
    }
    pub fn clear(&mut self) {
        self.cache.clear();
        self.scene_index = None;
        self.stats = PickStats::default();
    }

    pub fn ray_for_screen(request: &PickRequest) -> Result<PickRay, PickError> {
        let [width, height] = request.viewport;
        let [x, y] = request.screen_point;
        if !width.is_finite()
            || !height.is_finite()
            || width <= 0.
            || height <= 0.
            || !x.is_finite()
            || !y.is_finite()
            || x < 0.
            || y < 0.
            || x > width
            || y > height
        {
            return Err(PickError::InvalidScreenPoint);
        }
        let inverse = invert4(request.camera.view_projection)?;
        let ndc = [
            2. * f64::from(x) / f64::from(width) - 1.,
            1. - 2. * f64::from(y) / f64::from(height),
        ];
        let near = unproject(inverse, [ndc[0], ndc[1], 0., 1.])?;
        let far = unproject(inverse, [ndc[0], ndc[1], 1., 1.])?;
        let direction = normalize(sub(far, near))?;
        let origin = add(near, request.camera.origin);
        if !finite3(origin) {
            return Err(PickError::InvalidRay);
        }
        Ok(PickRay { origin, direction })
    }

    pub fn pick<S: PickGeometrySource>(
        &mut self,
        projection: &SceneProjection,
        request: &PickRequest,
        source: &S,
    ) -> Result<PickResult, PickError> {
        if request.max_hits == 0 || request.max_hits > 4096 {
            return Err(PickError::Budget);
        }
        let ray = Self::ray_for_screen(request)?;
        let mut hits = self.pick_triangles(projection, ray, source, &|_| Some(request.backface))?;
        hits.extend(pick_world_lines(projection, request, ray)?);
        finish_hits(hits, request.max_hits)
    }

    /// Scene mesh hits for a device-independent world ray, sorted by world distance.
    /// World lines are screen-space tools and continue to use the screen entry point.
    pub fn pick_ray<S: PickGeometrySource>(
        &mut self,
        projection: &SceneProjection,
        ray: PickRay,
        backface: PickBackfaceMode,
        max_hits: usize,
        source: &S,
    ) -> Result<PickResult, PickError> {
        self.pick_ray_where(projection, ray, backface, max_hits, source, |_| true)
    }

    /// Select eligible static blockers before applying the result limit.
    pub fn pick_ray_where<S: PickGeometrySource>(
        &mut self,
        projection: &SceneProjection,
        ray: PickRay,
        backface: PickBackfaceMode,
        max_hits: usize,
        source: &S,
        accepts: impl Fn(&crate::projection::StaticDraw) -> bool,
    ) -> Result<PickResult, PickError> {
        self.pick_ray_with(projection, ray, max_hits, source, |draw| {
            accepts(draw).then_some(backface)
        })
    }

    /// The display can choose the same sidedness it uses for each solid mesh.
    /// Returning None excludes a draw from the ray query.
    pub fn pick_ray_with<S: PickGeometrySource>(
        &mut self,
        projection: &SceneProjection,
        ray: PickRay,
        max_hits: usize,
        source: &S,
        sidedness: impl Fn(&crate::projection::StaticDraw) -> Option<PickBackfaceMode>,
    ) -> Result<PickResult, PickError> {
        if max_hits == 0 || max_hits > 4096 {
            return Err(PickError::Budget);
        }
        if !finite3(ray.origin) {
            return Err(PickError::InvalidRay);
        }
        let ray = PickRay {
            direction: normalize(ray.direction)?,
            ..ray
        };
        let hits = self.pick_triangles(projection, ray, source, &sidedness)?;
        finish_hits(hits, max_hits)
    }

    fn pick_triangles<S: PickGeometrySource>(
        &mut self,
        projection: &SceneProjection,
        ray: PickRay,
        source: &S,
        sidedness: &impl Fn(&crate::projection::StaticDraw) -> Option<PickBackfaceMode>,
    ) -> Result<Vec<PickHit>, PickError> {
        self.ensure_scene_index(projection, source)?;
        let mut hits = Vec::new();
        let mut candidates = Vec::new();
        if let Some(index) = &self.scene_index
            && !index.nodes.is_empty()
        {
            collect_bvh_candidates(0, index, ray, &mut candidates);
        }
        for entry_index in candidates {
            let index = self.scene_index.as_ref().expect("scene index exists");
            let entry = &index.entries[entry_index];
            let draw = &projection.draws[entry.draw_index];
            let Some(backface) = sidedness(draw) else {
                continue;
            };
            let primitive = &entry.primitive;
            if draw.section_plane.is_some_and(|section| {
                let p = section.plane;
                !p.iter().all(|v| v.is_finite()) || (p[0].hypot(p[1]).hypot(p[2]) - 1.).abs() > 1e-6
            }) {
                return Err(PickError::InvalidGeometry);
            }
            let inverse = draw.world.try_inverse().ok_or(PickError::InvalidGeometry)?;
            let local_origin = inverse.transform_point(ray.origin);
            let local_direction = inverse.transform_vector(ray.direction);
            if !finite3(local_origin) || !finite3(local_direction) {
                return Err(PickError::InvalidGeometry);
            }
            let mut triangles = Vec::new();
            if !primitive.triangle_bvh.nodes.is_empty() {
                collect_generic_bvh_candidates(
                    0,
                    &primitive.triangle_bvh.bounds,
                    &primitive.triangle_bvh.order,
                    &primitive.triangle_bvh.nodes,
                    PickRay {
                        origin: local_origin,
                        direction: local_direction,
                    },
                    &mut triangles,
                );
            }
            for triangle_index in triangles {
                let triangle = &primitive.indices[triangle_index * 3..triangle_index * 3 + 3];
                let a = primitive.positions[triangle[0] as usize].map(f64::from);
                let b = primitive.positions[triangle[1] as usize].map(f64::from);
                let c = primitive.positions[triangle[2] as usize].map(f64::from);
                let Some((_t, u, v, front)) = ray_triangle(local_origin, local_direction, a, b, c)
                else {
                    continue;
                };
                if backface == PickBackfaceMode::CullBackFaces && !front {
                    continue;
                }
                let local_position = add3(add3(scale3(a, 1. - u - v), scale3(b, u)), scale3(c, v));
                let world_position = draw.world.transform_point(local_position);
                // Reject each hidden intersection before collecting/sorting, so a visible back
                // intersection of the same mesh remains selectable through a section opening.
                if draw.section_plane.is_some_and(|section| {
                    (0..3)
                        .map(|i| world_position[i] * section.plane[i])
                        .sum::<f64>()
                        + section.plane[3]
                        < 0.
                }) {
                    continue;
                }
                let distance = dot(sub(world_position, ray.origin), ray.direction);
                if !distance.is_finite() || distance < 0. {
                    continue;
                }
                let normal = primitive.normals.as_ref().map(|normals| {
                    let value = normals[triangle[0] as usize].map(f64::from);
                    let value_b = normals[triangle[1] as usize].map(f64::from);
                    let value_c = normals[triangle[2] as usize].map(f64::from);
                    normalize(add3(
                        add3(scale3(value, 1. - u - v), scale3(value_b, u)),
                        scale3(value_c, v),
                    ))
                    .unwrap_or([0., 0., 1.])
                });
                let uv = primitive.texcoords.as_ref().map(|uvs| {
                    let value = uvs[triangle[0] as usize].map(f64::from);
                    let value_b = uvs[triangle[1] as usize].map(f64::from);
                    let value_c = uvs[triangle[2] as usize].map(f64::from);
                    add2(
                        add2(scale2(value, 1. - u - v), scale2(value_b, u)),
                        scale2(value_c, v),
                    )
                });
                hits.push(PickHit {
                    draw: draw.id.clone(),
                    entity: draw.entity,
                    primitive: draw.geometry.clone(),
                    triangle_index: triangle_index as u32,
                    distance,
                    world_position,
                    local_position,
                    barycentric: [1. - u - v, u, v],
                    normal,
                    uv,
                    material: draw.material,
                });
            }
        }
        Ok(hits)
    }

    fn ensure_scene_index<S: PickGeometrySource>(
        &mut self,
        projection: &SceneProjection,
        source: &S,
    ) -> Result<(), PickError> {
        if projection.draws.len() > self.limits.max_scene_draws {
            return Err(PickError::Budget);
        }
        if self.scene_index.as_ref().is_some_and(|i| {
            i.signature.len() == projection.draws.len()
                && i.signature.iter().zip(&projection.draws).all(|(s, d)| {
                    s.draw == d.id
                        && s.geometry == d.geometry
                        && s.world == d.world.columns().map(|c| c.map(f64::to_bits))
                })
        }) {
            return Ok(());
        }
        let count = projection.draws.len();
        let mut visible_count = 0;
        for draw in &projection.draws {
            let determinant = draw.world.determinant();
            if !draw.world.is_finite() || !determinant.is_finite() {
                return Err(PickError::InvalidGeometry);
            }
            // Match the renderer: zero-scale animation nodes are hidden, not pick failures.
            if determinant == 0. {
                continue;
            }
            draw.world.try_inverse().ok_or(PickError::InvalidGeometry)?;
            visible_count += 1;
        }
        let node_capacity = bvh_capacity(visible_count)?;
        let mut index_bytes = byte_sum(&[
            (count, std::mem::size_of::<ScenePickKey>()),
            (
                count,
                std::mem::size_of::<(DrawIdentity, GeometrySourceKey)>(),
            ),
            (visible_count, std::mem::size_of::<ScenePickEntry>()),
            (visible_count, std::mem::size_of::<usize>()),
            (node_capacity, std::mem::size_of::<PickBvhNode>()),
        ])?;
        for d in &projection.draws {
            let strings = byte_sum(&[
                (d.id.node.as_str().len(), 2),
                (d.id.primitive.as_str().len(), 2),
                (
                    d.geometry
                        .model()
                        .map_or(0, |key| key.primitive.as_str().len()),
                    2,
                ),
            ])?;
            index_bytes = index_bytes.checked_add(strings).ok_or(PickError::Budget)?;
        }
        let old_bytes = self
            .stats
            .geometry_bytes
            .checked_add(self.stats.scene_index_bytes)
            .ok_or(PickError::Budget)?;
        if index_bytes > self.limits.max_scene_index_bytes
            || old_bytes
                .checked_add(index_bytes)
                .is_none_or(|n| n > self.limits.max_prepare_bytes)
        {
            return Err(PickError::Budget);
        }
        let signature: Vec<_> = projection
            .draws
            .iter()
            .map(|d| ScenePickKey {
                draw: d.id.clone(),
                geometry: d.geometry.clone(),
                world: d.world.columns().map(|c| c.map(f64::to_bits)),
            })
            .collect();
        if let Some(index) = &mut self.scene_index
            && index.topology.len() == count
            && index.entries.iter().map(|e| e.draw_index).eq(projection
                .draws
                .iter()
                .enumerate()
                .filter(|(_, d)| d.world.determinant() != 0.)
                .map(|(i, _)| i))
            && index
                .topology
                .iter()
                .zip(&projection.draws)
                .all(|((id, key), d)| *id == d.id && *key == d.geometry)
        {
            // Validate all bounds before changing even one accepted entry.
            let bounds: Result<Vec<_>, _> = index
                .entries
                .iter()
                .map(|e| {
                    world_bounds(projection.draws[e.draw_index].world, e.primitive.bounds)
                        .ok_or(PickError::InvalidGeometry)
                })
                .collect();
            for (entry, bounds) in index.entries.iter_mut().zip(bounds?) {
                entry.bounds = bounds;
            }
            if !index.nodes.is_empty() {
                refit_bvh(0, index);
            }
            index.signature = signature;
            return Ok(());
        }
        let mut next_cache = BTreeMap::<GeometrySourceKey, Arc<PickPrimitive>>::new();
        let mut stats = PickStats {
            scene_index_bytes: index_bytes,
            ..Default::default()
        };
        let mut entries = Vec::with_capacity(visible_count);
        for (draw_index, draw) in projection.draws.iter().enumerate() {
            if draw.world.determinant() == 0. {
                continue;
            }
            let primitive = if let Some(p) = next_cache.get(&draw.geometry) {
                p.clone()
            } else {
                if next_cache.len() >= self.limits.max_primitives {
                    return Err(PickError::Budget);
                }
                let available = self
                    .limits
                    .max_geometry_bytes
                    .checked_sub(stats.geometry_bytes)
                    .ok_or(PickError::Budget)?
                    .min(
                        self.limits
                            .max_prepare_bytes
                            .checked_sub(old_bytes + index_bytes + stats.geometry_bytes)
                            .ok_or(PickError::Budget)?,
                    );
                let p = if let Some(p) = self.cache.get(&draw.geometry) {
                    p.clone()
                } else {
                    source.primitive_with_budget(&draw.geometry, available)?
                };
                let bytes = p.retained_bytes()?;
                if bytes > available {
                    return Err(PickError::Budget);
                }
                stats.geometry_bytes += bytes;
                next_cache.insert(draw.geometry.clone(), p.clone());
                p
            };
            let bounds =
                world_bounds(draw.world, primitive.bounds).ok_or(PickError::InvalidGeometry)?;
            entries.push(ScenePickEntry {
                draw_index,
                bounds,
                primitive,
            });
        }
        let topology = projection
            .draws
            .iter()
            .map(|d| (d.id.clone(), d.geometry.clone()))
            .collect();
        let mut order: Vec<_> = (0..visible_count).collect();
        let mut nodes = Vec::with_capacity(node_capacity);
        if visible_count > 0 {
            build_bvh(&entries, &mut order, &mut nodes, 0, visible_count);
        }
        stats.cached_primitives = next_cache.len();
        self.scene_index = Some(ScenePickIndex {
            signature,
            topology,
            entries,
            order,
            nodes,
        });
        self.cache = next_cache;
        self.stats = stats;
        Ok(())
    }
}

fn finish_hits(mut hits: Vec<PickHit>, max_hits: usize) -> Result<PickResult, PickError> {
    if max_hits == 0 || max_hits > 4096 {
        return Err(PickError::Budget);
    }
    hits.sort_by(|a, b| {
        a.distance
            .total_cmp(&b.distance)
            .then_with(|| a.draw.cmp(&b.draw))
            .then_with(|| a.triangle_index.cmp(&b.triangle_index))
    });
    hits.truncate(max_hits);
    Ok(PickResult { hits })
}

/// Intersect both faces. Returns (ray parameter, barycentric u, barycentric v, front face).
/// Transform the direction without normalizing to compare distances across scaled instances.
pub fn ray_triangle(
    origin: [f64; 3],
    direction: [f64; 3],
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
) -> Option<(f64, f64, f64, bool)> {
    let edge1 = sub(b, a);
    let edge2 = sub(c, a);
    let p = cross(direction, edge2);
    let determinant = dot(edge1, p);
    let parallel_tolerance = 1e-12 * length(edge1) * length(edge2) * length(direction);
    if !determinant.is_finite() || determinant.abs() <= parallel_tolerance {
        return None;
    }
    let inverse = 1. / determinant;
    let q = sub(origin, a);
    let u = dot(q, p) * inverse;
    const EDGE_TOLERANCE: f64 = 1e-10;
    if !(-EDGE_TOLERANCE..=1. + EDGE_TOLERANCE).contains(&u) {
        return None;
    }
    let r = cross(q, edge1);
    let v = dot(direction, r) * inverse;
    if v < -EDGE_TOLERANCE || u + v > 1. + EDGE_TOLERANCE {
        return None;
    }
    let t = dot(edge2, r) * inverse;
    (t >= -1e-12 && t.is_finite()).then_some((t.max(0.), u, v, determinant > 0.))
}

fn world_bounds(world: Affine3d, bounds: Bounds) -> Option<[[f64; 3]; 2]> {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for corner in 0..8 {
        let point = world.transform_point(std::array::from_fn(|axis| {
            if corner & (1 << axis) == 0 {
                bounds.min[axis]
            } else {
                bounds.max[axis]
            }
        }));
        if !point.iter().all(|value| value.is_finite()) {
            return None;
        }
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    min.iter()
        .chain(max.iter())
        .all(|value| value.is_finite())
        .then_some([min, max])
}

/// Test a forward ray against a closed axis-aligned box given as [minimum, maximum].
pub fn aabb_hit(bounds: [[f64; 3]; 2], ray: PickRay) -> bool {
    let [min, max] = bounds;
    let mut near: f64 = 0.;
    let mut far = f64::INFINITY;
    for axis in 0..3 {
        if ray.direction[axis].abs() < 1e-15 {
            if ray.origin[axis] < min[axis] || ray.origin[axis] > max[axis] {
                return false;
            }
            continue;
        }
        let mut a = (min[axis] - ray.origin[axis]) / ray.direction[axis];
        let mut b = (max[axis] - ray.origin[axis]) / ray.direction[axis];
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        near = near.max(a);
        far = far.min(b);
        if near > far || far < 0. {
            return false;
        }
    }
    true
}

fn build_bvh(
    entries: &[ScenePickEntry],
    order: &mut [usize],
    nodes: &mut Vec<PickBvhNode>,
    start: usize,
    end: usize,
) -> usize {
    let bounds = order[start..end]
        .iter()
        .map(|index| entries[*index].bounds)
        .reduce(union_bounds)
        .expect("non-empty BVH range");
    let node_index = nodes.len();
    nodes.push(PickBvhNode {
        bounds,
        children: None,
        start,
        count: end - start,
    });
    if end - start > 8 {
        let mut centroid_min = [f64::INFINITY; 3];
        let mut centroid_max = [f64::NEG_INFINITY; 3];
        for index in &order[start..end] {
            let centroid = centroid(entries[*index].bounds);
            for axis in 0..3 {
                centroid_min[axis] = centroid_min[axis].min(centroid[axis]);
                centroid_max[axis] = centroid_max[axis].max(centroid[axis]);
            }
        }
        let axis = (0..3)
            .max_by(|left, right| {
                (centroid_max[*left] - centroid_min[*left])
                    .total_cmp(&(centroid_max[*right] - centroid_min[*right]))
            })
            .unwrap();
        order[start..end].sort_unstable_by(|left, right| {
            centroid(entries[*left].bounds)[axis]
                .total_cmp(&centroid(entries[*right].bounds)[axis])
                .then_with(|| left.cmp(right))
        });
        let middle = start + (end - start) / 2;
        let left = build_bvh(entries, order, nodes, start, middle);
        let right = build_bvh(entries, order, nodes, middle, end);
        nodes[node_index].children = Some((left, right));
        nodes[node_index].start = 0;
        nodes[node_index].count = 0;
    }
    node_index
}

fn build_generic_bvh(
    bounds: &[[[f64; 3]; 2]],
    order: &mut [usize],
    nodes: &mut Vec<PickBvhNode>,
    start: usize,
    end: usize,
) -> usize {
    let node_bounds = order[start..end]
        .iter()
        .map(|index| bounds[*index])
        .reduce(union_bounds)
        .expect("non-empty BVH range");
    let node_index = nodes.len();
    nodes.push(PickBvhNode {
        bounds: node_bounds,
        children: None,
        start,
        count: end - start,
    });
    if end - start > 8 {
        let mut centroid_min = [f64::INFINITY; 3];
        let mut centroid_max = [f64::NEG_INFINITY; 3];
        for index in &order[start..end] {
            let value = centroid(bounds[*index]);
            for axis in 0..3 {
                centroid_min[axis] = centroid_min[axis].min(value[axis]);
                centroid_max[axis] = centroid_max[axis].max(value[axis]);
            }
        }
        let axis = (0..3)
            .max_by(|left, right| {
                (centroid_max[*left] - centroid_min[*left])
                    .total_cmp(&(centroid_max[*right] - centroid_min[*right]))
            })
            .unwrap();
        order[start..end].sort_unstable_by(|left, right| {
            centroid(bounds[*left])[axis]
                .total_cmp(&centroid(bounds[*right])[axis])
                .then_with(|| left.cmp(right))
        });
        let middle = start + (end - start) / 2;
        let left = build_generic_bvh(bounds, order, nodes, start, middle);
        let right = build_generic_bvh(bounds, order, nodes, middle, end);
        nodes[node_index].children = Some((left, right));
        nodes[node_index].start = 0;
        nodes[node_index].count = 0;
    }
    node_index
}

fn collect_bvh_candidates(
    node_index: usize,
    index: &ScenePickIndex,
    ray: PickRay,
    candidates: &mut Vec<usize>,
) {
    let node = &index.nodes[node_index];
    if !aabb_hit(node.bounds, ray) {
        return;
    }
    if let Some((left, right)) = node.children {
        collect_bvh_candidates(left, index, ray, candidates);
        collect_bvh_candidates(right, index, ray, candidates);
    } else {
        candidates.extend(&index.order[node.start..node.start + node.count]);
    }
}

fn collect_generic_bvh_candidates(
    node_index: usize,
    bounds: &[[[f64; 3]; 2]],
    order: &[usize],
    nodes: &[PickBvhNode],
    ray: PickRay,
    candidates: &mut Vec<usize>,
) {
    let node = &nodes[node_index];
    if !aabb_hit(node.bounds, ray) {
        return;
    }
    if let Some((left, right)) = node.children {
        collect_generic_bvh_candidates(left, bounds, order, nodes, ray, candidates);
        collect_generic_bvh_candidates(right, bounds, order, nodes, ray, candidates);
    } else {
        candidates.extend(
            order[node.start..node.start + node.count]
                .iter()
                .copied()
                .filter(|index| aabb_hit(bounds[*index], ray)),
        );
    }
}

fn refit_bvh(node_index: usize, index: &mut ScenePickIndex) -> [[f64; 3]; 2] {
    let children = index.nodes[node_index].children;
    let bounds = if let Some((left, right)) = children {
        union_bounds(refit_bvh(left, index), refit_bvh(right, index))
    } else {
        index.order[index.nodes[node_index].start
            ..index.nodes[node_index].start + index.nodes[node_index].count]
            .iter()
            .map(|entry| index.entries[*entry].bounds)
            .reduce(union_bounds)
            .unwrap_or([[0.; 3]; 2])
    };
    index.nodes[node_index].bounds = bounds;
    bounds
}

fn centroid(bounds: [[f64; 3]; 2]) -> [f64; 3] {
    std::array::from_fn(|axis| (bounds[0][axis] + bounds[1][axis]) * 0.5)
}

fn union_bounds(a: [[f64; 3]; 2], b: [[f64; 3]; 2]) -> [[f64; 3]; 2] {
    [
        std::array::from_fn(|axis| a[0][axis].min(b[0][axis])),
        std::array::from_fn(|axis| a[1][axis].max(b[1][axis])),
    ]
}

fn invert4(input: [[f32; 4]; 4]) -> Result<[[f64; 4]; 4], PickError> {
    let mut a = [[0.; 8]; 4];
    for row in 0..4 {
        for column in 0..4 {
            a[row][column] = f64::from(input[column][row]);
        }
        a[row][row + 4] = 1.;
    }
    for column in 0..4 {
        let pivot = (column..4)
            .max_by(|left, right| a[*left][column].abs().total_cmp(&a[*right][column].abs()))
            .unwrap();
        if !a[pivot][column].is_finite() || a[pivot][column].abs() < 1e-15 {
            return Err(PickError::NonInvertibleCamera);
        }
        a.swap(column, pivot);
        let divisor = a[column][column];
        for value in &mut a[column] {
            *value /= divisor;
        }
        for row in 0..4 {
            if row == column {
                continue;
            }
            let factor = a[row][column];
            let pivot_row = a[column];
            for (value, pivot_value) in a[row].iter_mut().zip(pivot_row) {
                *value -= factor * pivot_value;
            }
        }
    }
    Ok(std::array::from_fn(|row| {
        std::array::from_fn(|column| a[row][column + 4])
    }))
}

fn unproject(matrix: [[f64; 4]; 4], value: [f64; 4]) -> Result<[f64; 3], PickError> {
    let result: [f64; 4] = std::array::from_fn(|row| {
        (0..4)
            .map(|column| matrix[row][column] * value[column])
            .sum::<f64>()
    });
    if !result.iter().all(|value| value.is_finite()) || result[3].abs() < 1e-15 {
        return Err(PickError::NonInvertibleCamera);
    }
    Ok([
        result[0] / result[3],
        result[1] / result[3],
        result[2] / result[3],
    ])
}
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
pub(crate) fn normalize(a: [f64; 3]) -> Result<[f64; 3], PickError> {
    let length = length(a);
    if !length.is_finite() || length <= 1e-15 {
        return Err(PickError::InvalidRay);
    }
    Ok([a[0] / length, a[1] / length, a[2] / length])
}
fn finite3(a: [f64; 3]) -> bool {
    a.iter().all(|value| value.is_finite())
}
fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale2(a: [f64; 2], s: f64) -> [f64; 2] {
    [a[0] * s, a[1] * s]
}
fn add2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        asset::LocalId,
        projection::{
            GeometrySourceKey, PrimitiveKey, ProjectedComponentId, ResourceVersion, StaticDraw,
        },
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn local(value: &str) -> LocalId {
        LocalId::new(value).unwrap()
    }

    struct Source {
        key: GeometrySourceKey,
        primitive: Arc<PickPrimitive>,
    }
    impl PickGeometrySource for Source {
        fn primitive(&self, key: &GeometrySourceKey) -> Result<Arc<PickPrimitive>, PickError> {
            (key == &self.key)
                .then(|| Arc::clone(&self.primitive))
                .ok_or(PickError::MissingPrimitive)
        }
    }
    fn request(x: f32) -> PickRequest {
        PickRequest {
            viewport: [100., 100.],
            screen_point: [x, 50.],
            camera: PickCamera {
                view_projection: [
                    [1., 0., 0., 0.],
                    [0., 1., 0., 0.],
                    [0., 0., 1., 0.],
                    [0., 0., 0., 1.],
                ],
                origin: [0.; 3],
            },
            backface: PickBackfaceMode::IncludeBackFaces,
            max_hits: 8,
        }
    }
    #[test]
    fn screen_ray_and_nearest_triangle_are_stable() {
        let primitive = Arc::new(
            PickPrimitive::new(
                Arc::from(vec![[-0.8, -0.8, 0.5], [0.8, -0.8, 0.5], [0., 0.8, 0.5]]),
                Arc::from(vec![0, 1, 2]),
                None,
                None,
            )
            .unwrap(),
        );
        let mut ids = SequenceIdGenerator::new(1);
        let key: GeometrySourceKey = PrimitiveKey {
            model: ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            },
            primitive: local("tri"),
        }
        .into();
        let source = Source {
            key: key.clone(),
            primitive,
        };
        let draw = StaticDraw {
            section_plane: None,
            id: DrawIdentity {
                component: ProjectedComponentId::Author(ids.generate()),
                node: local("node"),
                primitive: local("tri"),
            },
            entity: ProjectedEntityId::Author(ids.generate()),
            geometry: key.clone(),
            world: Affine3d::IDENTITY,
            material: None,
            cast_shadows: false,
            receive_shadows: false,
            skin_palette: None,
        };
        let projection = SceneProjection {
            draws: vec![draw],
            ..Default::default()
        };
        let mut picker = PickService::default();
        let result = picker.pick(&projection, &request(50.), &source).unwrap();
        assert_eq!(result.hits.len(), 1);
        assert_eq!(result.nearest().unwrap().triangle_index, 0);
        assert!((result.nearest().unwrap().distance - 0.5).abs() < 1e-9);
        let ray = PickRay {
            origin: [0.; 3],
            direction: [0., 0., 9.],
        };
        assert_eq!(
            picker
                .pick_ray(
                    &projection,
                    ray,
                    PickBackfaceMode::IncludeBackFaces,
                    1,
                    &source
                )
                .unwrap(),
            result,
        );
        assert!(
            picker
                .pick_ray_with(&projection, ray, 1, &source, |_| None)
                .unwrap()
                .hits
                .is_empty()
        );
        assert!(
            picker
                .pick_ray_with(&projection, ray, 1, &source, |_| Some(
                    PickBackfaceMode::CullBackFaces
                ),)
                .unwrap()
                .hits
                .is_empty()
        );
    }
    #[test]
    fn section_hides_front_hit_without_losing_visible_back_of_same_draw_or_rebuilding_bvh() {
        let primitive = Arc::new(
            PickPrimitive::new(
                Arc::from(vec![
                    [-0.8, -0.8, 0.25],
                    [0.8, -0.8, 0.25],
                    [0., 0.8, 0.25],
                    [-0.8, -0.8, 0.75],
                    [0.8, -0.8, 0.75],
                    [0., 0.8, 0.75],
                ]),
                Arc::from(vec![0, 1, 2, 3, 4, 5]),
                None,
                None,
            )
            .unwrap(),
        );
        let mut ids = SequenceIdGenerator::new(812_999);
        let key: GeometrySourceKey = PrimitiveKey {
            model: ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            },
            primitive: local("shell"),
        }
        .into();
        let source = Source {
            key: key.clone(),
            primitive,
        };
        let entity = ProjectedEntityId::Author(ids.generate());
        let mut projection = SceneProjection {
            draws: vec![StaticDraw {
                section_plane: None,
                id: DrawIdentity {
                    component: ProjectedComponentId::Author(ids.generate()),
                    node: local("node"),
                    primitive: local("shell"),
                },
                entity,
                geometry: key,
                world: Affine3d::IDENTITY,
                material: None,
                cast_shadows: false,
                receive_shadows: false,
                skin_palette: None,
            }],
            ..Default::default()
        };
        let mut picker = PickService::default();
        let mut query = request(50.);
        query.max_hits = 1;
        assert_eq!(
            picker
                .pick(&projection, &query, &source)
                .unwrap()
                .nearest()
                .unwrap()
                .triangle_index,
            0
        );
        projection.draws[0].section_plane = Some(crate::projection::ProjectedSectionPlane {
            owner: entity,
            plane: [0., 0., 1., -0.5],
        });
        let clipped = picker.pick(&projection, &query, &source).unwrap();
        assert_eq!(clipped.nearest().unwrap().triangle_index, 1);
        assert!((clipped.nearest().unwrap().distance - 0.75).abs() < 1e-9);
        projection.draws[0].section_plane = None;
        assert_eq!(
            picker
                .pick(&projection, &query, &source)
                .unwrap()
                .nearest()
                .unwrap()
                .triangle_index,
            0
        );
    }
    #[test]
    fn nearest_hit_sorts_overlapping_objects_and_respects_backface() {
        let primitive = Arc::new(
            PickPrimitive::new(
                Arc::from(vec![[-0.5, -0.5, 0.], [0.5, -0.5, 0.], [0., 0.5, 0.]]),
                Arc::from(vec![0, 2, 1]),
                None,
                None,
            )
            .unwrap(),
        );
        let mut ids = SequenceIdGenerator::new(10);
        let key: GeometrySourceKey = PrimitiveKey {
            model: ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            },
            primitive: local("tri"),
        }
        .into();
        let source = Source {
            key: key.clone(),
            primitive,
        };
        let first = StaticDraw {
            section_plane: None,
            id: DrawIdentity {
                component: ProjectedComponentId::Author(ids.generate()),
                node: local("near"),
                primitive: local("tri"),
            },
            entity: ProjectedEntityId::Author(ids.generate()),
            geometry: key.clone(),
            world: Affine3d::from_columns([
                [1., 0., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
                [0., 0., 0.5],
            ]),
            material: None,
            cast_shadows: false,
            receive_shadows: false,
            skin_palette: None,
        };
        let mut second = first.clone();
        second.id.node = local("far");
        second.world =
            Affine3d::from_columns([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [0., 0., 0.8]]);
        let projection = SceneProjection {
            draws: vec![second, first.clone()],
            ..Default::default()
        };
        let mut picker = PickService::default();
        let result = picker.pick(&projection, &request(50.), &source).unwrap();
        assert_eq!(result.hits.len(), 2);
        assert_eq!(result.nearest().unwrap().draw.node, local("near"));
        let backface = Arc::new(
            PickPrimitive::new(
                Arc::from(vec![[-0.5, -0.5, 0.], [0.5, -0.5, 0.], [0., 0.5, 0.]]),
                Arc::from(vec![0, 1, 2]),
                None,
                None,
            )
            .unwrap(),
        );
        let back_source = Source {
            key: key.clone(),
            primitive: backface,
        };
        let mut back_request = request(50.);
        back_request.backface = PickBackfaceMode::CullBackFaces;
        let projection = SceneProjection {
            draws: vec![first],
            ..Default::default()
        };
        let mut back_picker = PickService::default();
        assert!(
            back_picker
                .pick(&projection, &back_request, &back_source)
                .unwrap()
                .hits
                .is_empty()
        );
    }

    #[test]
    fn scene_bvh_splits_large_draw_sets_before_triangle_tests() {
        let primitive = Arc::new(
            PickPrimitive::new(
                Arc::from(vec![[-0.2, -0.2, 0.], [0.2, -0.2, 0.], [0., 0.2, 0.]]),
                Arc::from(vec![0, 1, 2]),
                None,
                None,
            )
            .unwrap(),
        );
        let mut ids = SequenceIdGenerator::new(100);
        let key: GeometrySourceKey = PrimitiveKey {
            model: ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            },
            primitive: local("tri"),
        }
        .into();
        let source = Source {
            key: key.clone(),
            primitive,
        };
        let draws = (0..16)
            .map(|index| StaticDraw {
                section_plane: None,
                id: DrawIdentity {
                    component: ProjectedComponentId::Author(ids.generate()),
                    node: local(&format!("node-{index}")),
                    primitive: local("tri"),
                },
                entity: ProjectedEntityId::Author(ids.generate()),
                geometry: key.clone(),
                world: Affine3d::from_columns([
                    [1., 0., 0.],
                    [0., 1., 0.],
                    [0., 0., 1.],
                    [if index == 8 { 0. } else { 3. }, 0., 0.5],
                ]),
                material: None,
                cast_shadows: false,
                receive_shadows: false,
                skin_palette: None,
            })
            .collect();
        let projection = SceneProjection {
            draws,
            ..Default::default()
        };
        let mut picker = PickService::default();
        let result = picker.pick(&projection, &request(50.), &source).unwrap();
        assert_eq!(result.hits.len(), 1);
        assert_eq!(result.nearest().unwrap().draw.node, local("node-8"));
        assert!(picker.scene_index.as_ref().unwrap().nodes.len() > 1);
    }

    #[test]
    fn primitive_bvh_splits_large_triangle_sets() {
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        for index in 0..16 {
            let x = index as f32 * 2.;
            let base = positions.len() as u32;
            positions.extend([[-0.2 + x, -0.2, 0.], [0.2 + x, -0.2, 0.], [x, 0.2, 0.]]);
            indices.extend([base, base + 1, base + 2]);
        }
        let primitive =
            PickPrimitive::new(Arc::from(positions), Arc::from(indices), None, None).unwrap();
        assert!(primitive.triangle_bvh.nodes.len() > 1);
    }
    fn cache_primitive(offset: f32) -> Arc<PickPrimitive> {
        Arc::new(
            PickPrimitive::new(
                Arc::from(vec![
                    [-0.5 + offset, -0.5, 0.],
                    [0.5 + offset, -0.5, 0.],
                    [offset, 0.5, 0.],
                ]),
                Arc::from(vec![0, 1, 2]),
                None,
                None,
            )
            .unwrap(),
        )
    }
    fn cache_fixture() -> (Source, SceneProjection) {
        let mut ids = SequenceIdGenerator::new(901_000);
        let key: GeometrySourceKey = PrimitiveKey {
            model: ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            },
            primitive: local("triangle"),
        }
        .into();
        let source = Source {
            key: key.clone(),
            primitive: cache_primitive(0.),
        };
        let draw = StaticDraw {
            section_plane: None,
            id: DrawIdentity {
                component: ProjectedComponentId::Author(ids.generate()),
                node: local("node"),
                primitive: key.model().unwrap().primitive.clone(),
            },
            entity: ProjectedEntityId::Author(ids.generate()),
            geometry: key,
            world: Affine3d::from_columns([
                [1., 0., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
                [0., 0., 0.5],
            ]),
            material: None,
            cast_shadows: false,
            receive_shadows: false,
            skin_palette: None,
        };
        (
            source,
            SceneProjection {
                draws: vec![draw],
                ..Default::default()
            },
        )
    }
    #[test]
    fn replacement_revisions_release_obsolete_primitives() {
        let (mut source, mut projection) = cache_fixture();
        let mut picker = PickService::default();
        let mut ids = SequenceIdGenerator::new(902_000);
        let mut weak = Vec::new();
        for _ in 0..16 {
            source.key.model_mut().unwrap().model.revision = ids.generate();
            source.primitive = cache_primitive(0.);
            projection.draws[0].geometry = source.key.clone();
            weak.push(Arc::downgrade(&source.primitive));
            assert_eq!(
                picker
                    .pick(&projection, &request(50.), &source)
                    .unwrap()
                    .hits
                    .len(),
                1
            );
        }
        drop(source);
        assert_eq!(weak.iter().filter(|w| w.upgrade().is_some()).count(), 1);
        assert_eq!(picker.stats().cached_primitives, 1);
        picker.clear();
        assert!(weak.iter().all(|w| w.upgrade().is_none()));
    }
    #[test]
    fn shared_primitive_is_charged_once_per_projection() {
        let (source, mut projection) = cache_fixture();
        struct Counting<'a> {
            source: &'a Source,
            reads: std::cell::Cell<usize>,
        }
        impl PickGeometrySource for Counting<'_> {
            fn primitive(&self, key: &GeometrySourceKey) -> Result<Arc<PickPrimitive>, PickError> {
                self.reads.set(self.reads.get() + 1);
                self.source.primitive(key)
            }
        }
        let counted = Counting {
            source: &source,
            reads: std::cell::Cell::new(0),
        };
        projection.draws = (0..16)
            .map(|n| {
                let mut d = projection.draws[0].clone();
                d.id.node = local(&format!("copy{n}"));
                d
            })
            .collect();
        let mut picker = PickService::default();
        picker.pick(&projection, &request(50.), &counted).unwrap();
        assert_eq!(counted.reads.get(), 1);
        assert_eq!(picker.stats().cached_primitives, 1);
        assert_eq!(
            picker.stats().geometry_bytes,
            source.primitive.retained_bytes().unwrap()
        );
    }
    #[test]
    fn failed_replacement_preserves_previous_cache_and_index() {
        let (source, projection) = cache_fixture();
        for primitive_limit in [1, 16] {
            let mut picker = PickService::with_limits(PickLimits {
                max_primitives: primitive_limit,
                ..Default::default()
            });
            picker.pick(&projection, &request(50.), &source).unwrap();
            let old = picker.stats();
            let signature = picker.scene_index.as_ref().unwrap().signature.clone();
            let mut bad = projection.clone();
            bad.draws[0].geometry.model_mut().unwrap().primitive = local("replacement");
            let candidate = Source {
                key: bad.draws[0].geometry.clone(),
                primitive: cache_primitive(0.),
            };
            let mut missing = bad.draws[0].clone();
            missing.geometry.model_mut().unwrap().primitive = local("missing");
            bad.draws.push(missing);
            let error = picker.pick(&bad, &request(50.), &candidate).unwrap_err();
            assert_eq!(
                error,
                if primitive_limit == 1 {
                    PickError::Budget
                } else {
                    PickError::MissingPrimitive
                }
            );
            assert_eq!(Arc::strong_count(&candidate.primitive), 1);
            assert_eq!(picker.stats(), old);
            assert_eq!(picker.scene_index.as_ref().unwrap().signature, signature);
            assert_eq!(
                picker
                    .pick(&projection, &request(50.), &source)
                    .unwrap()
                    .hits
                    .len(),
                1
            );
        }
    }
    #[test]
    fn invalid_refit_preserves_all_previous_bounds() {
        let (source, mut projection) = cache_fixture();
        let mut other = projection.draws[0].clone();
        other.id.node = local("other");
        projection.draws.push(other);
        let mut picker = PickService::default();
        picker.pick(&projection, &request(50.), &source).unwrap();
        let before: Vec<_> = picker
            .scene_index
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .map(|e| e.bounds)
            .collect();
        let signature = picker.scene_index.as_ref().unwrap().signature.clone();
        projection.draws[0].world =
            Affine3d::from_columns([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [1., 0., 0.5]]);
        projection.draws[1].world = Affine3d::from_columns([
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [f64::NAN, 0., 0.5],
        ]);
        assert_eq!(
            picker
                .pick(&projection, &request(50.), &source)
                .unwrap_err(),
            PickError::InvalidGeometry
        );
        assert_eq!(
            picker
                .scene_index
                .as_ref()
                .unwrap()
                .entries
                .iter()
                .map(|e| e.bounds)
                .collect::<Vec<_>>(),
            before
        );
        assert_eq!(picker.scene_index.as_ref().unwrap().signature, signature);
    }
    #[test]
    fn retaining_empty_projection_releases_cache_without_pick() {
        let (source, projection) = cache_fixture();
        let weak = Arc::downgrade(&source.primitive);
        let mut picker = PickService::default();
        picker.pick(&projection, &request(50.), &source).unwrap();
        drop(source);
        assert!(weak.upgrade().is_some());
        picker.retain_for_projection(&SceneProjection::default());
        assert!(weak.upgrade().is_none());
        assert_eq!(picker.stats(), PickStats::default());
    }
    #[test]
    fn geometry_budget_includes_triangle_bvh_before_construction() {
        let positions = Arc::from(vec![[-0.5, -0.5, 0.], [0.5, -0.5, 0.], [0., 0.5, 0.]]);
        let indices = Arc::from(vec![0, 1, 2]);
        assert!(matches!(
            PickPrimitive::new_with_budget(positions, indices, None, None, 48),
            Err(PickError::Budget)
        ));
        assert!(cache_primitive(0.).retained_bytes().unwrap() > 48);
    }
    #[test]
    fn revision_undo_redo_keeps_only_current_geometry() {
        let (a, projection) = cache_fixture();
        let mut other = projection.clone();
        other.draws[0].geometry.model_mut().unwrap().primitive = local("other");
        let b = Source {
            key: other.draws[0].geometry.clone(),
            primitive: cache_primitive(2.),
        };
        let mut picker = PickService::default();
        for (p, s, count) in [(&projection, &a, 1), (&other, &b, 0), (&projection, &a, 1)] {
            assert_eq!(picker.pick(p, &request(50.), s).unwrap().hits.len(), count);
            assert_eq!(picker.stats().cached_primitives, 1);
        }
    }
    #[test]
    fn uninvertible_candidate_and_refit_fail_before_retiring_previous_geometry() {
        let (source, projection) = cache_fixture();
        for replace in [false, true] {
            let mut picker = PickService::default();
            picker.pick(&projection, &request(50.), &source).unwrap();
            let old = picker.stats();
            let signature = picker.scene_index.as_ref().unwrap().signature.clone();
            let mut bad = projection.clone();
            if replace {
                bad.draws[0].geometry.model_mut().unwrap().primitive = local("replacement");
            }
            bad.draws[0].world = Affine3d::from_columns([
                [1e-16, 0., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
                [0., 0., 0.5],
            ]);
            let candidate = Source {
                key: bad.draws[0].geometry.clone(),
                primitive: cache_primitive(0.),
            };
            assert_eq!(
                picker.pick(&bad, &request(50.), &candidate).unwrap_err(),
                PickError::InvalidGeometry
            );
            assert_eq!(picker.stats(), old);
            assert_eq!(picker.scene_index.as_ref().unwrap().signature, signature);
            assert!(picker.cache.contains_key(&source.key));
        }
    }
    #[test]
    fn zero_scale_draws_are_hidden_and_can_reappear() {
        let (source, projection) = cache_fixture();
        let mut hidden = projection.clone();
        hidden.draws[0].world =
            Affine3d::from_columns([[0., 0., 0.], [0., 1., 0.], [0., 0., 1.], [0., 0., 0.5]]);
        let mut picker = PickService::default();
        for (p, count) in [(&projection, 1), (&hidden, 0), (&projection, 1)] {
            assert_eq!(
                picker.pick(p, &request(50.), &source).unwrap().hits.len(),
                count
            );
        }
    }
}

/// Clipped world segment endpoints in logical screen pixels and WebGPU depth. This pure
/// projection is shared by fixed-pixel Line rendering and picking, including near-plane clips.
#[derive(Clone, Copy, Debug)]
pub struct ProjectedLineSegment {
    pub screen: [[f64; 2]; 2],
    pub depth: [f64; 2],
    pub reciprocal_w: [f64; 2],
    pub parameters: [f64; 2],
}
/// Rebase the affine translation before adding small local coordinates. This retains the same
/// large-world precision as the Mesh instance path instead of adding local points to 1e12 first.
pub fn project_local_line_segment(
    camera: PickCamera,
    viewport: [f32; 2],
    transform: Affine3d,
    local: [[f64; 3]; 2],
) -> Option<ProjectedLineSegment> {
    let translation = transform.columns()[3];
    let relative = local.map(|point| {
        let vector = transform.transform_vector(point);
        std::array::from_fn(|axis| vector[axis] + (translation[axis] - camera.origin[axis]))
    });
    project_world_line_segment(
        PickCamera {
            origin: [0.; 3],
            ..camera
        },
        viewport,
        relative,
    )
}
pub fn project_world_line_segment(
    camera: PickCamera,
    viewport: [f32; 2],
    world: [[f64; 3]; 2],
) -> Option<ProjectedLineSegment> {
    if viewport.iter().any(|v| !v.is_finite() || *v <= 0.) {
        return None;
    }
    let clip: [[f64; 4]; 2] = world.map(|p| {
        let v = [
            p[0] - camera.origin[0],
            p[1] - camera.origin[1],
            p[2] - camera.origin[2],
            1.,
        ];
        std::array::from_fn(|r| {
            (0..4)
                .map(|c| f64::from(camera.view_projection[c][r]) * v[c])
                .sum()
        })
    });
    if clip.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let planes = |v: [f64; 4]| {
        [
            v[3] + v[0],
            v[3] - v[0],
            v[3] + v[1],
            v[3] - v[1],
            v[2],
            v[3] - v[2],
            v[3] - 1e-12,
        ]
    };
    let a = planes(clip[0]);
    let b = planes(clip[1]);
    let mut lo: f64 = 0.;
    let mut hi: f64 = 1.;
    for i in 0..7 {
        if a[i] < 0. && b[i] < 0. {
            return None;
        }
        if a[i] < 0. {
            lo = lo.max(a[i] / (a[i] - b[i]));
        } else if b[i] < 0. {
            hi = hi.min(a[i] / (a[i] - b[i]));
        }
    }
    if lo > hi {
        return None;
    }
    let endpoints: [[f64; 4]; 2] =
        [lo, hi].map(|t| std::array::from_fn(|i| clip[0][i] * (1. - t) + clip[1][i] * t));
    let reciprocal_w = endpoints.map(|p| 1. / p[3]);
    let screen = endpoints.map(|p| {
        [
            (p[0] / p[3] * 0.5 + 0.5) * f64::from(viewport[0]),
            (0.5 - p[1] / p[3] * 0.5) * f64::from(viewport[1]),
        ]
    });
    let depth = endpoints.map(|p| (p[2] / p[3]).clamp(0., 1.));
    Some(ProjectedLineSegment {
        screen,
        depth,
        reciprocal_w,
        parameters: [lo, hi],
    })
}
fn pick_world_lines(
    projection: &SceneProjection,
    request: &PickRequest,
    ray: PickRay,
) -> Result<Vec<PickHit>, PickError> {
    let mut hits = Vec::new();
    let mut segments = 0usize;
    for draw in &projection.lines {
        let generated = projection
            .generated
            .get(&draw.geometry)
            .ok_or(PickError::MissingPrimitive)?;
        let crate::parametric::GeneratedCurve::Line(line) = generated.as_ref() else {
            return Err(PickError::InvalidGeometry);
        };
        if draw.world.determinant() == 0. {
            continue;
        }
        segments = segments
            .checked_add(line.segment_count())
            .ok_or(PickError::Budget)?;
        if segments > 262_144 {
            return Err(PickError::Budget);
        }
        let mut segment_index = 0usize;
        for polyline in line.polylines() {
            let count = polyline
                .points
                .len()
                .saturating_sub(usize::from(!polyline.closed));
            for (a, b) in polyline
                .points
                .iter()
                .copied()
                .zip(polyline.points.iter().copied().cycle().skip(1))
                .take(count)
            {
                let index = segment_index;
                segment_index += 1;
                let local = [a, b];
                let Some(segment) =
                    project_local_line_segment(request.camera, request.viewport, draw.world, local)
                else {
                    continue;
                };
                let [a, b] = segment.screen;
                let delta = [b[0] - a[0], b[1] - a[1]];
                let square = delta[0] * delta[0] + delta[1] * delta[1];
                if square <= 1e-18 {
                    continue;
                }
                let click = request.screen_point.map(f64::from);
                let u = (((click[0] - a[0]) * delta[0] + (click[1] - a[1]) * delta[1]) / square)
                    .clamp(0., 1.);
                let closest = [a[0] + delta[0] * u, a[1] + delta[1] * u];
                let radius = (line.width_pixels() * 0.5 + 3.).max(4.);
                if (click[0] - closest[0]).powi(2) + (click[1] - closest[1]).powi(2)
                    > radius * radius
                {
                    continue;
                }
                let denom = (1. - u) * segment.reciprocal_w[0] + u * segment.reciprocal_w[1];
                let t = ((1. - u) * segment.parameters[0] * segment.reciprocal_w[0]
                    + u * segment.parameters[1] * segment.reciprocal_w[1])
                    / denom;
                let local_position =
                    std::array::from_fn(|i| local[0][i] * (1. - t) + local[1][i] * t);
                let world_position = draw.world.transform_point(local_position);
                let distance = dot(sub(world_position, ray.origin), ray.direction);
                if distance < 0. || !distance.is_finite() {
                    continue;
                }
                hits.push(PickHit {
                    draw: draw.id.clone(),
                    entity: draw.entity,
                    primitive: GeometrySourceKey::Generated(draw.geometry.clone()),
                    triangle_index: index as u32,
                    distance,
                    world_position,
                    local_position,
                    barycentric: [1. - t, t, 0.],
                    normal: None,
                    uv: None,
                    material: None,
                });
            }
        }
    }
    Ok(hits)
}
