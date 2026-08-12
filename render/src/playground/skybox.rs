use std::{
    borrow::Cow,
    f32::consts::PI,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow};
use bytemuck::{bytes_of, cast_slice};
use half::f16;
use image::{DynamicImage, ImageReader};
use log::warn;
use math::core::{Mat4, Quat, Vec3};
use wgpu::util::DeviceExt;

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

const DEFAULT_DOME_RADIUS: f32 = 500.0;

/// Skybox mesh rendering mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkyboxMeshMode {
    /// Render a procedurally generated full sphere to guarantee complete coverage.
    FullSphere,
    /// Render the authored EnviroDome mesh layered on top of the full sphere for better ground parallax.
    EnviroDome,
    /// Render a unit cube, useful for visualizing cubemap faces directly.
    Cube,
}

impl Default for SkyboxMeshMode {
    fn default() -> Self {
        Self::FullSphere
    }
}

/// Renderer responsible for drawing skyboxes using either cubemap or equirectangular sources.
///
/// 新增的 `SkyboxProjectionSettings` 用于描述类似 UE5 HDRIBackdrop 中
/// 的投影中心（Projection Center）与尺寸（Size），并额外提供旋转修正，
/// 方便在程序化贴图或真实 HDRI 中校准地平线与整体朝向。
pub struct SkyboxRenderer {
    cubemap_pipeline: wgpu::RenderPipeline,
    cubemap_layout: wgpu::BindGroupLayout,
    equirect_pipeline: wgpu::RenderPipeline,
    equirect_layout: wgpu::BindGroupLayout,
    params_bind_group: wgpu::BindGroup,
    params_buffer: wgpu::Buffer,
    cubemap: Option<SkyboxCubemap>,
    equirect: Option<SkyboxEquirect>,
    mode: SkyboxMode,
    projection: SkyboxProjectionSettings,
    sphere_mesh: SkyboxMesh,
    cube_mesh: SkyboxMesh,
    enviro_dome_mesh: Option<SkyboxMesh>,
    mesh_mode: SkyboxMeshMode,
    missing_enviro_warned: bool,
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

struct SkyboxMesh {
    vertex_buffer: wgpu::Buffer,
    index_buffer: Option<wgpu::Buffer>,
    index_count: u32,
    vertex_count: u32,
    index_format: Option<wgpu::IndexFormat>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SkyboxVertex {
    position: [f32; 3],
    uv: [f32; 2],
}

/// Skybox 投影参数，提供投影中心、尺寸以及旋转信息。
///
/// * `projection_center` —— 模拟 UE5 HDRIBackdrop 的 Projection Center，
///   控制天空盒方向向量在归一化前的平移（可理解为“观察原点”的微调）。
/// * `projection_size` —— 模拟 UE5 HDRIBackdrop 的 Size，控制方向向量的缩放，
///   可用于放大或缩小环境的透视感。
/// * `rotation` —— 额外补充的欧拉角（度），遵循 Yaw-Pitch-Roll (Y, X, Z) 顺序，
///   用于修正地平线倾斜等问题。
/// * `dome_radius` —— 对应 UE HDRIBackdrop 的 Size 数值，控制几何穹顶的实际半径。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyboxProjectionSettings {
    pub projection_center: Vec3,
    pub projection_size: Vec3,
    pub rotation: Vec3,
    pub dome_radius: f32,
}

impl Default for SkyboxProjectionSettings {
    fn default() -> Self {
        Self {
            projection_center: Vec3::ZERO,
            projection_size: Vec3::splat(1.0),
            rotation: Vec3::ZERO,
            dome_radius: DEFAULT_DOME_RADIUS,
        }
    }
}

impl SkyboxProjectionSettings {
    /// 以投影中心与尺寸创建新的设置，旋转默认为 0°。
    pub fn new(center: Vec3, size: Vec3) -> Self {
        Self {
            projection_center: center,
            projection_size: size,
            rotation: Vec3::ZERO,
            dome_radius: DEFAULT_DOME_RADIUS,
        }
    }

    /// 设置旋转（单位：度），并返回修改后的设置。
    pub fn with_rotation(mut self, rotation: Vec3) -> Self {
        self.rotation = rotation;
        self
    }

