use std::{borrow::Cow, f32::consts::PI, mem::size_of, num::NonZeroU64, path::Path};

use anyhow::{Context, Result, anyhow};
use bytemuck::{Pod, Zeroable, bytes_of, cast_slice};
use half::f16;
use image::{DynamicImage, ImageReader, Rgba, RgbaImage};

/// Cubemap 面的固定顺序，与 shader 中的采样约定保持一致。
pub const SKYBOX_CUBEMAP_FACE_NAMES: [&str; 6] = [
    "positive_x",
    "negative_x",
    "positive_y",
    "negative_y",
    "positive_z",
    "negative_z",
];

/// 投影参数：可调节全景贴图的中心（偏航/俯仰）与缩放。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyboxProjectionSettings {
    /// 偏航/俯仰偏移（单位：弧度）。
    pub projection_center: [f32; 2],
    /// 水平/垂直覆盖比例，默认为 1.0 即 360° × 180°。
    pub projection_size: [f32; 2],
}

impl Default for SkyboxProjectionSettings {
    fn default() -> Self {
        Self {
            projection_center: [0.0, 0.0],
            projection_size: [1.0, 1.0],
        }
    }
}

impl SkyboxProjectionSettings {
    const MIN_SIZE: f32 = 1.0e-3;

    /// 以中心与尺寸构造，并执行最小尺寸约束。
    pub fn new(center: [f32; 2], size: [f32; 2]) -> Self {
        let mut settings = Self {
            projection_center: center,
            projection_size: size,
        };
        settings.sanitize_size();
        settings
    }

    /// 返回归一化后的设置（保证 size 分量有效）。
    pub fn sanitized(self) -> Self {
        let mut settings = self;
        settings.sanitize_size();
        settings
    }

    /// 将方向向量映射为 equirect UV（0..1）。
    pub fn direction_to_uv(&self, direction: [f32; 3]) -> [f32; 2] {
        let dir = normalize(direction);
        let yaw = dir[2].atan2(dir[0]);
        let pitch = dir[1].clamp(-1.0, 1.0).asin();
        let yaw_scaled = (yaw - self.projection_center[0]) / self.projection_size[0];
        let pitch_scaled = (pitch - self.projection_center[1]) / self.projection_size[1];
        let raw_u = yaw_scaled / (2.0 * PI) + 0.5;
        let mut wrapped_u = raw_u - raw_u.floor();
        if wrapped_u < 0.0 {
            wrapped_u += 1.0;
        }
        let raw_v = pitch_scaled / PI + 0.5;
        let flipped_v = (1.0 - raw_v.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        [wrapped_u, flipped_v]
    }

    /// 将 equirect UV 还原为方向向量。
    pub fn uv_to_direction(&self, uv: [f32; 2]) -> [f32; 3] {
        let yaw_adjusted = (uv[0] - 0.5) * 2.0 * PI;
        let yaw = yaw_adjusted * self.projection_size[0] + self.projection_center[0];
        let v = (1.0 - uv[1]).clamp(0.0, 1.0);
        let pitch_adjusted = (v - 0.5) * PI;
        let pitch = pitch_adjusted * self.projection_size[1] + self.projection_center[1];
        let cos_pitch = pitch.cos();
        let x = cos_pitch * yaw.cos();
        let y = pitch.sin();
        let z = cos_pitch * yaw.sin();
        normalize([x, y, z])
    }

    fn sanitize_size(&mut self) {
        for axis in &mut self.projection_size {
            if axis.abs() < Self::MIN_SIZE {
                *axis = if *axis >= 0.0 {
                    Self::MIN_SIZE
                } else {
                    -Self::MIN_SIZE
                };
            }
        }
    }

    fn to_uniform(&self) -> SkyboxProjectionUniform {
        SkyboxProjectionUniform {
            center: self.projection_center,
            size: self.projection_size,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Zeroable, Pod)]
struct SkyboxProjectionUniform {
    center: [f32; 2],
    size: [f32; 2],
}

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

/// Skybox 渲染器：同时支持 Cubemap 与 Equirectangular 来源，并允许自定义投影。
pub struct SkyboxRenderer {
    cubemap_pipeline: wgpu::RenderPipeline,
    cubemap_layout: wgpu::BindGroupLayout,
    equirect_pipeline: wgpu::RenderPipeline,
    equirect_layout: wgpu::BindGroupLayout,
    cubemap: Option<SkyboxCubemap>,
    equirect: Option<SkyboxEquirect>,
    mode: SkyboxMode,
    projection: SkyboxProjectionSettings,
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
    projection_buffer: wgpu::Buffer,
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
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            size_of::<SkyboxProjectionUniform>() as u64
                        ),
                    },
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
            projection: SkyboxProjectionSettings::default().sanitized(),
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

