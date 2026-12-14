//! Selection uses the camera's admitted slots, never the later volume draw order.
use super::*;

const MAX_POINTS: usize = 4;
const FACES: u32 = 6;
const MAX_POINT_BYTES: u64 = 6 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::three_d) struct ShadowMaps {
    pub directional: u32,
    pub point_size: u32,
    pub points: u32,
    pub smoke: u32,
}
impl ShadowMaps {
    pub fn layers(self) -> u32 {
        if self.point_size == 0 {
            0
        } else {
            self.points * FACES
        }
    }

    pub fn bytes(self) -> u64 {
        if self == Self::default() {
            return 0;
        }
        let depth = u64::from(self.directional).pow(2)
            + u64::from(self.point_size).pow(2) * u64::from(self.layers());
        let density = u64::from(self.smoke) * u64::from(SMOKE_EDGE).pow(3);
        // A disabled binding uses a single texel.
        depth.max(1) * 4 + density.max(1) * 2
    }
}

pub(in crate::three_d) struct PointShadow {
    pub buffer: wgpu::Buffer,
    pub faces_offset: u64,
    camera_index: u32,
}

pub(in crate::three_d) struct ShadowPlan {
    pub directional: Option<DirectionalPlan>,
    pub points: Vec<PointShadow>,
    pub smoke: Vec<SmokeVolume>,
    pub maps: ShadowMaps,
}

impl ShadowPlan {
    pub fn new(
        directional: Option<DirectionalPlan>,
        settings: Option<DirectionalShadowSettings>,
        limits: &wgpu::Limits,
        first_light: usize,
        batches: &[GpuLightBatch],
        casters: bool,
        mut smoke: Vec<SmokeVolume>,
    ) -> Option<Self> {
        let mut maps = ShadowMaps {
            directional: directional.as_ref().map_or(0, |d| d.resolution),
            ..Default::default()
        };
        let mut points = Vec::new();
        if let Some(settings) = settings
            && !batches.is_empty()
            && limits.max_bind_groups >= 4
        {
            let size = match settings.resolution {
                ..=512 => 128,
                ..=1024 => 192,
                _ => 256,
            };
            let count = if casters {
                point_capacity(size, settings.max_map_bytes, limits)
            } else {
                MAX_POINTS
            };
            // Slots in each batch are already ranked by the current emission.
            // Take one from each fire before assigning additional faces.
            for (batch, slot, camera_index) in
                point_slots(first_light, batches.iter().map(|b| b.count), count)
            {
                points.push(PointShadow {
                    buffer: batches[batch].buffer.clone(),
                    faces_offset: batches[batch].faces_offset
                        + slot as u64 * u64::from(FACES) * MATRIX_BYTES,
                    camera_index,
                });
            }
            if !points.is_empty() {
                maps.points = points.len() as u32;
                if casters {
                    maps.point_size = size;
                }
                let available = settings.max_map_bytes.saturating_sub(
                    u64::from(maps.point_size).pow(2) * u64::from(maps.layers()) * 4,
                );
                let volume_bytes = u64::from(SMOKE_EDGE).pow(3) * 2;
                let count = (available / volume_bytes)
                    .min(u64::from(limits.max_texture_dimension_3d / SMOKE_EDGE));
                smoke.truncate(count as usize);
                maps.smoke = smoke.len() as u32;
                if !casters && smoke.is_empty() {
                    points.clear();
                    maps.points = 0;
                }
            }
        }
        if points.is_empty() {
            smoke.clear();
        }
        (directional.is_some() || !points.is_empty()).then_some(Self {
            directional,
            smoke,
            points,
            maps,
        })
    }

    pub fn drop_smoke(&mut self) {
        self.smoke.clear();
        self.maps.smoke = 0;
    }

    pub fn drop_points(&mut self) {
        self.drop_smoke();
        self.points.clear();
        self.maps.point_size = 0;
        self.maps.points = 0;
    }

    pub fn uniform(&self) -> ShadowUniform {
        let mut uniform = self
            .directional
            .as_ref()
            .map_or_else(ShadowUniform::zeroed, |d| d.uniform);
        uniform.flags = [self.maps.smoke, self.maps.point_size, 0, 0];
        for (slot, volume) in uniform.smoke.iter_mut().zip(&self.smoke) {
            *slot = volume.region;
        }
        uniform.point_indices =
            std::array::from_fn(|i| self.points.get(i).map_or(u32::MAX, |p| p.camera_index));
        uniform
    }
}

fn point_capacity(size: u32, limit: u64, device: &wgpu::Limits) -> usize {
    if size > device.max_texture_dimension_2d {
        return 0;
    }
    let bytes = u64::from(size).pow(2) * 4 * u64::from(FACES);
    let capacity = limit.min(MAX_POINT_BYTES) / bytes;
    (capacity as usize)
        .min((device.max_texture_array_layers / FACES) as usize)
        .min(MAX_POINTS)
}

pub(in crate::three_d) fn point_slots(
    first_light: usize,
    counts: impl Iterator<Item = usize> + Clone,
    limit: usize,
) -> impl Iterator<Item = (usize, usize, u32)> {
    (0..MAX_POINTS)
        .flat_map(move |slot| {
            let mut start = first_light;
            counts
                .clone()
                .enumerate()
                .filter_map(move |(batch, count)| {
                    let index = start + slot;
                    start += count;
                    (slot < count).then_some((batch, slot, index as u32))
                })
        })
        .take(limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fire_slots_respect_authored_lights_and_admitted_batch_sizes() {
        assert_eq!(
            point_slots(89, [4, 0, 2, 1].into_iter(), 4).collect::<Vec<_>>(),
            [(0, 0, 89), (2, 0, 93), (3, 0, 95), (0, 1, 90)]
        );
        assert_eq!(point_slots(96, [0, 0].into_iter(), 4).count(), 0);
    }

    #[test]
    fn fire_shadow_capacity_counts_six_faces_per_light() {
        let mut limits = wgpu::Limits::default();
        assert_eq!(point_capacity(256, u64::MAX, &limits), 4);
        assert_eq!(point_capacity(256, MAX_POINT_BYTES / 4 - 1, &limits), 0);
        limits.max_texture_array_layers = 17;
        assert_eq!(point_capacity(128, MAX_POINT_BYTES, &limits), 2);
        limits.max_texture_dimension_2d = 127;
        assert_eq!(point_capacity(128, MAX_POINT_BYTES, &limits), 0);
        let maps = ShadowMaps {
            directional: 2048,
            point_size: 256,
            points: 4,
            smoke: 0,
        };
        assert_eq!(maps.bytes(), 16 * 1024 * 1024 + MAX_POINT_BYTES + 2);
        let smoke = ShadowMaps { smoke: 4, ..maps };
        assert_eq!(smoke.bytes(), 18 * 1024 * 1024 + MAX_POINT_BYTES);
    }
}
