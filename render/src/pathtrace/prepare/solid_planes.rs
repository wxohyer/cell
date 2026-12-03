//! Prepared-only local plane identities for active Solid geometry.
//!
//! A candidate joins a representative plane only when its unnormalized f64
//! cross product is parallel (all three cross components compare exactly zero)
//! and all three candidate vertices give exactly zero plane dot products. This
//! uses no epsilon, but finite f64 equality is not an exact geometric predicate
//! certificate. Plane IDs are mesh-local; consumers must also match the same
//! prepared instance/owner. IDs 1..=16384 are exact normal f32 integers, avoiding
//! a subnormal bitcast payload. Author data and source triangle ordinals remain
//! unchanged. positions[0].w carries the plane ID; positions[1].w,
//! positions[2].w and normals[1].w carry neighbor triangle index+1 opposite
//! vertices 0,1,2, respectively. These global indices are also exact f32 integers.
use super::{Bounds, GpuTriangle, MAX_INSTANCES, TraceResult, TraceScene};

const MAX_FACES: usize = 16_384;
const MAX_MESHES: usize = 16_384;
const MAX_WORK: usize = 256_000_000;
const MAX_SCRATCH_BYTES: usize = 64 * 1024 * 1024;
const MAX_EXACT_TRIANGLES: usize = (1 << 24) - 1;

#[derive(Clone, Copy)]
struct Plane {
    point: [f64; 3],
    normal: [f64; 3],
}
#[derive(Clone, Copy)]
struct PendingTag {
    triangle: usize,
    id: u32,
    adjacent: [u32; 3],
    previous: [u32; 4],
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Edge {
    vertices: [[u32; 3]; 2],
    face: usize,
    opposite: usize,
}

struct Work<'a, F: Fn() -> TraceResult<()>> {
    count: usize,
    cancelled: &'a F,
}
impl<'a, F: Fn() -> TraceResult<()>> Work<'a, F> {
    fn step(&mut self) -> TraceResult<()> {
        self.count = self
            .count
            .checked_add(1)
            .ok_or("solid plane work overflow")?;
        if self.count > MAX_WORK {
            return Err("solid plane work budget exceeded".into());
        }
        if self.count % 256 == 1 {
            (self.cancelled)()?;
        }
        Ok(())
    }
}

