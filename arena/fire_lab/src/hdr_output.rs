//! 原生预览的线性色彩合成目标和显示转换。

use crate::gpu::TARGET_FORMAT;

pub(crate) const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

struct SceneColor {
    extent: [u32; 2],
    view: wgpu::TextureView,
    display_input: wgpu::BindGroup,
}

pub(crate) struct HdrOutput {
    pipeline: wgpu::RenderPipeline,
    color: Option<SceneColor>,
}

impl HdrOutput {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("预览 ACES 显示转换"),
            source: wgpu::ShaderSource::Wgsl(include_str!("hdr_output.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("线性预览到显示目标"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("fullscreen_vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("display_fragment"),
                targets: &[Some(TARGET_FORMAT.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            color: None,
        }
    }

    pub(crate) fn resize(&mut self, device: &wgpu::Device, extent: [u32; 2]) {
        if self
            .color
            .as_ref()
            .is_some_and(|color| color.extent == extent)
        {
            return;
        }
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("线性 HDR 舞台和烟火"),
                size: wgpu::Extent3d {
                    width: extent[0],
                    height: extent[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let display_input = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ACES 显示输入"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        self.color = Some(SceneColor {
            extent,
            view,
            display_input,
        });
    }

    pub(crate) fn view(&self) -> &wgpu::TextureView {
        &self.color.as_ref().expect("HDR 目标已调整尺寸").view
    }

    pub(crate) fn display(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let color = self.color.as_ref().expect("HDR 目标已调整尺寸");
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ACES 显示转换"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &color.display_input, &[]);
        pass.draw(0..3, 0..1);
    }
}
