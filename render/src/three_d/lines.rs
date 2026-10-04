//! Immutable author Line output, rendered in world depth with a fixed logical pixel width.
use super::{StaticCamera, StaticRenderError};
use bytemuck::{Pod, Zeroable};
use cell_3d::{
    parametric::{GeneratedCurve, GeneratedLine},
    projection::{ProjectedLine, SceneProjection},
};
use std::sync::Arc;
#[derive(Clone)]
pub(super) struct RenderLine {
    pub draw: ProjectedLine,
    pub source: Arc<GeneratedCurve>,
}
impl RenderLine {
    pub fn segment_count(&self) -> usize {
        self.line()
            .points()
            .len()
            .saturating_sub(usize::from(!self.line().closed()))
    }
    fn line(&self) -> &GeneratedLine {
        match self.source.as_ref() {
            GeneratedCurve::Line(line) => line,
            _ => unreachable!("validated line source"),
        }
    }
}
pub(super) fn collect(projection: &SceneProjection) -> Result<Vec<RenderLine>, StaticRenderError> {
    if projection.lines.len()
        + projection
            .draws
            .iter()
            .filter(|d| {
                matches!(
                    d.geometry,
                    cell_3d::projection::GeometrySourceKey::Generated(_)
                )
            })
            .count()
        > 256
    {
        return Err(StaticRenderError::Budget("generated components"));
    }
    let mut segments = 0usize;
    let mut lines = Vec::new();
    for draw in &projection.lines {
        let source = projection
            .generated
            .get(&draw.geometry)
            .ok_or(StaticRenderError::Missing("line source"))?;
        let GeneratedCurve::Line(line) = source.as_ref() else {
            return Err(StaticRenderError::Missing("line source type"));
        };
        if source.fingerprint() != draw.geometry.fingerprint || !draw.world.is_finite() {
            return Err(StaticRenderError::Missing("line source identity"));
        }
        segments = segments
            .checked_add(
                line.points()
                    .len()
                    .saturating_sub(usize::from(!line.closed())),
            )
            .ok_or(StaticRenderError::Budget("line segments"))?;
        if segments > 262_144 {
            return Err(StaticRenderError::Budget("line segments"));
        }
        lines.push(RenderLine {
            draw: draw.clone(),
            source: source.clone(),
        });
    }
    Ok(lines)
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct LineVertex {
    position: [f32; 3],
    color: [f32; 4],
}
pub(super) fn prepare(
    lines: &[RenderLine],
    camera: StaticCamera,
    physical: (u32, u32),
    logical: [f32; 2],
    highlights: Option<
        &std::collections::BTreeMap<cell_3d::projection::DrawIdentity, super::SceneHighlight>,
    >,
) -> Result<Vec<LineVertex>, StaticRenderError> {
    if physical.0 == 0 || physical.1 == 0 || logical.iter().any(|v| !v.is_finite() || *v <= 0.) {
        return Err(StaticRenderError::NonFinite);
    }
    let mut vertices = Vec::new();
    for draw in lines {
        if draw.draw.world.determinant() == 0. {
            continue;
        }
        let line = draw.line();
        let color = match highlights.and_then(|h| h.get(&draw.draw.id)) {
            Some(super::SceneHighlight::Selected) => [1., 0.65, 0.12, 1.],
            Some(super::SceneHighlight::Hovered) => [0.9, 0.8, 0.35, 1.],
            None => [
                line.color_linear()[0] as f32,
                line.color_linear()[1] as f32,
                line.color_linear()[2] as f32,
                1.,
            ],
        };
        for (a, b) in line
            .points()
            .iter()
            .copied()
            .zip(line.points().iter().copied().cycle().skip(1))
            .take(
                line.points()
                    .len()
                    .saturating_sub(usize::from(!line.closed())),
            )
        {
            let local = [a, b];
            let Some(segment) = cell_3d::picking::project_local_line_segment(
                cell_3d::picking::PickCamera {
                    view_projection: camera.view_projection,
                    origin: camera.origin,
                },
                logical,
                draw.draw.world,
                local,
            ) else {
                continue;
            };
            let [a, b] = segment.screen;
            let delta = [b[0] - a[0], b[1] - a[1]];
            let length = delta[0].hypot(delta[1]);
            if length <= 1e-9 {
                continue;
            }
            let half = line.width_pixels() * 0.5;
            let offset = [-delta[1] / length * half, delta[0] / length * half];
            let point = |p: [f64; 2], sign: f64, z: f64| LineVertex {
                position: [
                    ((p[0] + offset[0] * sign) / f64::from(logical[0]) * 2. - 1.) as f32,
                    (1. - (p[1] + offset[1] * sign) / f64::from(logical[1]) * 2.) as f32,
                    z as f32,
                ],
                color,
            };
            let a0 = point(a, -1., segment.depth[0]);
            let a1 = point(a, 1., segment.depth[0]);
            let b0 = point(b, -1., segment.depth[1]);
            let b1 = point(b, 1., segment.depth[1]);
            vertices.extend([a0, b0, a1, a1, b0, b1]);
        }
    }
    Ok(vertices)
}
pub(super) fn pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor{label:Some("scene.world-lines"),source:wgpu::ShaderSource::Wgsl("struct Out { @builtin(position) position:vec4<f32>, @location(0) color:vec4<f32> }; @vertex fn vs_main(@location(0) position:vec3<f32>,@location(1) color:vec4<f32>)->Out {var out:Out;out.position=vec4<f32>(position,1.);out.color=color;return out;} @fragment fn fs_main(input:Out)->@location(0) vec4<f32> {return input.color;}".into())});
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("scene.world-lines.layout"),
        bind_group_layouts: &[],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("scene.world-lines.pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<LineVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x4],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba16Float,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
