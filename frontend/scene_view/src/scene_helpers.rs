//! Disposable projected light/camera/audio helpers. Their identity always resolves to an author entity.
use cell_3d::{
    audio::AudioSpatialMode,
    document::{SceneComponentKind, SceneDocument, SceneEntityId},
    light::PunctualLight,
    projection::{ProjectedComponentId, ProjectedEntityId, ProjectedLightId, SceneProjection},
};
use math::{Vec2, core::Affine3d};
use render::three_d::{GizmoMesh, GizmoVertex, StaticCamera};

const MAX_HELPERS: usize = 128;
const COLOR_LIGHT: [f32; 4] = [0.864, 0.639, 0.216, 0.9];
const COLOR_CAMERA: [f32; 4] = [0.342, 0.702, 0.873, 0.9];
const COLOR_AUDIO: [f32; 4] = [0.40, 0.77, 0.56, 0.9];
const COLOR_AUDIO_INNER: [f32; 4] = [0.21, 0.44, 0.30, 0.65];
const COLOR_AUDIO_OUTER: [f32; 4] = [0.15, 0.31, 0.22, 0.45];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Point,
    Sun,
    Spot,
    Area,
    Camera,
    Audio,
}
#[derive(Clone, Copy)]
struct Helper {
    entity: SceneEntityId,
    center: Vec2,
    depth: f64,
}

pub struct ProjectedHelpers {
    pub mesh: GizmoMesh,
    entries: Vec<Helper>,
}

impl ProjectedHelpers {
    pub fn new(
        document: &SceneDocument,
        projection: &SceneProjection,
        camera: StaticCamera,
        size: Vec2,
    ) -> Self {
        let mut result = Self {
            mesh: GizmoMesh::default(),
            entries: Vec::new(),
        };
        if size.x <= 0. || size.y <= 0. {
            return result;
        }
        for light in &projection.lights {
            let ProjectedLightId::Author(ProjectedComponentId::Author(component)) = &light.id
            else {
                continue;
            };
            let Some(owner) = document.components.get(component) else {
                continue;
            };
            let kind = match &light.light {
                PunctualLight::Point { .. } => Kind::Point,
                PunctualLight::Directional { .. } => Kind::Sun,
                PunctualLight::Spot { .. } => Kind::Spot,
            };
            result.push(
                owner.entity,
                kind,
                light.world,
                camera,
                size,
                match &light.light {
                    PunctualLight::Spot {
                        outer_cone_angle_rad,
                        ..
                    } => Some(*outer_cone_angle_rad),
                    _ => None,
                },
                None,
            );
            if let PunctualLight::Point {
                range_meters: Some(range),
                ..
            } = &light.light
            {
                if result
                    .entries
                    .last()
                    .is_some_and(|entry| entry.entity == owner.entity)
                {
                    point_range(
                        &mut result.mesh,
                        camera,
                        size,
                        light.world.columns()[3],
                        *range,
                    );
                }
            }
        }
        for area in &projection.area_lights {
            let ProjectedEntityId::Author(entity) = area.entity else {
                continue;
            };
            result.push(
                entity,
                Kind::Area,
                area.world,
                camera,
                size,
                None,
                Some([area.light.width_meters, area.light.height_meters]),
            );
        }
        for authored in &projection.cameras {
            let ProjectedEntityId::Author(entity) = authored.entity else {
                continue;
            };
            result.push(
                entity,
                Kind::Camera,
                authored.world,
                camera,
                size,
                None,
                None,
            );
            if result
                .entries
                .last()
                .is_some_and(|entry| entry.entity == entity)
            {
                camera_frustum(&mut result.mesh, camera, size, authored);
            }
        }
        // Audio has no render primitive. Reuse the projection's full world pose and activity,
        // but expose only real author entity identities, never expanded Prefab-local targets.
        for projected in &projection.entities {
            if result.entries.len() >= MAX_HELPERS {
                break;
            }
            let ProjectedEntityId::Author(entity) = projected.id else {
                continue;
            };
            if !projected.active {
                continue;
            }
            let has_source = document.entities.get(&entity).is_some_and(|owner| {
                owner.components.iter().any(|id| {
                    document.components.get(id).is_some_and(|component| {
                        matches!(component.kind, SceneComponentKind::AudioSource(_))
                    })
                })
            });
            if has_source {
                result.push(
                    entity,
                    Kind::Audio,
                    projected.world,
                    camera,
                    size,
                    None,
                    None,
                );
            }
        }
        result
    }

