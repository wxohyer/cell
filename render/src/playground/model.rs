use std::path::Path;

use crate::scene::material::standard::{
    StandardMaterial, StandardMaterialUniform, TextureReference, TextureSlot,
};
use anyhow::{Context, Result, anyhow};
use bytemuck::{Pod, Zeroable};
use gltf::{buffer::Data as BufferData, image::Data as ImageData};
use math::core::{Mat3, Mat4, Point3, Vec2, Vec3, Vec4};
use wgpu::util::DeviceExt;

use super::RenderMode;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ModelVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    tangent: [f32; 4],
}

impl ModelVertex {
    fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
        const ATTRS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x3,
            2 => Float32x2,
            3 => Float32x4
        ];
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ModelVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRS,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkinnedVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    tangent: [f32; 4],
    joints: [u16; 4],
    weights: [f32; 4],
}

impl SkinnedVertex {
    fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
        const ATTRS: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x3,
            2 => Float32x2,
            3 => Float32x4,
            4 => Uint16x4,
            5 => Float32x4
        ];
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinnedVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRS,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkinUniformRaw {
    model: [[f32; 4]; 4],
    joint_info: [u32; 4],
    _padding: [u32; 4],
}

struct Skin {
    joint_buffer: wgpu::Buffer,
    joint_count: u32,
}

#[derive(Clone, Debug)]
pub struct SkinInfo {
    pub gltf_index: usize,
    pub joint_count: u32,
    pub name: Option<String>,
}

pub struct ModelRenderer {
    pipeline_lit: wgpu::RenderPipeline,
    pipeline_lit_double_sided: wgpu::RenderPipeline,
    pipeline_wireframe: wgpu::RenderPipeline,
    pipeline_skinned_lit: Option<wgpu::RenderPipeline>,
    pipeline_skinned_lit_double_sided: Option<wgpu::RenderPipeline>,
    pipeline_skinned_wireframe: Option<wgpu::RenderPipeline>,
    primitives: Vec<ModelPrimitive>,
    skinned_primitives: Vec<SkinnedPrimitive>,
    skins: Vec<Option<Skin>>,
    skin_infos: Vec<SkinInfo>,
}

