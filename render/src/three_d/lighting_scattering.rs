//! Forward the scene's admitted GPU emitters to each active smoke lattice.
//! Shadow slots are resolved after final budget admission, by camera index.
use super::lighting::{CameraUniform, LightUniform};
use super::{StaticCamera, StaticSceneView};
use cell_fire::engine::scattering::{
    IncidentSource, MAX_SCATTER_LIGHTS, ScatteringSpace, ScatteringTarget,
};
use cell_fire::{engine::scattering::transport::Medium, library::smoke_shadow::SmokeGrid};
use math::core::Affine3d;

pub(super) struct VolumeReceiver {
    target: ScatteringTarget,
    space: ScatteringSpace,
    own_batch: Option<usize>,
}

fn source_radius_squared(world: Affine3d, draw: &cell_3d::effects::FireDraw) -> f32 {
    let scale = world.determinant().abs().cbrt() as f32;
    (3. * draw.definition.grid.voxel_size * scale)
        .max(0.001)
        .powi(2)
}

impl StaticSceneView {
    pub(crate) fn smoke_medium(
        &self,
        grid: &SmokeGrid,
        camera: StaticCamera,
        draw: &cell_3d::effects::FireDraw,
    ) -> Result<Medium, String> {
        let mut columns = draw.local_to_world.map(|[x, y, z, _]| [x, y, z]);
        for (value, origin) in columns[3].iter_mut().zip(camera.origin) {
            *value -= origin;
        }
        let world = Affine3d::from_columns(columns);
        let [w, h, d] = grid.size;
        let box_to_local =
            Affine3d::from_columns([[w, 0., 0.], [0., h, 0.], [0., 0., d], grid.min]);
        let from_grid = (world * box_to_local)
            .relative_columns_f32([0.; 3])
            .ok_or("烟雾散射区域超出范围")?;
        let smoke = draw.definition.smoke;
        let alpha = draw.tint[3].min(1.);
        let shadow = if self.shadow_settings.is_some() {
            smoke.shadow_density * alpha
        } else {
            0.
        };
        let [r, g, b] =
            std::array::from_fn(|i| (smoke.color[i] * draw.tint[i] * 0.65).clamp(0., 1.));
        Ok(Medium {
            to_grid: Self::smoke_to_grid(grid, camera, draw)?,
            from_grid,
            size_shadow: [w as f32, h as f32, d as f32, shadow],
            albedo_density: [r, g, b, smoke.density * alpha],
            soft_radius: [source_radius_squared(world, draw), 0., 0., 0.],
        })
    }

    pub(crate) fn receive_fire_light(
        &mut self,
        target: ScatteringTarget,
        draw: &cell_3d::effects::FireDraw,
        camera: StaticCamera,
        own_batch: Option<usize>,
        medium: u32,
    ) -> Result<(), String> {
        let world = Affine3d::from_columns(draw.local_to_world.map(|[x, y, z, _]| [x, y, z]));
        let local = crate::fire_preview::scene_to_local(camera, draw.local_to_world)
            .map_err(|e| e.to_string())?;

        let extinction = if self.shadow_settings.is_some() {
            draw.tint[3].min(1.)
        } else {
            0.
        };
        let space = ScatteringSpace {
            lamps: bytemuck::Zeroable::zeroed(),
            local_to_view: world
                .relative_columns_f32(camera.origin)
                .ok_or("烟火散射坐标超出范围")?,
            view_to_local: local
                .relative_columns_f32([0.; 3])
                .ok_or("烟火散射逆变换超出范围")?,
            shadow_matrix: [[0.; 4]; 4],
            shadow_params: [0.; 4],
            shadow_slots: [0; 4],
            eye: [0.; 4],
            tint: draw.tint,
            sun: [0.; 4],
            irradiance: [0.; 4],
            attenuation: [
                extinction,
                source_radius_squared(world, draw),
                1.,
                medium as f32,
            ],
        };
        self.volume_receivers.push(VolumeReceiver {
            target,
            space,
            own_batch,
        });
        Ok(())
    }

    pub(super) fn encode_scattering(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        camera: &CameraUniform,
        first_gpu_light: usize,
        lamps: &super::lighting::SmokeLamps,
        plan: Option<&super::shadow::ShadowPlan>,
    ) {
        let batches = &self.gpu_light_batches;
        let maps = self
            .shadow
            .as_ref()
            .zip(plan)
            .filter(|(s, _)| s.maps.point_size != 0 || s.maps.directional != 0);
        let uniform = maps.map(|(_, p)| p.uniform());
        for mut receiver in self.volume_receivers.drain(..) {
            receiver.space.eye = camera.scattering_eye();
            for (dest, &(index, mut lamp)) in receiver.space.lamps.iter_mut().zip(&lamps.selected) {
                if let Some(u) = uniform.filter(|_| plan.is_some_and(|p| p.maps.point_size > 0)) {
                    lamp.cone[3] = shadow_slot(u.point_indices, index) as f32;
                }
                *dest = lamp;
            }
            let (sun, irradiance, sun_id) = camera.scattering_sun();
            receiver.space.sun = sun;
            receiver.space.irradiance = irradiance;
            if let Some(u) = uniform
                && sun_id.is_some_and(|i| u.params[0] == i as f32)
                && u.params[3] > 0.
            {
                receiver.space.shadow_matrix = u.matrix;
                receiver.space.shadow_params = u.params;
            }
            receiver
                .target
                .set_geometry(maps.map(|(s, _)| (&s.view, &s.point_view)));
            let slots = super::shadow::point_slots(
                first_gpu_light,
                batches.iter().map(|b| b.count),
                MAX_SCATTER_LIGHTS,
            )
            .collect::<Vec<_>>();
            if let Some(u) = uniform.filter(|_| plan.is_some_and(|p| p.maps.point_size > 0)) {
                for (i, &(_, _, index)) in slots.iter().enumerate() {
                    receiver.space.shadow_slots[i] = shadow_slot(u.point_indices, index);
                }
            }
            let sources = slots.into_iter().map(|(batch, slot, _)| IncidentSource {
                buffer: &batches[batch].buffer,
                offset: (slot * size_of::<LightUniform>()) as u64,
                local: receiver.own_batch == Some(batch),
            });
            receiver
                .target
                .encode(queue, encoder, &receiver.space, sources);
        }
    }
}

fn shadow_slot(indices: [u32; 4], camera_index: u32) -> u32 {
    indices
        .iter()
        .position(|&i| i == camera_index)
        .map_or(0, |slot| slot as u32 + 1)
}

#[test]
fn fire_volume_slots_are_selected_by_admitted_camera_index() {
    let maps = [93, 89, u32::MAX, u32::MAX];
    assert_eq!(shadow_slot(maps, 89), 2);
    assert_eq!(shadow_slot(maps, 93), 1);
    assert_eq!(shadow_slot(maps, 95), 0);
}