    /// 设置用于网格天空盒的半径（单位：与场景一致），并返回修改后的设置。
    pub fn with_dome_radius(mut self, radius: f32) -> Self {
        self.dome_radius = radius.max(1.0);
        self
    }

    /// 将当前设置转换为 GPU Uniform 所需的原始数据格式。
    fn to_raw(self) -> SkyboxParamsRaw {
        SkyboxParamsRaw::from_settings(&self)
    }

    /// 计算旋转矩阵（列主序），方便 CPU 与 GPU 保持一致行为。
    pub fn rotation_matrix(&self) -> Mat4 {
        let yaw = self.rotation.y.to_radians();
        let pitch = self.rotation.x.to_radians();
        let roll = self.rotation.z.to_radians();
        Quat::from_yaw_pitch_roll(yaw, pitch, roll).to_mat4()
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SkyboxParamsRaw {
    rotation: [[f32; 4]; 4],
    projection_center: [f32; 4],
    projection_size: [f32; 4],
}

impl SkyboxParamsRaw {
    fn from_settings(settings: &SkyboxProjectionSettings) -> Self {
        let rotation = settings.rotation_matrix().to_cols_array_2d();
        let center = settings.projection_center;
        let size = settings.projection_size;
        Self {
            rotation,
            projection_center: [center.x, center.y, center.z, 0.0],
            projection_size: [size.x, size.y, size.z, settings.dome_radius.max(1.0)],
        }
    }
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

        let params_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.playground.skybox.params_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(
                        std::mem::size_of::<SkyboxParamsRaw>() as u64,
                    ),
                },
                count: None,
            }],
        });

        let cubemap_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("render.playground.skybox.cubemap_pipeline_layout"),
                bind_group_layouts: &[
                    Some(camera_layout),
                    Some(&params_layout),
                    Some(&cubemap_layout),
                ],
                immediate_size: 0,
            });

        let equirect_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("render.playground.skybox.equirect_pipeline_layout"),
                bind_group_layouts: &[
                    Some(camera_layout),
                    Some(&params_layout),
                    Some(&equirect_layout),
                ],
                immediate_size: 0,
            });

        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkyboxVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 12,
                    shader_location: 1,
                },
            ],
        };

        let vertex_state = wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_skybox_mesh"),
            buffers: &[vertex_layout],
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
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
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
            multiview_mask: None,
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
            multiview_mask: None,
            cache: None,
        });

        let projection = SkyboxProjectionSettings::default();
        let params_raw = projection.to_raw();
        let params_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.skybox.params_buffer"),
            contents: bytes_of(&params_raw),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let params_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.skybox.params_bind_group"),
            layout: &params_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: params_buffer.as_entire_binding(),
            }],
        });

        let sphere_mesh = generate_sphere_skybox_mesh(device)
            .expect("failed to create procedural sphere skybox mesh");
        let cube_mesh = generate_cube_skybox_mesh(device)
            .expect("failed to create procedural cube skybox mesh");
        let enviro_dome_mesh = match load_enviro_dome_mesh(device) {
            Ok(mesh) => Some(mesh),
            Err(err) => {
                warn!("加载 EnviroDome 天空盒模型失败：{err}");
                None
            }
        };
        let mesh_mode = if enviro_dome_mesh.is_some() {
            SkyboxMeshMode::EnviroDome
        } else {
            SkyboxMeshMode::FullSphere
        };

        Self {
            cubemap_pipeline,
            cubemap_layout,
            equirect_pipeline,
            equirect_layout,
            params_bind_group,
            params_buffer,
            cubemap: None,
            equirect: None,
            mode: SkyboxMode::None,
            projection,
            sphere_mesh,
            cube_mesh,
            enviro_dome_mesh,
            mesh_mode,
            missing_enviro_warned: false,
        }
    }

    /// Returns the currently active mode.
    pub fn mode(&self) -> SkyboxMode {
        self.mode
    }

    /// 读取当前的投影参数配置。
    pub fn projection_settings(&self) -> SkyboxProjectionSettings {
        self.projection
    }

    /// 更新完整的投影参数，并立即写入 GPU Uniform 缓冲。
    pub fn set_projection_settings(
        &mut self,
        queue: &wgpu::Queue,
        settings: SkyboxProjectionSettings,
    ) {
        self.projection = settings;
        self.upload_projection(queue);
    }

    /// 单独设置投影中心（Projection Center）。
    pub fn set_projection_center(&mut self, queue: &wgpu::Queue, center: Vec3) {
        self.projection.projection_center = center;
        self.upload_projection(queue);
    }

    /// 单独设置尺寸（Size）。
    pub fn set_projection_size(&mut self, queue: &wgpu::Queue, size: Vec3) {
        self.projection.projection_size = size;
        self.upload_projection(queue);
    }

    /// 调整天空穹顶半径（Size），匹配 UE HDRIBackdrop 的 Size 行为。
    pub fn set_dome_radius(&mut self, queue: &wgpu::Queue, radius: f32) {
        self.projection.dome_radius = radius.max(1.0);
        self.upload_projection(queue);
    }

    /// 单独设置欧拉角旋转（Yaw-Pitch-Roll, 单位：度）。
    pub fn set_projection_rotation(&mut self, queue: &wgpu::Queue, rotation: Vec3) {
        self.projection.rotation = rotation;
        self.upload_projection(queue);
    }

    fn upload_projection(&self, queue: &wgpu::Queue) {
        let raw = self.projection.to_raw();
        queue.write_buffer(&self.params_buffer, 0, bytes_of(&raw));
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

    /// Current mesh mode.
    pub fn mesh_mode(&self) -> SkyboxMeshMode {
        self.mesh_mode
    }

    /// Set mesh mode, falling back to full sphere if the EnviroDome mesh is unavailable.
    pub fn set_mesh_mode(&mut self, mode: SkyboxMeshMode) -> SkyboxMeshMode {
        let previous = self.mesh_mode;
        self.mesh_mode = match mode {
            SkyboxMeshMode::EnviroDome => {
                if self.enviro_dome_mesh.is_some() {
                    self.missing_enviro_warned = false;
                    SkyboxMeshMode::EnviroDome
                } else {
                    if !self.missing_enviro_warned {
                        warn!("EnviroDome 网格尚未加载，天空盒渲染回退至整球模式");
                        self.missing_enviro_warned = true;
                    }
                    SkyboxMeshMode::FullSphere
                }
            }
            SkyboxMeshMode::FullSphere => {
                self.missing_enviro_warned = false;
                SkyboxMeshMode::FullSphere
            }
            SkyboxMeshMode::Cube => {
                self.missing_enviro_warned = false;
                SkyboxMeshMode::Cube
            }
        };
        previous
    }

    fn draw_geometry<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        match self.mesh_mode {
            SkyboxMeshMode::FullSphere => {
                self.draw_mesh(pass, &self.sphere_mesh);
            }
            SkyboxMeshMode::EnviroDome => {
                self.draw_mesh(pass, &self.sphere_mesh);
                if let Some(mesh) = &self.enviro_dome_mesh {
                    self.draw_mesh(pass, mesh);
                }
            }
            SkyboxMeshMode::Cube => {
                self.draw_mesh(pass, &self.cube_mesh);
            }
        }
    }

    fn draw_mesh<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, mesh: &'a SkyboxMesh) {
        pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
        if let Some(index_buffer) = &mesh.index_buffer {
            let format = mesh
                .index_format
                .expect("indexed mesh missing index format");
            pass.set_index_buffer(index_buffer.slice(..), format);
            pass.draw_indexed(0..mesh.index_count, 0, 0..1);
        } else {
            pass.draw(0..mesh.vertex_count, 0..1);
        }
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
                    pass.set_bind_group(1, &self.params_bind_group, &[]);
                    pass.set_bind_group(2, &cubemap.bind_group, &[]);
                    self.draw_geometry(pass);
                }
            }
            SkyboxMode::Equirectangular => {
                if let Some(equirect) = &self.equirect {
                    pass.set_pipeline(&self.equirect_pipeline);
                    pass.set_bind_group(0, camera_bind_group, &[]);
                    pass.set_bind_group(1, &self.params_bind_group, &[]);
                    pass.set_bind_group(2, &equirect.bind_group, &[]);
                    self.draw_geometry(pass);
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
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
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
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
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

fn generate_sphere_skybox_mesh(device: &wgpu::Device) -> Result<SkyboxMesh> {
    const LATITUDE_SEGMENTS: usize = 32;
    const LONGITUDE_SEGMENTS: usize = 64;

    if LATITUDE_SEGMENTS < 2 || LONGITUDE_SEGMENTS < 3 {
        return Err(anyhow!("天空盒球网格细分度必须至少为 2x3"));
    }

    let vertex_count = (LATITUDE_SEGMENTS + 1) * (LONGITUDE_SEGMENTS + 1);
    let mut vertices = Vec::with_capacity(vertex_count);

    for lat in 0..=LATITUDE_SEGMENTS {
        let v = lat as f32 / LATITUDE_SEGMENTS as f32;
        let theta = v * PI;
        let sin_theta = theta.sin();
        let cos_theta = theta.cos();

        for lon in 0..=LONGITUDE_SEGMENTS {
            let u = lon as f32 / LONGITUDE_SEGMENTS as f32;
            let phi = u * 2.0 * PI;
            let sin_phi = phi.sin();
            let cos_phi = phi.cos();

            let x = sin_theta * cos_phi;
            let y = cos_theta;
            let z = sin_theta * sin_phi;

            vertices.push(SkyboxVertex {
                position: [x, y, z],
                uv: [u, 1.0 - v],
            });
        }
    }

    let mut indices = Vec::with_capacity(LATITUDE_SEGMENTS * LONGITUDE_SEGMENTS * 6);
    let stride = LONGITUDE_SEGMENTS + 1;
    for lat in 0..LATITUDE_SEGMENTS {
        for lon in 0..LONGITUDE_SEGMENTS {
            let current = lat * stride + lon;
            let next = current + stride;
            indices.extend_from_slice(&[
                current as u32,
                next as u32,
                (current + 1) as u32,
                (current + 1) as u32,
                next as u32,
                (next + 1) as u32,
            ]);
        }
    }

    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.skybox.sphere.vertex_buffer"),
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });

    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.skybox.sphere.index_buffer"),
        contents: bytemuck::cast_slice(indices.as_slice()),
        usage: wgpu::BufferUsages::INDEX,
    });

    Ok(SkyboxMesh {
        vertex_buffer,
        index_buffer: Some(index_buffer),
        index_count: indices.len() as u32,
        vertex_count: vertices.len() as u32,
        index_format: Some(wgpu::IndexFormat::Uint32),
    })
}