impl ModelRenderer {
    #[allow(clippy::too_many_arguments)]
    pub fn from_gltf(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
        wireframe_supported: bool,
        camera_layout: &wgpu::BindGroupLayout,
        light_layout: &wgpu::BindGroupLayout,
        material_layout: &wgpu::BindGroupLayout,
        options_layout: &wgpu::BindGroupLayout,
        options_buffer: &wgpu::Buffer,
        fallback_texture_view: &wgpu::TextureView,
        fallback_normal_view: &wgpu::TextureView,
        fallback_metallic_roughness_view: &wgpu::TextureView,
        fallback_sampler: &wgpu::Sampler,
        path: &Path,
    ) -> Result<(Self, ModelBounds)> {
        let (document, buffers, images) = gltf::import(path)
            .with_context(|| format!("Failed to import glTF file: {}", path.display()))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.playground.model_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/model.wgsl").into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.playground.model_pipeline_layout"),
            bind_group_layouts: &[
                Some(camera_layout),
                Some(light_layout),
                Some(material_layout),
                Some(options_layout),
            ],
            immediate_size: 0,
        });

        let pipeline_lit = create_pipeline(
            device,
            surface_format,
            &pipeline_layout,
            &shader,
            "render.playground.model_pipeline",
            Some(wgpu::Face::Back),
            wgpu::PolygonMode::Fill,
            &[ModelVertex::layout()],
        );
        let pipeline_lit_double_sided = create_pipeline(
            device,
            surface_format,
            &pipeline_layout,
            &shader,
            "render.playground.model_pipeline.double_sided",
            None,
            wgpu::PolygonMode::Fill,
            &[ModelVertex::layout()],
        );
        let pipeline_wireframe = create_pipeline(
            device,
            surface_format,
            &pipeline_layout,
            &shader,
            "render.playground.model_pipeline.wireframe",
            None,
            if wireframe_supported {
                wgpu::PolygonMode::Line
            } else {
                wgpu::PolygonMode::Fill
            },
            &[ModelVertex::layout()],
        );

        let skin_count = document.skins().len();
        let mut skins: Vec<Option<Skin>> = (0..skin_count).map(|_| None).collect();
        let mut skin_infos = Vec::new();
        let (
            skin_bind_group_layout,
            pipeline_skinned_lit,
            pipeline_skinned_lit_double_sided,
            pipeline_skinned_wireframe,
        ) = if skin_count > 0 {
            let skin_bind_group_layout =
                device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("render.playground.skin_bind_group_layout"),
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
                            visibility: wgpu::ShaderStages::VERTEX,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Storage { read_only: true },
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::VERTEX,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                    ],
                });

            let skinned_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("render.playground.model_skinned_shader"),
                source: wgpu::ShaderSource::Wgsl(
                    include_str!("../shaders/skinned_model.wgsl").into(),
                ),
            });

            let skinned_pipeline_layout =
                device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("render.playground.model_skinned_pipeline_layout"),
                    bind_group_layouts: &[
                        Some(camera_layout),
                        Some(light_layout),
                        Some(material_layout),
                        Some(&skin_bind_group_layout),
                    ],
                    immediate_size: 0,
                });

            let pipeline_lit = create_pipeline(
                device,
                surface_format,
                &skinned_pipeline_layout,
                &skinned_shader,
                "render.playground.model_skinned_pipeline",
                Some(wgpu::Face::Back),
                wgpu::PolygonMode::Fill,
                &[SkinnedVertex::layout()],
            );
            let pipeline_double = create_pipeline(
                device,
                surface_format,
                &skinned_pipeline_layout,
                &skinned_shader,
                "render.playground.model_skinned_pipeline.double_sided",
                None,
                wgpu::PolygonMode::Fill,
                &[SkinnedVertex::layout()],
            );
            let pipeline_wire = create_pipeline(
                device,
                surface_format,
                &skinned_pipeline_layout,
                &skinned_shader,
                "render.playground.model_skinned_pipeline.wireframe",
                None,
                if wireframe_supported {
                    wgpu::PolygonMode::Line
                } else {
                    wgpu::PolygonMode::Fill
                },
                &[SkinnedVertex::layout()],
            );

            for skin in document.skins() {
                let joint_count = skin.joints().len() as u32;
                let buffer_size =
                    (joint_count as usize * std::mem::size_of::<[[f32; 4]; 4]>()) as u64;
                let joint_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("render.playground.skin_joint_buffer"),
                    size: buffer_size.max(64),
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                if joint_count > 0 {
                    let identity = Mat4::IDENTITY.to_cols_array_2d();
                    let data = vec![identity; joint_count as usize];
                    queue.write_buffer(&joint_buffer, 0, bytemuck::cast_slice(&data));
                }
                skins[skin.index()] = Some(Skin {
                    joint_buffer,
                    joint_count,
                });
                skin_infos.push(SkinInfo {
                    gltf_index: skin.index(),
                    joint_count,
                    name: skin.name().map(|n| n.to_owned()),
                });
            }

            (
                Some(skin_bind_group_layout),
                Some(pipeline_lit),
                Some(pipeline_double),
                Some(pipeline_wire),
            )
        } else {
            (None, None, None, None)
        };

        let mut primitives = Vec::new();
        let mut skinned_primitives = Vec::new();
        let mut bounds = Bounds::default();

        let scene = document
            .default_scene()
            .or_else(|| document.scenes().next())
            .context("glTF file contains no scenes")?;

        for node in scene.nodes() {
            load_node(
                node,
                &Mat4::IDENTITY,
                device,
                queue,
                material_layout,
                skin_bind_group_layout.as_ref(),
                &skins,
                options_buffer,
                fallback_texture_view,
                fallback_normal_view,
                fallback_metallic_roughness_view,
                fallback_sampler,
                &buffers,
                &images,
                &mut primitives,
                &mut skinned_primitives,
                &mut bounds,
            )?;
        }

        if primitives.is_empty() && skinned_primitives.is_empty() {
            return Err(anyhow!("glTF scene does not contain any mesh primitives"));
        }

        let model = Self {
            pipeline_lit,
            pipeline_lit_double_sided,
            pipeline_wireframe,
            pipeline_skinned_lit,
            pipeline_skinned_lit_double_sided,
            pipeline_skinned_wireframe,
            primitives,
            skinned_primitives,
            skins,
            skin_infos,
        };
        Ok((model, bounds.into_model_bounds()))
    }

    pub fn draw<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        camera_bind_group: &'a wgpu::BindGroup,
        light_bind_group: &'a wgpu::BindGroup,
        options_bind_group: &'a wgpu::BindGroup,
        mode: RenderMode,
    ) {
        pass.set_bind_group(0, camera_bind_group, &[]);
        pass.set_bind_group(1, light_bind_group, &[]);
        if !self.primitives.is_empty() {
            pass.set_bind_group(3, options_bind_group, &[]);
        }
        let mut current_state: Option<(RenderMode, bool)> = None;
        for primitive in &self.primitives {
            let use_double_sided = primitive.double_sided;
            let state_flag = if matches!(mode, RenderMode::Wireframe) {
                false
            } else {
                use_double_sided
            };
            if current_state != Some((mode, state_flag)) {
                let pipeline = match mode {
                    RenderMode::Lit | RenderMode::White => {
                        if use_double_sided {
                            &self.pipeline_lit_double_sided
                        } else {
                            &self.pipeline_lit
                        }
                    }
                    RenderMode::Wireframe => &self.pipeline_wireframe,
                };
                pass.set_pipeline(pipeline);
                current_state = Some((mode, state_flag));
            }
            pass.set_bind_group(2, &primitive.material_bind_group, &[]);
            pass.set_vertex_buffer(0, primitive.vertex_buffer.slice(..));
            if let Some(index_buffer) = &primitive.index_buffer {
                pass.set_index_buffer(index_buffer.slice(..), primitive.index_format);
                pass.draw_indexed(0..primitive.index_count, 0, 0..1);
            } else {
                pass.draw(0..primitive.vertex_count, 0..1);
            }
        }

        if !self.skinned_primitives.is_empty() {
            if let (Some(pipeline_lit), Some(pipeline_double), Some(pipeline_wire)) = (
                self.pipeline_skinned_lit.as_ref(),
                self.pipeline_skinned_lit_double_sided.as_ref(),
                self.pipeline_skinned_wireframe.as_ref(),
            ) {
                let mut current_state: Option<(RenderMode, bool)> = None;
                for primitive in &self.skinned_primitives {
                    let use_double_sided = primitive.double_sided;
                    let state_flag = if matches!(mode, RenderMode::Wireframe) {
                        false
                    } else {
                        use_double_sided
                    };
                    if current_state != Some((mode, state_flag)) {
                        let pipeline = match mode {
                            RenderMode::Lit | RenderMode::White => {
                                if use_double_sided {
                                    pipeline_double
                                } else {
                                    pipeline_lit
                                }
                            }
                            RenderMode::Wireframe => pipeline_wire,
                        };
                        pass.set_pipeline(pipeline);
                        current_state = Some((mode, state_flag));
                    }
                    pass.set_bind_group(2, &primitive.material_bind_group, &[]);
                    pass.set_bind_group(3, &primitive.skin_bind_group, &[]);
                    pass.set_vertex_buffer(0, primitive.vertex_buffer.slice(..));
                    if let Some(index_buffer) = &primitive.index_buffer {
                        pass.set_index_buffer(index_buffer.slice(..), primitive.index_format);
                        pass.draw_indexed(0..primitive.index_count, 0, 0..1);
                    } else {
                        pass.draw(0..primitive.vertex_count, 0..1);
                    }
                }
            }
        }
    }

    pub fn skin_infos(&self) -> &[SkinInfo] {
        &self.skin_infos
    }

    pub fn write_skin_matrices(
        &self,
        queue: &wgpu::Queue,
        skin_index: usize,
        matrices: &[[[f32; 4]; 4]],
    ) -> bool {
        if let Some(Some(skin)) = self.skins.get(skin_index) {
            if matrices.len() != skin.joint_count as usize {
                return false;
            }
            queue.write_buffer(&skin.joint_buffer, 0, bytemuck::cast_slice(matrices));
            true
        } else {
            false
        }
    }
}

