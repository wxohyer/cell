use bytemuck::bytes_of;
use eui::{SharedFontAtlas, SharedImageAtlas};
use math::UiMesh;
use wgpu::util::DeviceExt;

use crate::scene::light::SceneLights;

use super::{
    camera_uniform::CameraUniformRaw,
    depth_texture::DepthTexture,
    grid::GridRenderer,
    model::{ModelBounds, ModelRenderer, SkinInfo},
    render_mode::RenderMode,
    render_options::RenderOptionsUniform,
    skybox::{SkyboxMode, SkyboxProjectionSettings, SkyboxRenderer},
    ui::UiRenderer,
};

/// Playground 的主渲染器，负责模型与 UI 的绘制。
pub struct PlaygroundRenderer {
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    camera_bind_group_layout: wgpu::BindGroupLayout,
    light_buffer: wgpu::Buffer,
    light_bind_group: wgpu::BindGroup,
    light_bind_group_layout: wgpu::BindGroupLayout,
    material_bind_group_layout: wgpu::BindGroupLayout,
    options_bind_group_layout: wgpu::BindGroupLayout,
    options_buffer: wgpu::Buffer,
    options_bind_group: wgpu::BindGroup,
    white_texture_view: wgpu::TextureView,
    flat_normal_texture_view: wgpu::TextureView,
    default_metallic_roughness_view: wgpu::TextureView,
    default_sampler: wgpu::Sampler,
    depth_texture: DepthTexture,
    grid: GridRenderer,
    skybox: SkyboxRenderer,
    model: Option<ModelRenderer>,
    surface_format: wgpu::TextureFormat,
    ui: UiRenderer,
    render_mode: RenderMode,
    lights: SceneLights,
    wireframe_supported: bool,
}

