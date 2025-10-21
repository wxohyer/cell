use std::{collections::HashMap, path::Path};

use ::animation::{
    JointPose, Key, Skeleton, SkeletonAnimationClip, SkeletonAnimator, SkeletonInterpolationMode,
    Track,
};
use anyhow::{Context, Result, anyhow};
use bytemuck::{Pod, Zeroable, bytes_of, cast_slice};
use gltf::{
    animation::{self, Property, util::ReadOutputs},
    buffer::Data as BufferData,
    image::Data as ImageData,
};
use math::core::{Mat4, Point3, Quat, Vec2, Vec3, Vec4};
use wgpu::util::DeviceExt;

use crate::scene::material::standard::{
    StandardMaterial, StandardMaterialUniform, TextureReference, TextureSlot,
};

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
struct ObjectUniform {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkinnedObjectUniform {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 4],
    joint_count: u32,
    _padding: [u32; 3],
}
pub struct ModelRenderer {
    static_pipeline_lit: wgpu::RenderPipeline,
    static_pipeline_lit_double_sided: wgpu::RenderPipeline,
    static_pipeline_wireframe: wgpu::RenderPipeline,
    skinned_pipeline_lit: wgpu::RenderPipeline,
    skinned_pipeline_lit_double_sided: wgpu::RenderPipeline,
    skinned_pipeline_wireframe: wgpu::RenderPipeline,
    static_primitives: Vec<StaticPrimitive>,
    skinned_primitives: Vec<SkinnedPrimitive>,
    skeletons: Vec<SkeletonInstance>,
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
        fallback_texture_view: &wgpu::TextureView,
        fallback_normal_view: &wgpu::TextureView,
        fallback_metallic_roughness_view: &wgpu::TextureView,
        fallback_sampler: &wgpu::Sampler,
        path: &Path,
    ) -> Result<(Self, ModelBounds)> {
        let (document, buffers, images) = gltf::import(path)
            .with_context(|| format!("Failed to import glTF file: {}", path.display()))?;

        let object_static_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.playground.model_object_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let object_skinned_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.playground.model_object_skinned_layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX,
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
                ],
            });

        let static_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.playground.model_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/model.wgsl").into()),
        });
        let skinned_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.playground.model_skinned_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/skinned_model.wgsl").into()),
        });

        let static_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("render.playground.model_static_pipeline_layout"),
                bind_group_layouts: &[
                    camera_layout,
                    light_layout,
                    material_layout,
                    options_layout,
                    &object_static_layout,
                ],
                push_constant_ranges: &[],
            });
        let skinned_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("render.playground.model_skinned_pipeline_layout"),
                bind_group_layouts: &[
                    camera_layout,
                    light_layout,
                    material_layout,
                    options_layout,
                    &object_skinned_layout,
                ],
                push_constant_ranges: &[],
            });

        let static_pipeline_lit = create_pipeline(
            device,
            surface_format,
            &static_pipeline_layout,
            &static_shader,
            &[ModelVertex::layout()],
            "render.playground.model_static_pipeline",
            Some(wgpu::Face::Back),
            wgpu::PolygonMode::Fill,
        );
        let static_pipeline_lit_double_sided = create_pipeline(
            device,
            surface_format,
            &static_pipeline_layout,
            &static_shader,
            &[ModelVertex::layout()],
            "render.playground.model_static_pipeline.double_sided",
            None,
            wgpu::PolygonMode::Fill,
        );
        let static_pipeline_wireframe = create_pipeline(
            device,
            surface_format,
            &static_pipeline_layout,
            &static_shader,
            &[ModelVertex::layout()],
            "render.playground.model_static_pipeline.wireframe",
            None,
            if wireframe_supported {
                wgpu::PolygonMode::Line
            } else {
                wgpu::PolygonMode::Fill
            },
        );

        let skinned_pipeline_lit = create_pipeline(
            device,
            surface_format,
            &skinned_pipeline_layout,
            &skinned_shader,
            &[SkinnedVertex::layout()],
            "render.playground.model_skinned_pipeline",
            Some(wgpu::Face::Back),
            wgpu::PolygonMode::Fill,
        );
        let skinned_pipeline_lit_double_sided = create_pipeline(
            device,
            surface_format,
            &skinned_pipeline_layout,
            &skinned_shader,
            &[SkinnedVertex::layout()],
            "render.playground.model_skinned_pipeline.double_sided",
            None,
            wgpu::PolygonMode::Fill,
        );
        let skinned_pipeline_wireframe = create_pipeline(
            device,
            surface_format,
            &skinned_pipeline_layout,
            &skinned_shader,
            &[SkinnedVertex::layout()],
            "render.playground.model_skinned_pipeline.wireframe",
            None,
            if wireframe_supported {
                wgpu::PolygonMode::Line
            } else {
                wgpu::PolygonMode::Fill
            },
        );

        let loaded_skeletons = build_skeletons(&document, &buffers)?;
        let mut skeletons = Vec::new();
        let mut skin_map = vec![None; document.skins().len()];
        for (skin_index, loaded) in loaded_skeletons.into_iter().enumerate() {
            if let Some(data) = loaded {
                let mut animator = SkeletonAnimator::new(data.skeleton, data.clip);
                animator.set_looping(true);
                animator.reset();
                let joint_count = animator.skeleton().joint_count();
                if joint_count == 0 {
                    continue;
                }
                let joint_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("render.playground.model_skinned_joint_buffer"),
                    size: (joint_count * 64) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let mut palette = Vec::with_capacity(joint_count);
                for mat in animator.skin_matrices() {
                    palette.push(mat.to_cols_array_2d());
                }
                if !palette.is_empty() {
                    queue.write_buffer(&joint_buffer, 0, cast_slice(&palette));
                }
                skin_map[skin_index] = Some(skeletons.len());
                skeletons.push(SkeletonInstance {
                    animator,
                    joint_buffer,
                    palette,
                });
            }
        }

        let mut static_primitives = Vec::new();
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
                &object_static_layout,
                &object_skinned_layout,
                fallback_texture_view,
                fallback_normal_view,
                fallback_metallic_roughness_view,
                fallback_sampler,
                &buffers,
                &images,
                &skin_map,
                &skeletons,
                &mut static_primitives,
                &mut skinned_primitives,
                &mut bounds,
            )?;
        }

        if static_primitives.is_empty() && skinned_primitives.is_empty() {
            return Err(anyhow!("glTF scene does not contain any mesh primitives"));
        }

        let renderer = Self {
            static_pipeline_lit,
            static_pipeline_lit_double_sided,
            static_pipeline_wireframe,
            skinned_pipeline_lit,
            skinned_pipeline_lit_double_sided,
            skinned_pipeline_wireframe,
            static_primitives,
            skinned_primitives,
            skeletons,
        };

        Ok((renderer, bounds.into_model_bounds()))
    }
    pub fn update(&mut self, queue: &wgpu::Queue, dt: f32) {
        for skeleton in &mut self.skeletons {
            if skeleton.animator.skeleton().joint_count() == 0 {
                continue;
            }
            skeleton.animator.advance(dt);
            for (dst, mat) in skeleton
                .palette
                .iter_mut()
                .zip(skeleton.animator.skin_matrices().iter())
            {
                *dst = mat.to_cols_array_2d();
            }
            if !skeleton.palette.is_empty() {
                queue.write_buffer(&skeleton.joint_buffer, 0, cast_slice(&skeleton.palette));
            }
        }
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
        pass.set_bind_group(3, options_bind_group, &[]);

        let mut current: Option<(PipelineKind, RenderMode, bool)> = None;

        for primitive in &self.static_primitives {
            let double = primitive.double_sided && !matches!(mode, RenderMode::Wireframe);
            let key = (PipelineKind::Static, mode, double);
            if current != Some(key) {
                let pipeline = match (mode, double) {
                    (RenderMode::Wireframe, _) => &self.static_pipeline_wireframe,
                    (RenderMode::White | RenderMode::Lit, true) => {
                        &self.static_pipeline_lit_double_sided
                    }
                    _ => &self.static_pipeline_lit,
                };
                pass.set_pipeline(pipeline);
                current = Some(key);
            }
            pass.set_bind_group(2, &primitive.material_bind_group, &[]);
            pass.set_bind_group(4, &primitive.object_bind_group, &[]);
            pass.set_vertex_buffer(0, primitive.vertex_buffer.slice(..));
            if let Some(index_buffer) = &primitive.index_buffer {
                pass.set_index_buffer(index_buffer.slice(..), primitive.index_format);
                pass.draw_indexed(0..primitive.index_count, 0, 0..1);
            } else {
                pass.draw(0..primitive.vertex_count, 0..1);
            }
        }

        for primitive in &self.skinned_primitives {
            let double = primitive.double_sided && !matches!(mode, RenderMode::Wireframe);
            let key = (PipelineKind::Skinned, mode, double);
            if current != Some(key) {
                let pipeline = match (mode, double) {
                    (RenderMode::Wireframe, _) => &self.skinned_pipeline_wireframe,
                    (RenderMode::White | RenderMode::Lit, true) => {
                        &self.skinned_pipeline_lit_double_sided
                    }
                    _ => &self.skinned_pipeline_lit,
                };
                pass.set_pipeline(pipeline);
                current = Some(key);
            }
            pass.set_bind_group(2, &primitive.material_bind_group, &[]);
            pass.set_bind_group(4, &primitive.object_bind_group, &[]);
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
#[derive(Clone)]
struct GpuTexture {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

struct StaticPrimitive {
    vertex_buffer: wgpu::Buffer,
    index_buffer: Option<wgpu::Buffer>,
    index_format: wgpu::IndexFormat,
    index_count: u32,
    vertex_count: u32,
    material_bind_group: wgpu::BindGroup,
    object_bind_group: wgpu::BindGroup,
    _object_buffer: wgpu::Buffer,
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

struct SkinnedPrimitive {
    vertex_buffer: wgpu::Buffer,
    index_buffer: Option<wgpu::Buffer>,
    index_format: wgpu::IndexFormat,
    index_count: u32,
    vertex_count: u32,
    material_bind_group: wgpu::BindGroup,
    object_bind_group: wgpu::BindGroup,
    _object_buffer: wgpu::Buffer,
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

struct SkeletonInstance {
    animator: SkeletonAnimator,
    joint_buffer: wgpu::Buffer,
    palette: Vec<[[f32; 4]; 4]>,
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

#[derive(PartialEq, Eq, Hash, Clone, Copy)]
enum PipelineKind {
    Static,
    Skinned,
}
fn load_node(
    node: gltf::Node,
    parent_transform: &Mat4,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material_layout: &wgpu::BindGroupLayout,
    object_static_layout: &wgpu::BindGroupLayout,
    object_skinned_layout: &wgpu::BindGroupLayout,
    fallback_texture_view: &wgpu::TextureView,
    fallback_normal_view: &wgpu::TextureView,
    fallback_metallic_roughness_view: &wgpu::TextureView,
    fallback_sampler: &wgpu::Sampler,
    buffers: &[BufferData],
    images: &[ImageData],
    skin_map: &[Option<usize>],
    skeletons: &[SkeletonInstance],
    static_primitives: &mut Vec<StaticPrimitive>,
    skinned_primitives: &mut Vec<SkinnedPrimitive>,
    bounds: &mut Bounds,
) -> Result<()> {
    let local = mat4_from_gltf(node.transform().matrix());
    let world = parent_transform.mul_mat4(&local);

    if let Some(mesh) = node.mesh() {
        let skin_index = node.skin().map(|skin| skin.index());
        for primitive in mesh.primitives() {
            if let Some(skin_index) = skin_index {
                let Some(skeleton_index) = skin_map.get(skin_index).and_then(|idx| *idx) else {
                    continue;
                };
                let Some(skeleton) = skeletons.get(skeleton_index) else {
                    continue;
                };
                let skinned = load_skinned_primitive(
                    &primitive,
                    &world,
                    device,
                    queue,
                    material_layout,
                    object_skinned_layout,
                    fallback_texture_view,
                    fallback_normal_view,
                    fallback_metallic_roughness_view,
                    fallback_sampler,
                    buffers,
                    images,
                    skeleton.animator.skeleton().joint_count() as u32,
                    &skeleton.joint_buffer,
                    bounds,
                )?;
                skinned_primitives.push(skinned);
            } else {
                let static_primitive = load_static_primitive(
                    &primitive,
                    &world,
                    device,
                    queue,
                    material_layout,
                    object_static_layout,
                    fallback_texture_view,
                    fallback_normal_view,
                    fallback_metallic_roughness_view,
                    fallback_sampler,
                    buffers,
                    images,
                    bounds,
                )?;
                static_primitives.push(static_primitive);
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
            object_static_layout,
            object_skinned_layout,
            fallback_texture_view,
            fallback_normal_view,
            fallback_metallic_roughness_view,
            fallback_sampler,
            buffers,
            images,
            skin_map,
            skeletons,
            static_primitives,
            skinned_primitives,
            bounds,
        )?;
    }

    Ok(())
}
fn load_static_primitive(
    primitive: &gltf::Primitive,
    transform: &Mat4,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material_layout: &wgpu::BindGroupLayout,
    object_layout: &wgpu::BindGroupLayout,
    fallback_texture_view: &wgpu::TextureView,
    fallback_normal_view: &wgpu::TextureView,
    fallback_metallic_roughness_view: &wgpu::TextureView,
    fallback_sampler: &wgpu::Sampler,
    buffers: &[BufferData],
    images: &[ImageData],
    bounds: &mut Bounds,
) -> Result<StaticPrimitive> {
    let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));

    let positions: Vec<Vec3> = reader
        .read_positions()
        .context("Mesh primitive is missing POSITION attribute")?
        .map(|p| Vec3::new(p[0], p[1], p[2]))
        .collect();

    for position in &positions {
        let world_point = transform.transform_point3(Point3::from(*position));
        bounds.include(Vec3::new(world_point.x, world_point.y, world_point.z));
    }

    let tex_coords: Vec<Vec2> = reader
        .read_tex_coords(0)
        .map(|coords| coords.into_f32().map(Vec2::from).collect())
        .unwrap_or_else(|| vec![Vec2::new(0.0, 0.0); positions.len()]);

    let normals: Vec<Vec3> = reader
        .read_normals()
        .map(|n| n.map(|v| Vec3::new(v[0], v[1], v[2])).collect())
        .unwrap_or_else(|| vec![Vec3::ZERO; positions.len()]);

    let indices: Vec<u32> = reader
        .read_indices()
        .map(|indices| indices.into_u32().collect())
        .unwrap_or_else(|| (0..positions.len() as u32).collect());

    let normals = if reader.read_normals().is_some() {
        normals
    } else {
        recompute_normals(&positions, &indices)
    };

    let tangents = compute_tangents(&positions, &tex_coords, &indices, &normals);

    let vertices: Vec<ModelVertex> = positions
        .iter()
        .enumerate()
        .map(|(i, position)| ModelVertex {
            position: [position.x, position.y, position.z],
            normal: [normals[i].x, normals[i].y, normals[i].z],
            uv: [tex_coords[i].x, tex_coords[i].y],
            tangent: [tangents[i].x, tangents[i].y, tangents[i].z, tangents[i].w],
        })
        .collect();

    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.model_vertex_buffer"),
        contents: cast_slice(&vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });

    let index_buffer = if !indices.is_empty() {
        Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.playground.model_index_buffer"),
                contents: cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
        )
    } else {
        None
    };

    let material = primitive.material();
    let standard = StandardMaterial::from_gltf(&material);
    let material_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.model_material_buffer"),
        contents: bytes_of(&StandardMaterialUniform::from(&standard)),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let base_color_texture =
        load_material_texture(device, queue, standard.textures.base_color.as_ref(), images)?;
    let normal_texture =
        load_material_texture(device, queue, standard.textures.normal.as_ref(), images)?;
    let metallic_roughness_texture = load_material_texture(
        device,
        queue,
        standard.textures.metallic_roughness.as_ref(),
        images,
    )?;
    let clearcoat_texture =
        load_material_texture(device, queue, standard.textures.clearcoat.as_ref(), images)?;
    let clearcoat_roughness_texture = load_material_texture(
        device,
        queue,
        standard.textures.clearcoat_roughness.as_ref(),
        images,
    )?;
    let clearcoat_normal_texture = load_material_texture(
        device,
        queue,
        standard.textures.clearcoat_normal.as_ref(),
        images,
    )?;
    let sheen_color_texture = load_material_texture(
        device,
        queue,
        standard.textures.sheen_color.as_ref(),
        images,
    )?;
    let sheen_roughness_texture = load_material_texture(
        device,
        queue,
        standard.textures.sheen_roughness.as_ref(),
        images,
    )?;
    let transmission_texture = load_material_texture(
        device,
        queue,
        standard.textures.transmission.as_ref(),
        images,
    )?;

    let material_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("render.playground.model_material_bind_group"),
        layout: material_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: material_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(
                    base_color_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_texture_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(fallback_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(
                    normal_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_normal_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(
                    metallic_roughness_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_metallic_roughness_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(
                    clearcoat_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_texture_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(
                    clearcoat_roughness_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_texture_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(
                    clearcoat_normal_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_normal_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::TextureView(
                    sheen_color_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_texture_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::TextureView(
                    sheen_roughness_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_texture_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 10,
                resource: wgpu::BindingResource::TextureView(
                    transmission_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_texture_view),
                ),
            },
        ],
    });

    let object_uniform = ObjectUniform {
        model: transform.to_cols_array_2d(),
        normal: normal_matrix(transform).to_cols_array_2d(),
    };

    let object_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.model_object_buffer"),
        contents: bytes_of(&object_uniform),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let object_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("render.playground.model_object_bind_group"),
        layout: object_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: object_buffer.as_entire_binding(),
        }],
    });

    Ok(StaticPrimitive {
        vertex_buffer,
        index_buffer,
        index_format: wgpu::IndexFormat::Uint32,
        index_count: indices.len() as u32,
        vertex_count: vertices.len() as u32,
        material_bind_group,
        object_bind_group,
        _object_buffer: object_buffer,
        _material_buffer: material_buffer,
        _base_color_texture: base_color_texture,
        _normal_texture: normal_texture,
        _metallic_roughness_texture: metallic_roughness_texture,
        _clearcoat_texture: clearcoat_texture,
        _clearcoat_roughness_texture: clearcoat_roughness_texture,
        _clearcoat_normal_texture: clearcoat_normal_texture,
        _sheen_color_texture: sheen_color_texture,
        _sheen_roughness_texture: sheen_roughness_texture,
        _transmission_texture: transmission_texture,
        double_sided: standard.double_sided,
    })
}
fn load_skinned_primitive(
    primitive: &gltf::Primitive,
    transform: &Mat4,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material_layout: &wgpu::BindGroupLayout,
    object_layout: &wgpu::BindGroupLayout,
    fallback_texture_view: &wgpu::TextureView,
    fallback_normal_view: &wgpu::TextureView,
    fallback_metallic_roughness_view: &wgpu::TextureView,
    fallback_sampler: &wgpu::Sampler,
    buffers: &[BufferData],
    images: &[ImageData],
    joint_count: u32,
    joint_buffer: &wgpu::Buffer,
    bounds: &mut Bounds,
) -> Result<SkinnedPrimitive> {
    let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));

    let positions: Vec<Vec3> = reader
        .read_positions()
        .context("Skinned mesh primitive is missing POSITION attribute")?
        .map(|p| Vec3::new(p[0], p[1], p[2]))
        .collect();

    for position in &positions {
        let world_point = transform.transform_point3(Point3::from(*position));
        bounds.include(Vec3::new(world_point.x, world_point.y, world_point.z));
    }

    let tex_coords: Vec<Vec2> = reader
        .read_tex_coords(0)
        .map(|coords| coords.into_f32().map(Vec2::from).collect())
        .unwrap_or_else(|| vec![Vec2::new(0.0, 0.0); positions.len()]);

    let normals: Vec<Vec3> = reader
        .read_normals()
        .map(|n| n.map(|v| Vec3::new(v[0], v[1], v[2])).collect())
        .unwrap_or_else(|| vec![Vec3::ZERO; positions.len()]);

    let indices: Vec<u32> = reader
        .read_indices()
        .map(|indices| indices.into_u32().collect())
        .unwrap_or_else(|| (0..positions.len() as u32).collect());

    let normals = if reader.read_normals().is_some() {
        normals
    } else {
        recompute_normals(&positions, &indices)
    };

    let tangents = compute_tangents(&positions, &tex_coords, &indices, &normals);

    let joints: Vec<[u16; 4]> = reader
        .read_joints(0)
        .context("Skinned mesh primitive is missing JOINTS_0 attribute")?
        .into_u16()
        .map(|j| [j[0], j[1], j[2], j[3]])
        .collect();

    let weights: Vec<[f32; 4]> = reader
        .read_weights(0)
        .context("Skinned mesh primitive is missing WEIGHTS_0 attribute")?
        .into_f32()
        .map(|w| [w[0], w[1], w[2], w[3]])
        .collect();

    let vertices: Vec<SkinnedVertex> = positions
        .iter()
        .enumerate()
        .map(|(i, position)| {
            let normal = normals[i];
            let tangent = tangents[i];
            SkinnedVertex {
                position: [position.x, position.y, position.z],
                normal: [normal.x, normal.y, normal.z],
                uv: [tex_coords[i].x, tex_coords[i].y],
                tangent: [tangent.x, tangent.y, tangent.z, tangent.w],
                joints: joints.get(i).copied().unwrap_or([0, 0, 0, 0]),
                weights: weights.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]),
            }
        })
        .collect();

    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.model_skinned_vertex_buffer"),
        contents: cast_slice(&vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });

    let index_buffer = if !indices.is_empty() {
        Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.playground.model_skinned_index_buffer"),
                contents: cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
        )
    } else {
        None
    };

    let material = primitive.material();
    let standard = StandardMaterial::from_gltf(&material);
    let material_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.model_skinned_material_buffer"),
        contents: bytes_of(&StandardMaterialUniform::from(&standard)),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let base_color_texture =
        load_material_texture(device, queue, standard.textures.base_color.as_ref(), images)?;
    let normal_texture =
        load_material_texture(device, queue, standard.textures.normal.as_ref(), images)?;
    let metallic_roughness_texture = load_material_texture(
        device,
        queue,
        standard.textures.metallic_roughness.as_ref(),
        images,
    )?;
    let clearcoat_texture =
        load_material_texture(device, queue, standard.textures.clearcoat.as_ref(), images)?;
    let clearcoat_roughness_texture = load_material_texture(
        device,
        queue,
        standard.textures.clearcoat_roughness.as_ref(),
        images,
    )?;
    let clearcoat_normal_texture = load_material_texture(
        device,
        queue,
        standard.textures.clearcoat_normal.as_ref(),
        images,
    )?;
    let sheen_color_texture = load_material_texture(
        device,
        queue,
        standard.textures.sheen_color.as_ref(),
        images,
    )?;
    let sheen_roughness_texture = load_material_texture(
        device,
        queue,
        standard.textures.sheen_roughness.as_ref(),
        images,
    )?;
    let transmission_texture = load_material_texture(
        device,
        queue,
        standard.textures.transmission.as_ref(),
        images,
    )?;

    let material_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("render.playground.model_skinned_material_bind_group"),
        layout: material_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: material_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(
                    base_color_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_texture_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(fallback_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(
                    normal_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_normal_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(
                    metallic_roughness_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_metallic_roughness_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(
                    clearcoat_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_texture_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(
                    clearcoat_roughness_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_texture_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(
                    clearcoat_normal_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_normal_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::TextureView(
                    sheen_color_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_texture_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::TextureView(
                    sheen_roughness_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_texture_view),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 10,
                resource: wgpu::BindingResource::TextureView(
                    transmission_texture
                        .as_ref()
                        .map(|t| &t.view)
                        .unwrap_or(fallback_texture_view),
                ),
            },
        ],
    });

    let object_uniform = SkinnedObjectUniform {
        model: transform.to_cols_array_2d(),
        normal: normal_matrix(transform).to_cols_array_2d(),
        joint_count,
        _padding: [0; 3],
    };

    let object_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.model_skinned_object_buffer"),
        contents: bytes_of(&object_uniform),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let object_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("render.playground.model_skinned_object_bind_group"),
        layout: object_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: object_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: joint_buffer,
                    offset: 0,
                    size: None,
                }),
            },
        ],
    });

    Ok(SkinnedPrimitive {
        vertex_buffer,
        index_buffer,
        index_format: wgpu::IndexFormat::Uint32,
        index_count: indices.len() as u32,
        vertex_count: vertices.len() as u32,
        material_bind_group,
        object_bind_group,
        _object_buffer: object_buffer,
        _material_buffer: material_buffer,
        _base_color_texture: base_color_texture,
        _normal_texture: normal_texture,
        _metallic_roughness_texture: metallic_roughness_texture,
        _clearcoat_texture: clearcoat_texture,
        _clearcoat_roughness_texture: clearcoat_roughness_texture,
        _clearcoat_normal_texture: clearcoat_normal_texture,
        _sheen_color_texture: sheen_color_texture,
        _sheen_roughness_texture: sheen_roughness_texture,
        _transmission_texture: transmission_texture,
        double_sided: standard.double_sided,
    })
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
fn create_pipeline(
    device: &wgpu::Device,
    surface_format: wgpu::TextureFormat,
    pipeline_layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    vertex_layouts: &[wgpu::VertexBufferLayout],
    label: &str,
    cull_mode: Option<wgpu::Face>,
    polygon_mode: wgpu::PolygonMode,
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
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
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
                for rgb in chunk.chunks_exact(2) {
                    let value = u16::from_ne_bytes([rgb[0], rgb[1]]);
                    converted.push((value >> 8) as u8);
                }
                converted.push(255);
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
fn recompute_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for chunk in indices.chunks_exact(3) {
        let i0 = chunk[0] as usize;
        let i1 = chunk[1] as usize;
        let i2 = chunk[2] as usize;

        let p0 = positions[i0];
        let p1 = positions[i1];
        let p2 = positions[i2];

        let normal = (p1 - p0).cross(p2 - p0);
        normals[i0] = normals[i0] + normal;
        normals[i1] = normals[i1] + normal;
        normals[i2] = normals[i2] + normal;
    }

    normals.into_iter().map(|n| n.normalize_or_zero()).collect()
}
fn compute_tangents(
    positions: &[Vec3],
    tex_coords: &[Vec2],
    indices: &[u32],
    normals: &[Vec3],
) -> Vec<Vec4> {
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

    positions
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let normal = normals[i];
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
            Vec4::new(tangent.x, tangent.y, tangent.z, handedness)
        })
        .collect()
}
fn normal_matrix(transform: &Mat4) -> Mat4 {
    transform
        .try_inverse()
        .unwrap_or(Mat4::IDENTITY)
        .transpose()
}

