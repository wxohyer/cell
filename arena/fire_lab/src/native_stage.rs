//! Fire Pro 本地舞台资源与原生不透明渲染。网格、纹理和实例在切换预设时准备。

use std::{collections::HashMap, ops::Range};

use anyhow::{Context, Result, bail, ensure};
use bytemuck::{Pod, Zeroable};
use gltf::{Document, Node, Primitive, buffer, image, mesh};
use math::core::{Mat4, Vec4};
use wgpu::util::DeviceExt;

use crate::{
    gpu::Uniform,
    hdr_output::HDR_FORMAT,
    library::scene_lights::{FIXED_LIGHTS, ScenePointLight},
    recipe::PresetRecipe,
};

#[derive(Clone, Copy)]
pub struct Assets {
    pub stages: &'static [u8],
    pub daylight: &'static [u8],
    /// 可选的舞台布光函数，提供 `stageEnvironment` 和 `stageLighting`。
    pub stage_lighting_shader: Option<&'static str>,
    /// 可选的深度测试叠加层，提供 `overlay_vertex` 和 `overlay_fragment`。
    pub overlay_shader: Option<&'static str>,
    /// 可选的体积材质函数 `volumeMaterial`，由直接光线积分和切片共用。
    pub volume_shader: Option<&'static str>,
}

