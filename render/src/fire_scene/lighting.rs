//! Convert the solver's linear emission integrals into camera-relative point
//! lights on the GPU. One small compute pipeline per view, one output per grid.
use crate::{
    RenderContext,
    three_d::{GpuLightBatch, StaticCamera},
};
use cell_3d::effects::FireDraw;
use cell_fire::library::scene_lights::{FIXED_LIGHTS, LightSums};

// PackedLights WGSL prefix is copied verbatim into the scene camera. The
// following matrices are consumed directly by the depth pass, never mapped.
const _: () = assert!(FIXED_LIGHTS == 4);
const LIGHT_BYTES: u64 = (FIXED_LIGHTS * 64) as u64;
const FACE_BYTES: u64 = (FIXED_LIGHTS * 6 * size_of::<[[f32; 4]; 4]>()) as u64;

pub(super) struct LightPacker(wgpu::ComputePipeline);

struct Binding {
    anchors: wgpu::Buffer,
    sums: wgpu::Buffer,
    group: wgpu::BindGroup,
}

pub(super) struct PackedLights {
    parameters: wgpu::Buffer,
    output: wgpu::Buffer,
    binding: Option<Binding>,
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Parameters {
    local_to_camera_relative: [[f32; 4]; 4],
    tint: [f32; 4],
    gain: f32,
    area_scale: f32,
    count: u32,
    slots: u32,
}

impl PackedLights {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        use wgpu::BufferUsages as U;
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            parameters: buffer(
                "fire.light.parameters",
                size_of::<Parameters>() as u64,
                U::UNIFORM | U::COPY_DST,
            ),
            output: buffer(
                "fire.light.points",
                LIGHT_BYTES + FACE_BYTES,
                U::STORAGE | U::COPY_SRC,
            ),
            binding: None,
        }
    }
}

impl LightPacker {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fire.light.pack"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../three_d/shadow/point_projection.wgsl"),
                    "\n",
                    include_str!("lighting.wgsl")
                )
                .into(),
            ),
        });
        Self(
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("fire.light.pack"),
                layout: None,
                module: &module,
                entry_point: Some("pack_lights"),
                compilation_options: Default::default(),
                cache: None,
            }),
        )
    }

    pub(super) fn encode(
        &self,
        context: &RenderContext<'_>,
        encoder: &mut wgpu::CommandEncoder,
        lights: &mut PackedLights,
        sums: LightSums,
        camera: StaticCamera,
        draw: &FireDraw,
    ) -> Result<GpuLightBatch, String> {
        let world =
            math::core::Affine3d::from_columns(draw.local_to_world.map(|[x, y, z, _]| [x, y, z]));
        let matrix = world
            .relative_columns_f32(camera.origin)
            .ok_or("烟火灯光坐标超出范围")?;
        // Inverse-square attenuation: scaling an instance by s should preserve
        // illuminance at corresponding points. Use the volume-equivalent scale.
        let area_scale = world.determinant().abs().cbrt().powi(2) as f32;
        if !area_scale.is_finite() {
            return Err("烟火灯光比例超出范围".into());
        }
        let slots = sums.count.min(FIXED_LIGHTS as u32);
        let params = Parameters {
            local_to_camera_relative: matrix,
            tint: draw.tint,
            // Distribute the integrated flux over the sphere of an isotropic
            // point source. The PBR pass expects intensity per solid angle.
            gain: sums.sample_volume * draw.definition.lighting.intensity
                / (4. * std::f32::consts::PI),
            area_scale,
            count: sums.count,
            slots,
        };
        context
            .queue()
            .write_buffer(&lights.parameters, 0, bytemuck::bytes_of(&params));
        if lights
            .binding
            .as_ref()
            .is_none_or(|b| b.anchors != sums.anchors || b.sums != sums.sums)
        {
            let entries = [
                &lights.parameters,
                &sums.anchors,
                &sums.sums,
                &lights.output,
            ];
            let group = context
                .device()
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fire.light.pack"),
                    layout: &self.0.get_bind_group_layout(0),
                    entries: &std::array::from_fn::<_, 4, _>(|i| wgpu::BindGroupEntry {
                        binding: i as u32,
                        resource: entries[i].as_entire_binding(),
                    }),
                });
            lights.binding = Some(Binding {
                anchors: sums.anchors,
                sums: sums.sums,
                group,
            });
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fire.light.pack"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.0);
        pass.set_bind_group(0, &lights.binding.as_ref().unwrap().group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
        Ok(GpuLightBatch {
            buffer: lights.output.clone(),
            count: slots as usize,
            faces_offset: LIGHT_BYTES,
        })
    }
}
