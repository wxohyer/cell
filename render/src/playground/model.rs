use std::path::Path;

use crate::scene::material::standard::{
    StandardMaterial, StandardMaterialUniform, TextureReference, TextureSlot,
};
use animation::{
    JointPose, JointTrack, Key, MAX_JOINTS, Skeleton, SkeletonClip, SkeletonJoint,
    TrackInterpolation,
};
use anyhow::{Context, Result, anyhow};
use bytemuck::{Pod, Zeroable, cast_slice};
use gltf::{animation::util::ReadOutputs, buffer::Data as BufferData, image::Data as ImageData};
use log::warn;
use math::core::{Mat3, Mat4, Point3, Quat, Vec2, Vec3, Vec4};
use wgpu::util::DeviceExt;

use super::RenderMode;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ModelVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    tangent: [f32; 4],
    joints: [u16; 4],
    weights: [f32; 4],
}

impl ModelVertex {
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
            array_stride: std::mem::size_of::<ModelVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRS,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PrimitiveUniformRaw {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 4],
    joint_count: u32,
    _padding: [u32; 3],
}

impl PrimitiveUniformRaw {
    fn from_transform(transform: &Mat4, joint_count: u32) -> Self {
        let model = transform.to_cols_array_2d();
        let normal_mat = normal_matrix(transform).to_mat4().to_cols_array_2d();
        Self {
            model,
            normal: normal_mat,
            joint_count,
            _padding: [0; 3],
        }
    }
}

pub struct ModelSkin {
    name: Option<String>,
    skeleton: Skeleton,
    animations: Vec<SkeletonClip>,
    joint_buffer: wgpu::Buffer,
}

impl ModelSkin {
    fn new(device: &wgpu::Device, name: Option<String>, skeleton: Skeleton) -> Self {
        let joint_count = skeleton.joint_count();
        let mut identity = Vec::with_capacity(joint_count.max(1));
        for _ in 0..joint_count.max(1) {
            identity.push(Mat4::IDENTITY.to_cols_array());
        }
        let joint_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.model_skin_buffer"),
            contents: cast_slice(&identity),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        Self {
            name,
            skeleton,
            animations: Vec::new(),
            joint_buffer,
        }
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }

    pub fn animations(&self) -> &[SkeletonClip] {
        &self.animations
    }

    pub fn animations_mut(&mut self) -> &mut Vec<SkeletonClip> {
        &mut self.animations
    }

    pub fn joint_count(&self) -> usize {
        self.skeleton.joint_count()
    }

    pub fn joint_buffer(&self) -> &wgpu::Buffer {
        &self.joint_buffer
    }

    pub fn write_joint_matrices(&self, queue: &wgpu::Queue, matrices: &[Mat4]) {
        if matrices.is_empty() {
            return;
        }
        let raw: Vec<[f32; 16]> = matrices.iter().map(Mat4::to_cols_array).collect();
        queue.write_buffer(&self.joint_buffer, 0, cast_slice(&raw));
    }
}