impl Assets {
    /// 从舞台资源提取可见字形的局部三角形，供发射与碰撞共用。
    pub fn letter_triangles(self) -> Result<Vec<[f64; 3]>> {
        let glb = gltf::Gltf::from_slice(self.stages).context("解析文字舞台资源")?;
        let blob = glb.blob.as_deref().context("文字舞台缺少二进制网格")?;
        let scene = glb
            .scenes()
            .find(|scene| scene.name() == Some("flaming-letters"))
            .context("未找到火焰文字舞台")?;
        let mut glyphs = scene
            .nodes()
            .filter(|node| node.name() != Some("stage-ground"))
            .filter_map(|node| node.mesh());
        let mesh = glyphs.next().context("文字舞台缺少字形网格")?;
        ensure!(glyphs.next().is_none(), "文字舞台包含多个字形网格");
        let mut triangles = Vec::new();
        for primitive in mesh.primitives() {
            ensure!(
                primitive.mode() == mesh::Mode::Triangles,
                "字形需要三角形拓扑"
            );
            let reader = primitive
                .reader(|buffer| matches!(buffer.source(), buffer::Source::Bin).then_some(blob));
            let positions: Vec<_> = reader
                .read_positions()
                .context("字形缺少位置")?
                .map(|point| point.map(f64::from))
                .collect();
            if let Some(indices) = reader.read_indices() {
                for index in indices.into_u32() {
                    triangles.push(*positions.get(index as usize).context("字形顶点索引越界")?);
                }
            } else {
                triangles.extend(positions);
            }
        }
        Ok(triangles)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    uv2: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    world: [[f32; 4]; 4],
    normal: [[f32; 4]; 3],
    pivot: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    projection: [[f32; 4]; 4],
    eye: [f32; 4],
    forward: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    optics: [f32; 4],
    point_lights: [PointLight; FIXED_LIGHTS],
    motion: [f32; 4],
    control: [u32; 4],
    overlay: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PointLight {
    position_inverse_range_squared: [f32; 4],
    radiance: [f32; 4],
}

impl From<ScenePointLight> for PointLight {
    fn from(light: ScenePointLight) -> Self {
        let [x, y, z] = light.position;
        let [r, g, b] = light.color.map(|channel| channel * light.intensity);
        Self {
            position_inverse_range_squared: [x, y, z, light.distance.recip().powi(2)],
            radiance: [r, g, b, 0.0],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Surface {
    base_color: [f32; 4],
    emissive_cutoff: [f32; 4],
    properties: [f32; 4],
    uv_transform: [f32; 4],
    uv_rotation: [f32; 4],
    uv_sets: [u32; 4],
}

struct PrimitiveGpu {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    material: Option<usize>,
}

struct Gathered<'a> {
    primitive: Primitive<'a>,
    instances: Vec<(usize, Instance)>,
}

struct Batch {
    key: (usize, usize),
    instances: Range<u32>,
}

struct MaterialGpu {
    group: wgpu::BindGroup,
    double_sided: bool,
    alpha_mask: bool,
}

pub(crate) struct NativeStage {
    asset: Assets,
    document: Document,
    buffers: Vec<buffer::Data>,
    images: Vec<image::Data>,
    textures: HashMap<(usize, bool), wgpu::TextureView>,
    materials: HashMap<Option<usize>, MaterialGpu>,
    geometry: HashMap<(usize, usize), PrimitiveGpu>,
    instances: Option<wgpu::Buffer>,
    batches: Vec<Batch>,
    animated_nodes: Vec<usize>,
    animated_instances: Vec<Instance>,
    animated_instances_dirty: bool,
    animated_tick: Option<u64>,
    active: Option<(PresetRecipe, bool)>,
    frame: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    material_layout: wgpu::BindGroupLayout,
    stage_opaque_cull: wgpu::RenderPipeline,
    stage_opaque_double: wgpu::RenderPipeline,
    stage_masked_double: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    overlay_pipeline: Option<wgpu::RenderPipeline>,
    show_overlay: bool,
    white: wgpu::TextureView,
    neutral_normal: wgpu::TextureView,
    black: wgpu::TextureView,
}

const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x2];
const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 8] = wgpu::vertex_attr_array![4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4,
                             8 => Float32x4, 9 => Float32x4, 10 => Float32x4, 11 => Float32x4];

impl NativeStage {
    pub(crate) fn matches(&self, asset: Assets) -> bool {
        std::ptr::eq(self.asset.stages, asset.stages)
            && std::ptr::eq(self.asset.daylight, asset.daylight)
            && self.asset.stage_lighting_shader == asset.stage_lighting_shader
            && self.asset.overlay_shader == asset.overlay_shader
            && self.asset.volume_shader == asset.volume_shader
    }

    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, asset: Assets) -> Result<Self> {
        let (document, buffers, images) =
            gltf::import_slice(asset.stages).context("读取 Fire Pro GLB 舞台资源")?;
        let daylight = cube_map(device, queue, asset.daylight)?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("原生 Fire Pro 舞台着色器"),
            source: wgpu::ShaderSource::Wgsl(
                [
                    include_str!("native_stage.wgsl"),
                    asset
                        .stage_lighting_shader
                        .unwrap_or(include_str!("native_daylight.wgsl")),
                    asset.overlay_shader.unwrap_or_default(),
                ]
                .join("\n")
                .into(),
            ),
        });
        let uniform_entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let texture_entry = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("舞台相机和天空布局"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                texture_entry(1, wgpu::TextureViewDimension::Cube),
                sampler_entry(2),
            ],
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("舞台材质布局"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                sampler_entry(1),
                texture_entry(2, wgpu::TextureViewDimension::D2),
                texture_entry(3, wgpu::TextureViewDimension::D2),
                texture_entry(4, wgpu::TextureViewDimension::D2),
                texture_entry(5, wgpu::TextureViewDimension::D2),
                texture_entry(6, wgpu::TextureViewDimension::D2),
            ],
        });
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("舞台帧参数"),
            size: size_of::<Frame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sky_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let frame_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("舞台相机和天空"),
            layout: &frame_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&daylight),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sky_sampler),
                },
            ],
        });
        let make_pipeline = |sky: bool, masked: bool, cull_back: bool| {
            let bind_group_layouts: &[Option<&wgpu::BindGroupLayout>] = if sky {
                &[Some(&frame_layout)]
            } else {
                &[Some(&frame_layout), Some(&material_layout)]
            };
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("原生舞台管线布局"),
                bind_group_layouts,
                immediate_size: 0,
            });
            let expanded_layouts = [
                Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &VERTEX_ATTRIBUTES,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &INSTANCE_ATTRIBUTES,
                }),
            ];
            let frag_entry = if sky {
                "sky_fragment"
            } else if masked {
                "mesh_fragment_masked"
            } else {
                "mesh_fragment_opaque"
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if sky {
                    "原始天空背景"
                } else if masked {
                    "原始舞台镂空模型"
                } else {
                    "原始舞台不透明模型"
                }),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(if sky { "sky_vertex" } else { "mesh_vertex" }),
                    buffers: if sky { &[] } else { &expanded_layouts },
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(frag_entry),
                    targets: &[Some(HDR_FORMAT.into())],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: if cull_back {
                        Some(wgpu::Face::Back)
                    } else {
                        None
                    },
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(!sky),
                    depth_compare: Some(if sky {
                        wgpu::CompareFunction::LessEqual
                    } else {
                        wgpu::CompareFunction::Less
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let sky_pipeline = make_pipeline(true, false, false);
        let stage_opaque_cull = make_pipeline(false, false, true);
        let stage_opaque_double = make_pipeline(false, false, false);
        let stage_masked_double = make_pipeline(false, true, false);
        let overlay_pipeline = asset.overlay_shader.map(|_| {
            let overlay_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("视口叠加布局"),
                bind_group_layouts: &[Some(&frame_layout)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("视口叠加"),
                layout: Some(&overlay_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("overlay_vertex"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("overlay_fragment"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::One,
                                dst_factor: wgpu::BlendFactor::One,
                                operation: wgpu::BlendOperation::Add,
                            },
                            alpha: wgpu::BlendComponent::REPLACE,
                        }),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        });
        Ok(Self {
            asset,
            document,
            buffers,
            images,
            textures: HashMap::new(),
            materials: HashMap::new(),
            geometry: HashMap::new(),
            instances: None,
            batches: Vec::new(),
            animated_nodes: Vec::new(),
            animated_instances: Vec::new(),
            animated_instances_dirty: false,
            animated_tick: None,
            active: None,
            frame,
            frame_group,
            material_layout,
            stage_opaque_cull,
            stage_opaque_double,
            stage_masked_double,
            sky_pipeline,
            overlay_pipeline,
            show_overlay: false,
            white: create_texture(device, queue, 1, 1, &[255, 255, 255, 255], false),
            neutral_normal: create_texture(device, queue, 1, 1, &[128, 128, 255, 255], false),
            black: create_texture(device, queue, 1, 1, &[0, 0, 0, 255], false),
        })
    }

    fn select(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        recipe: PresetRecipe,
        animated: bool,
    ) -> Result<()> {
        if self.active == Some((recipe, animated)) {
            return Ok(());
        }
        let scene = if animated {
            self.document.default_scene()
        } else {
            self.document
                .scenes()
                .find(|scene| scene.name() == Some(recipe_name(recipe)))
        }
        .context("GLB 中缺少对应预设舞台")?;
        let mut gathered = std::collections::BTreeMap::new();
        for node in scene.nodes() {
            gather(node, Mat4::IDENTITY, [0.; 4], &mut gathered)?;
        }
        let mut instances = Vec::new();
        self.animated_nodes.clear();
        self.animated_tick = None;
        let mut batches = Vec::with_capacity(gathered.len());
        for (key, group) in gathered {
            if !self.geometry.contains_key(&key) {
                if let Some(geometry) = load_primitive(device, &self.buffers, group.primitive)? {
                    self.geometry.insert(key, geometry);
                } else {
                    continue;
                }
            }
            let first = instances.len() as u32;
            for (node, instance) in group.instances {
                instances.push(instance);
                if animated {
                    self.animated_nodes.push(node);
                }
            }
            batches.push(Batch {
                key,
                instances: first..instances.len() as u32,
            });
        }
        for batch in &batches {
            let index = self.geometry[&batch.key].material;
            if !self.materials.contains_key(&index) {
                let material = index.and_then(|index| self.document.materials().nth(index));
                let gpu = create_material(
                    device,
                    queue,
                    &self.material_layout,
                    &self.images,
                    &mut self.textures,
                    [&self.white, &self.neutral_normal, &self.black],
                    material,
                )?;
                self.materials.insert(index, gpu);
            }
        }
        self.instances = (!instances.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("舞台实例变换"),
                contents: bytemuck::cast_slice(&instances),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            })
        });
        self.animated_instances = if animated { instances } else { Vec::new() };
        self.animated_instances_dirty = false;
        self.batches = batches;
        self.active = Some((recipe, animated));
        Ok(())
    }

    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        recipe: PresetRecipe,
        view_projection: Mat4,
        uniform: Uniform,
        lights: &[ScenePointLight],
        node_poses: Option<(u64, &[Mat4])>,
        overlay: [f32; 4],
    ) -> Result<()> {
        self.select(device, queue, recipe, node_poses.is_some())?;
        if let Some((tick, worlds)) = node_poses
            && self.animated_tick != Some(tick)
            && let Some(buffer) = &self.instances
        {
            for (&node, instance) in self.animated_nodes.iter().zip(&mut self.animated_instances) {
                let world = *worlds.get(node).context("舞台节点缺少预览变换")?;
                self.animated_instances_dirty |= update_animated_instance(instance, world)?;
            }
            if self.animated_instances_dirty {
                // 如果前一帧在更新中途失败，保留尚未上传的实例修改。
                queue.write_buffer(buffer, 0, bytemuck::cast_slice(&self.animated_instances));
                self.animated_instances_dirty = false;
            }
            self.animated_tick = Some(tick);
        }
        let mut point_lights = [PointLight::zeroed(); FIXED_LIGHTS];
        for (slot, light) in point_lights.iter_mut().zip(lights.iter().copied()) {
            *slot = light.into();
        }
        let params = Frame {
            projection: view_projection.to_cols_array_2d(),
            eye: uniform.eye,
            forward: uniform.forward,
            right: uniform.right,
            up: uniform.up,
            optics: uniform.optics,
            point_lights,
            motion: [
                uniform.simulation[0],
                uniform.eye[3],
                uniform.up[3],
                uniform.right[3],
            ],
            control: [
                lights.len().min(FIXED_LIGHTS) as u32,
                uniform.control[1],
                uniform.control[2],
                uniform.control[3],
            ],
            overlay,
        };
        self.show_overlay = overlay[3] > 0.;
        queue.write_buffer(&self.frame, 0, bytemuck::bytes_of(&params));
        Ok(())
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(instances) = &self.instances {
            pass.set_bind_group(0, &self.frame_group, &[]);
            pass.set_vertex_buffer(1, instances.slice(..));
            let mut active_pipeline: Option<u8> = None;
            let mut selected = None;
            for batch in &self.batches {
                let model = &self.geometry[&batch.key];
                let mat = &self.materials[&model.material];
                let pipeline_kind = if mat.alpha_mask {
                    2u8
                } else if mat.double_sided {
                    1u8
                } else {
                    0u8
                };
                if active_pipeline != Some(pipeline_kind) {
                    let pipeline = match pipeline_kind {
                        0 => &self.stage_opaque_cull,
                        1 => &self.stage_opaque_double,
                        _ => &self.stage_masked_double,
                    };
                    pass.set_pipeline(pipeline);
                    active_pipeline = Some(pipeline_kind);
                }
                if selected != Some(model.material) {
                    pass.set_bind_group(1, &mat.group, &[]);
                    selected = Some(model.material);
                }
                pass.set_vertex_buffer(0, model.vertices.slice(..));
                pass.set_index_buffer(model.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..model.count, 0, batch.instances.clone());
            }
        }
        // 天空后置绘制，仅填充未被舞台几何遮挡的远裁面像素（depth == 1.0）。
        pass.set_pipeline(&self.sky_pipeline);
        pass.set_bind_group(0, &self.frame_group, &[]);
        pass.draw(0..3, 0..1);
        if self.show_overlay
            && let Some(pipeline) = &self.overlay_pipeline
        {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.frame_group, &[]);
            pass.draw(0..6, 0..1);
        }
    }
}

