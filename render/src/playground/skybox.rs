use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow};
use bytemuck::cast_slice;
use half::f16;
use image::ImageDecoder;
use image::codecs::hdr::HdrDecoder;

/// Skybox resources supporting either cubemap or equirectangular HDR textures.
pub struct SkyboxRenderer {
    cube_pipeline: wgpu::RenderPipeline,
    cube_bind_group_layout: wgpu::BindGroupLayout,
    equirect_pipeline: wgpu::RenderPipeline,
    equirect_bind_group_layout: wgpu::BindGroupLayout,
    cube_sampler: wgpu::Sampler,
    equirect_sampler: wgpu::Sampler,
    current: Option<SkyboxTexture>,
}

struct CubeSkybox {
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

struct EquirectSkybox {
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

enum SkyboxTexture {
    Cube(CubeSkybox),
    Equirect(EquirectSkybox),
}

impl SkyboxRenderer {
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        camera_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let cube_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.playground.skybox_cube_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/skybox_cube.wgsl").into()),
        });

        let equirect_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.playground.skybox_equirect_shader"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../shaders/skybox_equirect.wgsl").into(),
            ),
        });

        let cube_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.playground.skybox_cube_bind_group_layout"),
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

        let equirect_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.playground.skybox_equirect_bind_group_layout"),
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

        let cube_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.playground.skybox_cube_pipeline_layout"),
            bind_group_layouts: &[camera_layout, &cube_bind_group_layout],
            push_constant_ranges: &[],
        });

        let cube_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.playground.skybox_cube_pipeline"),
            layout: Some(&cube_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &cube_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &cube_shader,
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
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let equirect_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("render.playground.skybox_equirect_pipeline_layout"),
                bind_group_layouts: &[camera_layout, &equirect_bind_group_layout],
                push_constant_ranges: &[],
            });

        let equirect_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.playground.skybox_equirect_pipeline"),
            layout: Some(&equirect_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &equirect_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &equirect_shader,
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
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let cube_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.playground.skybox_cube_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            lod_min_clamp: 0.0,
            lod_max_clamp: 32.0,
            compare: None,
            anisotropy_clamp: 16,
            border_color: None,
        });

        let equirect_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.playground.skybox_equirect_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            lod_min_clamp: 0.0,
            lod_max_clamp: 32.0,
            compare: None,
            anisotropy_clamp: 16,
            border_color: None,
        });

        Self {
            cube_pipeline,
            cube_bind_group_layout,
            equirect_pipeline,
            equirect_bind_group_layout,
            cube_sampler,
            equirect_sampler,
            current: None,
        }
    }

    pub fn clear(&mut self) {
        self.current = None;
    }

    pub fn load_cubemap<P: AsRef<Path>>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        faces: [P; 6],
    ) -> Result<()> {
        let paths: [PathBuf; 6] = faces.map(|p| p.as_ref().to_path_buf());
        let mut decoded = Vec::with_capacity(6);
        let mut face_dimensions = None;
        for path in &paths {
            let image = image::open(path)
                .with_context(|| format!("无法打开立方体贴图纹理: {}", path.display()))?;
            let rgba = image.to_rgba8();
            let width = rgba.width();
            let height = rgba.height();
            if width != height {
                return Err(anyhow!("立方体贴图的每个面必须是方形纹理"));
            }
            if let Some((w, h)) = face_dimensions {
                if w != width || h != height {
                    return Err(anyhow!("立方体贴图的所有面必须具有相同尺寸"));
                }
            } else {
                face_dimensions = Some((width, height));
            }
            decoded.push(rgba.into_raw());
        }

        let (face_width, face_height) =
            face_dimensions.ok_or_else(|| anyhow!("缺少立方体贴图数据"))?;

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.playground.skybox_cube_texture"),
            size: wgpu::Extent3d {
                width: face_width,
                height: face_height,
                depth_or_array_layers: 6,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        for (index, data) in decoded.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: index as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * face_width),
                    rows_per_image: Some(face_height),
                },
                wgpu::Extent3d {
                    width: face_width,
                    height: face_height,
                    depth_or_array_layers: 1,
                },
            );
        }

        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("render.playground.skybox_cube_view"),
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.skybox_cube_bind_group"),
            layout: &self.cube_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Sampler(&self.cube_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });

        self.current = Some(SkyboxTexture::Cube(CubeSkybox {
            _texture: texture,
            bind_group,
        }));
        Ok(())
    }

    pub fn load_equirect<P: AsRef<Path>>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: P,
    ) -> Result<()> {
        let path = path.as_ref();
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let (format, data, width, height) = if extension == "hdr" {
            Self::load_hdr_texture(path)?
        } else {
            let image = image::open(path)
                .with_context(|| format!("无法打开全景纹理: {}", path.display()))?;
            let rgba = image.to_rgba8();
            (
                wgpu::TextureFormat::Rgba8UnormSrgb,
                rgba.into_raw(),
                image.width(),
                image.height(),
            )
        };

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.playground.skybox_equirect_texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let bytes_per_row = match format {
            wgpu::TextureFormat::Rgba16Float => width * 8,
            wgpu::TextureFormat::Rgba8UnormSrgb => width * 4,
            _ => unreachable!("不支持的天空盒纹理格式"),
        };

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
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

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.skybox_equirect_bind_group"),
            layout: &self.equirect_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Sampler(&self.equirect_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });

        self.current = Some(SkyboxTexture::Equirect(EquirectSkybox {
            _texture: texture,
            bind_group,
        }));
        Ok(())
    }

    fn load_hdr_texture(path: &Path) -> Result<(wgpu::TextureFormat, Vec<u8>, u32, u32)> {
        let file =
            File::open(path).with_context(|| format!("无法打开 HDR 贴图: {}", path.display()))?;
        let decoder = HdrDecoder::new(BufReader::new(file))
            .with_context(|| format!("解析 HDR 贴图失败: {}", path.display()))?;
        let metadata = decoder.metadata();
        let width = metadata.width;
        let height = metadata.height;
        let mut buffer =
            vec![0u8; width as usize * height as usize * 3 * std::mem::size_of::<f32>()];
        decoder
            .read_image(&mut buffer)
            .with_context(|| format!("读取 HDR 贴图数据失败: {}", path.display()))?;

        let floats: &[f32] = cast_slice(&buffer);
        let mut converted = Vec::with_capacity(width as usize * height as usize * 4 * 2);
        for chunk in floats.chunks_exact(3) {
            for &channel in chunk {
                converted.extend_from_slice(&f16::from_f32(channel).to_bits().to_le_bytes());
            }
            converted.extend_from_slice(&f16::from_f32(1.0).to_bits().to_le_bytes());
        }

        Ok((wgpu::TextureFormat::Rgba16Float, converted, width, height))
    }

    pub fn draw<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        camera_bind_group: &'a wgpu::BindGroup,
    ) {
        match &self.current {
            Some(SkyboxTexture::Cube(cube)) => {
                pass.set_pipeline(&self.cube_pipeline);
                pass.set_bind_group(0, camera_bind_group, &[]);
                pass.set_bind_group(1, &cube.bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            Some(SkyboxTexture::Equirect(eq)) => {
                pass.set_pipeline(&self.equirect_pipeline);
                pass.set_bind_group(0, camera_bind_group, &[]);
                pass.set_bind_group(1, &eq.bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            None => {}
        }
    }
}
