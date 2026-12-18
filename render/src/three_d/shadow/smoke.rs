//! Each grid keeps its own affine transform, so moving a prefab never
//! changes another grid's resolution or optical path length.
use super::*;
pub(in crate::three_d) use cell_fire::library::smoke_shadow::SMOKE_EDGE;
use cell_fire::library::smoke_shadow::{SmokeGrid, SmokePacker};

pub(super) const MAX_SMOKE: usize = cell_3d::effects::MAX_FIRE_SYSTEMS;
const _: () = assert!(MAX_SMOKE == 4);

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub(super) struct SmokeRegion {
    to_grid: [[f32; 4]; 4],
    size_density: [f32; 4],
}

pub(in crate::three_d) struct SmokeVolume {
    pub(super) region: SmokeRegion,
    pub(super) grid: SmokeGrid,
}

impl StaticSceneView {
    pub(crate) fn smoke_slot(&self) -> Option<u32> {
        (self.shadow_settings.is_some() && self.smoke_volumes.len() < MAX_SMOKE)
            .then_some(self.smoke_volumes.len() as u32)
    }

    pub(in crate::three_d) fn smoke_to_grid(
        grid: &SmokeGrid,
        camera: StaticCamera,
        draw: &cell_3d::effects::FireDraw,
    ) -> Result<[[f32; 4]; 4], String> {
        let local = crate::fire_preview::scene_to_local(camera, draw.local_to_world)
            .map_err(|e| e.to_string())?;
        // Subtract origin and normalize in f64, including the translation column.
        let mut columns = local.columns();
        for (axis, extent) in grid.size.into_iter().enumerate() {
            columns[3][axis] -= grid.min[axis];
            for column in &mut columns {
                column[axis] /= extent;
            }
        }
        math::core::Affine3d::from_columns(columns)
            .relative_columns_f32([0.; 3])
            .ok_or_else(|| "烟雾投影坐标超出范围".into())
    }

    pub(crate) fn add_smoke(
        &mut self,
        grid: SmokeGrid,
        camera: StaticCamera,
        draw: &cell_3d::effects::FireDraw,
    ) -> Result<(), String> {
        let to_grid = Self::smoke_to_grid(&grid, camera, draw)?;
        let [w, h, d] = grid.size.map(|v| v as f32);
        let density = draw.definition.smoke.shadow_density * draw.tint[3].min(1.);
        self.smoke_volumes.push(SmokeVolume {
            grid,
            region: SmokeRegion {
                to_grid,
                size_density: [w, h, d, density],
            },
        });
        Ok(())
    }
}

impl ShadowShared {
    pub(in crate::three_d) fn pack_smoke(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        plan: &ShadowPlan,
        target: &ShadowTargets,
    ) {
        let packer = self.smoke_packer.get_or_init(|| SmokePacker::new(device));
        for volume in &plan.smoke {
            packer.encode(device, encoder, &volume.grid, &self.linear, &target.smoke);
        }
    }
}

pub(super) fn atlas(device: &wgpu::Device, count: u32) -> wgpu::TextureView {
    let edge = if count == 0 { 1 } else { SMOKE_EDGE };
    let mut usage = wgpu::TextureUsages::TEXTURE_BINDING;
    if count != 0 {
        usage |= wgpu::TextureUsages::STORAGE_BINDING;
    }
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow.smoke"),
            size: wgpu::Extent3d {
                width: edge,
                height: edge,
                depth_or_array_layers: edge * count.max(1),
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: cell_fire::library::smoke_shadow::smoke_atlas_format(device),
            usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}
