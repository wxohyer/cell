//! 独立碰撞体的显示和拾取共用同一组逻辑像素线段。
use super::{ParticleSelection, ParticleVisibilityFilter};
use cell_3d::effects::{EffectAsset, FireColliderShape, FireObjectKind};
use cell_fire::library::handles::RigidTransform;
use math::Vec2;
use render::three_d::{GizmoMesh, GizmoVertex, MAX_GIZMO_VERTICES, StaticCamera, ViewportPalette};
use scene_view::scene_helpers::project;

const HIT_RADIUS: f32 = 6.;
const RING_STEPS: usize = 48;

pub(super) fn rings(radii: [f32; 3], mut edge: impl FnMut([f32; 3], [f32; 3])) {
    for axis in 0..3 {
        let next = (axis + 1) % 3;
        let point = |step: usize| {
            let (s, c) = (std::f32::consts::TAU * step as f32 / RING_STEPS as f32).sin_cos();
            let mut p = [0.; 3];
            p[axis] = radii[axis] * c;
            p[next] = radii[next] * s;
            p
        };
        let mut prev = point(0);
        for k in 1..=RING_STEPS {
            let next = point(k % RING_STEPS);
            edge(prev, next);
            prev = next;
        }
    }
}

fn segments(
    asset: &EffectAsset,
    selected: &ParticleSelection,
    visibility: &ParticleVisibilityFilter,
    camera: StaticCamera,
    size: Vec2,
    phase: f64,
    mut visit: impl FnMut(usize, bool, Vec2, Vec2, f64, f64),
) {
    if !(size.x > 0. && size.y > 0.) {
        return;
    }
    for (index, object) in asset.colliders.iter().enumerate() {
        let active = *selected == ParticleSelection::Collider(index);
        if !visibility.is_visible(&ParticleSelection::Collider(index), selected, asset) {
            continue;
        }
        let FireObjectKind::Collider(collider) = &object.kind else {
            continue;
        };
        let position = asset
            .fire_collider_position(index, phase)
            .unwrap_or(collider.position);
        let Ok(transform) = RigidTransform::euler_xyz(position, collider.rotation) else {
            continue;
        };
        let mut edge = |from, to| {
            let a = transform.transform_point(from).map(f64::from);
            let b = transform.transform_point(to).map(f64::from);
            let Some(((a, za), (b, zb))) = project_edge(camera, size, a, b) else {
                return;
            };
            let length = (b - a).length_squared();
            if length.is_finite() && length >= 1e-8 {
                visit(index, active, a, b, za, zb);
            }
        };
        match collider.effective_shape() {
            FireColliderShape::Box { size } => {
                let corner = |bits: usize| {
                    std::array::from_fn(|i| size[i] * if bits & (1 << i) == 0 { -0.5 } else { 0.5 })
                };
                for bits in 0..8 {
                    for axis in [1, 2, 4] {
                        if bits & axis == 0 {
                            edge(corner(bits), corner(bits | axis));
                        }
                    }
                }
            }
            FireColliderShape::Sphere { radius } => rings([radius; 3], edge),
            FireColliderShape::Ellipsoid { radii } => rings(radii, edge),
        }
    }
}

// 在透视除法前裁剪近、远面，避免镜头靠近时整条边消失。
fn project_edge(
    camera: StaticCamera,
    size: Vec2,
    a: [f64; 3],
    b: [f64; 3],
) -> Option<((Vec2, f64), (Vec2, f64))> {
    let limits = |p: [f64; 3]| {
        let clip = |row: usize| {
            let m = camera.view_projection;
            (0..3).fold(m[3][row] as f64, |v, i| {
                v + (p[i] - camera.origin[i]) * m[i][row] as f64
            })
        };
        let z = clip(2);
        [z, clip(3) - z]
    };
    let (mut start, mut end) = (0_f64, 1_f64);
    for (u, v) in limits(a).into_iter().zip(limits(b)) {
        if u < 0. && v < 0. {
            return None;
        }
        if u < 0. {
            start = start.max(u / (u - v) + 1e-10);
        }
        if v < 0. {
            end = end.min(u / (u - v) - 1e-10);
        }
    }
    if start >= end {
        return None;
    }
    let at = |t| {
        project(
            camera,
            size,
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t),
        )
    };
    Some((at(start)?, at(end)?))
}

pub fn append_collider_wire(
    mesh: &mut GizmoMesh,
    asset: &EffectAsset,
    selected: &ParticleSelection,
    visibility: &ParticleVisibilityFilter,
    camera: StaticCamera,
    size: Vec2,
    palette: ViewportPalette,
) {
    append_collider_wire_at_phase(mesh, asset, selected, visibility, camera, size, palette, 0.);
}