struct ModelPrimitive {
    vertex_buffer: wgpu::Buffer,
    index_buffer: Option<wgpu::Buffer>,
    index_format: wgpu::IndexFormat,
    index_count: u32,
    vertex_count: u32,
    material_bind_group: wgpu::BindGroup,
    _material_buffer: wgpu::Buffer,
    _base_color_texture: Option<GpuTexture>,
    _normal_texture: Option<GpuTexture>,
    _metallic_roughness_texture: Option<GpuTexture>,
    _clearcoat_texture: Option<GpuTexture>,
    _clearcoat_roughness_texture: Option<GpuTexture>,
    _clearcoat_normal_texture: Option<GpuTexture>,
    _sheen_color_texture: Option<GpuTexture>,
    _sheen_roughness_texture: Option<GpuTexture>,
    _transmission_texture: Option<GpuTexture>,
    double_sided: bool,
}

struct MaterialResources {
    bind_group: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    base_color_texture: Option<GpuTexture>,
    normal_texture: Option<GpuTexture>,
    metallic_roughness_texture: Option<GpuTexture>,
    clearcoat_texture: Option<GpuTexture>,
    clearcoat_roughness_texture: Option<GpuTexture>,
    clearcoat_normal_texture: Option<GpuTexture>,
    sheen_color_texture: Option<GpuTexture>,
    sheen_roughness_texture: Option<GpuTexture>,
    transmission_texture: Option<GpuTexture>,
    double_sided: bool,
}

struct SkinnedPrimitive {
    vertex_buffer: wgpu::Buffer,
    index_buffer: Option<wgpu::Buffer>,
    index_format: wgpu::IndexFormat,
    index_count: u32,
    vertex_count: u32,
    material_bind_group: wgpu::BindGroup,
    skin_bind_group: wgpu::BindGroup,
    _material_buffer: wgpu::Buffer,
    _base_color_texture: Option<GpuTexture>,
    _normal_texture: Option<GpuTexture>,
    _metallic_roughness_texture: Option<GpuTexture>,
    _clearcoat_texture: Option<GpuTexture>,
    _clearcoat_roughness_texture: Option<GpuTexture>,
    _clearcoat_normal_texture: Option<GpuTexture>,
    _sheen_color_texture: Option<GpuTexture>,
    _sheen_roughness_texture: Option<GpuTexture>,
    _transmission_texture: Option<GpuTexture>,
    _skin_uniform_buffer: wgpu::Buffer,
    double_sided: bool,
}

#[derive(Default)]
struct Bounds {
    min: Vec3,
    max: Vec3,
    valid: bool,
}

impl Bounds {
    fn include(&mut self, point: Vec3) {
        if !self.valid {
            self.min = point;
            self.max = point;
            self.valid = true;
        } else {
            self.min.x = self.min.x.min(point.x);
            self.min.y = self.min.y.min(point.y);
            self.min.z = self.min.z.min(point.z);
            self.max.x = self.max.x.max(point.x);
            self.max.y = self.max.y.max(point.y);
            self.max.z = self.max.z.max(point.z);
        }
    }

    fn into_model_bounds(self) -> ModelBounds {
        if !self.valid {
            ModelBounds {
                center: [0.0, 0.0, 0.0],
                radius: 1.0,
            }
        } else {
            let center = (self.min + self.max) * 0.5;
            let radius = (self.max - center).length().max(0.1);
            ModelBounds {
                center: [center.x, center.y, center.z],
                radius,
            }
        }
    }
}

pub struct ModelBounds {
    pub center: [f32; 3],
    pub radius: f32,
}

struct GpuTexture {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl GpuTexture {
    fn from_image(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &ImageData,
        srgb: bool,
    ) -> Result<Self> {
        let (format, data) = rgba_from_image(image, srgb)?;
        let size = wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        };

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.playground.model_texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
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
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * image.width),
                rows_per_image: Some(image.height),
            },
            size,
        );

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(Self {
            _texture: texture,
            view,
        })
    }
}

fn load_material_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    slot: Option<&TextureSlot>,
    images: &[ImageData],
) -> Result<Option<GpuTexture>> {
    let Some(slot) = slot else {
        return Ok(None);
    };

    match &slot.reference {
        TextureReference::GltfImage(index) => {
            if let Some(image_data) = images.get(*index) {
                GpuTexture::from_image(device, queue, image_data, slot.srgb).map(Some)
            } else {
                Ok(None)
            }
        }
        TextureReference::GldfFile(_) => Ok(None),
    }
}

