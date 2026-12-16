//! Reference models are standalone projections with no synthetic Scene entities.
use super::EffectPreview;
use cell_3d::{
    asset::DecodedPrimitive,
    picking::{
        PickBackfaceMode, PickCamera, PickLimits, PickRay, PickRequest, PickService, aabb_hit,
        ray_triangle,
    },
    skinning::{JointPaletteMatrix, skin_positions},
};
use math::{Vec2, core::Affine3d};
use std::collections::BTreeMap;

impl EffectPreview {
    pub(crate) fn pick_reference(&self, position: Vec2, size: Vec2) -> Option<usize> {
        let viewport = [size.x, size.y];
        let camera = match self.drawn_camera {
            Some((camera, drawn)) if drawn == viewport => camera,
            _ => {
                let camera = self.orbit.camera(size).ok()?;
                PickCamera {
                    view_projection: camera.view_projection,
                    origin: camera.origin,
                }
            }
        };
        let mut query = Query::new(camera, viewport, position)?;
        let source = self.source.as_deref()?;
        let mut meshes = BTreeMap::new();
        // Charge repeated instances too. Shared geometry can otherwise multiply
        // the amount of skinned vertex and triangle work without bound.
        let mut remaining = PickLimits::default().max_geometry_bytes;
        for (projection, pose) in self.references.iter().zip(&self.reference_poses) {
            if !pose.visible {
                continue;
            }
            if projection
                .bounds
                .is_some_and(|b| !aabb_hit([b.min, b.max], query.ray))
                && projection.draws.iter().all(|d| d.skin_palette.is_none())
            {
                continue;
            }
            let model = source.models.get(&projection.model)?;
            let bounds: BTreeMap<_, _> = model
                .meshes
                .iter()
                .flat_map(|m| &m.primitives)
                .map(|p| (&p.id, &p.bounds))
                .collect();
            for draw in &projection.draws {
                let key = &draw.geometry;
                let Some(local) = query.local_ray(draw.world) else {
                    continue;
                };
                if draw.skin_palette.is_none() {
                    let b = bounds.get(&key.primitive)?;
                    if !aabb_hit([b.min, b.max], local) {
                        continue;
                    }
                }
                if !meshes.contains_key(key) {
                    let decoded = if let Some(mesh) = source.prepared.primitive(key, model) {
                        mesh.decoded_arc()
                    } else {
                        model
                            .decode_primitive(&key.primitive, remaining, |block| {
                                source.blocks.get(&block.blob).map(AsRef::as_ref)
                            })
                            .ok()?
                            .into()
                    };
                    let bytes = model.primitive_output_bytes(&key.primitive).ok()?;
                    meshes.insert(key, (decoded, bytes));
                }
                let (mesh, bytes) = meshes.get(key)?;
                remaining = remaining.checked_sub(*bytes)?;
                query.visit(
                    pose.slot,
                    local,
                    mesh.as_ref(),
                    draw.skin_palette.as_deref(),
                )?;
            }
        }
        query.nearest.map(|(_, slot)| slot)
    }
}