pub struct ModelRenderer {
    pipeline_lit: wgpu::RenderPipeline,
    pipeline_lit_double_sided: wgpu::RenderPipeline,
    pipeline_wireframe: wgpu::RenderPipeline,
    primitives: Vec<ModelPrimitive>,
    skins: Vec<ModelSkin>,
    _default_joint_buffer: wgpu::Buffer,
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
        primitive_layout: &wgpu::BindGroupLayout,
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
                camera_layout,
                light_layout,
                material_layout,
                options_layout,
                primitive_layout,
            ],
            push_constant_ranges: &[],
        });

        let pipeline_lit = create_pipeline(
            device,
            surface_format,
            &pipeline_layout,
            &shader,
            "render.playground.model_pipeline",
            Some(wgpu::Face::Back),
            wgpu::PolygonMode::Fill,
        );
        let pipeline_lit_double_sided = create_pipeline(
            device,
            surface_format,
            &pipeline_layout,
            &shader,
            "render.playground.model_pipeline.double_sided",
            None,
            wgpu::PolygonMode::Fill,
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
        );

        let node_count = document.nodes().len();
        let skin_count = document.skins().len();
        let mut node_joint_map: Vec<Option<(usize, usize)>> = vec![None; node_count];
        let mut skin_index_map: Vec<Option<usize>> = vec![None; skin_count];
        let mut skins = Vec::new();

        for skin in document.skins() {
            let internal_index = skins.len();
            if let Some(slot) = skin_index_map.get_mut(skin.index()) {
                *slot = Some(internal_index);
            }
            let (skeleton, joint_map) = build_skeleton(&document, &skin, node_count, &buffers)?;
            if skeleton.joint_count() > MAX_JOINTS {
                return Err(anyhow!(
                    "Skin '{}' has {} joints which exceeds the supported maximum of {}",
                    skin.name().unwrap_or("<unnamed>"),
                    skeleton.joint_count(),
                    MAX_JOINTS
                ));
            }
            for (node_idx, joint_idx) in joint_map.into_iter().enumerate() {
                if let Some(joint_idx) = joint_idx {
                    node_joint_map[node_idx] = Some((internal_index, joint_idx));
                }
            }
            let name = skin.name().map(|s| s.to_string());
            skins.push(ModelSkin::new(device, name, skeleton));
        }

        load_animations(&document, &buffers, &node_joint_map, &mut skins)?;

        let default_joint_raw = [Mat4::IDENTITY.to_cols_array()];
        let default_joint_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.model_default_joint_buffer"),
            contents: cast_slice(&default_joint_raw),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let mut primitives = Vec::new();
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
                primitive_layout,
                fallback_texture_view,
                fallback_normal_view,
                fallback_metallic_roughness_view,
                fallback_sampler,
                &buffers,
                &images,
                &skins,
                &skin_index_map,
                &default_joint_buffer,
                &mut primitives,
                &mut bounds,
            )?;
        }

        if primitives.is_empty() {
            return Err(anyhow!("glTF scene does not contain any mesh primitives"));
        }

        let model = Self {
            pipeline_lit,
            pipeline_lit_double_sided,
            pipeline_wireframe,
            primitives,
            skins,
            _default_joint_buffer: default_joint_buffer,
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
        pass.set_bind_group(3, options_bind_group, &[]);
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
            pass.set_bind_group(4, &primitive.primitive_bind_group, &[]);
            pass.set_vertex_buffer(0, primitive.vertex_buffer.slice(..));
            if let Some(index_buffer) = &primitive.index_buffer {
                pass.set_index_buffer(index_buffer.slice(..), primitive.index_format);
                pass.draw_indexed(0..primitive.index_count, 0, 0..1);
            } else {
                pass.draw(0..primitive.vertex_count, 0..1);
            }
        }
    }

    pub fn skins(&self) -> &[ModelSkin] {
        &self.skins
    }

    pub fn skin(&self, index: usize) -> Option<&ModelSkin> {
        self.skins.get(index)
    }
}