fn mat4_from_gltf(matrix: [[f32; 4]; 4]) -> Mat4 {
    Mat4::from_cols(
        Vec4::new(matrix[0][0], matrix[0][1], matrix[0][2], matrix[0][3]),
        Vec4::new(matrix[1][0], matrix[1][1], matrix[1][2], matrix[1][3]),
        Vec4::new(matrix[2][0], matrix[2][1], matrix[2][2], matrix[2][3]),
        Vec4::new(matrix[3][0], matrix[3][1], matrix[3][2], matrix[3][3]),
    )
}
struct LoadedSkeleton {
    skeleton: Skeleton,
    clip: SkeletonAnimationClip,
}

fn build_skeletons(
    document: &gltf::Document,
    buffers: &[BufferData],
) -> Result<Vec<Option<LoadedSkeleton>>> {
    let node_count = document.nodes().count();
    let mut node_transforms = vec![JointPose::IDENTITY; node_count];
    for node in document.nodes() {
        let (translation, rotation, scale) = node.transform().decomposed();
        node_transforms[node.index()] = JointPose {
            translation: Vec3::new(translation[0], translation[1], translation[2]),
            rotation: Quat::new(rotation[0], rotation[1], rotation[2], rotation[3]).normalize(),
            scale: Vec3::new(scale[0], scale[1], scale[2]),
        };
    }

    let skin_count = document.skins().len();
    let mut skeletons: Vec<Option<LoadedSkeleton>> = Vec::with_capacity(skin_count);
    skeletons.resize_with(skin_count, || None);
    let mut node_maps: Vec<Option<HashMap<usize, usize>>> = Vec::with_capacity(skin_count);
    node_maps.resize_with(skin_count, || None);

    for skin in document.skins() {
        let joints: Vec<_> = skin.joints().collect();
        if joints.is_empty() {
            continue;
        }

        let mut node_to_joint = HashMap::new();
        for (i, joint) in joints.iter().enumerate() {
            node_to_joint.insert(joint.index(), i);
        }

        let mut parents = vec![None; joints.len()];
        for joint in &joints {
            let joint_index = *node_to_joint.get(&joint.index()).unwrap();
            for child in joint.children() {
                if let Some(&child_index) = node_to_joint.get(&child.index()) {
                    parents[child_index] = Some(joint_index);
                }
            }
        }

        let mut inverse_bind_matrices = vec![Mat4::IDENTITY; joints.len()];
        if let Some(reader) = skin
            .reader(|buffer| Some(&buffers[buffer.index()]))
            .read_inverse_bind_matrices()
        {
            for (i, matrix) in reader.enumerate() {
                inverse_bind_matrices[i] = mat4_from_gltf(matrix);
            }
        }

        let rest_pose = joints
            .iter()
            .map(|joint| node_transforms[joint.index()])
            .collect();

        skeletons[skin.index()] = Some(LoadedSkeleton {
            skeleton: Skeleton::new(parents, inverse_bind_matrices, rest_pose),
            clip: SkeletonAnimationClip::new(None, 0.0, joints.len()),
        });
        node_maps[skin.index()] = Some(node_to_joint);
    }

    if let Some(animation) = document.animations().next() {
        let animation_name = animation.name().map(|s| s.to_string());
        let mut duration = 0.0f32;
        for channel in animation.channels() {
            let sampler = channel.sampler();
            let reader = channel.reader(|buffer| Some(&buffers[buffer.index()]));
            let Some(inputs) = reader.read_inputs() else {
                continue;
            };
            let times: Vec<f32> = inputs.collect();
            if times.is_empty() {
                continue;
            }
            if let Some(&last) = times.last() {
                duration = duration.max(last);
            }
            let interpolation = match sampler.interpolation() {
                animation::Interpolation::Step => SkeletonInterpolationMode::Step,
                _ => SkeletonInterpolationMode::Linear,
            };
            let target_node = channel.target().node().index();
            let mut target: Option<(usize, usize)> = None;
            for (skin_index, map_opt) in node_maps.iter().enumerate() {
                if let Some(map) = map_opt.as_ref() {
                    if let Some(&joint_index) = map.get(&target_node) {
                        target = Some((skin_index, joint_index));
                        break;
                    }
                }
            }
            let Some((skin_index, joint_index)) = target else {
                continue;
            };
            let Some(skeleton) = skeletons[skin_index].as_mut() else {
                continue;
            };
            let track = skeleton.clip.ensure_track(joint_index);
            if let Some(outputs) = reader.read_outputs() {
                match (channel.target().property(), outputs) {
                    (Property::Translation, ReadOutputs::Translations(values)) => {
                        let values: Vec<Vec3> =
                            values.map(|v| Vec3::new(v[0], v[1], v[2])).collect();
                        let keys = times
                            .iter()
                            .copied()
                            .zip(values.into_iter())
                            .map(|(t, v)| Key { t, v })
                            .collect();
                        track.translation = Some(Track {
                            keys,
                            interpolation,
                        });
                    }
                    (Property::Rotation, ReadOutputs::Rotations(values)) => {
                        let values: Vec<Quat> = values
                            .into_f32()
                            .map(|v| Quat::new(v[0], v[1], v[2], v[3]).normalize())
                            .collect();
                        let keys = times
                            .iter()
                            .copied()
                            .zip(values.into_iter())
                            .map(|(t, v)| Key { t, v })
                            .collect();
                        track.rotation = Some(Track {
                            keys,
                            interpolation,
                        });
                    }
                    (Property::Scale, ReadOutputs::Scales(values)) => {
                        let values: Vec<Vec3> =
                            values.map(|v| Vec3::new(v[0], v[1], v[2])).collect();
                        let keys = times
                            .iter()
                            .copied()
                            .zip(values.into_iter())
                            .map(|(t, v)| Key { t, v })
                            .collect();
                        track.scale = Some(Track {
                            keys,
                            interpolation,
                        });
                    }
                    _ => {}
                }
            }
        }
        for skeleton in skeletons.iter_mut().flatten() {
            skeleton.clip.set_duration(duration);
            if skeleton.clip.name.is_none() {
                skeleton.clip.set_name(animation_name.clone());
            }
        }
    }

    Ok(skeletons)
}