fn load_node(
    node: gltf::Node,
    parent_transform: &Mat4,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material_layout: &wgpu::BindGroupLayout,
    skin_layout: Option<&wgpu::BindGroupLayout>,
    skins: &[Option<Skin>],
    options_buffer: &wgpu::Buffer,
    fallback_texture_view: &wgpu::TextureView,
    fallback_normal_view: &wgpu::TextureView,
    fallback_metallic_roughness_view: &wgpu::TextureView,
    fallback_sampler: &wgpu::Sampler,
    buffers: &[BufferData],
    images: &[ImageData],
    primitives: &mut Vec<ModelPrimitive>,
    skinned_primitives: &mut Vec<SkinnedPrimitive>,
    bounds: &mut Bounds,
) -> Result<()> {
    let local = mat4_from_gltf(node.transform().matrix());
    let world = parent_transform.mul_mat4(&local);

    if let Some(mesh) = node.mesh() {
        let skin_index = node.skin().map(|skin| skin.index());
        for primitive in mesh.primitives() {
            if let Some(skin_idx) = skin_index {
                if let (Some(layout), Some(Some(skin_data))) = (skin_layout, skins.get(skin_idx)) {
                    skinned_primitives.push(load_skinned_primitive(
                        &primitive,
                        &world,
                        skin_data,
                        layout,
                        options_buffer,
                        device,
                        queue,
                        material_layout,
                        fallback_texture_view,
                        fallback_normal_view,
                        fallback_metallic_roughness_view,
                        fallback_sampler,
                        buffers,
                        images,
                        bounds,
                    )?);
                } else {
                    primitives.push(load_primitive(
                        &primitive,
                        &world,
                        device,
                        queue,
                        material_layout,
                        fallback_texture_view,
                        fallback_normal_view,
                        fallback_metallic_roughness_view,
                        fallback_sampler,
                        buffers,
                        images,
                        bounds,
                    )?);
                }
            } else {
                primitives.push(load_primitive(
                    &primitive,
                    &world,
                    device,
                    queue,
                    material_layout,
                    fallback_texture_view,
                    fallback_normal_view,
                    fallback_metallic_roughness_view,
                    fallback_sampler,
                    buffers,
                    images,
                    bounds,
                )?);
            }
        }
    }

    for child in node.children() {
        load_node(
            child,
            &world,
            device,
            queue,
            material_layout,
            skin_layout,
            skins,
            options_buffer,
            fallback_texture_view,
            fallback_normal_view,
            fallback_metallic_roughness_view,
            fallback_sampler,
            buffers,
            images,
            primitives,
            skinned_primitives,
            bounds,
        )?;
    }

    Ok(())
}