struct Query {
    ray: PickRay,
    camera: PickCamera,
    viewport: [f32; 2],
    nearest: Option<(f64, usize)>,
}
impl Query {
    fn new(camera: PickCamera, viewport: [f32; 2], point: Vec2) -> Option<Self> {
        let ray = PickService::ray_for_screen(&PickRequest {
            camera,
            viewport,
            screen_point: [point.x, point.y],
            backface: PickBackfaceMode::IncludeBackFaces,
            max_hits: 1,
        })
        .ok()?;
        Some(Self {
            ray,
            camera,
            viewport,
            nearest: None,
        })
    }
    fn local_ray(&self, world: Affine3d) -> Option<PickRay> {
        let inverse = world.try_inverse()?;
        // Preserve the world ray parameter under nonuniform scale.
        Some(PickRay {
            origin: inverse.transform_point(self.ray.origin),
            direction: inverse.transform_vector(self.ray.direction),
        })
    }
    fn visit(
        &mut self,
        slot: usize,
        ray: PickRay,
        mesh: &DecodedPrimitive,
        palette: Option<&[[[f32; 4]; 4]]>,
    ) -> Option<()> {
        let skinned = if let (Some(palette), Some(joints), Some(weights)) =
            (palette, mesh.joints.as_ref(), mesh.weights.as_ref())
        {
            let palette = palette
                .iter()
                .map(|m| JointPaletteMatrix(m.map(|col| col.map(f64::from))))
                .collect::<Vec<_>>();
            let points = mesh
                .positions
                .iter()
                .map(|p| p.map(f64::from))
                .collect::<Vec<_>>();
            let weights = weights.iter().map(|w| w.map(f64::from)).collect::<Vec<_>>();
            Some(skin_positions(&points, joints, &weights, &palette).ok()?)
        } else {
            None
        };
        let vertex = |index: u32| match &skinned {
            Some(points) => points[index as usize],
            None => mesh.positions[index as usize].map(f64::from),
        };
        for tri in mesh.indices.chunks_exact(3) {
            let Some((distance, ..)) = ray_triangle(
                ray.origin,
                ray.direction,
                vertex(tri[0]),
                vertex(tri[1]),
                vertex(tri[2]),
            ) else {
                continue;
            };
            if self.nearest.is_some_and(|(best, _)| distance >= best) {
                continue;
            }
            let point =
                std::array::from_fn(|i| self.ray.origin[i] + distance * self.ray.direction[i]);
            if self.camera.project_point(point, self.viewport).is_some() {
                self.nearest = Some((distance, slot));
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const IDENTITY: [[f32; 4]; 4] = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    fn query(x: f32, y: f32) -> Option<Query> {
        Query::new(
            PickCamera {
                view_projection: IDENTITY,
                origin: [12., 0., 0.],
            },
            [200., 100.],
            Vec2::new(x, y),
        )
    }
    fn triangle() -> DecodedPrimitive {
        DecodedPrimitive {
            positions: vec![[-0.8, -0.8, 0.], [0.8, -0.8, 0.], [0., 0.8, 0.]],
            indices: vec![0, 1, 2],
            normals: None,
            tangents: None,
            texcoords: vec![],
            colors: None,
            joints: None,
            weights: None,
        }
    }
    fn pose(z: f64, scale: f64) -> Affine3d {
        Affine3d::from_scale_rotation_translation([1., 1., scale], [0., 0., 0., 1.], [12., 0., z])
    }

    #[test]
    fn reference_pick_uses_nearest_world_hit_across_scaled_instances() {
        for slots in [
            [(7, 0.7, 10.), (3, 0.2, 0.1)],
            [(3, 0.2, 0.1), (7, 0.7, 10.)],
        ] {
            let mut q = query(100., 50.).unwrap();
            for (slot, z, scale) in slots {
                let local = q.local_ray(pose(z, scale)).unwrap();
                q.visit(slot, local, &triangle(), None).unwrap();
            }
            assert_eq!(q.nearest.unwrap().1, 3);
        }
    }
    #[test]
    fn reference_pick_rejects_outside_viewport_far_plane_and_triangle_gaps() {
        assert!(query(201., 50.).is_none());
        let mut gap = query(170., 20.).unwrap();
        let ray = gap.local_ray(pose(0.5, 1.)).unwrap();
        assert!(aabb_hit([[-0.8, -0.8, 0.], [0.8, 0.8, 0.]], ray));
        gap.visit(1, ray, &triangle(), None).unwrap();
        assert!(gap.nearest.is_none());
        let mut center = query(100., 50.).unwrap();
        let ray = center.local_ray(pose(2., 1.)).unwrap();
        center.visit(2, ray, &triangle(), None).unwrap();
        assert!(center.nearest.is_none());
    }
    #[test]
    fn reference_pick_applies_mesh_local_skin_palette() {
        let mut q = query(100., 50.).unwrap();
        let ray = q.local_ray(pose(0.5, 1.)).unwrap();
        let mut mesh = triangle();
        mesh.joints = Some(vec![[0; 4]; 3]);
        mesh.weights = Some(vec![[1., 0., 0., 0.]; 3]);
        let mut moved = IDENTITY;
        moved[3][0] = 1.;
        q.visit(1, ray, &mesh, Some(&[moved])).unwrap();
        assert!(q.nearest.is_none());
        q.visit(2, ray, &mesh, Some(&[IDENTITY])).unwrap();
        assert_eq!(q.nearest.unwrap().1, 2);
    }
}
