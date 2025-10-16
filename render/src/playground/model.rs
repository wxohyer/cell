use std::path::Path;

use anyhow::{Context, Result, anyhow};
use bytemuck::{Pod, Zeroable};
use gltf::{buffer::Data as BufferData, image::Data as ImageData};
use math::core::{Mat3, Mat4, Point3, Vec2, Vec3, Vec4};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ModelVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

impl ModelVertex {
    fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
        const ATTRS: [wgpu::VertexAttribute; 3] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ModelVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRS,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MaterialUniform {
    base_color_factor: [f32; 4],
}

pub struct ModelRenderer {
    pipeline: wgpu::RenderPipeline,
    pipeline_double_sided: wgpu::RenderPipeline,
    primitives: Vec<ModelPrimitive>,
}

impl ModelRenderer {
    #[allow(clippy::too_many_arguments)]
    pub fn from_gltf(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
        camera_layout: &wgpu::BindGroupLayout,
        light_layout: &wgpu::BindGroupLayout,
        material_layout: &wgpu::BindGroupLayout,
        fallback_texture_view: &wgpu::TextureView,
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
            bind_group_layouts: &[camera_layout, light_layout, material_layout],
            push_constant_ranges: &[],
        });

        let pipeline = create_pipeline(
            device,
            surface_format,
            &pipeline_layout,
            &shader,
            "render.playground.model_pipeline",
            Some(wgpu::Face::Back),
        );
        let pipeline_double_sided = create_pipeline(
            device,
            surface_format,
            &pipeline_layout,
            &shader,
            "render.playground.model_pipeline.double_sided",
            None,
        );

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
                fallback_texture_view,
                fallback_sampler,
                &buffers,
                &images,
                &mut primitives,
                &mut bounds,
            )?;
        }

        if primitives.is_empty() {
            return Err(anyhow!("glTF scene does not contain any mesh primitives"));
        }

        let model = Self {
            pipeline,
            pipeline_double_sided,
            primitives,
        };
        Ok((model, bounds.into_model_bounds()))
    }

    pub fn draw<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        camera_bind_group: &'a wgpu::BindGroup,
        light_bind_group: &'a wgpu::BindGroup,
    ) {
        pass.set_bind_group(0, camera_bind_group, &[]);
        pass.set_bind_group(1, light_bind_group, &[]);
        let mut current_pipeline: Option<bool> = None;
        for primitive in &self.primitives {
            let use_double_sided = primitive.double_sided;
            if current_pipeline != Some(use_double_sided) {
                let pipeline = if use_double_sided {
                    &self.pipeline_double_sided
                } else {
                    &self.pipeline
                };
                pass.set_pipeline(pipeline);
                current_pipeline = Some(use_double_sided);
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
    _texture: Option<GpuTexture>,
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
    fn from_image(device: &wgpu::Device, queue: &wgpu::Queue, image: &ImageData) -> Result<Self> {
        let (format, data) = rgba_from_image(image)?;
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

fn load_node(
    node: gltf::Node,
    parent_transform: &Mat4,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material_layout: &wgpu::BindGroupLayout,
    fallback_texture_view: &wgpu::TextureView,
    fallback_sampler: &wgpu::Sampler,
    buffers: &[BufferData],
    images: &[ImageData],
    primitives: &mut Vec<ModelPrimitive>,
    bounds: &mut Bounds,
) -> Result<()> {
    let local = mat4_from_gltf(node.transform().matrix());
    let world = parent_transform.mul_mat4(&local);

    if let Some(mesh) = node.mesh() {
        for primitive in mesh.primitives() {
            primitives.push(load_primitive(
                &primitive,
                &world,
                device,
                queue,
                material_layout,
                fallback_texture_view,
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
            fallback_texture_view,
            fallback_sampler,
            buffers,
            images,
            primitives,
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

    let vertices: Vec<ModelVertex> = transformed_positions
        .iter()
        .enumerate()
        .map(|(i, position)| ModelVertex {
            position: [position.x, position.y, position.z],
            normal: [
                transformed_normals[i].x,
                transformed_normals[i].y,
                transformed_normals[i].z,
            ],
            uv: tex_coords
                .get(i)
                .copied()
                .unwrap_or_else(|| Vec2::new(0.0, 0.0))
                .into(),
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

    let material = primitive.material();
    let double_sided = material.double_sided();
    let pbr = material.pbr_metallic_roughness();
    let factor = pbr.base_color_factor();

    let material_uniform = MaterialUniform {
        base_color_factor: factor,
    };

    let material_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.playground.model_material_buffer"),
        contents: bytemuck::bytes_of(&material_uniform),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let texture = pbr
        .base_color_texture()
        .map(|info| info.texture().source().index())
        .and_then(|index| images.get(index))
        .map(|image_data| GpuTexture::from_image(device, queue, image_data))
        .transpose()?;

    let texture_view = texture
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
                resource: wgpu::BindingResource::TextureView(texture_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(fallback_sampler),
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
        _material_buffer: material_buffer,
        _texture: texture,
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

fn rgba_from_image(image: &ImageData) -> Result<(wgpu::TextureFormat, Vec<u8>)> {
    use gltf::image::Format;

    let (format, data) = match image.format {
        Format::R8G8B8A8 => (wgpu::TextureFormat::Rgba8UnormSrgb, image.pixels.clone()),
        Format::R8G8B8 => {
            let mut converted = Vec::with_capacity(image.pixels.len() / 3 * 4);
            for chunk in image.pixels.chunks_exact(3) {
                converted.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            (wgpu::TextureFormat::Rgba8UnormSrgb, converted)
        }
        Format::R8 => {
            let mut converted = Vec::with_capacity(image.pixels.len() * 4);
            for &value in &image.pixels {
                converted.extend_from_slice(&[value, value, value, 255]);
            }
            (wgpu::TextureFormat::Rgba8UnormSrgb, converted)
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