fn recipe_name(recipe: PresetRecipe) -> &'static str {
    match recipe {
        PresetRecipe::Empty => "empty",
        PresetRecipe::Campfire => "campfire",
        PresetRecipe::FlamingLetters => "flaming-letters",
        PresetRecipe::Fireplace => "fireplace",
        PresetRecipe::IndustrialSmoke => "industrial-smoke",
        PresetRecipe::MagicalFire => "magical-fire",
        PresetRecipe::DelayedIgnition => "delayed-ignition",
        PresetRecipe::Projectiles => "projectiles",
        PresetRecipe::Flamethrower => "flamethrower",
        PresetRecipe::FireTornado => "fire-tornado",
        PresetRecipe::FuelFireball => "fuel-fireball",
        PresetRecipe::MovingEmitter | PresetRecipe::PrewarmedTrail => "moving-emitter",
    }
}

fn matrix(cols: [[f32; 4]; 4]) -> Mat4 {
    let col = |v: [f32; 4]| Vec4::new(v[0], v[1], v[2], v[3]);
    Mat4::from_cols(col(cols[0]), col(cols[1]), col(cols[2]), col(cols[3]))
}

fn gather<'a>(
    node: Node<'a>,
    parent: Mat4,
    inherited: [f32; 4],
    grouped: &mut std::collections::BTreeMap<(usize, usize), Gathered<'a>>,
) -> Result<()> {
    let world = parent.mul_mat4(&matrix(node.transform().matrix()));
    let marker = match node.name() {
        Some("stage-ground") => 1.0,
        Some("flamethrower-nozzle") => 2.0,
        Some("moving-sphere") => 3.0,
        Some("projectile-orb") => 4.0,
        _ => 0.0,
    };
    let [x, y, z, _] = world.to_cols_array_2d()[3];
    let pivot = if marker == 0.0 {
        inherited
    } else {
        [x, y, z, marker]
    };
    if let Some(mesh) = node.mesh() {
        let instance = instance_at(world, pivot)?;
        for primitive in mesh.primitives() {
            grouped
                .entry((mesh.index(), primitive.index()))
                .or_insert_with(|| Gathered {
                    primitive,
                    instances: Vec::new(),
                })
                .instances
                .push((node.index(), instance));
        }
    }
    for child in node.children() {
        gather(child, world, pivot, grouped)?;
    }
    Ok(())
}