    /// 获取当前的投影设置，便于界面显示或序列化。
    pub fn projection_settings(&self) -> SkyboxProjectionSettings {
        self.projection
    }

    /// 更新投影设置并同步到 GPU，返回实际生效的配置。
    pub fn set_projection_settings(
        &mut self,
        queue: &wgpu::Queue,
        settings: SkyboxProjectionSettings,
    ) -> SkyboxProjectionSettings {
        self.projection = settings.sanitized();
        if let Some(equirect) = &self.equirect {
            write_projection_uniform(queue, &equirect.projection_buffer, self.projection);
        }
        self.projection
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

        let projection_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.playground.skybox.equirect_projection"),
            size: size_of::<SkyboxProjectionUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        write_projection_uniform(queue, &projection_buffer, self.projection);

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
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: projection_buffer.as_entire_binding(),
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
            projection_buffer,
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

fn write_projection_uniform(
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    settings: SkyboxProjectionSettings,
) {
    let uniform = settings.sanitized().to_uniform();
    queue.write_buffer(buffer, 0, bytes_of(&uniform));
}

/// 将 equirect 全景图转换为六张 Cubemap 贴图（RGBA8）。
pub fn equirectangular_to_cubemap_rgba8(
    panorama: &RgbaImage,
    face_size: u32,
    settings: SkyboxProjectionSettings,
) -> [RgbaImage; 6] {
    assert!(face_size > 0, "face_size must be greater than zero");
    let sanitized = settings.sanitized();
    let mut faces: [RgbaImage; 6] = std::array::from_fn(|_| RgbaImage::new(face_size, face_size));
    for (face_index, face_image) in faces.iter_mut().enumerate() {
        for y in 0..face_size {
            for x in 0..face_size {
                let u = (x as f32 + 0.5) / face_size as f32;
                let v = (y as f32 + 0.5) / face_size as f32;
                let direction = face_uv_to_direction(face_index, u, v);
                let uv = sanitized.direction_to_uv(direction);
                let color = sample_equirect_rgba(panorama, uv);
                face_image.put_pixel(x, y, Rgba(color));
            }
        }
    }
    faces
}

/// 将六张 Cubemap（RGBA8）重新投影为 equirect 全景图。
pub fn cubemap_to_equirectangular_rgba8(
    faces: [&RgbaImage; 6],
    width: u32,
    height: u32,
    settings: SkyboxProjectionSettings,
) -> RgbaImage {
    assert!(width > 0 && height > 0, "panorama size must be positive");
    let sanitized = settings.sanitized();
    let mut panorama = RgbaImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let uv = [
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            ];
            let direction = sanitized.uv_to_direction(uv);
            let (face_index, face_u, face_v) = direction_to_face_uv(direction);
            let color = sample_cubemap_rgba(faces[face_index], face_u, face_v);
            panorama.put_pixel(x, y, Rgba(color));
        }
    }
    panorama
}

/// 使用浮点 HDR 数据执行 Cubemap → Equirect 投影。
pub fn cubemap_to_equirectangular_hdr(
    faces: [&[f32]; 6],
    face_size: u32,
    width: u32,
    height: u32,
    settings: SkyboxProjectionSettings,
) -> Vec<f32> {
    assert!(
        face_size > 0 && width > 0 && height > 0,
        "image dimensions must be positive"
    );
    for (index, face) in faces.iter().enumerate() {
        let expected = (face_size * face_size * 3) as usize;
        assert!(
            face.len() == expected,
            "face {index} has invalid length: {} vs {expected}",
            face.len()
        );
    }
    let sanitized = settings.sanitized();
    let mut panorama = vec![0.0f32; (width * height * 3) as usize];
    for y in 0..height {
        for x in 0..width {
            let uv = [
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            ];
            let direction = sanitized.uv_to_direction(uv);
            let (face_index, face_u, face_v) = direction_to_face_uv(direction);
            let sample = sample_cubemap_rgb32f(faces[face_index], face_size, face_u, face_v);
            let offset = ((y * width + x) * 3) as usize;
            panorama[offset..offset + 3].copy_from_slice(&sample);
        }
    }
    panorama
}

