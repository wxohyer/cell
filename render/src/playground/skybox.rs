use std::path::Path;

use anyhow::{Context, anyhow};
use bytemuck::cast_slice;
use half::f16;
use image::{DynamicImage, ImageReader, Rgb32FImage};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SkyboxMode {
    None,
    Cubemap,
    Panorama,
}

struct CubeResources {
    _texture: wgpu::Texture,
    _view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

struct PanoramaResources {
    _texture: wgpu::Texture,
    _view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

pub struct SkyboxRenderer {
    cube_pipeline: wgpu::RenderPipeline,
    panorama_pipeline: wgpu::RenderPipeline,
    cube_layout: wgpu::BindGroupLayout,
    panorama_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    cube: Option<CubeResources>,
    panorama: Option<PanoramaResources>,
    mode: SkyboxMode,
}

impl SkyboxRenderer {
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        camera_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.playground.skybox.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let cube_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.playground.skybox.cube_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::Cube,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let panorama_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.playground.skybox.panorama_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let cube_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.playground.skybox.cube_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/skybox_cube.wgsl").into()),
        });
        let panorama_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.playground.skybox.panorama_shader"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../shaders/skybox_panorama.wgsl").into(),
            ),
        });

        let cube_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.playground.skybox.cube_pipeline_layout"),
            bind_group_layouts: &[camera_layout, &cube_layout],
            push_constant_ranges: &[],
        });
        let panorama_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("render.playground.skybox.panorama_pipeline_layout"),
                bind_group_layouts: &[camera_layout, &panorama_layout],
                push_constant_ranges: &[],
            });

        let base_pipeline = |layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("render.playground.skybox.pipeline"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: surface_format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    unclipped_depth: false,
                    conservative: false,
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: depth_format,
                    depth_write_enabled: false,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };

        let cube_pipeline = base_pipeline(&cube_pipeline_layout, &cube_shader);
        let panorama_pipeline = base_pipeline(&panorama_pipeline_layout, &panorama_shader);

        Self {
            cube_pipeline,
            panorama_pipeline,
            cube_layout,
            panorama_layout,
            sampler,
            cube: None,
            panorama: None,
            mode: SkyboxMode::None,
        }
    }

    pub fn load_cubemap_from_paths(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        face_paths: [&Path; 6],
    ) -> anyhow::Result<()> {
        let mut faces = Vec::with_capacity(6);
        for (index, path) in face_paths.iter().enumerate() {
            let dyn_img = ImageReader::open(path)
                .with_context(|| format!("打开天空盒立方体贴图面 {index} ({})", path.display()))?
                .decode()
                .with_context(|| format!("读取天空盒立方体贴图面 {index} ({})", path.display()))?;
            let rgba = dyn_img.to_rgba8();
            faces.push(rgba);
        }

        if faces.is_empty() {
            return Err(anyhow!("未提供任何立方体贴图面"));
        }

        let width = faces[0].width();
        let height = faces[0].height();
        for (i, image) in faces.iter().enumerate() {
            if image.width() != width || image.height() != height {
                return Err(anyhow!(
                    "立方体贴图的所有面必须具有相同尺寸，但面 {i} 为 {}x{}",
                    image.width(),
                    image.height()
                ));
            }
        }

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.playground.skybox.cube_texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 6,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        for (layer, image) in faces.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                image.as_raw(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * width),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }

        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("render.playground.skybox.cube_view"),
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.skybox.cube_bind_group"),
            layout: &self.cube_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });

        self.cube = Some(CubeResources {
            _texture: texture,
            _view: view,
            bind_group,
        });

        if matches!(self.mode, SkyboxMode::None) {
            self.mode = SkyboxMode::Cubemap;
        }

        Ok(())
    }

    pub fn load_panorama_hdr(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &Path,
    ) -> anyhow::Result<()> {
        let reader = ImageReader::open(path)
            .with_context(|| format!("打开 HDR 全景图 ({})", path.display()))?;
        let dyn_img = reader
            .with_guessed_format()
            .context("无法识别 HDR 全景图的文件格式")?
            .decode()
            .with_context(|| format!("读取 HDR 全景图 ({})", path.display()))?;

        let rgb = match dyn_img {
            DynamicImage::ImageRgb32F(img) => img,
            other => other.into_rgb32f(),
        };

        Self::upload_panorama_texture(device, queue, rgb, &self.sampler, &self.panorama_layout).map(
            |resources| {
                self.panorama = Some(resources);
                if matches!(self.mode, SkyboxMode::None) {
                    self.mode = SkyboxMode::Panorama;
                }
            },
        )
    }

    fn upload_panorama_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: Rgb32FImage,
        sampler: &wgpu::Sampler,
        layout: &wgpu::BindGroupLayout,
    ) -> anyhow::Result<PanoramaResources> {
        let width = image.width();
        let height = image.height();

        if width == 0 || height == 0 {
            return Err(anyhow!("HDR 全景图的尺寸不能为空"));
        }

        let mut data = Vec::with_capacity((width * height * 4) as usize);
        for pixel in image.pixels() {
            data.push(f16::from_f32(pixel[0]).to_bits());
            data.push(f16::from_f32(pixel[1]).to_bits());
            data.push(f16::from_f32(pixel[2]).to_bits());
            data.push(f16::from_f32(1.0).to_bits());
        }

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.playground.skybox.panorama_texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            cast_slice(&data),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8 * width),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("render.playground.skybox.panorama_view"),
            dimension: Some(wgpu::TextureViewDimension::D2),
            ..Default::default()
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.skybox.panorama_bind_group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });

        Ok(PanoramaResources {
            _texture: texture,
            _view: view,
            bind_group,
        })
    }

    pub fn set_mode(&mut self, mode: SkyboxMode) -> SkyboxMode {
        let applied = match mode {
            SkyboxMode::Cubemap => {
                if self.cube.is_some() {
                    SkyboxMode::Cubemap
                } else if self.panorama.is_some() {
                    SkyboxMode::Panorama
                } else {
                    SkyboxMode::None
                }
            }
            SkyboxMode::Panorama => {
                if self.panorama.is_some() {
                    SkyboxMode::Panorama
                } else if self.cube.is_some() {
                    SkyboxMode::Cubemap
                } else {
                    SkyboxMode::None
                }
            }
            SkyboxMode::None => SkyboxMode::None,
        };
        self.mode = applied;
        applied
    }

    pub fn mode(&self) -> SkyboxMode {
        self.mode
    }

    pub fn draw<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        camera_bind_group: &'a wgpu::BindGroup,
    ) {
        match self.mode {
            SkyboxMode::Cubemap => {
                if let Some(resources) = &self.cube {
                    pass.set_pipeline(&self.cube_pipeline);
                    pass.set_bind_group(0, camera_bind_group, &[]);
                    pass.set_bind_group(1, &resources.bind_group, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
            SkyboxMode::Panorama => {
                if let Some(resources) = &self.panorama {
                    pass.set_pipeline(&self.panorama_pipeline);
                    pass.set_bind_group(0, camera_bind_group, &[]);
                    pass.set_bind_group(1, &resources.bind_group, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
            SkyboxMode::None => {}
        }
    }
}