    /// Selected-source world distance guides. These are read-only overlay geometry,
    /// independent of entity scale and orientation, allocating no author IDs or hit targets.
    pub fn add_selected_audio_ranges(
        &mut self,
        document: &SceneDocument,
        projection: &SceneProjection,
        camera: StaticCamera,
        size: Vec2,
        selected: Option<SceneEntityId>,
    ) {
        if size.x <= 0. || size.y <= 0. {
            return;
        }
        let Some(owner) = selected.and_then(|id| document.entities.get(&id)) else {
            return;
        };
        let Some(projected) = projection
            .entities
            .iter()
            .find(|entity| entity.id == ProjectedEntityId::Author(owner.id) && entity.active)
        else {
            return;
        };
        let sources = owner.components.iter().filter_map(|id| {
            let component = document.components.get(id)?;
            match &component.kind {
                SceneComponentKind::AudioSource(source)
                    if source.enabled && source.spatial_mode == AudioSpatialMode::ThreeD =>
                {
                    Some(source)
                }
                _ => None,
            }
        });
        for source in sources.take(MAX_HELPERS) {
            sphere_range(
                &mut self.mesh,
                camera,
                size,
                projected.world.columns()[3],
                source.inner_radius,
                COLOR_AUDIO_INNER,
            );
            sphere_range(
                &mut self.mesh,
                camera,
                size,
                projected.world.columns()[3],
                source.outer_radius,
                COLOR_AUDIO_OUTER,
            );
        }
    }

    /// View-only Orbit guide for the selected Camera. It adds neither geometry nor hit targets
    /// to the authored scene and shares the same scaled-parent-independent optical pose.
    pub fn add_selected_orbit_pivot(
        &mut self,
        document: &SceneDocument,
        projection: &SceneProjection,
        camera: StaticCamera,
        size: Vec2,
        selected: Option<SceneEntityId>,
    ) {
        let Some(entity) = selected.and_then(|id| document.entities.get(&id)) else {
            return;
        };
        let Some(config) =
            entity
                .components
                .iter()
                .find_map(|id| match &document.components[id].kind {
                    cell_3d::document::SceneComponentKind::OrbitCameraController(v)
                        if v.enabled =>
                    {
                        Some(v)
                    }
                    _ => None,
                })
        else {
            return;
        };
        let Some(projected) = projection
            .cameras
            .iter()
            .find(|c| c.entity == ProjectedEntityId::Author(entity.id))
        else {
            return;
        };
        let Ok(pose) = crate::scene_camera::authored_pose(projected, size) else {
            return;
        };
        let pivot = std::array::from_fn(|axis| {
            pose.eye[axis] + pose.scene.forward[axis] * config.focus_distance
        });
        world_line(&mut self.mesh, camera, size, pose.eye, pivot, COLOR_CAMERA);
        if let Some((p, _)) = project(camera, size, pivot) {
            circle(&mut self.mesh, p, 5., COLOR_CAMERA);
            line(
                &mut self.mesh,
                p - Vec2::new(8., 0.),
                p + Vec2::new(8., 0.),
                COLOR_CAMERA,
            );
            line(
                &mut self.mesh,
                p - Vec2::new(0., 8.),
                p + Vec2::new(0., 8.),
                COLOR_CAMERA,
            );
        }
    }

    pub fn hit(&self, point: Vec2) -> Option<SceneEntityId> {
        self.entries
            .iter()
            .filter(|item| (item.center - point).length_squared() <= 14.0_f32.powi(2))
            .min_by(|a, b| {
                a.depth
                    .total_cmp(&b.depth)
                    .then_with(|| a.entity.cmp(&b.entity))
            })
            .map(|item| item.entity)
    }

