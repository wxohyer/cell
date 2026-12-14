//! Per-view frozen opaque color/depth and per-draw exit depth for screen-space transmission.
//! The depth pair is an interactive approximation, not a nested-volume transport solution.
pub(in crate::three_d) struct Shared {
    pub layout: wgpu::BindGroupLayout,
    mip_layout: wgpu::BindGroupLayout,
    mip_pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}
pub(in crate::three_d) struct Targets {
    pub size: (u32, u32),
    color: wgpu::Texture,
    pub opaque_depth: wgpu::Texture,
    pub back_view: Option<wgpu::TextureView>,
    pub mip_count: u32,
    pub binding: wgpu::BindGroup,
    pub base_binding: Option<wgpu::BindGroup>,
    levels: Vec<wgpu::TextureView>,
    mip_bindings: Vec<wgpu::BindGroup>,
}
impl Shared {
    pub fn new(device: &wgpu::Device) -> Self {
        let texture_entry = |binding, depth| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: if depth {
                    wgpu::TextureSampleType::Depth
                } else {
                    wgpu::TextureSampleType::Float { filterable: true }
                },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("static.transmission.layout"),
            entries: &[
                texture_entry(0, false),
                texture_entry(1, true),
                texture_entry(2, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let mip_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("static.transmission.mip-layout"),
            entries: &[texture_entry(0, false)],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("static.transmission.mips"),
            source: wgpu::ShaderSource::Wgsl(include_str!("transmission_mip.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("static.transmission.mip-pipeline-layout"),
            bind_group_layouts: &[Some(&mip_layout)],
            immediate_size: 0,
        });
        let mip_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("static.transmission.mip-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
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
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("static.transmission.sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            layout,
            mip_layout,
            mip_pipeline,
            sampler,
        }
    }
    pub fn targets(
        &self,
        device: &wgpu::Device,
        size: (u32, u32),
        mip_count: u32,
        glass: bool,
    ) -> Targets {
        let texture = |label, format, mip_level_count, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let color = texture(
            "static.transmission.opaque-color",
            wgpu::TextureFormat::Rgba16Float,
            mip_count,
            wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let opaque_depth = texture(
            "static.transmission.opaque-depth",
            wgpu::TextureFormat::Depth32Float,
            1,
            wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let back_view = glass.then(|| {
            texture(
                "static.transmission.exit-depth",
                wgpu::TextureFormat::Depth32Float,
                1,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            )
            .create_view(&Default::default())
        });
        let color_view = color.create_view(&Default::default());
        let opaque_view = opaque_depth.create_view(&Default::default());
        let bind = |color_view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("static.transmission.binding"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(color_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&opaque_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(
                            back_view.as_ref().unwrap_or(&opaque_view),
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        };
        let levels: Vec<_> = (0..mip_count)
            .map(|mip| {
                color.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: mip,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        // A later glass pass needs a full chain even on Balanced. Expose only
        // level zero to the water pass so its shader keeps the one-tap path.
        let binding = bind(&color_view);
        let base_binding = (glass && mip_count > 1).then(|| bind(&levels[0]));
        let mip_bindings = levels
            .iter()
            .take((mip_count - 1) as usize)
            .map(|level| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("static.transmission.mip-binding"),
                    layout: &self.mip_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(level),
                    }],
                })
            })
            .collect();
        Targets {
            size,
            color,
            opaque_depth,
            mip_count,
            back_view,
            binding,
            base_binding,
            levels,
            mip_bindings,
        }
    }
    pub fn snapshot(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        targets: &Targets,
        color: &wgpu::Texture,
        depth: &wgpu::Texture,
        generate_mips: bool,
    ) {
        let extent = wgpu::Extent3d {
            width: targets.size.0,
            height: targets.size.1,
            depth_or_array_layers: 1,
        };
        encoder.copy_texture_to_texture(
            color.as_image_copy(),
            targets.color.as_image_copy(),
            extent,
        );
        encoder.copy_texture_to_texture(
            depth.as_image_copy(),
            targets.opaque_depth.as_image_copy(),
            extent,
        );
        if !generate_mips {
            return;
        }
        for (i, binding) in targets.mip_bindings.iter().enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("static.transmission.mip"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.levels[i + 1],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.mip_pipeline);
            pass.set_bind_group(0, binding, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