fn update_animated_instance(instance: &mut Instance, world: Mat4) -> Result<bool> {
    if instance.world != world.to_cols_array_2d() {
        *instance = instance_at(world, [0.; 4])?;
        return Ok(true);
    }
    // 动画节点不使用静态舞台的枢轴标记。
    let pivot_changed = instance.pivot != [0.; 4];
    instance.pivot = [0.; 4];
    Ok(pivot_changed)
}

#[cfg(test)]
#[test]
fn animated_instance_only_changes_for_a_new_world_or_static_pivot() {
    let mut instance = instance_at(Mat4::IDENTITY, [1., 2., 3., 4.]).unwrap();
    assert!(update_animated_instance(&mut instance, Mat4::IDENTITY).unwrap());
    assert_eq!(instance.pivot, [0.; 4]);
    assert!(!update_animated_instance(&mut instance, Mat4::IDENTITY).unwrap());

    let world = matrix([
        [2., 0., 0., 0.],
        [0., 3., 0., 0.],
        [0., 0., 4., 0.],
        [1., 2., 3., 1.],
    ]);
    let expected = instance_at(world, [0.; 4]).unwrap();
    assert!(update_animated_instance(&mut instance, world).unwrap());
    assert_eq!(instance.world, expected.world);
    assert_eq!(instance.normal, expected.normal);
    assert!(!update_animated_instance(&mut instance, world).unwrap());
}