fn generate_cube_skybox_mesh(device: &wgpu::Device) -> Result<SkyboxMesh> {
    const VERTICES: &[[f32; 3]] = &[
        // +X
        [1.0, -1.0, -1.0],
        [1.0, -1.0, 1.0],
        [1.0, 1.0, -1.0],
        [1.0, 1.0, 1.0],
        // -X
        [-1.0, -1.0, 1.0],
        [-1.0, -1.0, -1.0],
        [-1.0, 1.0, 1.0],
        [-1.0, 1.0, -1.0],
        // +Y
        [-1.0, 1.0, -1.0],
        [1.0, 1.0, -1.0],
        [-1.0, 1.0, 1.0],
        [1.0, 1.0, 1.0],
        // -Y
        [-1.0, -1.0, 1.0],
        [1.0, -1.0, 1.0],
        [-1.0, -1.0, -1.0],
        [1.0, -1.0, -1.0],
        // +Z
        [-1.0, -1.0, 1.0],
        [-1.0, 1.0, 1.0],
        [1.0, -1.0, 1.0],
        [1.0, 1.0, 1.0],
        // -Z
        [1.0, -1.0, -1.0],
        [1.0, 1.0, -1.0],
        [-1.0, -1.0, -1.0],
        [-1.0, 1.0, -1.0],
    ];

    const INDICES: &[u16] = &[
        0, 1, 2, 2, 1, 3, // +X
        4, 5, 6, 6, 5, 7, // -X
        8, 9, 10, 10, 9, 11, // +Y
        12, 13, 14, 14, 13, 15, // -Y
        16, 17, 18, 18, 17, 19, // +Z
        20, 21, 22, 22, 21, 23, // -Z
    ];

    let vertices: Vec<SkyboxVertex> = VERTICES
        .iter()
        .map(|position| SkyboxVertex {
            position: *position,
            uv: [0.0, 0.0],
        })
        .collect();

    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.skybox.cube.vertex_buffer"),
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });

    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.skybox.cube.index_buffer"),
        contents: bytemuck::cast_slice(INDICES),
        usage: wgpu::BufferUsages::INDEX,
    });

    Ok(SkyboxMesh {
        vertex_buffer,
        index_buffer: Some(index_buffer),
        index_count: INDICES.len() as u32,
        vertex_count: vertices.len() as u32,
        index_format: Some(wgpu::IndexFormat::Uint16),
    })
}

