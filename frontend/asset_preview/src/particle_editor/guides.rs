//! 特效视口辅助线，包含粒子路径、发射锥、锚点与烟火对象轮廓。
use super::hierarchy::{ParticleSelection, ParticleVisibilityFilter};
use cell_3d::{
    asset::{DecodedTextureMip, LocalId, TexturePixels},
    effects::{
        BlendMode, EffectAsset, EffectFrame, EvaluatedOutput, FireColliderShape, FireForceField,
        FireObjectKind, FireShape, Motion, ParticleDraw, ParticleId, matrix_mul, transform_point,
    },
    projection::WorldBounds,
};
use cell_fire::library::handles::RigidTransform;
use render::{effects::EffectRenderResources, three_d::ViewportPalette};
use std::sync::Arc;

pub fn build_particle_guides(
    asset: &EffectAsset,
    bounds: Option<WorldBounds>,
    selected: &ParticleSelection,
) -> (EffectFrame, EffectRenderResources) {
    build_particle_guides_with_palette(
        asset,
        bounds,
        selected,
        ViewportPalette::dark(),
        &Default::default(),
    )
}

pub(crate) fn build_particle_guides_with_palette(
    asset: &EffectAsset,
    bounds: Option<WorldBounds>,
    selected: &ParticleSelection,
    palette: ViewportPalette,
    visibility: &ParticleVisibilityFilter,
) -> (EffectFrame, EffectRenderResources) {
    // 辅助点和作品粒子分别合成。颜色为未预乘的线性 RGB，选中时保持实色。
    let marker = |color, selected: bool| {
        let mut rgba = ViewportPalette::linear(color);
        if !selected {
            rgba[3] *= 0.68;
        }
        rgba
    };
    let id = LocalId::new("guide").unwrap();
    let mut resources = EffectRenderResources::default();
    resources.textures.insert(
        id.clone(),
        Arc::new(DecodedTextureMip {
            width: 1,
            height: 1,
            pixels: TexturePixels::Rgba8Unorm(vec![255; 4]),
        }),
    );
    let diag = bounds.map_or(1., |b| {
        ((0..3).map(|i| (b.max[i] - b.min[i]).powi(2)).sum::<f64>()).sqrt()
    });
    let dot_size = (diag * 0.004).max(0.002);
    let cone_len = (diag * 0.18).clamp(0.15, 2.0);
    let mut frame = EffectFrame::default();

    let mut push_dot = |position: [f64; 3], size: f64, color: [f32; 4]| {
        if frame.particles.len() >= cell_3d::effects::MAX_PARTICLES {
            return;
        }
        frame.particles.push(ParticleDraw {
            id: ParticleId {
                emitter: id.clone(),
                cycle: 0,
                kind: 0,
                index: frame.particles.len() as u32,
            },
            position,
            size,
            color,
            output: EvaluatedOutput {
                texture: id.clone(),
                blend: BlendMode::Alpha,
                intensity: 1.,
                uv: Default::default(),
                time_seconds: 0.,
                frame: None,
            },
        });
    };

    // Unbound curves have no emitter to draw their guide. Their eye still
    // controls the editor stroke, independently of the runtime Render component.
    for (index, path) in asset.paths.iter().enumerate() {
        let active = *selected == ParticleSelection::Path(index);
        if !visibility.is_visible(&ParticleSelection::Path(index), selected, asset)
            || (!active
                && (path.render.is_some()
                    || asset.emitters().any(
                        |e| matches!(&e.motion, Motion::Path { path: id, .. } if id == &path.id),
                    )))
        {
            continue;
        }
        let Some(parent) = super::ParticleTransformTarget::path_world(asset, &path.id) else {
            continue;
        };
        let line = marker(palette.axis_y, active);
        let handle = marker(palette.axis_z, true);
        for segment in &path.segments {
            let points = segment.map(|p| parent.transform_point(p));
            for step in 0..=48 {
                let t = step as f64 / 48.;
                let q = 1. - t;
                let p = std::array::from_fn(|i| {
                    q * q * q * points[0][i]
                        + 3. * q * q * t * points[1][i]
                        + 3. * q * t * t * points[2][i]
                        + t * t * t * points[3][i]
                });
                push_dot(p, dot_size * 1.4, line);
            }
            if !active || path.curve.is_some() {
                continue;
            }
            for [a, b] in [[0, 1], [3, 2]] {
                for step in 1..10 {
                    let t = step as f64 / 10.;
                    push_dot(
                        std::array::from_fn(|i| points[a][i] * (1. - t) + points[b][i] * t),
                        dot_size,
                        handle,
                    );
                }
                push_dot(points[a], dot_size * 5., line);
                push_dot(points[b], dot_size * 4., handle);
            }
        }
    }

    for (idx, e) in asset.emitters().enumerate() {
        if !visibility.is_emitter_visible(&e.id, selected, asset) {
            continue;
        }
        let Some(anchor) = asset.anchors.iter().find(|a| a.id == e.anchor) else {
            continue;
        };
        let matrix = matrix_mul(anchor.preview_transform.matrix(), e.transform.matrix());
        let is_selected = matches!(selected, ParticleSelection::Emitter(i) if *i == idx);

        match &e.motion {
            Motion::Path { path, .. } => {
                // A bound path is a curve guide even when emitter shapes are hidden.
                if !visibility.hide_curves
                    && visibility.is_path_visible(path, selected, asset)
                    && let Some(p) = asset.paths.iter().find(|p| p.id == *path)
                {
                    let color = marker(palette.axis_y, is_selected);
                    let matrix = matrix_mul(matrix, p.transform.matrix());
                    for segment in &p.segments {
                        for k in 0..=8 {
                            let t = k as f64 / 8.;
                            let q = 1. - t;
                            let pt = std::array::from_fn(|i| {
                                q * q * q * segment[0][i]
                                    + 3. * q * q * t * segment[1][i]
                                    + 3. * q * t * t * segment[2][i]
                                    + t * t * t * segment[3][i]
                            });
                            push_dot(transform_point(matrix, pt), dot_size, color);
                        }
                    }
                }
            }
            Motion::Ballistic { .. } if visibility.hide_emitters => continue,
            Motion::Ballistic { cone_degrees, .. } => {
                let color = marker(palette.axis_z, is_selected);
                // Emitter origin
                push_dot(transform_point(matrix, [0., 0., 0.]), dot_size * 1.8, color);
                // Cone ring (+Z is ballistic forward axis in evaluate.rs)
                let rad = cone_degrees.clamp(0., 179.).to_radians();
                let ring_r = cone_len * rad.sin();
                let ring_z = cone_len * rad.cos();
                for k in 0..12 {
                    let phi = (k as f64 / 12.) * std::f64::consts::TAU;
                    let pt = [ring_r * phi.cos(), ring_r * phi.sin(), ring_z];
                    push_dot(transform_point(matrix, pt), dot_size, color);
                }
                for ray in 0..4 {
                    let phi = (ray as f64 / 4.) * std::f64::consts::TAU;
                    for step in [0.33, 0.66] {
                        let pt = [
                            ring_r * step * phi.cos(),
                            ring_r * step * phi.sin(),
                            ring_z * step,
                        ];
                        push_dot(transform_point(matrix, pt), dot_size * 0.8, color);
                    }
                }
            }
        }
    }

    for (i, system) in asset.systems.iter().enumerate() {
        if !system.enabled || !visibility.is_system_visible(i, selected, asset) {
            continue;
        }
        if let Some(f) = system.fluid()
            && *selected == ParticleSelection::FluidBaffle(i)
            && visibility.is_visible(selected, selected, asset)
            && let Some(anchor) = asset.anchors.iter().find(|a| a.id == f.anchor)
        {
            let matrix = anchor.preview_transform.matrix();
            let [x, z] = f.baffle_center.map(f64::from);
            let [w, d] = f.baffle_size.map(f64::from);
            let y = f64::from(f.initial_depth + 0.12).max(1.2);
            let color = marker(palette.selection, true);
            for j in 0..=16 {
                let t = j as f64 / 16. - 0.5;
                for side in [-0.5, 0.5] {
                    for p in [[x + t * w, y, z + side * d], [x + side * w, y, z + t * d]] {
                        push_dot(transform_point(matrix, p), dot_size * 1.5, color);
                    }
                }
            }
        }
        let Some(fire) = system.fire() else { continue };
        let Some(anchor) = asset.anchors.iter().find(|a| a.id == fire.anchor) else {
            continue;
        };
        let matrix = anchor.preview_transform.matrix();
        for (j, object) in fire.objects.iter().enumerate() {
            if !visibility.is_visible(&ParticleSelection::FireObject(i, j), selected, asset) {
                continue;
            }
            let active = *selected == ParticleSelection::FireObject(i, j)
                || *selected == ParticleSelection::System(i);
            let color = match &object.kind {
                FireObjectKind::Emitter(_) => palette.axis_y,
                FireObjectKind::Force(_) => palette.axis_z,
                FireObjectKind::Collider(_) => palette.axis_x,
            };
            let rgba = marker(if active { palette.selection } else { color }, active);
            // A bound source has no fixed position. Mark both cross sections
            // when selected, so the editable taper is visible even when paused.
            if let Some(motion) = &object.motion {
                if active
                    && let FireObjectKind::Emitter(emitter) = &object.kind
                    && let Some(path) = asset.paths.iter().find(|p| p.id == motion.path)
                    && let (Some(first), Some(last)) = (path.segments.first(), path.segments.last())
                {
                    for (point, scale) in [(first[0], 1.), (last[3], motion.end_scale)] {
                        let mut sphere = *emitter;
                        sphere.position =
                            transform_point(path.transform.matrix(), point).map(|v| v as f32);
                        sphere.radius *= scale;
                        fire_outline(&FireObjectKind::Emitter(sphere), |p| {
                            push_dot(transform_point(matrix, p), dot_size, rgba)
                        });
                    }
                }
                continue;
            }
            fire_outline(&object.kind, |p| {
                push_dot(
                    transform_point(matrix, p),
                    dot_size * if active { 1.5 } else { 1. },
                    rgba,
                )
            });
        }
    }

    for (index, field) in asset.force_fields.iter().enumerate() {
        let active = *selected == ParticleSelection::Force(index);
        if !visibility.is_visible(&ParticleSelection::Force(index), selected, asset) {
            continue;
        }
        let rgba = marker(
            if active {
                palette.selection
            } else {
                palette.axis_z
            },
            active,
        );
        fire_outline(&field.object.kind, |p| {
            push_dot(p, dot_size * if active { 1.5 } else { 1. }, rgba)
        });
    }

    // Anchor origin markers
    for (idx, a) in asset.anchors.iter().enumerate() {
        let is_selected = matches!(selected, ParticleSelection::Anchor(i) if *i == idx);
        if !visibility.is_visible(&ParticleSelection::Anchor(idx), selected, asset) {
            continue;
        }
        let color = marker(palette.selection, is_selected);
        push_dot(a.preview_transform.translation, dot_size * 1.6, color);
    }

    (frame, resources)
}