fn instance_at(world: Mat4, pivot: [f32; 4]) -> Result<Instance> {
    let inverse = world
        .inverse()
        .context("舞台网格变换不可逆")?
        .to_cols_array_2d();
    let normal = std::array::from_fn(|column| {
        [
            inverse[0][column],
            inverse[1][column],
            inverse[2][column],
            0.,
        ]
    });
    Ok(Instance {
        world: world.to_cols_array_2d(),
        normal,
        pivot,
    })
}

fn load_primitive(
    device: &wgpu::Device,
    buffers: &[buffer::Data],
    primitive: Primitive<'_>,
) -> Result<Option<PrimitiveGpu>> {
    ensure!(
        primitive.mode() == mesh::Mode::Triangles,
        "舞台网格需要三角形拓扑"
    );
    let reader =
        primitive.reader(|buffer| buffers.get(buffer.index()).map(|value| value.0.as_slice()));
    let position = reader.read_positions().context("原始网格缺少位置")?;
    let mut vertices: Vec<_> = position
        .map(|position| Vertex {
            position,
            normal: [0., 1., 0.],
            uv: [0.; 2],
            uv2: [0.; 2],
        })
        .collect();
    if let Some(values) = reader.read_normals() {
        for (vertex, value) in vertices.iter_mut().zip(values) {
            vertex.normal = value;
        }
    }
    if let Some(values) = reader.read_tex_coords(0) {
        for (vertex, value) in vertices.iter_mut().zip(values.into_f32()) {
            vertex.uv = value;
            vertex.uv2 = value;
        }
    }
    if let Some(values) = reader.read_tex_coords(1) {
        for (vertex, value) in vertices.iter_mut().zip(values.into_f32()) {
            vertex.uv2 = value;
        }
    }
    let indices: Vec<u32> = reader.read_indices().map_or_else(
        || (0..vertices.len() as u32).collect(),
        |values| values.into_u32().collect(),
    );
    if indices.is_empty() {
        return Ok(None);
    }
    let buffer = |label, contents, usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents,
            usage,
        })
    };
    Ok(Some(PrimitiveGpu {
        vertices: buffer(
            "舞台顶点",
            bytemuck::cast_slice(&vertices),
            wgpu::BufferUsages::VERTEX,
        ),
        indices: buffer(
            "舞台索引",
            bytemuck::cast_slice(&indices),
            wgpu::BufferUsages::INDEX,
        ),
        count: indices.len() as u32,
        material: primitive.material().index(),
    }))
}