impl PlaygroundRenderer {
    /// 创建渲染器并准备所有需要的 GPU 资源。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        font_atlas: SharedFontAtlas,
        image_atlas: SharedImageAtlas,
    ) -> Self {
        let camera_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.playground.camera_bind_group_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.camera_buffer"),
            contents: bytes_of(&CameraUniformRaw::identity()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.camera_bind_group"),
            layout: &camera_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        let light_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.playground.light_bind_group_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let lights = SceneLights::default();
        let initial_light_uniform = lights.to_uniform();

        let light_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.light_buffer"),
            contents: bytes_of(&initial_light_uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let light_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.light_bind_group"),
            layout: &light_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: light_buffer.as_entire_binding(),
            }],
        });

        let material_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.playground.material_bind_group_layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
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
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 7,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 8,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 9,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 10,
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

        let white_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.playground.white_texture"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &white_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let white_texture_view = white_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let flat_normal_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.playground.flat_normal_texture"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &flat_normal_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[128, 128, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let flat_normal_texture_view =
            flat_normal_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let default_metallic_roughness = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.playground.default_metallic_roughness"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &default_metallic_roughness,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255, 255, 0, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let default_metallic_roughness_view =
            default_metallic_roughness.create_view(&wgpu::TextureViewDescriptor::default());

        let default_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.playground.default_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let options_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.playground.options_bind_group_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let options_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.options_buffer"),
            contents: bytes_of(&RenderOptionsUniform::from_mode(RenderMode::Lit)),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let options_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.options_bind_group"),
            layout: &options_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: options_buffer.as_entire_binding(),
            }],
        });

        let wireframe_supported = device
            .features()
            .contains(wgpu::Features::POLYGON_MODE_LINE);

        let depth_texture = DepthTexture::new(device, width, height);
        let grid = GridRenderer::new(
            device,
            surface_format,
            wgpu::TextureFormat::Depth32Float,
            &camera_bind_group_layout,
        );
        let skybox = SkyboxRenderer::new(
            device,
            surface_format,
            wgpu::TextureFormat::Depth32Float,
            &camera_bind_group_layout,
        );

        let ui = UiRenderer::new(device, surface_format, font_atlas, image_atlas);

        Self {
            camera_buffer,
            camera_bind_group,
            camera_bind_group_layout,
            light_buffer,
            light_bind_group,
            light_bind_group_layout,
            material_bind_group_layout,
            options_bind_group_layout,
            options_buffer,
            options_bind_group,
            white_texture_view,
            flat_normal_texture_view,
            default_metallic_roughness_view,
            default_sampler,
            depth_texture,
            grid,
            skybox,
            model: None,
            surface_format,
            ui,
            render_mode: RenderMode::Lit,
            lights,
            wireframe_supported,
        }
    }

    /// 更新窗口尺寸对应的 GPU 资源。
    pub fn resize(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32) {
        self.depth_texture.resize(device, width, height);
        self.ui
            .update_screen_uniform(queue, width as f32, height as f32);
    }

    /// 更新相机 Uniform 数据。
    pub fn update_camera(&self, queue: &wgpu::Queue, uniform: &CameraUniformRaw) {
        queue.write_buffer(&self.camera_buffer, 0, bytes_of(uniform));
    }

    /// 上传 UI 网格数据，准备渲染。
    pub fn update_ui(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, mesh: &UiMesh) {
        self.ui.ensure_font_texture(device, queue);
        self.ui.ensure_image_texture(device, queue);
        self.ui.upload_mesh(device, mesh);
    }

    /// 获取场景灯光状态的不可变引用。
    pub fn lights(&self) -> &SceneLights {
        &self.lights
    }

    /// 获取场景灯光状态的可变引用。
    pub fn lights_mut(&mut self) -> &mut SceneLights {
        &mut self.lights
    }

    /// 将当前灯光状态写入 GPU。
    pub fn apply_lights(&self, queue: &wgpu::Queue) {
        let uniform = self.lights.to_uniform();
        queue.write_buffer(&self.light_buffer, 0, bytes_of(&uniform));
    }

    /// 设置新的灯光状态，并立即同步到 GPU。
    pub fn set_lights(&mut self, queue: &wgpu::Queue, lights: SceneLights) {
        self.lights = lights;
        self.apply_lights(queue);
    }

    /// 加载 glTF 模型并创建对应的渲染数据。
    pub fn load_gltf(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &std::path::Path,
    ) -> anyhow::Result<ModelBounds> {
        let (model, bounds) = ModelRenderer::from_gltf(
            device,
            queue,
            self.surface_format,
            self.wireframe_supported,
            &self.camera_bind_group_layout,
            &self.light_bind_group_layout,
            &self.material_bind_group_layout,
            &self.options_bind_group_layout,
            &self.options_buffer,
            &self.white_texture_view,
            &self.flat_normal_texture_view,
            &self.default_metallic_roughness_view,
            &self.default_sampler,
            path,
        )?;
        self.model = Some(model);
        Ok(bounds)
    }

    /// 切换渲染模式，并更新 Uniform。
    pub fn set_render_mode(&mut self, queue: &wgpu::Queue, mode: RenderMode) -> RenderMode {
        let applied_mode = if mode == RenderMode::Wireframe && !self.wireframe_supported {
            RenderMode::White
        } else {
            mode
        };
        if self.render_mode == applied_mode {
            return applied_mode;
        }
        self.render_mode = applied_mode;
        let uniform = RenderOptionsUniform::from_mode(applied_mode);
        queue.write_buffer(&self.options_buffer, 0, bytes_of(&uniform));
        applied_mode
    }

    /// 获取当前渲染模式。
    pub fn render_mode(&self) -> RenderMode {
        self.render_mode
    }

    pub fn skin_infos(&self) -> &[SkinInfo] {
        self.model
            .as_ref()
            .map(|model| model.skin_infos())
            .unwrap_or(&[])
    }

    pub fn write_skin_matrices(
        &self,
        queue: &wgpu::Queue,
        skin_index: usize,
        matrices: &[[[f32; 4]; 4]],
    ) -> bool {
        self.model
            .as_ref()
            .map(|model| model.write_skin_matrices(queue, skin_index, matrices))
            .unwrap_or(false)
    }

    /// 执行渲染，将模型和 UI 绘制到给定的视图上。
    pub fn render(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("render.playground.render_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.05,
                        g: 0.08,
                        b: 0.12,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: self.depth_texture.view(),
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });

        self.skybox.draw(&mut pass, &self.camera_bind_group);

        if let Some(model) = &self.model {
            model.draw(
                &mut pass,
                &self.camera_bind_group,
                &self.light_bind_group,
                &self.options_bind_group,
                self.render_mode,
            );
        }
        self.grid.draw(&mut pass, &self.camera_bind_group);
        // Draw UI on top
        self.ui.render(&mut pass);
    }

    /// Mutable accessor for skybox renderer.
    pub fn skybox_mut(&mut self) -> &mut SkyboxRenderer {
        &mut self.skybox
    }

    /// Immutable accessor for skybox renderer.
    pub fn skybox(&self) -> &SkyboxRenderer {
        &self.skybox
    }

    /// 读取天空盒的投影配置，用于调试或序列化。
    pub fn skybox_projection(&self) -> SkyboxProjectionSettings {
        self.skybox.projection_settings()
    }

    /// 调整天空盒投影参数，例如修复地平线倾斜。
    pub fn set_skybox_projection(
        &mut self,
        queue: &wgpu::Queue,
        settings: SkyboxProjectionSettings,
    ) -> SkyboxProjectionSettings {
        self.skybox.set_projection_settings(queue, settings)
    }

    /// Set the active skybox mode.
    pub fn set_skybox_mode(&mut self, mode: SkyboxMode) -> SkyboxMode {
        self.skybox.set_mode(mode)
    }

    /// Get the active skybox mode.
    pub fn skybox_mode(&self) -> SkyboxMode {
        self.skybox.mode()
    }
}