fn enviro_dome_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .join("arena/render_playground/assets/skybox/EnviroDome.glb")
}

fn load_enviro_dome_mesh(device: &wgpu::Device) -> Result<SkyboxMesh> {
    let path = enviro_dome_path();
    let (document, buffers, _images) = gltf::import(&path)
        .with_context(|| format!("无法加载 EnviroDome 模型：{}", path.display()))?;

    let mesh = document
        .meshes()
        .next()
        .context("EnviroDome 模型中未找到网格")?;
    let primitive = mesh
        .primitives()
        .next()
        .context("EnviroDome 模型中未找到 mesh primitive")?;

    let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));

    let positions: Vec<[f32; 3]> = reader
        .read_positions()
        .context("EnviroDome primitive 缺少 POSITION 属性")?
        .collect();

    let tex_coords: Vec<[f32; 2]> = reader
        .read_tex_coords(0)
        .map(|coords| coords.into_f32().collect())
        .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);

    let indices: Vec<u32> = reader
        .read_indices()
        .map(|indices| indices.into_u32().collect())
        .unwrap_or_else(|| (0..positions.len() as u32).collect());

    let vertices: Vec<SkyboxVertex> = positions
        .iter()
        .enumerate()
        .map(|(i, position)| SkyboxVertex {
            position: *position,
            uv: tex_coords.get(i).copied().unwrap_or([0.0, 0.0]),
        })
        .collect();

    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.skybox.enviro.vertex_buffer"),
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });

    let (index_buffer, index_count) = if indices.is_empty() {
        (None, vertices.len() as u32)
    } else {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.skybox.enviro.index_buffer"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        (Some(buffer), indices.len() as u32)
    };

    let index_format = if index_buffer.is_some() {
        Some(wgpu::IndexFormat::Uint32)
    } else {
        None
    };

    Ok(SkyboxMesh {
        vertex_buffer,
        index_buffer,
        index_count,
        vertex_count: vertices.len() as u32,
        index_format,
    })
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