fn create_material(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    images: &[image::Data],
    textures: &mut HashMap<(usize, bool), wgpu::TextureView>,
    fallback: [&wgpu::TextureView; 3],
    material: Option<gltf::Material<'_>>,
) -> Result<MaterialGpu> {
    let metallic_roughness = material
        .as_ref()
        .map(gltf::Material::pbr_metallic_roughness);
    let base = metallic_roughness
        .as_ref()
        .and_then(|pbr| pbr.base_color_texture());
    let rough = metallic_roughness
        .as_ref()
        .and_then(|pbr| pbr.metallic_roughness_texture());
    let normal = material.as_ref().and_then(gltf::Material::normal_texture);
    let occlusion = material
        .as_ref()
        .and_then(gltf::Material::occlusion_texture);
    let emissive = material.as_ref().and_then(gltf::Material::emissive_texture);
    let binding = |texture: gltf::Texture<'_>, srgb| (texture.source().index(), srgb);
    let layers = [
        base.as_ref().map(|t| binding(t.texture(), true)),
        normal.as_ref().map(|t| binding(t.texture(), false)),
        rough.as_ref().map(|t| binding(t.texture(), false)),
        occlusion.as_ref().map(|t| binding(t.texture(), false)),
        emissive.as_ref().map(|t| binding(t.texture(), true)),
    ];
    for key in layers.iter().flatten().copied() {
        if let std::collections::hash_map::Entry::Vacant(slot) = textures.entry(key) {
            let image = images.get(key.0).context("舞台材质引用了不存在的纹理")?;
            let rgba = rgba8(image)?;
            slot.insert(create_texture(
                device,
                queue,
                image.width,
                image.height,
                &rgba,
                key.1,
            ));
        }
    }
    let transform = base.as_ref().and_then(|info| info.texture_transform());
    let angle = transform.as_ref().map_or(0.0, |t| t.rotation());
    let [sx, sy] = transform.as_ref().map_or([1.0, 1.0], |t| t.scale());
    let [tx, ty] = transform.as_ref().map_or([0.0, 0.0], |t| t.offset());
    let [r, g, b] = material.as_ref().map_or([0.0; 3], |m| {
        let strength = m.emissive_strength().unwrap_or(1.0);
        m.emissive_factor().map(|v| v * strength)
    });
    let cutoff = material
        .as_ref()
        .filter(|m| m.alpha_mode() == gltf::material::AlphaMode::Mask)
        .map_or(-1.0, |m| m.alpha_cutoff().unwrap_or(0.5));
    let surface = Surface {
        base_color: metallic_roughness
            .as_ref()
            .map_or([1.; 4], |p| p.base_color_factor()),
        emissive_cutoff: [r, g, b, cutoff],
        properties: [
            metallic_roughness
                .as_ref()
                .map_or(1., |p| p.roughness_factor()),
            metallic_roughness
                .as_ref()
                .map_or(1., |p| p.metallic_factor()),
            normal.as_ref().map_or(0., |t| t.scale()),
            occlusion.as_ref().map_or(0., |t| t.strength()),
        ],
        uv_transform: [sx, sy, tx, ty],
        uv_rotation: [
            angle.cos(),
            angle.sin(),
            f32::from(u8::from(emissive.is_some())),
            0.,
        ],
        uv_sets: [
            transform
                .as_ref()
                .and_then(|t| t.tex_coord())
                .or_else(|| base.as_ref().map(|t| t.tex_coord()))
                .unwrap_or(0),
            normal.as_ref().map_or(0, |t| t.tex_coord()),
            rough.as_ref().map_or(0, |t| t.tex_coord()),
            occlusion.as_ref().map_or(0, |t| t.tex_coord()),
        ],
    };
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("原始舞台金属粗糙度材质"),
        contents: bytemuck::bytes_of(&surface),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let address = |mode| match mode {
        gltf::texture::WrappingMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
        gltf::texture::WrappingMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
        gltf::texture::WrappingMode::Repeat => wgpu::AddressMode::Repeat,
    };
    let source_sampler = base.as_ref().map(|info| info.texture().sampler());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        address_mode_u: source_sampler
            .as_ref()
            .map_or(wgpu::AddressMode::Repeat, |s| address(s.wrap_s())),
        address_mode_v: source_sampler
            .as_ref()
            .map_or(wgpu::AddressMode::Repeat, |s| address(s.wrap_t())),
        min_filter: wgpu::FilterMode::Linear,
        mag_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: 4,
        ..Default::default()
    });
    let defaults = [
        fallback[0],
        fallback[1],
        fallback[0],
        fallback[0],
        fallback[2],
    ];
    let mut entries = Vec::with_capacity(7);
    entries.push(wgpu::BindGroupEntry {
        binding: 0,
        resource: buffer.as_entire_binding(),
    });
    entries.push(wgpu::BindGroupEntry {
        binding: 1,
        resource: wgpu::BindingResource::Sampler(&sampler),
    });
    for (index, layer) in layers.into_iter().enumerate() {
        let view = layer
            .and_then(|key| textures.get(&key))
            .unwrap_or(defaults[index]);
        entries.push(wgpu::BindGroupEntry {
            binding: index as u32 + 2,
            resource: wgpu::BindingResource::TextureView(view),
        });
    }
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("原始舞台纹理绑定"),
        layout,
        entries: &entries,
    });
    let alpha_mask = material
        .as_ref()
        .is_some_and(|m| m.alpha_mode() == gltf::material::AlphaMode::Mask);
    let double_sided = material.as_ref().is_some_and(|m| m.double_sided());
    Ok(MaterialGpu {
        group,
        double_sided,
        alpha_mask,
    })
}