fn load_primitive(
    primitive: &gltf::Primitive,
    transform: &Mat4,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material_layout: &wgpu::BindGroupLayout,
    fallback_texture_view: &wgpu::TextureView,
    fallback_normal_view: &wgpu::TextureView,
    fallback_metallic_roughness_view: &wgpu::TextureView,
    fallback_sampler: &wgpu::Sampler,
    buffers: &[BufferData],
    images: &[ImageData],
    bounds: &mut Bounds,
) -> Result<ModelPrimitive> {
    let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));

    let positions: Vec<Vec3> = reader
        .read_positions()
        .context("Mesh primitive is missing POSITION attribute")?
        .map(|p| Vec3::new(p[0], p[1], p[2]))
        .collect();

    let tex_coords: Vec<Vec2> = reader
        .read_tex_coords(0)
        .map(|coords| coords.into_f32().map(Vec2::from).collect())
        .unwrap_or_else(|| vec![Vec2::new(0.0, 0.0); positions.len()]);

    let (normals, has_normals): (Vec<Vec3>, bool) = if let Some(iter) = reader.read_normals() {
        (iter.map(|n| Vec3::new(n[0], n[1], n[2])).collect(), true)
    } else {
        (vec![Vec3::ZERO; positions.len()], false)
    };

    let indices: Vec<u32> = reader
        .read_indices()
        .map(|indices| indices.into_u32().collect())
        .unwrap_or_else(|| (0..positions.len() as u32).collect());

    let normal_matrix = normal_matrix(transform);

    let mut transformed_positions = Vec::with_capacity(positions.len());
    let mut transformed_normals = Vec::with_capacity(normals.len());

    for (i, position) in positions.iter().enumerate() {
        let world_point = transform.transform_point3(Point3::from(*position));
        let world_vec = Vec3::new(world_point.x, world_point.y, world_point.z);
        bounds.include(world_vec);
        transformed_positions.push(world_vec);

        let normal = normals.get(i).copied().unwrap_or(Vec3::Y);
        let transformed_normal = normal_matrix.mul_vec3(normal).normalize_or_zero();
        transformed_normals.push(transformed_normal);
    }

    if !has_normals {
        // Recompute normals from geometry.
        for chunk in indices.chunks_exact(3) {
            let i0 = chunk[0] as usize;
            let i1 = chunk[1] as usize;
            let i2 = chunk[2] as usize;

            let p0 = transformed_positions[i0];
            let p1 = transformed_positions[i1];
            let p2 = transformed_positions[i2];

            let normal = (p1 - p0).cross(p2 - p0).normalize_or_zero();
            transformed_normals[i0] = transformed_normals[i0] + normal;
            transformed_normals[i1] = transformed_normals[i1] + normal;
            transformed_normals[i2] = transformed_normals[i2] + normal;
        }

        for normal in &mut transformed_normals {
            *normal = normal.normalize_or_zero();
        }
    }

    let mut tan1 = vec![Vec3::ZERO; transformed_positions.len()];
    let mut tan2 = vec![Vec3::ZERO; transformed_positions.len()];

    for chunk in indices.chunks_exact(3) {
        let i0 = chunk[0] as usize;
        let i1 = chunk[1] as usize;
        let i2 = chunk[2] as usize;

        let p0 = transformed_positions[i0];
        let p1 = transformed_positions[i1];
        let p2 = transformed_positions[i2];

        let uv0 = tex_coords.get(i0).copied().unwrap_or(Vec2::ZERO);
        let uv1 = tex_coords.get(i1).copied().unwrap_or(Vec2::ZERO);
        let uv2 = tex_coords.get(i2).copied().unwrap_or(Vec2::ZERO);

        let delta_pos1 = p1 - p0;
        let delta_pos2 = p2 - p0;
        let delta_uv1 = uv1 - uv0;
        let delta_uv2 = uv2 - uv0;

        let denom = delta_uv1.x * delta_uv2.y - delta_uv1.y * delta_uv2.x;
        if denom.abs() < 1.0e-6 {
            continue;
        }
        let r = 1.0 / denom;
        let tangent = (delta_pos1 * delta_uv2.y - delta_pos2 * delta_uv1.y) * r;
        let bitangent = (delta_pos2 * delta_uv1.x - delta_pos1 * delta_uv2.x) * r;

        tan1[i0] = tan1[i0] + tangent;
        tan1[i1] = tan1[i1] + tangent;
        tan1[i2] = tan1[i2] + tangent;

        tan2[i0] = tan2[i0] + bitangent;
        tan2[i1] = tan2[i1] + bitangent;
        tan2[i2] = tan2[i2] + bitangent;
    }

    let vertices: Vec<ModelVertex> = transformed_positions
        .iter()
        .enumerate()
        .map(|(i, position)| {
            let normal = transformed_normals[i];
            let mut tangent = tan1[i] - normal * normal.dot(tan1[i]);
            if tangent.length_squared() <= 1.0e-6 {
                tangent = Vec3::X;
            }
            tangent = tangent.normalize_or_zero();
            let bitangent = tan2[i];
            let handedness = if normal.cross(tangent).dot(bitangent) < 0.0 {
                -1.0
            } else {
                1.0
            };
            ModelVertex {
                position: [position.x, position.y, position.z],
                normal: [normal.x, normal.y, normal.z],
                uv: tex_coords
                    .get(i)
                    .copied()
                    .unwrap_or_else(|| Vec2::new(0.0, 0.0))
                    .into(),
                tangent: [tangent.x, tangent.y, tangent.z, handedness],
            }
        })
        .collect();

    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.model_vertex_buffer"),
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });

    let index_buffer = if indices.is_empty() {
        None
    } else {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.model_index_buffer"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Some(buffer)
    };

    let materials = build_material_resources(
        primitive,
        device,
        queue,
        material_layout,
        fallback_texture_view,
        fallback_normal_view,
        fallback_metallic_roughness_view,
        fallback_sampler,
        images,
    )?;

    Ok(ModelPrimitive {
        vertex_buffer,
        index_buffer,
        index_format: wgpu::IndexFormat::Uint32,
        index_count: indices.len() as u32,
        vertex_count: vertices.len() as u32,
        material_bind_group: materials.bind_group,
        _material_buffer: materials.buffer,
        _base_color_texture: materials.base_color_texture,
        _normal_texture: materials.normal_texture,
        _metallic_roughness_texture: materials.metallic_roughness_texture,
        _clearcoat_texture: materials.clearcoat_texture,
        _clearcoat_roughness_texture: materials.clearcoat_roughness_texture,
        _clearcoat_normal_texture: materials.clearcoat_normal_texture,
        _sheen_color_texture: materials.sheen_color_texture,
        _sheen_roughness_texture: materials.sheen_roughness_texture,
        _transmission_texture: materials.transmission_texture,
        double_sided: materials.double_sided,
    })
}

