use std::{borrow::Cow, path::Path};

use anyhow::{Context, Result, anyhow};
use bytemuck::cast_slice;
use half::f16;
use image::{DynamicImage, ImageReader};

/// Skybox rendering mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkyboxMode {
    /// Skybox rendering disabled.
    None,
    /// Render from a cubemap texture.
    Cubemap,
    /// Render from an equirectangular HDR panorama.
    Equirectangular,
}

impl Default for SkyboxMode {
    fn default() -> Self {
        Self::None
    }
}

/// Renderer responsible for drawing skyboxes using either cubemap or equirectangular sources.
pub struct SkyboxRenderer {
    cubemap_pipeline: wgpu::RenderPipeline,
    cubemap_layout: wgpu::BindGroupLayout,
    equirect_pipeline: wgpu::RenderPipeline,
    equirect_layout: wgpu::BindGroupLayout,
    cubemap: Option<SkyboxCubemap>,
    equirect: Option<SkyboxEquirect>,
    mode: SkyboxMode,
}

struct SkyboxCubemap {
    _texture: wgpu::Texture,
    _view: wgpu::TextureView,
    _sampler: wgpu::Sampler,
    bind_group: wgpu::BindGroup,
    _size: (u32, u32),
    description: Option<String>,
}

struct SkyboxEquirect {
    _texture: wgpu::Texture,
    _view: wgpu::TextureView,
    _sampler: wgpu::Sampler,
    bind_group: wgpu::BindGroup,
    _size: (u32, u32),
    description: Option<String>,
}

