//! Bounded, transient screen-space triangles. The host owns hit testing and author edits.
use super::StaticRenderError;
use bytemuck::{Pod, Zeroable};
use cell_3d::projection::DrawIdentity;
use math::{Vec2, core::Affine3d};
use std::collections::BTreeMap;

/// Logical viewport pixels, with a top-left origin, and linear premultiplied RGBA.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct GizmoVertex {
    pub position: [f32; 2],
    pub color: [f32; 4],
}

/// Non-indexed triangles in painter order. Every three vertices form one triangle.
/// Coordinates use the accompanying environment's logical viewport size, independent of DPR.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GizmoMesh {
    pub vertices: Vec<GizmoVertex>,
}

/// Borrowed overrides for one encode only. Empty overrides restore the accepted scene exactly.
/// Keys identify existing draws, including the instance identity for expanded Prefabs.
pub struct StaticEditorOverlay<'a> {
    pub transforms: &'a BTreeMap<DrawIdentity, Affine3d>,
    pub gizmo: Option<&'a GizmoMesh>,
}

/// Per-view screen geometry budget (48 Ki vertices, 1,179,648 bytes).
pub const MAX_GIZMO_VERTICES: usize = 16_384 * 3;

impl GizmoMesh {
    pub(super) fn prepare(
        &self,
        logical_size: Vec2,
    ) -> Result<Vec<GizmoVertex>, StaticRenderError> {
        if self.vertices.len() > MAX_GIZMO_VERTICES {
            return Err(StaticRenderError::Budget("gizmo vertices"));
        }
        if self.vertices.len() % 3 != 0 {
            return Err(StaticRenderError::Unsupported("incomplete gizmo triangle"));
        }
        if !logical_size.x.is_finite()
            || !logical_size.y.is_finite()
            || logical_size.x <= 0.
            || logical_size.y <= 0.
        {
            return Err(StaticRenderError::NonFinite);
        }
        self.vertices
            .iter()
            .map(|vertex| {
                if !vertex
                    .position
                    .iter()
                    .chain(&vertex.color)
                    .all(|v| v.is_finite())
                    || !(0. ..=1.).contains(&vertex.color[3])
                    || !vertex.color[..3]
                        .iter()
                        .all(|v| (0. ..=vertex.color[3]).contains(v))
                {
                    return Err(StaticRenderError::NonFinite);
                }
                let position = [
                    (f64::from(vertex.position[0]) / f64::from(logical_size.x) * 2. - 1.) as f32,
                    (1. - f64::from(vertex.position[1]) / f64::from(logical_size.y) * 2.) as f32,
                ];
                if !position.iter().all(|v| v.is_finite()) {
                    return Err(StaticRenderError::NonFinite);
                }
                Ok(GizmoVertex {
                    position,
                    color: vertex.color,
                })
            })
            .collect()
    }
}

pub(super) fn pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render.three_d.gizmo"),
        source: wgpu::ShaderSource::Wgsl(include_str!("gizmo.wgsl").into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render.three_d.gizmo.layout"),
        bind_group_layouts: &[],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render.three_d.gizmo.pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<GizmoVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4],
            }],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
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
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn logical_triangles_map_to_ndc_and_reject_invalid_meshes() {
        let mut mesh = GizmoMesh {
            vertices: [[0., 0.], [800., 0.], [0., 400.]]
                .map(|position| GizmoVertex {
                    position,
                    color: [0.25, 0., 0., 0.5],
                })
                .to_vec(),
        };
        let prepared = mesh.prepare(Vec2::new(800., 400.)).unwrap();
        assert_eq!(
            prepared.iter().map(|v| v.position).collect::<Vec<_>>(),
            vec![[-1., 1.], [1., 1.], [-1., -1.]]
        );
        mesh.vertices[0].color[0] = 1.;
        assert!(mesh.prepare(Vec2::new(800., 400.)).is_err());
        mesh.vertices[0].color[0] = 0.;
        mesh.vertices[0].position[0] = f32::INFINITY;
        assert!(mesh.prepare(Vec2::new(800., 400.)).is_err());
        mesh.vertices.pop();
        assert!(mesh.prepare(Vec2::new(800., 400.)).is_err());
        mesh.vertices = vec![
            GizmoVertex {
                position: [0.; 2],
                color: [0.; 4]
            };
            MAX_GIZMO_VERTICES + 3
        ];
        assert!(matches!(
            mesh.prepare(Vec2::new(800., 400.)),
            Err(StaticRenderError::Budget(_))
        ));
    }
}