fn build_material_resources(
    primitive: &gltf::Primitive,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material_layout: &wgpu::BindGroupLayout,
    fallback_texture_view: &wgpu::TextureView,
    fallback_normal_view: &wgpu::TextureView,
    fallback_metallic_roughness_view: &wgpu::TextureView,
    fallback_sampler: &wgpu::Sampler,
    images: &[ImageData],
) -> Result<MaterialResources> {
    let gltf_material = primitive.material();
    let standard_material = StandardMaterial::from_gltf(&gltf_material);
    let double_sided = standard_material.double_sided;
    let mut material_uniform = StandardMaterialUniform::from(&standard_material);

    let textures = &standard_material.textures;
    let base_color_texture =
        load_material_texture(device, queue, textures.base_color.as_ref(), images)?;
    let normal_texture = load_material_texture(device, queue, textures.normal.as_ref(), images)?;
    let metallic_roughness_texture =
        load_material_texture(device, queue, textures.metallic_roughness.as_ref(), images)?;
    let clearcoat_texture =
        load_material_texture(device, queue, textures.clearcoat.as_ref(), images)?;
    let clearcoat_roughness_texture =
        load_material_texture(device, queue, textures.clearcoat_roughness.as_ref(), images)?;
    let clearcoat_normal_texture =
        load_material_texture(device, queue, textures.clearcoat_normal.as_ref(), images)?;
    let sheen_color_texture =
        load_material_texture(device, queue, textures.sheen_color.as_ref(), images)?;
    let sheen_roughness_texture =
        load_material_texture(device, queue, textures.sheen_roughness.as_ref(), images)?;
    let transmission_texture =
        load_material_texture(device, queue, textures.transmission.as_ref(), images)?;

    material_uniform.set_base_color_texture_enabled(base_color_texture.is_some());
    material_uniform.set_normal_texture_enabled(normal_texture.is_some());
    material_uniform.set_metallic_roughness_texture_enabled(metallic_roughness_texture.is_some());
    let occlusion_enabled = textures.occlusion.is_some() && metallic_roughness_texture.is_some();
    material_uniform.set_occlusion_texture_enabled(occlusion_enabled);
    if !occlusion_enabled {
        material_uniform.surface_params[3] = 1.0;
    }
    material_uniform.set_emissive_texture_enabled(false);
    material_uniform.set_clearcoat_texture_enabled(clearcoat_texture.is_some());
    material_uniform.set_clearcoat_roughness_texture_enabled(clearcoat_roughness_texture.is_some());
    material_uniform.set_clearcoat_normal_texture_enabled(clearcoat_normal_texture.is_some());
    material_uniform.set_sheen_color_texture_enabled(sheen_color_texture.is_some());
    material_uniform.set_sheen_roughness_texture_enabled(sheen_roughness_texture.is_some());
    material_uniform.set_transmission_texture_enabled(transmission_texture.is_some());

    let material_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.model_material_buffer"),
        contents: bytemuck::bytes_of(&material_uniform),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let base_color_view = base_color_texture
        .as_ref()
        .map(|tex| &tex.view)
        .unwrap_or(fallback_texture_view);
    let normal_view = normal_texture
        .as_ref()
        .map(|tex| &tex.view)
        .unwrap_or(fallback_normal_view);
    let metallic_roughness_view = metallic_roughness_texture
        .as_ref()
        .map(|tex| &tex.view)
        .unwrap_or(fallback_metallic_roughness_view);
    let clearcoat_view = clearcoat_texture
        .as_ref()
        .map(|tex| &tex.view)
        .unwrap_or(fallback_texture_view);
    let clearcoat_roughness_view = clearcoat_roughness_texture
        .as_ref()
        .map(|tex| &tex.view)
        .unwrap_or(fallback_metallic_roughness_view);
    let clearcoat_normal_view = clearcoat_normal_texture
        .as_ref()
        .map(|tex| &tex.view)
        .unwrap_or(fallback_normal_view);
    let sheen_color_view = sheen_color_texture
        .as_ref()
        .map(|tex| &tex.view)
        .unwrap_or(fallback_texture_view);
    let sheen_roughness_view = sheen_roughness_texture
        .as_ref()
        .map(|tex| &tex.view)
        .unwrap_or(fallback_metallic_roughness_view);
    let transmission_view = transmission_texture
        .as_ref()
        .map(|tex| &tex.view)
        .unwrap_or(fallback_texture_view);

    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("render.playground.model_material_bind_group"),
        layout: material_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: material_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(base_color_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(fallback_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(normal_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(metallic_roughness_view),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(clearcoat_view),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(clearcoat_roughness_view),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(clearcoat_normal_view),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::TextureView(sheen_color_view),
            },
            wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::TextureView(sheen_roughness_view),
            },
            wgpu::BindGroupEntry {
                binding: 10,
                resource: wgpu::BindingResource::TextureView(transmission_view),
            },
        ],
    });

    Ok(MaterialResources {
        bind_group,
        buffer: material_buffer,
        base_color_texture,
        normal_texture,
        metallic_roughness_texture,
        clearcoat_texture,
        clearcoat_roughness_texture,
        clearcoat_normal_texture,
        sheen_color_texture,
        sheen_roughness_texture,
        transmission_texture,
        double_sided,
    })
}

