//! 粒子编辑器 3D 视口辅助线：贝塞尔路径、Ballistic 发射锥体与锚点标记。
use super::hierarchy::ParticleSelection;
use cell_3d::{
    asset::{DecodedTextureMip, LocalId, TexturePixels},
    effects::{
        BlendMode, EffectAsset, EffectFrame, EvaluatedOutput, Motion, ParticleDraw, ParticleId,
        matrix_mul, transform_point,
    },
    projection::WorldBounds,
};
use render::{effects::EffectRenderResources, three_d::ViewportPalette};
use std::sync::Arc;

pub fn build_particle_guides(
    asset: &EffectAsset,
    bounds: Option<WorldBounds>,
    selected: &ParticleSelection,
) -> (EffectFrame, EffectRenderResources) {
    build_particle_guides_with_palette(asset, bounds, selected, ViewportPalette::dark())
}

pub(crate) fn build_particle_guides_with_palette(
    asset: &EffectAsset,
    bounds: Option<WorldBounds>,
    selected: &ParticleSelection,
    palette: ViewportPalette,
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

    for (idx, e) in asset.emitters.iter().enumerate() {
        let Some(anchor) = asset.anchors.iter().find(|a| a.id == e.anchor) else {
            continue;
        };
        let matrix = matrix_mul(anchor.preview_transform.matrix(), e.transform.matrix());
        let is_selected = matches!(selected, ParticleSelection::Emitter(i) if *i == idx);

        match &e.motion {
            Motion::Path { path, .. } => {
                if let Some(p) = asset.paths.iter().find(|p| p.id == *path) {
                    let color = marker(palette.axis_y, is_selected);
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

    // Anchor origin markers
    for (idx, a) in asset.anchors.iter().enumerate() {
        let is_selected = matches!(selected, ParticleSelection::Anchor(i) if *i == idx);
        let color = marker(palette.selection, is_selected);
        push_dot(a.preview_transform.translation, dot_size * 1.6, color);
    }

    (frame, resources)
}