    fn push(
        &mut self,
        entity: SceneEntityId,
        kind: Kind,
        world: Affine3d,
        camera: StaticCamera,
        size: Vec2,
        cone: Option<f64>,
        area: Option<[f64; 2]>,
    ) {
        if self.entries.len() >= MAX_HELPERS {
            return;
        }
        let Some((center, depth)) = project(camera, size, world.columns()[3]) else {
            return;
        };
        let color = match kind {
            Kind::Camera => COLOR_CAMERA,
            Kind::Audio => COLOR_AUDIO,
            _ => COLOR_LIGHT,
        };
        match kind {
            Kind::Audio => {
                let corners = [
                    (-10., -4.),
                    (-5., -4.),
                    (2., -9.),
                    (2., 9.),
                    (-5., 4.),
                    (-10., 4.),
                ]
                .map(|(x, y)| center + Vec2::new(x, y));
                for index in 0..corners.len() {
                    line(
                        &mut self.mesh,
                        corners[index],
                        corners[(index + 1) % corners.len()],
                        color,
                    );
                }
                for radius in [6., 10.] {
                    let point = |index: usize| {
                        let angle = -std::f32::consts::FRAC_PI_3
                            + index as f32 * (2. * std::f32::consts::FRAC_PI_3) / 8.;
                        center + Vec2::new(3. + radius * angle.cos(), radius * angle.sin())
                    };
                    for index in 0..8 {
                        line(&mut self.mesh, point(index), point(index + 1), color);
                    }
                }
            }
            Kind::Point => {
                circle(&mut self.mesh, center, 8., color);
                line(
                    &mut self.mesh,
                    center + Vec2::new(-3., 0.),
                    center + Vec2::new(3., 0.),
                    color,
                );
                line(
                    &mut self.mesh,
                    center + Vec2::new(0., -3.),
                    center + Vec2::new(0., 3.),
                    color,
                );
            }
            Kind::Sun => {
                circle(&mut self.mesh, center, 6., color);
                for i in 0..8 {
                    let angle = i as f32 * std::f32::consts::TAU / 8.;
                    let axis = Vec2::new(angle.cos(), angle.sin());
                    line(
                        &mut self.mesh,
                        center + axis * 9.,
                        center + axis * 14.,
                        color,
                    );
                }
            }
            Kind::Spot => {
                circle(&mut self.mesh, center, 5., color);
                let distance = 1.5;
                let radius = cone.unwrap_or(0.4).min(1.2).tan() * distance;
                let Some((right, up, forward)) = light_axes(world) else {
                    return;
                };
                let endpoints =
                    [(radius, 0.), (-radius, 0.), (0., radius), (0., -radius)].map(|(x, y)| {
                        std::array::from_fn(|axis| {
                            world.columns()[3][axis]
                                + right[axis] * x
                                + up[axis] * y
                                + forward[axis] * distance
                        })
                    });
                let points: Vec<_> = endpoints
                    .into_iter()
                    .filter_map(|p| project(camera, size, p).map(|v| v.0))
                    .collect();
                for p in &points {
                    line(&mut self.mesh, center, *p, color);
                }
                if points.len() == 4 {
                    line(&mut self.mesh, points[0], points[2], color);
                    line(&mut self.mesh, points[2], points[1], color);
                    line(&mut self.mesh, points[1], points[3], color);
                    line(&mut self.mesh, points[3], points[0], color);
                }
            }
            Kind::Area => {
                let [w, h] = area.unwrap_or([1., 1.]);
                let corners = [
                    [-w / 2., -h / 2., 0.],
                    [w / 2., -h / 2., 0.],
                    [w / 2., h / 2., 0.],
                    [-w / 2., h / 2., 0.],
                ];
                let points: Vec<_> = corners
                    .into_iter()
                    .filter_map(|p| project(camera, size, world.transform_point(p)).map(|v| v.0))
                    .collect();
                if points.len() == 4 {
                    for i in 0..4 {
                        line(&mut self.mesh, points[i], points[(i + 1) % 4], color);
                    }
                }
                line(&mut self.mesh, center, center + Vec2::new(0., -5.), color);
            }
            Kind::Camera => {
                let a = center + Vec2::new(-8., -6.);
                let b = center + Vec2::new(4., -6.);
                let c = center + Vec2::new(4., 6.);
                let d = center + Vec2::new(-8., 6.);
                line(&mut self.mesh, a, b, color);
                line(&mut self.mesh, b, c, color);
                line(&mut self.mesh, c, d, color);
                line(&mut self.mesh, d, a, color);
                line(&mut self.mesh, b, center + Vec2::new(13., -10.), color);
                line(&mut self.mesh, c, center + Vec2::new(13., 10.), color);
            }
        }
        self.entries.push(Helper {
            entity,
            center,
            depth,
        });
    }
}

fn light_axes(world: Affine3d) -> Option<([f64; 3], [f64; 3], [f64; 3])> {
    let unit = |v: [f64; 3]| {
        let length = v[0].hypot(v[1]).hypot(v[2]);
        (length.is_finite() && length > 1e-12).then(|| v.map(|value| value / length))
    };
    let forward = unit(world.transform_vector([0., 0., -1.]))?;
    let up = unit(world.transform_vector([0., 1., 0.]))?;
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let right = unit(cross(forward, up))?;
    let up = unit(cross(right, forward))?;
    Some((right, up, forward))
}