fn load_skinned_primitive(
    primitive: &gltf::Primitive,
    transform: &Mat4,
    skin: &Skin,
    skin_layout: &wgpu::BindGroupLayout,
    options_buffer: &wgpu::Buffer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material_layout: &wgpu::BindGroupLayout,
    fallback_texture_view: &wgpu::TextureView,
    fallback_normal_view: &wgpu::TextureView,
    fallback_metallic_roughness_view: &wgpu::TextureView,
    fallback_sampler: &wgpu::Sampler,
    buffers: &[BufferData],
    images: &[ImageData],
    bounds: &mut Bounds,
) -> Result<SkinnedPrimitive> {
    let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));

    let positions: Vec<Vec3> = reader
        .read_positions()
        .context("Skinned primitive is missing POSITION attribute")?
        .map(|p| Vec3::new(p[0], p[1], p[2]))
        .collect();

    for position in &positions {
        let world_point = transform.transform_point3(Point3::from(*position));
        let world_vec = Vec3::new(world_point.x, world_point.y, world_point.z);
        bounds.include(world_vec);
    }

    let tex_coords: Vec<Vec2> = reader
        .read_tex_coords(0)
        .map(|coords| coords.into_f32().map(Vec2::from).collect())
        .unwrap_or_else(|| vec![Vec2::new(0.0, 0.0); positions.len()]);

    let (normals, has_normals): (Vec<Vec3>, bool) = if let Some(iter) = reader.read_normals() {
        (iter.map(|n| Vec3::new(n[0], n[1], n[2])).collect(), true)
    } else {
        (vec![Vec3::ZERO; positions.len()], false)
    };

    let indices: Vec<u32> = reader
        .read_indices()
        .map(|indices| indices.into_u32().collect())
        .unwrap_or_else(|| (0..positions.len() as u32).collect());

    let mut final_normals = if has_normals {
        normals.clone()
    } else {
        let mut computed = vec![Vec3::ZERO; positions.len()];
        for chunk in indices.chunks_exact(3) {
            let i0 = chunk[0] as usize;
            let i1 = chunk[1] as usize;
            let i2 = chunk[2] as usize;

            let p0 = positions[i0];
            let p1 = positions[i1];
            let p2 = positions[i2];

            let normal = (p1 - p0).cross(p2 - p0).normalize_or_zero();
            computed[i0] = computed[i0] + normal;
            computed[i1] = computed[i1] + normal;
            computed[i2] = computed[i2] + normal;
        }
        for normal in &mut computed {
            *normal = normal.normalize_or_zero();
        }
        computed
    };

    if has_normals {
        final_normals = normals;
    }

    let mut tan1 = vec![Vec3::ZERO; positions.len()];
    let mut tan2 = vec![Vec3::ZERO; positions.len()];

    for chunk in indices.chunks_exact(3) {
        let i0 = chunk[0] as usize;
        let i1 = chunk[1] as usize;
        let i2 = chunk[2] as usize;

        let p0 = positions[i0];
        let p1 = positions[i1];
        let p2 = positions[i2];

        let uv0 = tex_coords.get(i0).copied().unwrap_or(Vec2::ZERO);
        let uv1 = tex_coords.get(i1).copied().unwrap_or(Vec2::ZERO);
        let uv2 = tex_coords.get(i2).copied().unwrap_or(Vec2::ZERO);

        let delta_pos1 = p1 - p0;
        let delta_pos2 = p2 - p0;
        let delta_uv1 = uv1 - uv0;
        let delta_uv2 = uv2 - uv0;

        let denom = delta_uv1.x * delta_uv2.y - delta_uv1.y * delta_uv2.x;
        if denom.abs() < 1.0e-6 {
            continue;
        }
        let r = 1.0 / denom;
        let tangent = (delta_pos1 * delta_uv2.y - delta_pos2 * delta_uv1.y) * r;
        let bitangent = (delta_pos2 * delta_uv1.x - delta_pos1 * delta_uv2.x) * r;

        tan1[i0] = tan1[i0] + tangent;
        tan1[i1] = tan1[i1] + tangent;
        tan1[i2] = tan1[i2] + tangent;

        tan2[i0] = tan2[i0] + bitangent;
        tan2[i1] = tan2[i1] + bitangent;
        tan2[i2] = tan2[i2] + bitangent;
    }

    let mut joints: Vec<[u16; 4]> = reader
        .read_joints(0)
        .context("Skinned primitive is missing JOINTS_0 attribute")?
        .into_u16()
        .collect();
    if joints.len() != positions.len() {
        joints.resize(positions.len(), [0, 0, 0, 0]);
    }

    let mut weights: Vec<[f32; 4]> = reader
        .read_weights(0)
        .map(|weights| weights.into_f32().collect())
        .unwrap_or_else(|| vec![[1.0, 0.0, 0.0, 0.0]; positions.len()]);
    if weights.len() != positions.len() {
        weights.resize(positions.len(), [1.0, 0.0, 0.0, 0.0]);
    }

    let vertices: Vec<SkinnedVertex> = positions
        .iter()
        .enumerate()
        .map(|(i, position)| {
            let normal = final_normals[i];
            let mut tangent = tan1[i] - normal * normal.dot(tan1[i]);
            if tangent.length_squared() <= 1.0e-6 {
                tangent = Vec3::X;
            }
            tangent = tangent.normalize_or_zero();
            let bitangent = tan2[i];
            let handedness = if normal.cross(tangent).dot(bitangent) < 0.0 {
                -1.0
            } else {
                1.0
            };
            let joints = joints[i];
            let weights = normalize_weights(weights[i]);
            SkinnedVertex {
                position: [position.x, position.y, position.z],
                normal: [normal.x, normal.y, normal.z],
                uv: tex_coords
                    .get(i)
                    .copied()
                    .unwrap_or_else(|| Vec2::new(0.0, 0.0))
                    .into(),
                tangent: [tangent.x, tangent.y, tangent.z, handedness],
                joints,
                weights,
            }
        })
        .collect();

    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.model_skinned_vertex_buffer"),
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });

    let index_buffer = if indices.is_empty() {
        None
    } else {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.model_skinned_index_buffer"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Some(buffer)
    };

    let materials = build_material_resources(
        primitive,
        device,
        queue,
        material_layout,
        fallback_texture_view,
        fallback_normal_view,
        fallback_metallic_roughness_view,
        fallback_sampler,
        images,
    )?;

    let skin_uniform = SkinUniformRaw {
        model: transform.to_cols_array_2d(),
        joint_info: [skin.joint_count, 0, 0, 0],
        _padding: [0, 0, 0, 0],
    };
    let skin_uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.model_skin_uniform_buffer"),
        contents: bytemuck::bytes_of(&skin_uniform),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let skin_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("render.playground.model_skin_bind_group"),
        layout: skin_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: options_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: skin.joint_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: skin_uniform_buffer.as_entire_binding(),
            },
        ],
    });

    Ok(SkinnedPrimitive {
        vertex_buffer,
        index_buffer,
        index_format: wgpu::IndexFormat::Uint32,
        index_count: indices.len() as u32,
        vertex_count: vertices.len() as u32,
        material_bind_group: materials.bind_group,
        skin_bind_group,
        _material_buffer: materials.buffer,
        _base_color_texture: materials.base_color_texture,
        _normal_texture: materials.normal_texture,
        _metallic_roughness_texture: materials.metallic_roughness_texture,
        _clearcoat_texture: materials.clearcoat_texture,
        _clearcoat_roughness_texture: materials.clearcoat_roughness_texture,
        _clearcoat_normal_texture: materials.clearcoat_normal_texture,
        _sheen_color_texture: materials.sheen_color_texture,
        _sheen_roughness_texture: materials.sheen_roughness_texture,
        _transmission_texture: materials.transmission_texture,
        _skin_uniform_buffer: skin_uniform_buffer,
        double_sided: materials.double_sided,
    })
}