#[inline]
fn normalize(direction: [f32; 3]) -> [f32; 3] {
    let len_sq =
        direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2];
    if len_sq > 1.0e-12 {
        let inv_len = len_sq.sqrt().recip();
        [
            direction[0] * inv_len,
            direction[1] * inv_len,
            direction[2] * inv_len,
        ]
    } else {
        [0.0, 0.0, 0.0]
    }
}

fn face_uv_to_direction(face_index: usize, u: f32, v: f32) -> [f32; 3] {
    let a = 2.0 * u - 1.0;
    let b = 2.0 * v - 1.0;
    let direction = match face_index {
        0 => [1.0, -b, -a],
        1 => [-1.0, -b, a],
        2 => [a, 1.0, b],
        3 => [a, -1.0, -b],
        4 => [a, -b, 1.0],
        5 => [-a, -b, -1.0],
        _ => panic!("invalid cubemap face index: {face_index}"),
    };
    normalize(direction)
}

fn direction_to_face_uv(direction: [f32; 3]) -> (usize, f32, f32) {
    let dir = normalize(direction);
    let abs_x = dir[0].abs();
    let abs_y = dir[1].abs();
    let abs_z = dir[2].abs();

    if abs_x < 1.0e-6 && abs_y < 1.0e-6 && abs_z < 1.0e-6 {
        return (4, 0.5, 0.5);
    }

    let (face, u, v) = if abs_x >= abs_y && abs_x >= abs_z {
        if dir[0] > 0.0 {
            (0usize, -dir[2] / abs_x, -dir[1] / abs_x)
        } else {
            (1usize, dir[2] / abs_x, -dir[1] / abs_x)
        }
    } else if abs_y >= abs_x && abs_y >= abs_z {
        if dir[1] > 0.0 {
            (2usize, dir[0] / abs_y, dir[2] / abs_y)
        } else {
            (3usize, dir[0] / abs_y, -dir[2] / abs_y)
        }
    } else if dir[2] > 0.0 {
        (4usize, dir[0] / abs_z, -dir[1] / abs_z)
    } else {
        (5usize, -dir[0] / abs_z, -dir[1] / abs_z)
    };

    let u = (u + 1.0) * 0.5;
    let v = (v + 1.0) * 0.5;
    (face, u.clamp(0.0, 1.0), v.clamp(0.0, 1.0))
}

fn sample_equirect_rgba(image: &RgbaImage, uv: [f32; 2]) -> [u8; 4] {
    let width = image.width().max(1);
    let height = image.height().max(1);
    let mut fx = uv[0] - uv[0].floor();
    if fx < 0.0 {
        fx += 1.0;
    }
    let fy = uv[1].clamp(0.0, 1.0);
    let x = ((fx * width as f32).floor() as u32).min(width - 1);
    let y = ((fy * height as f32).floor() as u32).min(height - 1);
    image.get_pixel(x, y).0
}

fn sample_cubemap_rgba(face: &RgbaImage, u: f32, v: f32) -> [u8; 4] {
    let width = face.width().max(1);
    let height = face.height().max(1);
    let fx = u.clamp(0.0, 1.0);
    let fy = v.clamp(0.0, 1.0);
    let x = ((fx * width as f32).floor() as u32).min(width - 1);
    let y = ((fy * height as f32).floor() as u32).min(height - 1);
    face.get_pixel(x, y).0
}

fn sample_cubemap_rgb32f(face: &[f32], face_size: u32, u: f32, v: f32) -> [f32; 3] {
    let width = face_size.max(1);
    let fx = u.clamp(0.0, 1.0 - f32::EPSILON);
    let fy = v.clamp(0.0, 1.0 - f32::EPSILON);
    let x = (fx * width as f32).floor() as u32;
    let y = (fy * width as f32).floor() as u32;
    let idx = ((y * width + x) * 3) as usize;
    [face[idx], face[idx + 1], face[idx + 2]]
}
