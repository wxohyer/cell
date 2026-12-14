//! Borrow the current sparse render directory for one camera's thermal projection.
//! Neither CPU readback nor a separate solver tick is involved.
use super::*;

pub struct HeatSource {
    pub field: wgpu::TextureView,
    pub pages: wgpu::TextureView,
    pub boxes: wgpu::TextureView,
    pub clip_to_local: [[f32; 4]; 4],
    pub grid: [f32; 4],
}

/// Reuse exactly the camera march's sparse-page, box, perspective and depth conventions.
pub fn heat_shader_source() -> String {
    [
        MARCH,
        DEFAULT_MATERIAL,
        include_str!("../../engine/shaders/heat.wgsl"),
    ]
    .join("\n")
}

impl SceneVolumeRenderer {
    /// Rebind the solver's current velocity after a ping-pong swap or pool resize.
    /// Only the filtered display copy is modified. Zero disables detail.
    pub fn set_flow_detail(&mut self, velocity: &wgpu::Texture, strength: f32) {
        self.lighting.set_flow_detail(velocity, strength);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_heat(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        source: &RenderSource<'_>,
        grid: SimulationGrid,
        options: SimulationOptions,
        sunlight: [f32; 4],
        clip_to_local: [[f32; 4]; 4],
        weight: f32,
    ) -> Result<Option<HeatSource>> {
        if source.boxes.is_empty() || weight <= 0.0 {
            return Ok(None);
        }
        let optics = optical_parameters(source, grid, options, sunlight);
        self.lighting.prepare_fields(
            queue,
            encoder,
            source,
            optics,
            self.light_grid(options.rendering.lighting_divisor),
        )?;
        let (pages, boxes, _, _) = self
            .lighting
            .render_textures()
            .context("热折射页表不可用")?;
        Ok(Some(HeatSource {
            field: source.field.create_view(&Default::default()),
            pages: pages.create_view(&Default::default()),
            boxes: boxes.create_view(&Default::default()),
            clip_to_local,
            grid: [
                grid.voxel_size,
                optics.grid[1],
                source.boxes.len() as f32,
                weight,
            ],
        }))
    }
}