fn create_pipeline(
    device: &wgpu::Device,
    surface_format: wgpu::TextureFormat,
    pipeline_layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    label: &str,
    cull_mode: Option<wgpu::Face>,
    polygon_mode: wgpu::PolygonMode,
    vertex_layouts: &[wgpu::VertexBufferLayout<'_>],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: vertex_layouts,
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode,
            polygon_mode,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn normalize_weights(weights: [f32; 4]) -> [f32; 4] {
    let sum: f32 = weights.iter().copied().sum();
    if sum > 1.0e-6 {
        [
            weights[0] / sum,
            weights[1] / sum,
            weights[2] / sum,
            weights[3] / sum,
        ]
    } else {
        [1.0, 0.0, 0.0, 0.0]
    }
}

fn rgba_from_image(image: &ImageData, srgb: bool) -> Result<(wgpu::TextureFormat, Vec<u8>)> {
    use gltf::image::Format;

    let format = if srgb {
        wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };

    let data = match image.format {
        Format::R8G8B8A8 => image.pixels.clone(),
        Format::R8G8B8 => {
            let mut converted = Vec::with_capacity(image.pixels.len() / 3 * 4);
            for chunk in image.pixels.chunks_exact(3) {
                converted.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            converted
        }
        Format::R8G8 => {
            let mut converted = Vec::with_capacity(image.pixels.len() / 2 * 4);
            for chunk in image.pixels.chunks_exact(2) {
                let luminance = chunk[0];
                let alpha = chunk[1];
                converted.extend_from_slice(&[luminance, luminance, luminance, alpha]);
            }
            converted
        }
        Format::R8 => {
            let mut converted = Vec::with_capacity(image.pixels.len() * 4);
            for &value in &image.pixels {
                converted.extend_from_slice(&[value, value, value, 255]);
            }
            converted
        }
        Format::R16G16B16A16 => {
            let mut converted = Vec::with_capacity(image.pixels.len() / 2);
            for chunk in image.pixels.chunks_exact(8) {
                for channel in chunk.chunks_exact(2).take(4) {
                    let value = u16::from_ne_bytes([channel[0], channel[1]]);
                    converted.push((value >> 8) as u8);
                }
            }
            converted
        }
        Format::R16G16B16 => {
            let mut converted = Vec::with_capacity(image.pixels.len() / 6 * 4);
            for chunk in image.pixels.chunks_exact(6) {
                let r = u16::from_ne_bytes([chunk[0], chunk[1]]);
                let g = u16::from_ne_bytes([chunk[2], chunk[3]]);
                let b = u16::from_ne_bytes([chunk[4], chunk[5]]);
                converted.extend_from_slice(&[(r >> 8) as u8, (g >> 8) as u8, (b >> 8) as u8, 255]);
            }
            converted
        }
        Format::R16G16 => {
            let mut converted = Vec::with_capacity(image.pixels.len());
            for chunk in image.pixels.chunks_exact(4) {
                let l = u16::from_ne_bytes([chunk[0], chunk[1]]);
                let a = u16::from_ne_bytes([chunk[2], chunk[3]]);
                let l8 = (l >> 8) as u8;
                let a8 = (a >> 8) as u8;
                converted.extend_from_slice(&[l8, l8, l8, a8]);
            }
            converted
        }
        Format::R16 => {
            let mut converted = Vec::with_capacity(image.pixels.len() * 2);
            for chunk in image.pixels.chunks_exact(2) {
                let value = u16::from_ne_bytes([chunk[0], chunk[1]]);
                let value = (value >> 8) as u8;
                converted.extend_from_slice(&[value, value, value, 255]);
            }
            converted
        }
        _ => {
            return Err(anyhow!(
                "Unsupported image format {:?} in glTF texture",
                image.format
            ));
        }
    };

    Ok((format, data))
}

fn normal_matrix(transform: &Mat4) -> Mat3 {
    let basis = Mat3::from_cols(
        Vec3::new(
            transform.cols[0].x,
            transform.cols[0].y,
            transform.cols[0].z,
        ),
        Vec3::new(
            transform.cols[1].x,
            transform.cols[1].y,
            transform.cols[1].z,
        ),
        Vec3::new(
            transform.cols[2].x,
            transform.cols[2].y,
            transform.cols[2].z,
        ),
    );
    basis.inverse().unwrap_or(Mat3::IDENTITY).transpose()
}

fn mat4_from_gltf(matrix: [[f32; 4]; 4]) -> Mat4 {
    Mat4::from_cols(
        Vec4::new(matrix[0][0], matrix[0][1], matrix[0][2], matrix[0][3]),
        Vec4::new(matrix[1][0], matrix[1][1], matrix[1][2], matrix[1][3]),
        Vec4::new(matrix[2][0], matrix[2][1], matrix[2][2], matrix[2][3]),
        Vec4::new(matrix[3][0], matrix[3][1], matrix[3][2], matrix[3][3]),
    )
}
