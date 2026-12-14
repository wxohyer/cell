//! 3D 静态视图着色管线索引、Tonemap 管线构造与预览预算单元测试。

use super::*;

pub(in super::super) const MASK_PIPELINE_BIT: usize = 128;
pub(super) const WIREFRAME_PIPELINE_BIT: usize = 256;
pub(super) const UNCLIPPED_OPAQUE: usize = 1024;
pub(super) const CLAY_PIPELINE_BIT: usize = 512;
pub(super) fn pipeline_index(blend: bool, mask: bool, double_sided: bool, mirror: bool) -> usize {
    usize::from(blend) * 4
        + usize::from(double_sided) * 2
        + usize::from(mirror)
        + usize::from(mask) * MASK_PIPELINE_BIT
}
// Stable variant keys within the shared display pipeline family (5).
pub(super) const DIRECT: usize = 0;
pub(super) const FUSED_AA: usize = 1;
pub(super) const RESOLVE_AA: usize = 2;
pub(super) const TONEMAP_FP16: usize = 3;

pub(in super::super) fn tonemap_pipeline(
    device: &wgpu::Device,
    camera: &wgpu::BindGroupLayout,
    hdr: &wgpu::BindGroupLayout,
    variant: usize,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render.three_d.tonemap.shader"),
        source: wgpu::ShaderSource::Wgsl(super::super::tonemap_shader_source().into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render.three_d.tonemap.layout"),
        bind_group_layouts: &[Some(camera), Some(hdr)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render.three_d.tonemap"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(match variant {
                RESOLVE_AA => "fs_aa_resolve",
                FUSED_AA => "fs_antialiased",
                _ => "fs_main",
            }),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: if variant == TONEMAP_FP16 {
                    wgpu::TextureFormat::Rgba16Float
                } else {
                    wgpu::TextureFormat::Rgba8UnormSrgb
                },
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
pub(in super::super) fn pipeline_for(
    device: &wgpu::Device,
    layouts: [&wgpu::BindGroupLayout; 3],
    highlight: Option<SceneHighlight>,
    index: usize,
    shadow_layout: Option<&wgpu::BindGroupLayout>,
    shadow_cast: bool,
) -> wgpu::RenderPipeline {
    let [view, material, skin] = layouts;
    let transmission = index & 16 != 0;
    let backface = index & 32 != 0;
    let shadow_cast = shadow_cast || backface;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render.three_d.static-preview.shader"),
        source: wgpu::ShaderSource::Wgsl(if transmission && !backface {
            super::super::shader_source::static_preview_transmission_shader_source().into()
        } else {
            static_preview_shader_source(shadow_layout.is_some()).into()
        }),
    });
    let mut layouts = vec![Some(view), Some(material), Some(skin)];
    if let Some(shadow) = shadow_layout {
        layouts.push(Some(shadow));
    }
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render.three_d.static-preview.layout"),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });

    let blend = index & 4 != 0;
    let mask = index & MASK_PIPELINE_BIT != 0 && highlight.is_none() && !shadow_cast;
    let wireframe = index & WIREFRAME_PIPELINE_BIT != 0;
    let clay = index & CLAY_PIPELINE_BIT != 0;
    let double_sided = wireframe || index & 2 != 0;
    let mirror = index & 1 != 0;
    let buffers = [
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4, 2 => Float32x2, 3 => Float32x2, 4 => Float32x2, 5 => Float32x2, 10 => Float32x3, 11 => Float32x4],
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 12 => Float32x4, 13 => Float32x4, 14 => Float32x4],
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![15 => Uint32x4],
        }),
    ];
    let targets = [Some(wgpu::ColorTargetState {
        format: if highlight.is_some() {
            wgpu::TextureFormat::Rgba8Unorm
        } else {
            wgpu::TextureFormat::Rgba16Float
        },
        blend: if highlight.is_some() {
            let max = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Max,
            };
            Some(wgpu::BlendState {
                color: max,
                alpha: max,
            })
        } else {
            (blend || mask).then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)
        },
        write_mask: wgpu::ColorWrites::ALL,
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render.three_d.static-preview.pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(if shadow_cast {
                "fs_shadow"
            } else {
                match highlight {
                    Some(SceneHighlight::Selected) => "fs_selected",
                    Some(SceneHighlight::Hovered) => "fs_hovered",
                    None if wireframe => "fs_wire",
                    None if clay => "fs_clay",
                    None if mask => "fs_mask",
                    None if index & UNCLIPPED_OPAQUE != 0 => "fs_opaque",
                    None => "fs_main",
                }
            }),
            compilation_options: Default::default(),
            targets: if shadow_cast { &[] } else { &targets },
        }),
        primitive: wgpu::PrimitiveState {
            topology: if wireframe {
                wgpu::PrimitiveTopology::LineList
            } else {
                wgpu::PrimitiveTopology::TriangleList
            },
            front_face: if mirror {
                wgpu::FrontFace::Cw
            } else {
                wgpu::FrontFace::Ccw
            },
            cull_mode: if backface {
                Some(wgpu::Face::Front)
            } else if transmission && index & 64 != 0 {
                Some(wgpu::Face::Back)
            } else {
                (!double_sided).then_some(wgpu::Face::Back)
            },
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(shadow_cast || (highlight.is_none() && !blend)),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: if shadow_cast && !backface {
                wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                }
            } else {
                Default::default()
            },
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod preview_budget_tests {
    use super::*;
    #[test]
    fn mask_pipeline_key_preserves_opaque_order_and_existing_variant_bits() {
        assert_eq!(MASK_PIPELINE_BIT & 127, 0);
        for double_sided in [false, true] {
            for mirror in [false, true] {
                let opaque = pipeline_index(false, false, double_sided, mirror);
                let mask = pipeline_index(false, true, double_sided, mirror);
                let blend = pipeline_index(true, false, double_sided, mirror);
                assert_eq!(mask, opaque | MASK_PIPELINE_BIT);
                assert_eq!(mask & 4, 0, "Mask remains an opaque depth-writing batch");
                assert_eq!(blend, opaque | 4);
                assert_eq!(blend & MASK_PIPELINE_BIT, 0);
                for feature_bits in [8, 16, 16 | 32, 16 | 64] {
                    assert_eq!(
                        (mask | feature_bits) & !MASK_PIPELINE_BIT,
                        opaque | feature_bits
                    );
                }
            }
        }
    }
    #[test]
    fn preview_limits_cover_exact_full_graph_at_host_sizes() {
        for edge in [1, 3, 192, 512, 2048] {
            let limits = StaticViewLimits::for_preview(edge, 1024 * 1024).unwrap();
            let graph = ViewGraph::compile(Features {
                size: (edge, edge),
                shadows: Default::default(),
                background: false,
                opaque: true,
                grid: false,
                fluid_snapshot: false,
                fluid_mips: false,
                transmission_count: 1,
                transparent: false,
                linear: false,
                depth_overlay: true,
                selection: true,
                gizmo: false,
                split_aa: false,
                heat: false,
                bloom: false,
            })
            .unwrap();
            let bytes = graph.target_bytes();
            assert_eq!(limits.max_hdr_bytes, bytes[0] + bytes[2] + bytes[3]);
            assert_eq!(
                limits.max_depth_bytes,
                u64::from(edge) * u64::from(edge) * 16
            );
            assert_eq!(limits.max_dimension, edge);
            assert_eq!(limits.max_instance_bytes, 1024 * 1024);
        }
        let full = StaticViewLimits::for_preview(2048, 4 * 1024 * 1024).unwrap();
        assert_eq!(full.max_hdr_bytes, 145_402_536);
        assert_eq!(full.max_depth_bytes, 67_108_864);
    }
    #[test]
    fn preview_limits_reject_zero_and_checked_byte_overflow() {
        assert!(matches!(
            StaticViewLimits::for_preview(0, 1024),
            Err(StaticRenderError::Budget("preview dimension"))
        ));
        assert!(matches!(
            StaticViewLimits::for_preview(u32::MAX, 1024),
            Err(StaticRenderError::Budget("preview target arithmetic"))
        ));
    }
}
