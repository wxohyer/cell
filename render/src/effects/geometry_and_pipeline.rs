//! 特效粒子/网格实例变换、图集边界、几何数据生成、着色管线构造与单元测试。

use super::*;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum SortId {
    Particle(ParticleId),
    Surface(LocalId),
}
pub(super) struct Pending {
    pub(super) depth: f64,
    pub(super) key: (u64, SortId),
    pub(super) instance: Instance,
    pub(super) texture: Arc<Texture>,
    pub(super) geometry: Arc<Geometry>,
    pub(super) blend: BlendMode,
}
pub(super) fn identity() -> [[f64; 4]; 4] {
    [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ]
}
pub(super) fn depth(position: [f64; 4], camera: StaticCamera) -> f64 {
    (0..3)
        .map(|axis| (position[axis] - camera.origin[axis]) * camera.forward[axis])
        .sum()
}
pub(super) fn geometry_depth(matrix: [[f64; 4]; 4], center: [f64; 3], camera: StaticCamera) -> f64 {
    (0..3)
        .map(|axis| {
            let relative = matrix[3][axis] - camera.origin[axis]
                + (0..3)
                    .map(|column| matrix[column][axis] * center[column])
                    .sum::<f64>();
            relative * camera.forward[axis]
        })
        .sum()
}