impl SkyboxRenderer {
    /// Create a new skybox renderer with pipelines prepared for cubemap and equirectangular sampling.
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        camera_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.playground.skybox_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/skybox.wgsl").into()),
        });

        let cubemap_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.playground.skybox.cubemap_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::Cube,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let equirect_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.playground.skybox.equirect_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let cubemap_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("render.playground.skybox.cubemap_pipeline_layout"),
                bind_group_layouts: &[camera_layout, &cubemap_layout],
                push_constant_ranges: &[],
            });

        let equirect_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("render.playground.skybox.equirect_pipeline_layout"),
                bind_group_layouts: &[camera_layout, &equirect_layout],
                push_constant_ranges: &[],
            });

        let vertex_state = wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_fullscreen"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        };

        let primitive_state = wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        };

        let depth_state = Some(wgpu::DepthStencilState {
            format: depth_format,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        });

        let cubemap_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.playground.skybox.cubemap_pipeline"),
            layout: Some(&cubemap_pipeline_layout),
            vertex: vertex_state.clone(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_cubemap"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: primitive_state,
            depth_stencil: depth_state.clone(),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let equirect_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.playground.skybox.equirect_pipeline"),
            layout: Some(&equirect_pipeline_layout),
            vertex: vertex_state,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_equirectangular"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: primitive_state,
            depth_stencil: depth_state,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        Self {
            cubemap_pipeline,
            cubemap_layout,
            equirect_pipeline,
            equirect_layout,
            cubemap: None,
            equirect: None,
            mode: SkyboxMode::None,
        }
    }

    /// Returns the currently active mode.
    pub fn mode(&self) -> SkyboxMode {
        self.mode
    }

    /// Enables or disables rendering mode, clamping to available resources.
    pub fn set_mode(&mut self, mode: SkyboxMode) -> SkyboxMode {
        self.mode = match mode {
            SkyboxMode::Cubemap if self.cubemap.is_some() => SkyboxMode::Cubemap,
            SkyboxMode::Equirectangular if self.equirect.is_some() => SkyboxMode::Equirectangular,
            _ => SkyboxMode::None,
        };
        self.mode
    }

    /// Remove loaded skybox textures and disable rendering.
    pub fn clear(&mut self) {
        self.cubemap = None;
        self.equirect = None;
        self.mode = SkyboxMode::None;
    }

    /// Returns true if a cubemap texture is available.
    pub fn has_cubemap(&self) -> bool {
        self.cubemap.is_some()
    }

    /// Returns true if an equirectangular texture is available.
    pub fn has_equirectangular(&self) -> bool {
        self.equirect.is_some()
    }

    /// Draw the skybox into the current render pass.
    pub fn draw<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        camera_bind_group: &'a wgpu::BindGroup,
    ) {
        match self.mode {
            SkyboxMode::Cubemap => {
                if let Some(cubemap) = &self.cubemap {
                    pass.set_pipeline(&self.cubemap_pipeline);
                    pass.set_bind_group(0, camera_bind_group, &[]);
                    pass.set_bind_group(1, &cubemap.bind_group, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
            SkyboxMode::Equirectangular => {
                if let Some(equirect) = &self.equirect {
                    pass.set_pipeline(&self.equirect_pipeline);
                    pass.set_bind_group(0, camera_bind_group, &[]);
                    pass.set_bind_group(1, &equirect.bind_group, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
            SkyboxMode::None => {}
        }
    }

    /// Load a cubemap skybox from the provided image files (order: +X, -X, +Y, -Y, +Z, -Z).
    pub fn load_cubemap_from_files(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        face_paths: [&Path; 6],
    ) -> Result<()> {
        let mut face_images = Vec::with_capacity(6);
        let mut target_size = None;
        for path in face_paths.iter() {
            let (width, height, data) = load_image_rgba8(path)
                .with_context(|| format!("无法加载 Cubemap 纹理：{}", path.display()))?;
            if let Some((w, h)) = target_size {
                if w != width || h != height {
                    return Err(anyhow!(
                        "Cubemap 面纹理尺寸不一致：期望 {}x{}，获得 {}x{} ({})",
                        w,
                        h,
                        width,
                        height,
                        path.display()
                    ));
                }
            } else {
                target_size = Some((width, height));
            }
            face_images.push(data);
        }
        if face_images.len() != 6 {
            return Err(anyhow!(
                "Cubemap 需要 6 张纹理，当前为 {}",
                face_images.len()
            ));
        }
        let (width, height) = target_size.unwrap_or((0, 0));
        let face_refs = [
            face_images[0].as_slice(),
            face_images[1].as_slice(),
            face_images[2].as_slice(),
            face_images[3].as_slice(),
            face_images[4].as_slice(),
            face_images[5].as_slice(),
        ];
        let primary_description = Some(face_paths[0].display().to_string());
        self.load_cubemap_rgba8(device, queue, width, height, face_refs, primary_description)
    }

    /// Load a cubemap skybox from RGBA8 image data.
    pub fn load_cubemap_rgba8(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        faces: [&[u8]; 6],
        description: Option<String>,
    ) -> Result<()> {
        if width == 0 || height == 0 {
            return Err(anyhow!("Cubemap 尺寸必须大于 0"));
        }

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.playground.skybox.cubemap_texture"),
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

        for (layer, data) in faces.into_iter().enumerate() {
            write_texture_layer(
                queue,
                &texture,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                width,
                height,
                layer as u32,
                data,
            );
        }

        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("render.playground.skybox.cubemap_view"),
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..wgpu::TextureViewDescriptor::default()
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.playground.skybox.cubemap_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.skybox.cubemap_bind_group"),
            layout: &self.cubemap_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        self.cubemap = Some(SkyboxCubemap {
            _texture: texture,
            _view: view,
            _sampler: sampler,
            bind_group,
            _size: (width, height),
            description,
        });
        self.mode = SkyboxMode::Cubemap;
        Ok(())
    }

    /// Load an equirectangular panorama from an image file. HDR (`.hdr`) and LDR formats are supported.
    pub fn load_equirectangular_from_file(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &Path,
    ) -> Result<()> {
        let reader = ImageReader::open(path)
            .with_context(|| format!("无法打开全景图纹理：{}", path.display()))?
            .with_guessed_format()
            .with_context(|| format!("无法识别全景图格式：{}", path.display()))?;
        let image = reader
            .decode()
            .with_context(|| format!("无法解码全景图纹理：{}", path.display()))?
            .into_rgba32f();
        let width = image.width();
        let height = image.height();
        let data = image.into_raw();
        self.load_equirectangular_rgba32f(
            device,
            queue,
            width,
            height,
            &data,
            Some(path.display().to_string()),
        )
    }

    /// Load an equirectangular panorama from RGBA32F (linear) data.
    pub fn load_equirectangular_rgba32f(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        data: &[f32],
        description: Option<String>,
    ) -> Result<()> {
        if width == 0 || height == 0 {
            return Err(anyhow!("全景图尺寸必须大于 0"));
        }
        if data.len() != (width as usize) * (height as usize) * 4 {
            return Err(anyhow!(
                "全景图数据长度不匹配：期望 {}，实际 {}",
                (width as usize) * (height as usize) * 4,
                data.len()
            ));
        }

        let mut converted = Vec::with_capacity(data.len());
        for value in data {
            converted.push(f16::from_f32(*value).to_bits());
        }

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.playground.skybox.equirect_texture"),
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

        write_texture_layer(
            queue,
            &texture,
            wgpu::TextureFormat::Rgba16Float,
            width,
            height,
            0,
            cast_slice(converted.as_slice()),
        );

        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("render.playground.skybox.equirect_view"),
            ..wgpu::TextureViewDescriptor::default()
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.playground.skybox.equirect_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.skybox.equirect_bind_group"),
            layout: &self.equirect_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        self.equirect = Some(SkyboxEquirect {
            _texture: texture,
            _view: view,
            _sampler: sampler,
            bind_group,
            _size: (width, height),
            description,
        });
        self.mode = SkyboxMode::Equirectangular;
        Ok(())
    }

    /// Source description for the currently loaded cubemap (if any).
    pub fn cubemap_label(&self) -> Option<&str> {
        self.cubemap.as_ref().and_then(|c| c.description.as_deref())
    }

    /// Source description for the currently loaded equirectangular panorama (if any).
    pub fn equirect_label(&self) -> Option<&str> {
        self.equirect
            .as_ref()
            .and_then(|c| c.description.as_deref())
    }
}

fn write_texture_layer(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    layer: u32,
    data: &[u8],
) {
    let bytes_per_pixel = match format {
        wgpu::TextureFormat::Rgba8Unorm
        | wgpu::TextureFormat::Rgba8UnormSrgb
        | wgpu::TextureFormat::Bgra8Unorm
        | wgpu::TextureFormat::Bgra8UnormSrgb => 4,
        wgpu::TextureFormat::Rgba16Float => 8,
        wgpu::TextureFormat::Rgba32Float => 16,
        other => panic!("unsupported skybox texture format: {other:?}"),
    };

    let row_bytes = (width as usize) * bytes_per_pixel;
    let aligned_row_bytes = (row_bytes + (wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize - 1))
        & !(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize - 1);

    let upload: Cow<[u8]>;
    let bytes_per_row;
    if aligned_row_bytes == row_bytes {
        upload = Cow::Borrowed(data);
        bytes_per_row = row_bytes as u32;
    } else {
        let mut padded = vec![0u8; aligned_row_bytes * height as usize];
        for row in 0..height as usize {
            let src_start = row * row_bytes;
            let dst_start = row * aligned_row_bytes;
            padded[dst_start..dst_start + row_bytes]
                .copy_from_slice(&data[src_start..src_start + row_bytes]);
        }
        upload = Cow::Owned(padded);
        bytes_per_row = aligned_row_bytes as u32;
    }

    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        upload.as_ref(),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(bytes_per_row),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

fn load_image_rgba8(path: &Path) -> Result<(u32, u32, Vec<u8>)> {
    let image = ImageReader::open(path)
        .with_context(|| format!("无法打开纹理文件：{}", path.display()))?
        .decode()
        .with_context(|| format!("无法解码纹理：{}", path.display()))?;
    Ok(convert_image_to_rgba8(image))
}

fn convert_image_to_rgba8(image: DynamicImage) -> (u32, u32, Vec<u8>) {
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    (width, height, rgba.into_raw())
}