struct ModelPrimitive {
    vertex_buffer: wgpu::Buffer,
    index_buffer: Option<wgpu::Buffer>,
    index_format: wgpu::IndexFormat,
    index_count: u32,
    vertex_count: u32,
    material_bind_group: wgpu::BindGroup,
    primitive_bind_group: wgpu::BindGroup,
    _primitive_buffer: wgpu::Buffer,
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
    primitive_layout: &wgpu::BindGroupLayout,
    fallback_texture_view: &wgpu::TextureView,
    fallback_normal_view: &wgpu::TextureView,
    fallback_metallic_roughness_view: &wgpu::TextureView,
    fallback_sampler: &wgpu::Sampler,
    buffers: &[BufferData],
    images: &[ImageData],
    skins: &[ModelSkin],
    skin_index_map: &[Option<usize>],
    default_joint_buffer: &wgpu::Buffer,
    primitives: &mut Vec<ModelPrimitive>,
    bounds: &mut Bounds,
) -> Result<()> {
    let local = mat4_from_gltf(node.transform().matrix());
    let world = parent_transform.mul_mat4(&local);

    let skin_index = node
        .skin()
        .and_then(|skin| skin_index_map.get(skin.index()).and_then(|opt| *opt));

    if let Some(mesh) = node.mesh() {
        for primitive in mesh.primitives() {
            let skin_ref = skin_index.and_then(|idx| skins.get(idx));
            primitives.push(load_primitive(
                &primitive,
                &world,
                skin_ref,
                default_joint_buffer,
                device,
                queue,
                material_layout,
                primitive_layout,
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

    for child in node.children() {
        load_node(
            child,
            &world,
            device,
            queue,
            material_layout,
            primitive_layout,
            fallback_texture_view,
            fallback_normal_view,
            fallback_metallic_roughness_view,
            fallback_sampler,
            buffers,
            images,
            skins,
            skin_index_map,
            default_joint_buffer,
            primitives,
            bounds,
        )?;
    }

    Ok(())
}

fn load_primitive(
    primitive: &gltf::Primitive,
    transform: &Mat4,
    skin: Option<&ModelSkin>,
    default_joint_buffer: &wgpu::Buffer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material_layout: &wgpu::BindGroupLayout,
    primitive_layout: &wgpu::BindGroupLayout,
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

    let (mut normals, has_normals) = if let Some(iter) = reader.read_normals() {
        (iter.map(|n| Vec3::new(n[0], n[1], n[2])).collect(), true)
    } else {
        (vec![Vec3::ZERO; positions.len()], false)
    };

    let joints: Vec<[u16; 4]> = reader
        .read_joints(0)
        .map(|iter| iter.into_u16().map(|j| [j[0], j[1], j[2], j[3]]).collect())
        .unwrap_or_else(|| vec![[0, 0, 0, 0]; positions.len()]);

    let weights: Vec<[f32; 4]> = reader
        .read_weights(0)
        .map(|iter| iter.into_f32().map(|w| [w[0], w[1], w[2], w[3]]).collect())
        .unwrap_or_else(|| vec![[1.0, 0.0, 0.0, 0.0]; positions.len()]);

    let indices: Vec<u32> = reader
        .read_indices()
        .map(|indices| indices.into_u32().collect())
        .unwrap_or_else(|| (0..positions.len() as u32).collect());

    for position in &positions {
        let world_point = transform.transform_point3(Point3::from(*position));
        bounds.include(Vec3::new(world_point.x, world_point.y, world_point.z));
    }

    if !has_normals {
        for chunk in indices.chunks_exact(3) {
            let i0 = chunk[0] as usize;
            let i1 = chunk[1] as usize;
            let i2 = chunk[2] as usize;

            let p0 = positions[i0];
            let p1 = positions[i1];
            let p2 = positions[i2];

            let normal = (p1 - p0).cross(p2 - p0).normalize_or_zero();
            normals[i0] = normals[i0] + normal;
            normals[i1] = normals[i1] + normal;
            normals[i2] = normals[i2] + normal;
        }

        for normal in &mut normals {
            *normal = normal.normalize_or_zero();
        }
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

        let uv0 = tex_coords
            .get(i0)
            .copied()
            .unwrap_or_else(|| Vec2::new(0.0, 0.0));
        let uv1 = tex_coords
            .get(i1)
            .copied()
            .unwrap_or_else(|| Vec2::new(0.0, 0.0));
        let uv2 = tex_coords
            .get(i2)
            .copied()
            .unwrap_or_else(|| Vec2::new(0.0, 0.0));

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

    let vertices: Vec<ModelVertex> = positions
        .iter()
        .enumerate()
        .map(|(i, position)| {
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
            let uv = tex_coords
                .get(i)
                .copied()
                .unwrap_or_else(|| Vec2::new(0.0, 0.0));
            ModelVertex {
                position: [position.x, position.y, position.z],
                normal: [normal.x, normal.y, normal.z],
                uv: uv.into(),
                tangent: [tangent.x, tangent.y, tangent.z, handedness],
                joints: joints.get(i).copied().unwrap_or([0, 0, 0, 0]),
                weights: weights.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]),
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
        .unwrap_or(fallback_texture_view);
    let transmission_view = transmission_texture
        .as_ref()
        .map(|tex| &tex.view)
        .unwrap_or(fallback_texture_view);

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

    let joint_count = skin.map(|s| s.joint_count() as u32).unwrap_or(0);
    let primitive_uniform = PrimitiveUniformRaw::from_transform(transform, joint_count);
    let primitive_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.model_primitive_buffer"),
        contents: bytemuck::bytes_of(&primitive_uniform),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });
    let joint_buffer = skin
        .map(|s| s.joint_buffer())
        .unwrap_or(default_joint_buffer);
    let primitive_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("render.playground.model_primitive_bind_group"),
        layout: primitive_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: primitive_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: joint_buffer.as_entire_binding(),
            },
        ],
    });

    Ok(ModelPrimitive {
        vertex_buffer,
        index_buffer,
        index_format: wgpu::IndexFormat::Uint32,
        index_count: indices.len() as u32,
        vertex_count: vertices.len() as u32,
        material_bind_group,
        primitive_bind_group,
        _primitive_buffer: primitive_buffer,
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
        double_sided,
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
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[ModelVertex::layout()],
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

fn build_skeleton(
    document: &gltf::Document,
    skin: &gltf::Skin,
    node_count: usize,
    buffers: &[BufferData],
) -> Result<(Skeleton, Vec<Option<usize>>)> {
    let mut joint_map = vec![None; node_count];
    let joint_nodes: Vec<gltf::Node> = skin.joints().collect();
    let mut joints = Vec::with_capacity(joint_nodes.len());
    let mut rest_pose = Vec::with_capacity(joint_nodes.len());

    for (index, node) in joint_nodes.iter().enumerate() {
        joint_map[node.index()] = Some(index);
    }

    let mut node_parents = vec![None; node_count];
    for node in document.nodes() {
        for child in node.children() {
            node_parents[child.index()] = Some(node.index());
        }
    }

    let mut inverse_bind_matrices = vec![Mat4::IDENTITY; joint_nodes.len()];
    if let Some(reader) = skin
        .reader(|buffer| Some(&buffers[buffer.index()]))
        .read_inverse_bind_matrices()
    {
        for (matrix, value) in inverse_bind_matrices.iter_mut().zip(reader) {
            *matrix = mat4_from_gltf(value);
        }
    }

    for (index, node) in joint_nodes.iter().enumerate() {
        let parent = node_parents[node.index()].and_then(|p| joint_map[p]);
        let (translation, rotation, scale) = node.transform().decomposed();
        let pose = JointPose {
            translation: Vec3::new(translation[0], translation[1], translation[2]),
            rotation: Quat::new(rotation[0], rotation[1], rotation[2], rotation[3]).normalize(),
            scale: Vec3::new(scale[0], scale[1], scale[2]),
        };
        rest_pose.push(pose);
        let inverse_bind = inverse_bind_matrices[index];
        joints.push(SkeletonJoint {
            name: node.name().map(|s| s.to_string()),
            parent,
            inverse_bind,
        });
    }

    Ok((Skeleton::new(joints, rest_pose), joint_map))
}

fn load_animations(
    document: &gltf::Document,
    buffers: &[BufferData],
    node_joint_map: &[Option<(usize, usize)>],
    skins: &mut [ModelSkin],
) -> Result<()> {
    if skins.is_empty() {
        return Ok(());
    }

    for animation in document.animations() {
        let clip_name = animation
            .name()
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("Animation {}", animation.index()));
        let mut per_skin_tracks: Vec<Option<Vec<JointTrack>>> = vec![None; skins.len()];
        let mut duration: f32 = 0.0;

        for channel in animation.channels() {
            let target_node = channel.target().node();
            let Some((skin_index, joint_index)) =
                node_joint_map.get(target_node.index()).and_then(|opt| *opt)
            else {
                continue;
            };
            if skin_index >= skins.len() {
                continue;
            }

            let reader = channel.reader(|buffer| Some(&buffers[buffer.index()]));
            let Some(inputs) = reader.read_inputs() else {
                continue;
            };
            let times: Vec<f32> = inputs.collect();
            if times.is_empty() {
                continue;
            }
            duration = duration.max(*times.last().unwrap());

            let interpolation = match channel.sampler().interpolation() {
                gltf::animation::Interpolation::Linear => TrackInterpolation::Linear,
                gltf::animation::Interpolation::Step => TrackInterpolation::Step,
                gltf::animation::Interpolation::CubicSpline => {
                    warn!(
                        "Unsupported cubic spline interpolation in animation '{}' (channel {}), falling back to linear",
                        clip_name,
                        channel.index()
                    );
                    TrackInterpolation::Linear
                }
            };

            let tracks = per_skin_tracks[skin_index].get_or_insert_with(|| {
                vec![JointTrack::default(); skins[skin_index].joint_count()]
            });
            if joint_index >= tracks.len() {
                continue;
            }
            let track = &mut tracks[joint_index];

            let Some(outputs) = reader.read_outputs() else {
                continue;
            };

            match (channel.target().property(), outputs) {
                (gltf::animation::Property::Translation, ReadOutputs::Translations(values)) => {
                    let values: Vec<Vec3> = values.map(|v| Vec3::new(v[0], v[1], v[2])).collect();
                    if values.len() != times.len() {
                        continue;
                    }
                    let keys = times
                        .iter()
                        .zip(values.into_iter())
                        .map(|(t, value)| Key { t: *t, v: value })
                        .collect();
                    track.set_translation_keys(keys, interpolation);
                }
                (gltf::animation::Property::Rotation, ReadOutputs::Rotations(rotations)) => {
                    let values: Vec<Quat> = rotations
                        .into_f32()
                        .map(|v| Quat::new(v[0], v[1], v[2], v[3]).normalize())
                        .collect();
                    if values.len() != times.len() {
                        continue;
                    }
                    let keys = times
                        .iter()
                        .zip(values.into_iter())
                        .map(|(t, value)| Key { t: *t, v: value })
                        .collect();
                    track.set_rotation_keys(keys, interpolation);
                }
                (gltf::animation::Property::Scale, ReadOutputs::Scales(values)) => {
                    let values: Vec<Vec3> = values.map(|v| Vec3::new(v[0], v[1], v[2])).collect();
                    if values.len() != times.len() {
                        continue;
                    }
                    let keys = times
                        .iter()
                        .zip(values.into_iter())
                        .map(|(t, value)| Key { t: *t, v: value })
                        .collect();
                    track.set_scale_keys(keys, interpolation);
                }
                (gltf::animation::Property::MorphTargetWeights, _) => {
                    continue;
                }
                _ => {}
            }
        }

        for (skin_index, maybe_tracks) in per_skin_tracks.into_iter().enumerate() {
            if let Some(tracks) = maybe_tracks {
                if tracks.iter().all(|track| track.is_empty()) {
                    continue;
                }
                let clip = SkeletonClip::new(clip_name.clone(), duration, tracks);
                skins[skin_index].animations_mut().push(clip);
            }
        }
    }

    Ok(())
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