fn rgba8(image: &image::Data) -> Result<Vec<u8>> {
    use image::Format::{R8, R8G8, R8G8B8, R8G8B8A8};
    let mut rgba = Vec::with_capacity(image.width as usize * image.height as usize * 4);
    match image.format {
        R8G8B8A8 => return Ok(image.pixels.clone()),
        R8G8B8 => image
            .pixels
            .chunks_exact(3)
            .for_each(|rgb| rgba.extend([rgb[0], rgb[1], rgb[2], 255])),
        R8G8 => image
            .pixels
            .chunks_exact(2)
            .for_each(|la| rgba.extend([la[0], la[0], la[0], la[1]])),
        R8 => image
            .pixels
            .iter()
            .for_each(|&l| rgba.extend([l, l, l, 255])),
        _ => bail!("舞台贴图的像素格式不支持: {:?}", image.format),
    }
    Ok(rgba)
}

fn create_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    pixels: &[u8],
    srgb: bool,
) -> wgpu::TextureView {
    let count = width.max(height).ilog2() + 1;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("舞台原始纹理与各级采样"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut current = std::borrow::Cow::Borrowed(pixels);
    let (mut w, mut h) = (width, height);
    for level in 0..count {
        upload(queue, &texture, level, w, h, 1, 4, &current);
        if level + 1 == count {
            break;
        }
        let (next_w, next_h) = ((w / 2).max(1), (h / 2).max(1));
        let mut next = Vec::with_capacity((next_w * next_h * 4) as usize);
        for y in 0..next_h {
            for x in 0..next_w {
                let pixel = |x, y| ((y * w + x) * 4) as usize;
                let x1 = (x * 2 + 1).min(w - 1);
                let y1 = (y * 2 + 1).min(h - 1);
                let a = pixel(x * 2, y * 2);
                let b = pixel(x1, y * 2);
                let c = pixel(x * 2, y1);
                let d = pixel(x1, y1);
                for i in 0..4 {
                    let sum = u16::from(current[a + i])
                        + u16::from(current[b + i])
                        + u16::from(current[c + i])
                        + u16::from(current[d + i]);
                    next.push(((sum + 2) / 4) as u8);
                }
            }
        }
        current = std::borrow::Cow::Owned(next);
        (w, h) = (next_w, next_h);
    }
    texture.create_view(&Default::default())
}

fn cube_map(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pixels: &[u8],
) -> Result<wgpu::TextureView> {
    const EDGE: u32 = 128;
    ensure!(
        pixels.len() == (EDGE * EDGE * 6 * 8) as usize,
        "天空立方体纹理长度无效"
    );
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Fire Pro 原始日光立方体"),
        size: wgpu::Extent3d {
            width: EDGE,
            height: EDGE,
            depth_or_array_layers: 6,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    upload(queue, &texture, 0, EDGE, EDGE, 6, 8, pixels);
    Ok(texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::Cube),
        ..Default::default()
    }))
}

fn upload(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    level: u32,
    width: u32,
    height: u32,
    layers: u32,
    pixel_bytes: u32,
    pixels: &[u8],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: level,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * pixel_bytes),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: layers,
        },
    );
}