pub(crate) fn append_collider_wire_at_phase(
    mesh: &mut GizmoMesh,
    asset: &EffectAsset,
    selected: &ParticleSelection,
    visibility: &ParticleVisibilityFilter,
    camera: StaticCamera,
    size: Vec2,
    palette: ViewportPalette,
    phase: f64,
) {
    segments(
        asset,
        selected,
        visibility,
        camera,
        size,
        phase,
        |_, active, a, b, _, _| {
            if mesh.vertices.len() + 6 > MAX_GIZMO_VERTICES {
                return;
            }
            let color = ViewportPalette::linear(if active {
                palette.selection
            } else {
                palette.axis_x
            });
            let delta = b - a;
            let normal =
                Vec2::new(-delta.y, delta.x).normalize_or_zero() * if active { 1.1 } else { 0.75 };
            for p in [
                a - normal,
                a + normal,
                b + normal,
                a - normal,
                b + normal,
                b - normal,
            ] {
                mesh.vertices.push(GizmoVertex {
                    position: [p.x, p.y],
                    color,
                });
            }
        },
    );
}

pub fn pick_collider_wire(
    asset: &EffectAsset,
    selected: &ParticleSelection,
    visibility: &ParticleVisibilityFilter,
    camera: StaticCamera,
    size: Vec2,
    pointer: Vec2,
) -> Option<usize> {
    pick_collider_wire_at_phase(asset, selected, visibility, camera, size, pointer, 0.)
}