/// Called only on the canonical prepare's private packed output. Both ABIs later
/// borrow these exact tagged triangles. Opaque-only inputs perform no writes.
/// Cancellation/budget failure rolls back any tag writes made during publication.
pub(super) fn tag_solid_coplanar_planes(
    scene: &TraceScene<impl Sized>,
    mesh_ranges: &[(u32, usize, usize, Bounds)],
    triangles: &mut [GpuTriangle],
    cancelled: &impl Fn() -> TraceResult<()>,
) -> TraceResult<()> {
    cancelled()?;
    let mut work = Work {
        count: 0,
        cancelled,
    };
    let mut active = false;
    for source in &scene.instances {
        work.step()?;
        let material = scene
            .materials
            .get(source.material)
            .ok_or("solid plane source material missing")?;
        active |= super::super::solid::closed_medium(&material.extensions);
    }
    if !active {
        cancelled()?;
        return Ok(());
    }
    validate_triangle_count(triangles.len())?;
    if scene.meshes.len() > MAX_MESHES
        || scene.instances.len() > MAX_INSTANCES
        || mesh_ranges.len() != scene.meshes.len()
    {
        return Err("solid plane frozen source membership/budget invalid".into());
    }
    let mut visited = vec![false; scene.meshes.len()];
    let mut ranges = Vec::with_capacity(scene.meshes.len());
    let mut total_faces = 0usize;
    let mut largest = 0usize;
    for source in &scene.instances {
        work.step()?;
        let material = &scene.materials[source.material];
        if !super::super::solid::closed_medium(&material.extensions) {
            continue;
        }
        let seen = visited
            .get_mut(source.mesh)
            .ok_or("solid plane source mesh missing")?;
        if *seen {
            continue;
        }
        *seen = true;
        let (_, first, end, _) = mesh_ranges[source.mesh];
        let count = end
            .checked_sub(first)
            .filter(|v| *v > 0 && *v <= MAX_FACES)
            .ok_or("solid plane face budget invalid")?;
        if end > triangles.len() {
            return Err("solid plane packed range invalid".into());
        }
        total_faces = total_faces
            .checked_add(count)
            .ok_or("solid plane total face overflow")?;
        largest = largest.max(count);
        ranges.push((first, end));
    }
    ranges.sort_unstable();
    if ranges.windows(2).any(|ranges| ranges[0].1 > ranges[1].0) {
        return Err("solid plane frozen packed ranges overlap".into());
    }
    admit_scratch(scene.meshes.len(), ranges.capacity(), total_faces, largest)?;
    let mut pending = Vec::with_capacity(total_faces);
    let mut groups = Vec::with_capacity(largest);
    let mut edges = Vec::with_capacity(largest * 3);
    for (first, end) in ranges {
        groups.clear();
        let begin = pending.len();
        for (offset, triangle) in triangles[first..end].iter().enumerate() {
            work.step()?;
            let points = triangle
                .positions
                .map(|p| [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]);
            if points.iter().flatten().any(|v| !v.is_finite()) {
                return Err("solid plane packed positions nonfinite".into());
            }
            let normal = cross(sub(points[1], points[0]), sub(points[2], points[0]));
            if normal.iter().all(|v| *v == 0.) {
                return Err("solid plane degenerate triangle".into());
            }
            let mut selected = None;
            for (index, plane) in groups.iter().enumerate() {
                work.step()?;
                if matches_plane(plane, normal, &points) {
                    selected = Some(index + 1);
                    break;
                }
            }
            let id = match selected {
                Some(id) => id,
                None => {
                    groups.push(Plane {
                        point: points[0],
                        normal,
                    });
                    groups.len()
                }
            };
            // Count is bounded by MAX_FACES, so the normal f32 integer tag is exact.
            pending.push(PendingTag {
                triangle: first + offset,
                id: id as u32,
                adjacent: [0; 3],
                previous: slots(triangle),
            });
        }
        derive_adjacency(
            &triangles[first..end],
            first,
            &mut pending[begin..],
            &mut edges,
            &mut work,
        )?;
    }
    cancelled()?;
    publish_tags(triangles, &pending, &mut work)
}

fn validate_triangle_count(count: usize) -> TraceResult<()> {
    if count > MAX_EXACT_TRIANGLES {
        return Err("solid adjacency requires total packed triangles <= 2^24-1 for exact normal f32 indices".into());
    }
    Ok(())
}

fn derive_adjacency<F: Fn() -> TraceResult<()>>(
    triangles: &[GpuTriangle],
    first: usize,
    tags: &mut [PendingTag],
    edges: &mut Vec<Edge>,
    work: &mut Work<'_, F>,
) -> TraceResult<()> {
    edges.clear();
    for (face, triangle) in triangles.iter().enumerate() {
        work.step()?;
        // Exact local xyz weld, with signed zero canonicalized. No tolerance or
        // second source identity is introduced by these temporary edge keys.
        let keys = triangle
            .positions
            .map(|p| [0, 1, 2].map(|i| if p[i] == 0. { 0 } else { p[i].to_bits() }));
        for (opposite, [a, b]) in [[1, 2], [2, 0], [0, 1]].into_iter().enumerate() {
            if keys[a] == keys[b] {
                return Err("solid adjacency has a degenerate edge".into());
            }
            edges.push(Edge {
                vertices: [keys[a].min(keys[b]), keys[a].max(keys[b])],
                face,
                opposite,
            });
        }
    }
    edges.sort_unstable();
    let mut cursor = 0;
    while cursor < edges.len() {
        work.step()?;
        let a = edges[cursor];
        let b = *edges
            .get(cursor + 1)
            .ok_or("solid adjacency requires two faces per edge")?;
        if a.vertices != b.vertices
            || a.face == b.face
            || edges
                .get(cursor + 2)
                .is_some_and(|edge| edge.vertices == a.vertices)
        {
            return Err(
                "solid adjacency requires exactly two distinct faces per welded edge".into(),
            );
        }
        tags[a.face].adjacent[a.opposite] = (first + b.face + 1) as u32;
        tags[b.face].adjacent[b.opposite] = (first + a.face + 1) as u32;
        cursor += 2;
    }
    Ok(())
}