fn project(camera: StaticCamera, size: Vec2, world: [f64; 3]) -> Option<(Vec2, f64)> {
    let relative = std::array::from_fn::<_, 3, _>(|axis| world[axis] - camera.origin[axis]);
    let clip = std::array::from_fn::<_, 4, _>(|row| {
        camera.view_projection[0][row] as f64 * relative[0]
            + camera.view_projection[1][row] as f64 * relative[1]
            + camera.view_projection[2][row] as f64 * relative[2]
            + camera.view_projection[3][row] as f64
    });
    if !clip.iter().all(|v| v.is_finite()) || clip[3] <= 1e-12 {
        return None;
    }
    let depth = clip[2] / clip[3];
    if !(0. ..=1.).contains(&depth) {
        return None;
    }
    let p = Vec2::new(
        ((clip[0] / clip[3] + 1.) * size.x as f64 * 0.5) as f32,
        ((1. - clip[1] / clip[3]) * size.y as f64 * 0.5) as f32,
    );
    (p.x.is_finite() && p.y.is_finite()).then_some((p, depth))
}
fn point_range(
    mesh: &mut GizmoMesh,
    camera: StaticCamera,
    size: Vec2,
    center: [f64; 3],
    radius: f64,
) {
    sphere_range(mesh, camera, size, center, radius, [0.36, 0.27, 0.10, 0.45]);
}

/// Three world-aligned great circles, each with a fixed 24-segment output budget.
fn sphere_range(
    mesh: &mut GizmoMesh,
    camera: StaticCamera,
    size: Vec2,
    center: [f64; 3],
    radius: f64,
    color: [f32; 4],
) {
    if !radius.is_finite() || radius <= 0. {
        return;
    }
    let axes = [(0, 1), (0, 2), (1, 2)];
    for (a, b) in axes {
        for index in 0..24 {
            let position = |index: usize| {
                let angle = index as f64 * std::f64::consts::TAU / 24.;
                let mut point = center;
                point[a] += angle.cos() * radius;
                point[b] += angle.sin() * radius;
                point
            };
            world_line(
                mesh,
                camera,
                size,
                position(index),
                position(index + 1),
                color,
            );
        }
    }
}

fn camera_frustum(
    mesh: &mut GizmoMesh,
    observer: StaticCamera,
    size: Vec2,
    authored: &cell_3d::projection::ProjectedCamera,
) {
    let Ok(pose) = crate::scene_camera::authored_pose(authored, size) else {
        return;
    };
    let aspect = f64::from(size.x) / f64::from(size.y);
    let depths = [0.25_f64, 1.5_f64];
    let corners = depths.map(|depth| {
        let height = match authored.projection {
            cell_3d::document::CameraProjection::Perspective => {
                (authored.field_of_view.to_radians() * 0.5).tan() * depth
            }
            cell_3d::document::CameraProjection::Orthographic => authored.orthographic_height * 0.5,
        }
        .min(4.);
        let width = (height * aspect).min(8.);
        [
            (-width, -height),
            (width, -height),
            (width, height),
            (-width, height),
        ]
        .map(|(x, y)| {
            std::array::from_fn(|axis| {
                pose.eye[axis]
                    + pose.right[axis] * x
                    + pose.up[axis] * y
                    + pose.scene.forward[axis] * depth
            })
        })
    });
    for ring in &corners {
        for index in 0..4 {
            world_line(
                mesh,
                observer,
                size,
                ring[index],
                ring[(index + 1) % 4],
                COLOR_CAMERA,
            );
        }
    }
    for index in 0..4 {
        world_line(
            mesh,
            observer,
            size,
            pose.eye,
            corners[0][index],
            COLOR_CAMERA,
        );
        world_line(
            mesh,
            observer,
            size,
            corners[0][index],
            corners[1][index],
            COLOR_CAMERA,
        );
    }
}

fn world_line(
    mesh: &mut GizmoMesh,
    camera: StaticCamera,
    size: Vec2,
    a: [f64; 3],
    b: [f64; 3],
    color: [f32; 4],
) {
    if let (Some((a, _)), Some((b, _))) = (project(camera, size, a), project(camera, size, b)) {
        line(mesh, a, b, color);
    }
}