pub(crate) fn pick_collider_wire_at_phase(
    asset: &EffectAsset,
    selected: &ParticleSelection,
    visibility: &ParticleVisibilityFilter,
    camera: StaticCamera,
    size: Vec2,
    pointer: Vec2,
    phase: f64,
) -> Option<usize> {
    let mut nearest = None;
    segments(
        asset,
        selected,
        visibility,
        camera,
        size,
        phase,
        |index, _, a, b, za, zb| {
            let delta = b - a;
            let t = ((pointer - a).dot(delta) / delta.length_squared()).clamp(0., 1.);
            let distance = (pointer - (a + delta * t)).length_squared();
            let hit = (distance, za + (zb - za) * f64::from(t), index);
            if distance <= HIT_RADIUS * HIT_RADIUS && nearest.is_none_or(|prev| hit < prev) {
                nearest = Some(hit);
            }
        },
    );
    nearest.map(|(_, _, index)| index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::effects::ops;
    fn camera() -> StaticCamera {
        StaticCamera {
            view_projection: [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.],
            ],
            origin: [0.; 3],
            forward: [0., 0., 1.],
        }
    }

    #[test]
    fn collider_shapes_use_logical_pixel_strokes_and_pick_radius() {
        for kind in ops::ColliderPrimitive::ALL {
            let mut asset = ops::ParticlePreset::Fountain.build("线框测试");
            let index = ops::add_collider(&mut asset, kind).unwrap();
            let FireObjectKind::Collider(c) = &mut asset.colliders[index].kind else {
                panic!()
            };
            c.position = [0., 0., 0.5];
            let edge_x = if kind == ops::ColliderPrimitive::Ellipsoid {
                0.875
            } else {
                0.75
            };
            let selected = ParticleSelection::Global;
            let filter = ParticleVisibilityFilter::default();
            for size in [Vec2::splat(400.), Vec2::splat(800.)] {
                let mut mesh = GizmoMesh::default();
                append_collider_wire(
                    &mut mesh,
                    &asset,
                    &selected,
                    &filter,
                    camera(),
                    size,
                    ViewportPalette::dark(),
                );
                for edge in mesh.vertices.chunks_exact(6) {
                    let [x, y] = edge[0].position;
                    let [u, v] = edge[1].position;
                    assert!(((x - u).hypot(y - v) - 1.5).abs() < 0.001);
                }
                assert!(!mesh.vertices.is_empty());
                let pick = |offset| {
                    pick_collider_wire(
                        &asset,
                        &selected,
                        &filter,
                        camera(),
                        size,
                        Vec2::new(size.x * edge_x + offset, size.y * 0.5),
                    )
                };
                assert_eq!(pick(5.), Some(index));
                assert_eq!(pick(7.), None);
            }
            asset.colliders[index].enabled = false;
            let size = Vec2::splat(400.);
            let pick = |selected| {
                pick_collider_wire(
                    &asset,
                    &selected,
                    &filter,
                    camera(),
                    size,
                    Vec2::new(size.x * edge_x, 200.),
                )
            };
            assert_eq!(pick(ParticleSelection::Global), None);
            assert_eq!(pick(ParticleSelection::Collider(index)), Some(index));
        }
    }

    #[test]
    fn hidden_selected_collider_is_neither_drawn_nor_pickable_until_solo() {
        let mut asset = ops::ParticlePreset::Fountain.build("wire");
        let index = ops::add_collider(&mut asset, ops::ColliderPrimitive::Sphere).unwrap();
        let FireObjectKind::Collider(c) = &mut asset.colliders[index].kind else {
            panic!()
        };
        c.position = [0., 0., 0.5];
        let selected = ParticleSelection::Collider(index);
        let size = Vec2::splat(400.);
        let mut filter = ParticleVisibilityFilter::default();
        let key = selected.key(&asset);
        assert!(filter.toggle_key(&key));
        for (solo, hide_category, visible) in [
            (false, false, false),
            (true, false, true),
            (true, true, false),
            (false, false, false),
        ] {
            filter.solo = solo;
            filter.hide_colliders = hide_category;
            let mut mesh = GizmoMesh::default();
            append_collider_wire(
                &mut mesh,
                &asset,
                &selected,
                &filter,
                camera(),
                size,
                ViewportPalette::dark(),
            );
            assert_eq!(!mesh.vertices.is_empty(), visible);
            assert_eq!(
                pick_collider_wire(
                    &asset,
                    &selected,
                    &filter,
                    camera(),
                    size,
                    Vec2::new(300., 200.)
                ),
                visible.then_some(index)
            );
        }
    }

    #[test]
    fn moving_collider_wire_pick_and_pivot_follow_phase_without_baking_motion() {
        use crate::particle_editor::ParticleTransformTarget;
        use cell_3d::effects::FirePathMotion;

        let mut asset = ops::ParticlePreset::Fountain.build("运动线框");
        let path = ops::add_default_path(&mut asset).unwrap();
        asset.paths[path].segments[0] = [
            [0., 0., 0.],
            [0.125, 0., 0.],
            [0.375, 0., 0.],
            [0.5, 0., 0.],
        ];
        let index = ops::add_collider(&mut asset, ops::ColliderPrimitive::Box).unwrap();
        let FireObjectKind::Collider(collider) = &mut asset.colliders[index].kind else {
            panic!()
        };
        collider.position = [-0.25, 0., 0.5];
        asset.colliders[index].motion = Some(FirePathMotion {
            path: asset.paths[path].id.clone(),
            window: [0, 120],
            end_scale: 1.,
            progress: vec![0., 1., 0.],
            initial_trail: None,
        });
        let original = asset.clone();
        let selected = ParticleSelection::Collider(index);
        let target = ParticleTransformTarget::selected(&asset, &selected).unwrap();
        let filter = ParticleVisibilityFilter::default();
        let size = Vec2::splat(400.);
        for (phase, center, edge, stale) in [
            (0., -0.25, 250., 350.),
            (0.5, 0.25, 350., 250.),
            (1., -0.25, 250., 350.),
        ] {
            let mut mesh = GizmoMesh::default();
            append_collider_wire_at_phase(
                &mut mesh,
                &asset,
                &selected,
                &filter,
                camera(),
                size,
                ViewportPalette::dark(),
                phase,
            );
            let right = mesh
                .vertices
                .iter()
                .map(|v| v.position[0])
                .fold(f32::NEG_INFINITY, f32::max);
            assert!((right - edge - 1.1).abs() < 0.01);
            let pick = |x| {
                pick_collider_wire_at_phase(
                    &asset,
                    &selected,
                    &filter,
                    camera(),
                    size,
                    Vec2::new(x, 200.),
                    phase,
                )
            };
            assert_eq!(pick(edge), Some(index));
            assert_eq!(pick(stale), None);
            let (pose, parent) = target.preview_pose(&asset, phase).unwrap();
            assert_eq!(pose.translation, [-0.25, 0., 0.5]);
            assert_eq!(parent.transform_point(pose.translation), [center, 0., 0.5]);
            let bounds = target.focus_bounds(&asset, None, phase).unwrap();
            assert!(((bounds.max[0] + bounds.min[0]) * 0.5 - center).abs() < 1e-6);
            assert!(target.write_pose(&mut asset, pose));
            assert_eq!(asset, original);
        }
    }

    #[test]
    fn wire_clips_both_depth_planes_and_ignores_fully_hidden_segments() {
        let size = Vec2::splat(300.);
        let ((a, _), (b, _)) = project_edge(camera(), size, [-1., 0., -1.], [1., 0., 2.]).unwrap();
        assert!((a.x - 100.).abs() < 0.001);
        assert!((b.x - 200.).abs() < 0.001);
        assert!(project_edge(camera(), size, [0., 0., -1.], [1., 0., -0.1]).is_none());
    }
}