/// 使用求解器同一 XYZ 欧拉角约定，将局部轮廓点投影到世界空间。
fn fire_outline(kind: &FireObjectKind, mut dot: impl FnMut([f64; 3])) {
    let (position, rotation, shape, radius, size) = match kind {
        FireObjectKind::Emitter(e) if e.burst_mode => (
            e.position,
            e.rotation,
            FireShape::Sphere,
            e.burst.radius,
            e.size,
        ),
        FireObjectKind::Emitter(e) => (e.position, e.rotation, e.shape, e.radius, e.size),
        FireObjectKind::Collider(c) => match c.effective_shape() {
            FireColliderShape::Ellipsoid { radii } => {
                let Ok(transform) = RigidTransform::euler_xyz(c.position, c.rotation) else {
                    return;
                };
                super::collider_wire::rings(radii, |point, _| {
                    dot(transform.transform_point(point).map(f64::from))
                });
                return;
            }
            FireColliderShape::Sphere { radius } => {
                (c.position, c.rotation, FireShape::Sphere, radius, [0.; 3])
            }
            FireColliderShape::Box { size } => (c.position, c.rotation, FireShape::Box, 0., size),
        },
        FireObjectKind::Force(f) => match f.field {
            FireForceField::Vortex { center, radius, .. }
            | FireForceField::Radial { center, radius, .. } => {
                (center, [0.; 3], FireShape::Sphere, radius, [0.; 3])
            }
            FireForceField::Wind { .. } | FireForceField::Turbulence { .. } => return,
        },
    };
    let Ok(transform) = RigidTransform::euler_xyz(position, rotation) else {
        return;
    };
    let mut point = |p| dot(transform.transform_point(p).map(f64::from));
    if shape == FireShape::Box {
        for axis in 0..3 {
            for a in [-0.5, 0.5] {
                for b in [-0.5, 0.5] {
                    for k in 0..=6 {
                        let mut p = [0.; 3];
                        for (j, value) in [k as f32 / 6. - 0.5, a, b].into_iter().enumerate() {
                            let i = (axis + j) % 3;
                            p[i] = value * size[i];
                        }
                        point(p);
                    }
                }
            }
        }
        return;
    }
    for k in 0..32 {
        let (s, c) = (std::f32::consts::TAU * k as f32 / 32.).sin_cos();
        let (x, z) = (radius * c, radius * s);
        if shape == FireShape::Torus {
            point([x * 0.6, 0., z * 0.6]);
            point([x * 1.4, 0., z * 1.4]);
        } else {
            point([x, 0., z]);
            if shape == FireShape::Sphere {
                point([x, z, 0.]);
                point([0., x, z]);
            }
        }
    }
}
