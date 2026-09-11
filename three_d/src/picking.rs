//! Read-only screen-to-triangle picking for projected 3D scenes.
//!
//! The picker owns no selection state and never writes a Scene or Project. Hosts provide the
//! immutable decoded primitive data; callers decide what to do with the returned hit.

use crate::asset::{AssetRef, Bounds};
use crate::projection::{DrawIdentity, PrimitiveKey, ProjectedEntityId, SceneProjection};
use math::core::Affine3d;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickCamera {
    /// Column-major WebGPU view-projection matrix. The matrix is relative to `origin`.
    pub view_projection: [[f32; 4]; 4],
    pub origin: [f64; 3],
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
        if positions.is_empty()
            || indices.is_empty()
            || indices.len() % 3 != 0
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
            .chunks_exact(3)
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
        let mut triangle_nodes = Vec::new();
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

pub trait PickGeometrySource {
    fn primitive(&self, key: &PrimitiveKey) -> Result<Arc<PickPrimitive>, PickError>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct PickHit {
    pub draw: DrawIdentity,
    pub entity: ProjectedEntityId,
    pub primitive: PrimitiveKey,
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
    #[error("pick result budget exceeded")]
    Budget,
}

#[derive(Default)]
pub struct PickService {
    cache: BTreeMap<PrimitiveKey, Arc<PickPrimitive>>,
    scene_index: Option<ScenePickIndex>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ScenePickKey {
    draw: DrawIdentity,
    geometry: PrimitiveKey,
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
    topology: Vec<(DrawIdentity, PrimitiveKey)>,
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
    pub fn clear(&mut self) {
        self.cache.clear();
        self.scene_index = None;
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
        let near = add(near, request.camera.origin);
        let far = add(far, request.camera.origin);
        let direction = normalize(sub(far, near))?;
        Ok(PickRay {
            origin: near,
            direction,
        })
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
        self.ensure_scene_index(projection, source)?;
        let mut hits = Vec::new();
        let mut candidates = Vec::new();
        if let Some(index) = &self.scene_index {
            if !index.nodes.is_empty() {
                collect_bvh_candidates(0, index, ray, &mut candidates);
            }
        }
        for entry_index in candidates {
            let index = self.scene_index.as_ref().expect("scene index exists");
            let entry = &index.entries[entry_index];
            let draw = &projection.draws[entry.draw_index];
            let primitive = &entry.primitive;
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
                if request.backface == PickBackfaceMode::CullBackFaces && !front {
                    continue;
                }
                let local_position = add3(add3(scale3(a, 1. - u - v), scale3(b, u)), scale3(c, v));
                let world_position = draw.world.transform_point(local_position);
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
        hits.sort_by(|a, b| {
            a.distance
                .total_cmp(&b.distance)
                .then_with(|| a.draw.cmp(&b.draw))
                .then_with(|| a.triangle_index.cmp(&b.triangle_index))
        });
        hits.truncate(request.max_hits);
        Ok(PickResult { hits })
    }

    fn ensure_scene_index<S: PickGeometrySource>(
        &mut self,
        projection: &SceneProjection,
        source: &S,
    ) -> Result<(), PickError> {
        let signature: Vec<_> = projection
            .draws
            .iter()
            .map(|draw| ScenePickKey {
                draw: draw.id.clone(),
                geometry: draw.geometry.clone(),
                world: draw.world.columns().map(|column| column.map(f64::to_bits)),
            })
            .collect();
        let topology: Vec<_> = projection
            .draws
            .iter()
            .map(|draw| (draw.id.clone(), draw.geometry.clone()))
            .collect();
        if self
            .scene_index
            .as_ref()
            .is_some_and(|index| index.signature == signature)
        {
            return Ok(());
        }
        if let Some(index) = &mut self.scene_index {
            if index.topology == topology {
                for entry in &mut index.entries {
                    let draw = &projection.draws[entry.draw_index];
                    entry.bounds = world_bounds(draw.world, entry.primitive.bounds)
                        .ok_or(PickError::InvalidGeometry)?;
                }
                if !index.nodes.is_empty() {
                    refit_bvh(0, index);
                }
                index.signature = signature;
                return Ok(());
            }
        }
        let mut entries = Vec::with_capacity(projection.draws.len());
        for (draw_index, draw) in projection.draws.iter().enumerate() {
            let primitive = if let Some(primitive) = self.cache.get(&draw.geometry) {
                Arc::clone(primitive)
            } else {
                let primitive = source.primitive(&draw.geometry)?;
                self.cache
                    .insert(draw.geometry.clone(), Arc::clone(&primitive));
                primitive
            };
            let bounds =
                world_bounds(draw.world, primitive.bounds).ok_or(PickError::InvalidGeometry)?;
            entries.push(ScenePickEntry {
                draw_index,
                bounds,
                primitive,
            });
        }
        let mut order: Vec<_> = (0..entries.len()).collect();
        let mut nodes = Vec::new();
        if !order.is_empty() {
            let order_len = order.len();
            build_bvh(&entries, &mut order, &mut nodes, 0, order_len);
        }
        self.scene_index = Some(ScenePickIndex {
            signature,
            topology,
            entries,
            order,
            nodes,
        });
        Ok(())
    }
}

fn ray_triangle(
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
    let scale = length(edge1).max(length(edge2)).max(1.);
    let epsilon = 1e-12 * scale;
    if !determinant.is_finite() || determinant.abs() <= epsilon {
        return None;
    }
    let inverse = 1. / determinant;
    let q = sub(origin, a);
    let u = dot(q, p) * inverse;
    if u < -epsilon || u > 1. + epsilon {
        return None;
    }
    let r = cross(q, edge1);
    let v = dot(direction, r) * inverse;
    if v < -epsilon || u + v > 1. + epsilon {
        return None;
    }
    let t = dot(edge2, r) * inverse;
    (t >= -epsilon && t.is_finite()).then_some((t.max(0.), u, v, determinant > 0.))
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

fn aabb_hit(bounds: [[f64; 3]; 2], ray: PickRay) -> bool {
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
        order[start..end].sort_by(|left, right| {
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
        order[start..end].sort_by(|left, right| {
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
            for index in 0..8 {
                a[row][index] -= factor * a[column][index];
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
fn normalize(a: [f64; 3]) -> Result<[f64; 3], PickError> {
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
        projection::{PrimitiveKey, ProjectedComponentId, ResourceVersion, StaticDraw},
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn local(value: &str) -> LocalId {
        LocalId::new(value).unwrap()
    }

    struct Source {
        key: PrimitiveKey,
        primitive: Arc<PickPrimitive>,
    }
    impl PickGeometrySource for Source {
        fn primitive(&self, key: &PrimitiveKey) -> Result<Arc<PickPrimitive>, PickError> {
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
        let key = PrimitiveKey {
            model: ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            },
            primitive: local("tri"),
        };
        let source = Source {
            key: key.clone(),
            primitive,
        };
        let draw = StaticDraw {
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
        let key = PrimitiveKey {
            model: ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            },
            primitive: local("tri"),
        };
        let source = Source {
            key: key.clone(),
            primitive,
        };
        let first = StaticDraw {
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
        let key = PrimitiveKey {
            model: ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            },
            primitive: local("tri"),
        };
        let source = Source {
            key: key.clone(),
            primitive,
        };
        let draws = (0..16)
            .map(|index| StaticDraw {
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
}