fn circle(mesh: &mut GizmoMesh, center: Vec2, r: f32, color: [f32; 4]) {
    for i in 0..20 {
        let a = i as f32 * std::f32::consts::TAU / 20.;
        let b = (i + 1) as f32 * std::f32::consts::TAU / 20.;
        line(
            mesh,
            center + Vec2::new(a.cos(), a.sin()) * r,
            center + Vec2::new(b.cos(), b.sin()) * r,
            color,
        );
    }
}
fn line(mesh: &mut GizmoMesh, a: Vec2, b: Vec2, color: [f32; 4]) {
    let delta = b - a;
    if !delta.x.is_finite() || !delta.y.is_finite() || delta.length_squared() < 1e-8 {
        return;
    }
    let normal = Vec2::new(-delta.y, delta.x).normalize_or_zero() * 0.75;
    let corners = [a - normal, a + normal, b + normal, b - normal];
    for index in [0, 1, 2, 0, 2, 3] {
        mesh.vertices.push(GizmoVertex {
            position: [corners[index].x, corners[index].y],
            color,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::SequenceIdGenerator;
    #[test]
    fn helper_projection_and_hit_are_bounded() {
        let camera = StaticCamera {
            view_projection: [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.],
            ],
            origin: [0.; 3],
            forward: [0., 0., 1.],
        };
        assert_eq!(
            project(camera, Vec2::new(200., 100.), [0., 0., 0.5])
                .unwrap()
                .0,
            Vec2::new(100., 50.)
        );
        assert!(project(camera, Vec2::new(200., 100.), [0., 0., 2.]).is_none());
    }
    #[test]
    fn light_without_mesh_renders_a_glyph_and_picks_its_author_entity() {
        use cell_3d::{
            document::SceneComponentKind,
            light::PointLight,
            projection::{ProjectedComponentId, ProjectedLight},
        };
        let mut ids = SequenceIdGenerator::new(1);
        let mut document = SceneDocument::new("helpers");
        let entity = document.create_entity(&mut ids, None, "Point").unwrap();
        let component = document
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::PointLight(PointLight {
                    color_linear: [1.; 3],
                    intensity_candela: 100.,
                    range_meters: Some(10.),
                }),
            )
            .unwrap();
        let projection = SceneProjection {
            lights: vec![ProjectedLight {
                id: ProjectedLightId::Author(ProjectedComponentId::Author(component)),
                light: PunctualLight::Point {
                    color_linear: [1.; 3],
                    intensity_candela: 100.,
                    range_meters: Some(10.),
                },
                world: Affine3d::from_scale_rotation_translation(
                    [1.; 3],
                    [0., 0., 0., 1.],
                    [0., 0., 0.5],
                ),
            }],
            ..Default::default()
        };
        let camera = StaticCamera {
            view_projection: [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.],
            ],
            origin: [0.; 3],
            forward: [0., 0., 1.],
        };
        let helpers = ProjectedHelpers::new(&document, &projection, camera, Vec2::new(200., 100.));
        assert!(!helpers.mesh.vertices.is_empty());
        assert!(helpers.mesh.vertices.iter().all(|vertex| {
            vertex.color[..3]
                .iter()
                .all(|channel| *channel <= vertex.color[3])
        }));
        assert_eq!(helpers.hit(Vec2::new(100., 50.)), Some(entity));
        assert_eq!(helpers.hit(Vec2::new(150., 50.)), None);
    }
    #[test]
    fn selected_orbit_pivot_is_bounded_view_geometry_without_author_or_hit_target_changes() {
        use cell_3d::document::{SceneCamera, SceneComponentKind};
        let mut ids = SequenceIdGenerator::new(991744);
        let mut document = SceneDocument::new("Orbit helper");
        let entity = document.create_entity(&mut ids, None, "Camera").unwrap();
        document
            .add_component(
                &mut ids,
                entity,
                SceneCamera::perspective_default().into_component(),
            )
            .unwrap();
        document
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::OrbitCameraController(
                    cell_3d::camera_controller::OrbitCameraController {
                        focus_distance: 2.,
                        ..Default::default()
                    },
                ),
            )
            .unwrap();
        let author = serde_json::to_vec(&document).unwrap();
        let projection = cell_3d::projection::project_static_scene(
            &document,
            &Default::default(),
            Default::default(),
            &|| false,
        )
        .unwrap();
        let size = Vec2::splat(512.);
        let camera = render::three_d::OrbitCamera::default()
            .camera(size)
            .unwrap();
        let mut helpers = ProjectedHelpers::new(&document, &projection, camera, size);
        let before = helpers.mesh.vertices.len();
        let targets = helpers.entries.len();
        helpers.add_selected_orbit_pivot(&document, &projection, camera, size, None);
        assert_eq!(helpers.mesh.vertices.len(), before);
        helpers.add_selected_orbit_pivot(&document, &projection, camera, size, Some(entity));
        assert!(helpers.mesh.vertices.len() > before);
        assert!(helpers.mesh.vertices.len() <= before + 138);
        assert_eq!(helpers.entries.len(), targets);
        assert_eq!(serde_json::to_vec(&document).unwrap(), author);
        assert!(
            helpers
                .mesh
                .vertices
                .iter()
                .all(|v| v.position.iter().all(|c| c.is_finite()))
        );
    }
}