pub(super) fn validate_camera(camera: EffectCamera) -> Result<(), EffectRenderError> {
    let dot = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    if !camera
        .scene
        .view_projection
        .iter()
        .flatten()
        .all(|v| v.is_finite())
        || !camera.scene.origin.iter().all(|v| v.is_finite())
        || ![camera.scene.forward, camera.right, camera.up]
            .iter()
            .all(|v| v.iter().all(|x| x.is_finite()) && (dot(*v, *v) - 1.).abs() < 1e-5)
        || dot(camera.right, camera.up).abs() > 1e-5
        || dot(camera.right, camera.scene.forward).abs() > 1e-5
        || dot(camera.up, camera.scene.forward).abs() > 1e-5
    {
        return Err(EffectRenderError::Invalid("camera basis"));
    }
    Ok(())
}
pub(super) fn gpu_instance(
    matrix: [[f64; 4]; 4],
    color: [f32; 4],
    output: &EvaluatedOutput,
    texture: &DecodedTextureMip,
    origin: [f64; 3],
) -> Result<Instance, EffectRenderError> {
    if !matrix.iter().flatten().all(|v| v.is_finite())
        || matrix[0][3].abs() > 1e-9
        || matrix[1][3].abs() > 1e-9
        || matrix[2][3].abs() > 1e-9
        || (matrix[3][3] - 1.).abs() > 1e-9
        || !color.iter().all(|v| v.is_finite() && *v >= 0. && *v <= 1.)
        || !output.intensity.is_finite()
        || output.intensity < 0.
        || output.intensity > 256.
        || !output.time_seconds.is_finite()
        || output.time_seconds < 0.
        || output.time_seconds > 60.
    {
        return Err(EffectRenderError::Invalid("transform, color or output"));
    }
    let uv = output.uv;
    if !uv
        .scale
        .iter()
        .all(|v| v.is_finite() && *v > 0. && *v <= 64.)
        || !uv
            .offset
            .iter()
            .chain(uv.scroll_per_second.iter())
            .all(|v| v.is_finite() && v.abs() <= 64.)
        || !uv.rotation_degrees.is_finite()
        || uv.rotation_degrees.abs() > 360.
        || !uv.rotation_speed_degrees.is_finite()
        || uv.rotation_speed_degrees.abs() > 3600.
    {
        return Err(EffectRenderError::Invalid("UV transform"));
    }
    let mut transform = matrix.map(|column| column.map(|v| v as f32));
    for axis in 0..3 {
        transform[3][axis] = (matrix[3][axis] - origin[axis]) as f32;
    }
    if !transform
        .iter()
        .flatten()
        .all(|v| v.is_finite() && v.abs() <= 1e15)
    {
        return Err(EffectRenderError::Invalid("relative transform"));
    }
    let theta = (uv.rotation_degrees + uv.rotation_speed_degrees * output.time_seconds)
        .rem_euclid(360.)
        .to_radians();
    let offset = std::array::from_fn::<_, 2, _>(|axis| {
        uv.offset[axis] + uv.scroll_per_second[axis] * output.time_seconds
    });
    // Reduce repeated offsets before f32 upload, preserving precision on long-running playback.
    let offset = offset.map(|v| match uv.address {
        UvAddress::Repeat => v.rem_euclid(1.),
        UvAddress::Clamp => v.clamp(-1e6, 1e6),
    });
    let color = [
        color[0] * output.intensity,
        color[1] * output.intensity,
        color[2] * output.intensity,
        color[3],
    ];
    Ok(Instance {
        transform,
        color,
        scale_offset: [
            uv.scale[0] as f32,
            uv.scale[1] as f32,
            offset[0] as f32,
            offset[1] as f32,
        ],
        rotation_address: [
            theta.cos() as f32,
            theta.sin() as f32,
            if uv.address == UvAddress::Repeat {
                1.
            } else {
                0.
            },
            0.,
        ],
        atlas: atlas_bounds(output.frame.as_ref(), texture.width, texture.height)?,
    })
}
/// Current-frame content texel centers, without ever sampling a neighboring atlas frame.
pub(super) fn atlas_bounds(
    frame: Option<&AtlasFrame>,
    width: u32,
    height: u32,
) -> Result<[f32; 4], EffectRenderError> {
    if width == 0 || height == 0 {
        return Err(EffectRenderError::Invalid("texture dimensions"));
    }
    let (columns, rows, index, padding) = frame.map_or((1, 1, 0, 0), |f| {
        (f.columns, f.rows, f.index, f.padding_pixels)
    });
    if columns == 0
        || rows == 0
        || columns > 32
        || rows > 32
        || index >= columns * rows
        || padding > 16
        || !width.is_multiple_of(columns)
        || !height.is_multiple_of(rows)
    {
        return Err(EffectRenderError::Invalid("atlas grid"));
    }
    let cell_width = width / columns;
    let cell_height = height / rows;
    if cell_width <= padding * 2 || cell_height <= padding * 2 {
        return Err(EffectRenderError::Invalid("atlas padding"));
    }
    let x = (index % columns) * cell_width;
    let y = (index / columns) * cell_height;
    Ok([
        (x as f32 + padding as f32 + 0.5) / width as f32,
        (y as f32 + padding as f32 + 0.5) / height as f32,
        ((x + cell_width - padding) as f32 - 0.5) / width as f32,
        ((y + cell_height - padding) as f32 - 0.5) / height as f32,
    ])
}
pub(super) fn geometry_data(
    shape: &SurfaceGeometry,
    source: Option<&DecodedPrimitive>,
) -> Result<(Vec<Vertex>, Vec<u32>), EffectRenderError> {
    match shape {
        SurfaceGeometry::Quad { .. } => Ok((
            vec![
                Vertex {
                    position: [-0.5, 0.5, 0.],
                    uv: [0., 0.],
                },
                Vertex {
                    position: [0.5, 0.5, 0.],
                    uv: [1., 0.],
                },
                Vertex {
                    position: [-0.5, -0.5, 0.],
                    uv: [0., 1.],
                },
                Vertex {
                    position: [0.5, -0.5, 0.],
                    uv: [1., 1.],
                },
            ],
            vec![0, 2, 1, 1, 2, 3],
        )),
        SurfaceGeometry::CylinderShell {
            radius,
            height,
            segments,
            pivot,
        } => {
            let center = match pivot {
                CylinderPivot::Center => 0.,
                CylinderPivot::Top => -height / 2.,
                CylinderPivot::Bottom => height / 2.,
            };
            let mut vertices = Vec::with_capacity((*segments as usize + 1) * 2);
            let mut indices = Vec::with_capacity(*segments as usize * 6);
            for index in 0..=*segments {
                let u = index as f64 / *segments as f64;
                let theta = u * std::f64::consts::TAU;
                for (y, v) in [(center + height / 2., 0.), (center - height / 2., 1.)] {
                    vertices.push(Vertex {
                        position: [
                            (radius * theta.cos()) as f32,
                            y as f32,
                            (radius * theta.sin()) as f32,
                        ],
                        uv: [u as f32, v],
                    });
                }
                if index < *segments {
                    let a = index * 2;
                    indices.extend_from_slice(&[a, a + 1, a + 2, a + 2, a + 1, a + 3]);
                }
            }
            Ok((vertices, indices))
        }
        SurfaceGeometry::ModelPrimitive { .. } => {
            let source = source.ok_or(EffectRenderError::Invalid("primitive source"))?;
            let uv = validated_model_uv(source)?;
            Ok((
                source
                    .positions
                    .iter()
                    .zip(uv)
                    .map(|(position, uv)| Vertex {
                        position: *position,
                        uv: *uv,
                    })
                    .collect(),
                source.indices.clone(),
            ))
        }
    }
}
pub(super) fn validated_model_uv(source: &DecodedPrimitive) -> Result<&Vec<[f32; 2]>, EffectRenderError> {
    let uv = source
        .texcoords
        .first()
        .ok_or(EffectRenderError::Invalid("primitive requires UV0"))?;
    if source.positions.is_empty()
        || source.positions.len() > 60_000
        || source.indices.is_empty()
        || source.indices.len() > 60_000
        || !source.indices.len().is_multiple_of(3)
        || source.joints.is_some()
        || source.weights.is_some()
        || uv.len() != source.positions.len()
        || source
            .indices
            .iter()
            .any(|i| *i as usize >= source.positions.len())
        || !source
            .positions
            .iter()
            .flatten()
            .chain(uv.iter().flatten())
            .all(|v| v.is_finite() && v.abs() <= 1e10)
    {
        return Err(EffectRenderError::Invalid("static UV primitive geometry"));
    }
    Ok(uv)
}
pub(super) fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    blend: BlendMode,
) -> wgpu::RenderPipeline {
    let vertices = wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x2];
    let instances = wgpu::vertex_attr_array![2=>Float32x4,3=>Float32x4,4=>Float32x4,5=>Float32x4,6=>Float32x4,7=>Float32x4,8=>Float32x4,9=>Float32x4];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("effects.linear-premultiplied"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &vertices,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &instances,
                }),
            ],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba16Float,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: match blend {
                            BlendMode::Alpha => wgpu::BlendFactor::OneMinusSrcAlpha,
                            BlendMode::Additive => wgpu::BlendFactor::One,
                        },
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent::REPLACE,
                }),
                write_mask: wgpu::ColorWrites::RED
                    | wgpu::ColorWrites::GREEN
                    | wgpu::ColorWrites::BLUE,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        },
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
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atlas_centers_stay_inside_selected_cell_and_reject_bad_padding() {
        let frame = AtlasFrame {
            columns: 2,
            rows: 2,
            index: 3,
            padding_pixels: 1,
        };
        assert_eq!(
            atlas_bounds(Some(&frame), 16, 16).unwrap(),
            [9.5 / 16., 9.5 / 16., 14.5 / 16., 14.5 / 16.]
        );
        assert!(atlas_bounds(Some(&frame), 3, 4).is_err());
        assert!(atlas_bounds(Some(&frame), 4, 4).is_err());
        assert_eq!(atlas_bounds(None, 1, 1).unwrap(), [0.5; 4]);
    }
    #[test]
    fn cylinder_pivot_uv_seam_and_budgeted_topology() {
        for (pivot, lo, hi) in [
            (CylinderPivot::Center, -1., 1.),
            (CylinderPivot::Top, -2., 0.),
            (CylinderPivot::Bottom, 0., 2.),
        ] {
            let (vertices, indices) = geometry_data(
                &SurfaceGeometry::CylinderShell {
                    radius: 0.5,
                    height: 2.,
                    segments: 8,
                    pivot,
                },
                None,
            )
            .unwrap();
            assert_eq!(vertices.len(), 18);
            assert_eq!(indices.len(), 48);
            assert_eq!(vertices[0].position[1], hi);
            assert_eq!(vertices[1].position[1], lo);
            assert_eq!(vertices[0].uv, [0., 0.]);
            assert_eq!(vertices[16].uv, [1., 0.]);
            assert!((vertices[0].position[2] - vertices[16].position[2]).abs() < 1e-6);
        }
    }
}