#[cfg(test)]
mod tests {
    use super::SkyboxProjectionSettings;
    use anyhow::{Context, Result};
    use image::{ColorType, ImageBuffer, ImageReader, Rgb, Rgba, codecs::hdr::HdrEncoder};
    use math::core::{Mat4, Vec3};
    use std::{
        f32::consts::PI,
        fs,
        io::BufWriter,
        path::{Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    };

    /// 创建临时输出目录，路径格式：`$TMP/cell_skybox_xxx`。
    fn create_temp_output_dir(suffix: &str) -> Result<PathBuf> {
        let mut dir = std::env::temp_dir();
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        dir.push(format!("cell_skybox_{suffix}_{timestamp}"));
        fs::create_dir_all(&dir)
            .with_context(|| format!("无法创建临时输出目录：{}", dir.display()))?;
        Ok(dir)
    }

    fn asset_path(relative: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root")
            .join(relative)
    }

    fn generate_debug_cubemap(face_size: u32) -> [Vec<[f32; 4]>; 6] {
        let face_pixel_count = (face_size * face_size) as usize;
        let mut faces = std::array::from_fn(|_| vec![[0.0; 4]; face_pixel_count]);
        let colors = [
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
            [1.0, 1.0, 0.0, 1.0],
            [0.0, 1.0, 1.0, 1.0],
            [1.0, 0.0, 1.0, 1.0],
        ];

        for (face_index, face) in faces.iter_mut().enumerate() {
            for y in 0..face_size {
                for x in 0..face_size {
                    let idx = (y * face_size + x) as usize;
                    let t = (x as f32) / (face_size as f32 - 1.0).max(1.0);
                    let gradient = [
                        colors[face_index][0] * (0.5 + 0.5 * t),
                        colors[face_index][1] * (0.5 + 0.5 * (1.0 - t)),
                        colors[face_index][2],
                        1.0,
                    ];
                    face[idx] = gradient;
                }
            }
        }

        faces
    }

    fn write_cubemap_faces(
        dir: &Path,
        faces: &[Vec<[f32; 4]>; 6],
        face_size: u32,
    ) -> Result<[PathBuf; 6]> {
        let names = ["px", "nx", "py", "ny", "pz", "nz"];
        let mut paths: [PathBuf; 6] = std::array::from_fn(|_| PathBuf::new());

        for (face_index, name) in names.iter().enumerate() {
            let mut buffer = vec![0u8; (face_size * face_size * 4) as usize];
            for (pixel_index, color) in faces[face_index].iter().enumerate() {
                let offset = pixel_index * 4;
                buffer[offset] = (color[0].clamp(0.0, 1.0) * 255.0).round() as u8;
                buffer[offset + 1] = (color[1].clamp(0.0, 1.0) * 255.0).round() as u8;
                buffer[offset + 2] = (color[2].clamp(0.0, 1.0) * 255.0).round() as u8;
                buffer[offset + 3] = (color[3].clamp(0.0, 1.0) * 255.0).round() as u8;
            }

            let path = dir.join(format!("skybox_{name}.png"));
            image::save_buffer(&path, &buffer, face_size, face_size, ColorType::Rgba8)
                .with_context(|| format!("无法写入 Cubemap 面纹理：{}", path.display()))?;
            paths[face_index] = path;
        }

        Ok(paths)
    }

    fn write_hdr_image(path: &Path, width: u32, height: u32, data: &[[f32; 4]]) -> Result<()> {
        let file = fs::File::create(path)
            .with_context(|| format!("无法创建 HDR 文件：{}", path.display()))?;
        let mut writer = BufWriter::new(file);
        let rgb: Vec<Rgb<f32>> = data.iter().map(|c| Rgb([c[0], c[1], c[2]])).collect();
        let encoder = HdrEncoder::new(&mut writer);
        encoder
            .encode(&rgb, width as usize, height as usize)
            .with_context(|| format!("无法写入 HDR 数据：{}", path.display()))?;
        Ok(())
    }

    fn apply_projection_cpu(
        direction: Vec3,
        rotation: &Mat4,
        settings: &SkyboxProjectionSettings,
    ) -> Vec3 {
        let rotated = rotation.transform_vector3(direction);
        let shifted = Vec3::new(
            rotated.x + settings.projection_center.x,
            rotated.y + settings.projection_center.y,
            rotated.z + settings.projection_center.z,
        );
        let scaled = Vec3::new(
            shifted.x * settings.projection_size.x,
            shifted.y * settings.projection_size.y,
            shifted.z * settings.projection_size.z,
        );
        scaled.normalize_or_zero()
    }

    fn cubemap_direction_to_face(dir: Vec3) -> (usize, f32, f32) {
        let abs_x = dir.x.abs();
        let abs_y = dir.y.abs();
        let abs_z = dir.z.abs();

        if abs_x >= abs_y && abs_x >= abs_z {
            let ma = abs_x;
            if dir.x > 0.0 {
                (0, -dir.z / ma, dir.y / ma)
            } else {
                (1, dir.z / ma, dir.y / ma)
            }
        } else if abs_y >= abs_x && abs_y >= abs_z {
            let ma = abs_y;
            if dir.y > 0.0 {
                (2, dir.x / ma, -dir.z / ma)
            } else {
                (3, dir.x / ma, dir.z / ma)
            }
        } else {
            let ma = abs_z;
            if dir.z > 0.0 {
                (4, dir.x / ma, dir.y / ma)
            } else {
                (5, -dir.x / ma, dir.y / ma)
            }
        }
    }

    fn sample_cubemap(faces: &[Vec<[f32; 4]>; 6], face_size: u32, direction: Vec3) -> [f32; 4] {
        let dir = direction.normalize_or_zero();
        let (face_index, u, v) = cubemap_direction_to_face(dir);
        let tex_u = ((u + 1.0) * 0.5).clamp(0.0, 1.0);
        let tex_v = ((v + 1.0) * 0.5).clamp(0.0, 1.0);
        let x = (tex_u * (face_size as f32 - 1.0))
            .round()
            .clamp(0.0, (face_size - 1) as f32);
        let y = (tex_v * (face_size as f32 - 1.0))
            .round()
            .clamp(0.0, (face_size - 1) as f32);
        let idx = (y as u32 * face_size + x as u32) as usize;
        faces[face_index][idx]
    }

    fn direction_to_equirect_uv(direction: Vec3) -> (f32, f32) {
        let dir = direction.normalize_or_zero();
        let u = dir.z.atan2(dir.x) / (2.0 * PI) + 0.5;
        let v = dir.y.clamp(-1.0, 1.0).asin() / PI + 0.5;
        let wrapped_u = u.fract();
        let flipped_v = (1.0 - v).clamp(0.0, 1.0);
        (wrapped_u, flipped_v)
    }

    fn uv_to_direction(u: f32, v: f32) -> Vec3 {
        let theta = (u - 0.5) * 2.0 * PI;
        let phi = (0.5 - v) * PI;
        let cos_phi = phi.cos();
        let dir = Vec3::new(cos_phi * theta.cos(), phi.sin(), cos_phi * theta.sin());
        dir.normalize_or_zero()
    }

    fn sample_equirect(data: &[[f32; 4]], width: u32, height: u32, direction: Vec3) -> [f32; 4] {
        let (u, v) = direction_to_equirect_uv(direction);
        let x = (u * (width as f32 - 1.0))
            .round()
            .clamp(0.0, (width - 1) as f32);
        let y = (v * (height as f32 - 1.0))
            .round()
            .clamp(0.0, (height - 1) as f32);
        let idx = (y as u32 * width + x as u32) as usize;
        data[idx]
    }

    fn cubemap_to_panorama(
        faces: &[Vec<[f32; 4]>; 6],
        face_size: u32,
        width: u32,
        height: u32,
        settings: &SkyboxProjectionSettings,
    ) -> Vec<[f32; 4]> {
        let mut panorama = vec![[0.0; 4]; (width * height) as usize];
        let rotation = settings.rotation_matrix();
        for y in 0..height {
            for x in 0..width {
                let u = x as f32 / (width as f32 - 1.0);
                let v = y as f32 / (height as f32 - 1.0);
                let direction = uv_to_direction(u, v);
                let adjusted = apply_projection_cpu(direction, &rotation, settings);
                let color = sample_cubemap(faces, face_size, adjusted);
                panorama[(y * width + x) as usize] = color;
            }
        }
        panorama
    }

    fn reproject_equirect(
        source: &[[f32; 4]],
        width: u32,
        height: u32,
        target_width: u32,
        target_height: u32,
        settings: &SkyboxProjectionSettings,
    ) -> Vec<[f32; 4]> {
        let mut output = vec![[0.0; 4]; (target_width * target_height) as usize];
        let rotation = settings.rotation_matrix();
        for y in 0..target_height {
            for x in 0..target_width {
                let u = x as f32 / (target_width as f32 - 1.0);
                let v = y as f32 / (target_height as f32 - 1.0);
                let direction = uv_to_direction(u, v);
                let adjusted = apply_projection_cpu(direction, &rotation, settings);
                let color = sample_equirect(source, width, height, adjusted);
                output[(y * target_width + x) as usize] = color;
            }
        }
        output
    }

    fn load_hdr_rgba32f(path: &Path) -> Result<(u32, u32, Vec<[f32; 4]>)> {
        let image = ImageReader::open(path)
            .with_context(|| format!("无法打开 HDR 纹理：{}", path.display()))?
            .with_guessed_format()
            .with_context(|| format!("无法识别 HDR 格式：{}", path.display()))?
            .decode()
            .with_context(|| format!("无法解码 HDR 纹理：{}", path.display()))?
            .to_rgba32f();
        let width = image.width();
        let height = image.height();
        let raw = image.into_vec();
        let mut data = Vec::with_capacity((width * height) as usize);
        for chunk in raw.chunks_exact(4) {
            data.push([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        Ok((width, height, data))
    }

    fn generate_placeholder_hdr(width: u32, height: u32) -> Vec<[f32; 4]> {
        let mut data = vec![[0.0; 4]; (width * height) as usize];
        for y in 0..height {
            for x in 0..width {
                let u = x as f32 / (width as f32 - 1.0).max(1.0);
                let v = y as f32 / (height as f32 - 1.0).max(1.0);
                let highlight = ((u - 0.35).abs() + (v - 0.55).abs())
                    .max(0.02)
                    .recip()
                    .clamp(0.0, 30.0);
                let base = 0.15 + 0.85 * (1.0 - v);
                let color = [
                    (base * (1.0 + 0.4 * (u - 0.5))).max(highlight * 0.8),
                    (base * (0.9 + 0.1 * v)).max(highlight * 0.6),
                    (base * (0.7 + 0.3 * u)).max(highlight * 0.45),
                    1.0,
                ];
                data[(y * width + x) as usize] = color;
            }
        }
        data
    }

    fn write_preview_png(path: &Path, width: u32, height: u32, data: &[[f32; 4]]) -> Result<()> {
        let mut buffer = vec![0u8; (width * height * 4) as usize];
        for (index, pixel) in data.iter().enumerate() {
            let offset = index * 4;
            buffer[offset] = (pixel[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            buffer[offset + 1] = (pixel[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            buffer[offset + 2] = (pixel[2].clamp(0.0, 1.0) * 255.0).round() as u8;
            buffer[offset + 3] = 255;
        }
        ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, buffer)
            .context("无法构建 PNG 图像缓冲")?
            .save(path)
            .with_context(|| format!("无法写入 PNG 预览：{}", path.display()))?;
        Ok(())
    }

    #[test]
    fn export_debug_cubemap_and_panorama() -> Result<()> {
        let face_size = 64;
        let faces = generate_debug_cubemap(face_size);
        let dir = create_temp_output_dir("debug")?;
        let paths = write_cubemap_faces(&dir, &faces, face_size)?;
        for path in paths.iter() {
            assert!(path.exists(), "Cubemap 面纹理未写入：{}", path.display());
        }

        let panorama = cubemap_to_panorama(
            &faces,
            face_size,
            256,
            128,
            &SkyboxProjectionSettings::default(),
        );
        let hdr_path = dir.join("debug_panorama.hdr");
        write_hdr_image(&hdr_path, 256, 128, &panorama)?;
        assert!(hdr_path.exists(), "HDR 输出不存在：{}", hdr_path.display());

        Ok(())
    }

    #[test]
    fn export_reprojected_hdr_environment() -> Result<()> {
        let hdr_path =
            asset_path("arena/render_playground/assets/skybox/modern_evening_street_1k.hdr");
        let (width, height, hdr) = match load_hdr_rgba32f(&hdr_path) {
            Ok(result) => result,
            Err(error) => {
                eprintln!("警告：加载 HDR 失败（{}），改用程序生成的占位纹理。", error);
                let width = 256;
                let height = 128;
                let hdr = generate_placeholder_hdr(width, height);
                (width, height, hdr)
            }
        };
        assert!(width > 0 && height > 0);

        let settings = SkyboxProjectionSettings {
            projection_center: Vec3::new(0.02, -0.05, 0.0),
            projection_size: Vec3::new(1.05, 0.95, 1.0),
            rotation: Vec3::new(0.0, 0.0, -2.5),
            ..SkyboxProjectionSettings::default()
        };

        let output = reproject_equirect(&hdr, width, height, 512, 256, &settings);
        let dir = create_temp_output_dir("hdr")?;
        let hdr_path = dir.join("evening_adjusted.hdr");
        write_hdr_image(&hdr_path, 512, 256, &output)?;
        assert!(hdr_path.exists());

        // 保存一张低分辨率 PNG 预览，方便人工查看。
        let preview = dir.join("evening_preview.png");
        write_preview_png(&preview, 512, 256, &output)?;
        assert!(preview.exists());

        // 粗略校验：亮度不应为零，同时不应出现 NaN。
        let average: f32 =
            output.iter().map(|p| p[0] + p[1] + p[2]).sum::<f32>() / (output.len() as f32 * 3.0);
        assert!(average.is_finite() && average > 0.0);

        Ok(())
    }
}