fn admit_scratch(
    meshes: usize,
    range_capacity: usize,
    faces: usize,
    planes: usize,
) -> TraceResult<()> {
    let bytes = meshes
        .checked_mul(std::mem::size_of::<bool>())
        .and_then(|v| {
            range_capacity
                .checked_mul(std::mem::size_of::<(usize, usize)>())
                .and_then(|n| v.checked_add(n))
        })
        .and_then(|v| {
            planes
                .checked_mul(3)
                .and_then(|n| n.checked_mul(std::mem::size_of::<Edge>()))
                .and_then(|n| v.checked_add(n))
        })
        .and_then(|v| {
            faces
                .checked_mul(std::mem::size_of::<PendingTag>())
                .and_then(|n| v.checked_add(n))
        })
        .and_then(|v| {
            planes
                .checked_mul(std::mem::size_of::<Plane>())
                .and_then(|n| v.checked_add(n))
        })
        .ok_or("solid plane scratch byte overflow")?;
    if bytes > MAX_SCRATCH_BYTES {
        return Err("solid plane scratch exceeds 64 MiB".into());
    }
    Ok(())
}
fn publish_tags<F: Fn() -> TraceResult<()>>(
    triangles: &mut [GpuTriangle],
    tags: &[PendingTag],
    work: &mut Work<'_, F>,
) -> TraceResult<()> {
    for (written, tag) in tags.iter().enumerate() {
        if let Err(error) = work.step() {
            for old in &tags[..written] {
                restore_slots(&mut triangles[old.triangle], old.previous);
            }
            return Err(error);
        }
        triangles[tag.triangle].positions[0][3] = tag.id as f32;
        triangles[tag.triangle].positions[1][3] = tag.adjacent[0] as f32;
        triangles[tag.triangle].positions[2][3] = tag.adjacent[1] as f32;
        triangles[tag.triangle].normals[1][3] = tag.adjacent[2] as f32;
    }
    // The final callback is also guarded by restoration, so cancellation never
    // returns private output carrying a partially or completely new tag set.
    if let Err(error) = (work.cancelled)() {
        for old in tags {
            restore_slots(&mut triangles[old.triangle], old.previous);
        }
        return Err(error);
    }
    Ok(())
}
fn slots(triangle: &GpuTriangle) -> [u32; 4] {
    [
        triangle.positions[0][3].to_bits(),
        triangle.positions[1][3].to_bits(),
        triangle.positions[2][3].to_bits(),
        triangle.normals[1][3].to_bits(),
    ]
}
fn restore_slots(triangle: &mut GpuTriangle, previous: [u32; 4]) {
    triangle.positions[0][3] = f32::from_bits(previous[0]);
    triangle.positions[1][3] = f32::from_bits(previous[1]);
    triangle.positions[2][3] = f32::from_bits(previous[2]);
    triangle.normals[1][3] = f32::from_bits(previous[3]);
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| a[i] - b[i])
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn matches_plane(plane: &Plane, normal: [f64; 3], points: &[[f64; 3]; 3]) -> bool {
    cross(normal, plane.normal).iter().all(|v| *v == 0.)
        && points
            .iter()
            .all(|point| dot(plane.normal, sub(*point, plane.point)) == 0.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pathtrace::input::{IDENTITY, TraceInstance, TraceMaterial, TraceMesh};
    use bytemuck::Zeroable;
    use cell_3d::asset::{DecodedPrimitive, PbrTransmission, PbrTransmissionProfile};
    fn triangle(points: [[f32; 3]; 3], ordinal: u32) -> GpuTriangle {
        let mut triangle = GpuTriangle::zeroed();
        triangle.positions = points.map(|p| [p[0], p[1], p[2], 0.]);
        triangle.normals[0][3] = ordinal as f32;
        triangle.colors = [[1.; 4]; 3];
        triangle
    }
    fn scene(active: bool) -> TraceScene {
        let mut material = TraceMaterial::default();
        material.extensions.transmission = PbrTransmission {
            profile: PbrTransmissionProfile::Solid,
            factor: if active { 1. } else { 0. },
        };
        TraceScene {
            meshes: vec![TraceMesh {
                name: "packed plane probe".into(),
                geometry: DecodedPrimitive {
                    positions: vec![],
                    normals: None,
                    tangents: None,
                    texcoords: vec![],
                    colors: None,
                    joints: None,
                    weights: None,
                    indices: vec![],
                },
            }],
            materials: vec![material],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            ..Default::default()
        }
    }
    fn range(count: usize) -> Vec<(u32, usize, usize, Bounds)> {
        vec![(
            0,
            0,
            count,
            Bounds {
                min: [0.; 3],
                max: [1.; 3],
            },
        )]
    }
    fn cube() -> Vec<GpuTriangle> {
        let p = [
            [-1., -1., -1.],
            [1., -1., -1.],
            [1., 1., -1.],
            [-1., 1., -1.],
            [-1., -1., 1.],
            [1., -1., 1.],
            [1., 1., 1.],
            [-1., 1., 1.],
        ];
        let indices = [
            [0, 3, 2],
            [0, 2, 1],
            [4, 5, 6],
            [4, 6, 7],
            [0, 4, 7],
            [0, 7, 3],
            [1, 2, 6],
            [1, 6, 5],
            [0, 1, 5],
            [0, 5, 4],
            [3, 7, 6],
            [3, 6, 2],
        ];
        indices
            .into_iter()
            .enumerate()
            .map(|(i, ids)| triangle(ids.map(|id| p[id]), i as u32))
            .collect()
    }
    #[test]
    fn coplanar_split_and_reverse_winding_share_normal_integer_tag_only() {
        let mut triangles = cube();
        triangles[1].positions.swap(1, 2);
        let before = triangles.clone();
        let mut source = scene(true);
        source.instances.push(source.instances[0].clone());
        let original = source.meshes[0].geometry.clone();
        tag_solid_coplanar_planes(&source, &range(12), &mut triangles, &|| Ok(())).unwrap();
        assert_eq!(triangles[0].positions[0][3], triangles[1].positions[0][3]);
        assert!(triangles.iter().all(|t| t.positions[0][3].is_normal()));
        let mut masked = triangles.clone();
        for (t, old) in masked.iter_mut().zip(&before) {
            restore_slots(t, slots(old));
        }
        assert_eq!(
            bytemuck::cast_slice::<GpuTriangle, u8>(&masked),
            bytemuck::cast_slice::<GpuTriangle, u8>(&before)
        );
        assert_eq!(source.meshes[0].geometry, original);
    }
    #[test]
    fn near_parallel_and_translated_planes_remain_distinct_without_epsilon() {
        let plane = Plane {
            point: [0.; 3],
            normal: [0., 0., 1.],
        };
        let near = [[0., 0., 0.], [1., 0., 0.], [0., 1., f64::from(1e-8f32)]];
        assert!(!matches_plane(
            &plane,
            cross(sub(near[1], near[0]), sub(near[2], near[0])),
            &near
        ));
        let z = f64::from(1e-8f32);
        let translated = [[0., 0., z], [1., 0., z], [0., 1., z]];
        assert!(!matches_plane(
            &plane,
            cross(
                sub(translated[1], translated[0]),
                sub(translated[2], translated[0])
            ),
            &translated
        ));
        assert!(matches_plane(
            &plane,
            [0., 0., -1.],
            &[[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
        ));
    }
    #[test]
    fn opaque_or_dormant_solid_keeps_full_packed_bytes_untouched() {
        let mut triangles = vec![triangle([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]], 3)];
        triangles[0].positions[0][3] = 17.;
        let before = bytemuck::cast_slice::<GpuTriangle, u8>(&triangles).to_vec();
        for source in [scene(false), TraceScene::default()] {
            tag_solid_coplanar_planes(&source, &range(1), &mut triangles, &|| Ok(())).unwrap();
            assert_eq!(bytemuck::cast_slice::<GpuTriangle, u8>(&triangles), before);
        }
    }
    #[test]
    fn adjacency_is_global_reciprocal_and_uses_opposite_vertex_slot_order() {
        let mut triangles = vec![triangle([[0., 0., 2.], [1., 0., 2.], [0., 1., 2.]], 73)];
        triangles.extend(cube());
        let untouched = triangles[0];
        let ranges = vec![(
            0,
            1,
            13,
            Bounds {
                min: [-1.; 3],
                max: [1.; 3],
            },
        )];
        tag_solid_coplanar_planes(&scene(true), &ranges, &mut triangles, &|| Ok(())).unwrap();
        assert_eq!(
            bytemuck::bytes_of(&triangles[0]),
            bytemuck::bytes_of(&untouched)
        );
        for index in 1..13 {
            let t = &triangles[index];
            let neighbors = [t.positions[1][3], t.positions[2][3], t.normals[1][3]];
            for (opposite, [a, b]) in [[1, 2], [2, 0], [0, 1]].into_iter().enumerate() {
                let neighbor = neighbors[opposite] as usize - 1;
                assert!(neighbor >= 1 && neighbor < 13 && neighbor != index);
                let n = &triangles[neighbor];
                let pair = [t.positions[a][..3].to_vec(), t.positions[b][..3].to_vec()];
                let slot = [[1, 2], [2, 0], [0, 1]]
                    .into_iter()
                    .position(|[na, nb]| {
                        let p = [n.positions[na][..3].to_vec(), n.positions[nb][..3].to_vec()];
                        p == pair || [p[1].clone(), p[0].clone()] == pair
                    })
                    .unwrap();
                let reverse = [n.positions[1][3], n.positions[2][3], n.normals[1][3]][slot];
                assert_eq!(reverse, (index + 1) as f32);
                assert_eq!(t.normals[0][3], (index - 1) as f32);
            }
        }
    }
    #[test]
    fn publication_cancellation_restores_every_existing_tag_bit() {
        let triangle = triangle([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]], 0);
        let mut triangles = vec![triangle; 513];
        for (i, t) in triangles.iter_mut().enumerate() {
            restore_slots(
                t,
                [
                    0x3f800000 + i as u32,
                    0x80000000,
                    0x7fc00001 + i as u32,
                    0x3f000000 + i as u32,
                ],
            );
        }
        let before = bytemuck::cast_slice::<GpuTriangle, u8>(&triangles).to_vec();
        let tags = triangles
            .iter()
            .enumerate()
            .map(|(i, t)| PendingTag {
                triangle: i,
                id: 1,
                adjacent: [2, 3, 4],
                previous: slots(t),
            })
            .collect::<Vec<_>>();
        let calls = std::cell::Cell::new(0usize);
        let cancelled = || {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                Err("cancelled plane publication".into())
            } else {
                Ok(())
            }
        };
        let mut work = Work {
            count: 0,
            cancelled: &cancelled,
        };
        assert!(publish_tags(&mut triangles, &tags, &mut work).is_err());
        assert_eq!(bytemuck::cast_slice::<GpuTriangle, u8>(&triangles), before);
    }
    #[test]
    fn face_work_and_scratch_budgets_reject_without_writes() {
        let t = triangle([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]], 0);
        let mut triangles = vec![t; MAX_FACES + 1];
        assert!(
            tag_solid_coplanar_planes(
                &scene(true),
                &range(triangles.len()),
                &mut triangles,
                &|| Ok(())
            )
            .is_err()
        );
        assert!(triangles.iter().all(|t| t.positions[0][3] == 0.));
        let no_cancel = || Ok(());
        let mut work = Work {
            count: MAX_WORK,
            cancelled: &no_cancel,
        };
        assert!(work.step().unwrap_err().contains("work budget"));
        assert!(admit_scratch(1, 1, MAX_SCRATCH_BYTES, MAX_FACES).is_err());
        assert!(validate_triangle_count(MAX_EXACT_TRIANGLES).is_ok());
        assert!(validate_triangle_count(MAX_EXACT_TRIANGLES + 1).is_err());
        assert!(admit_scratch(MAX_MESHES, MAX_MESHES, MAX_FACES * 8, MAX_FACES).is_ok());
    }
}
