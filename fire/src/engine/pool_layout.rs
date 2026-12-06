//! 依据设备限制计算稀疏砖块容量和纹理布局。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrickSize {
    Eight = 8,
    Sixteen = 16,
    ThirtyTwo = 32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridDivisor {
    Full = 1,
    Half = 2,
    Quarter = 4,
}

#[derive(Clone, Copy, Debug)]
pub struct PoolLimits {
    pub max_texture_dimension_3d: u32,
    pub max_storage_buffer_binding_size: u64,
    pub max_buffer_size: u64,
}

impl From<&wgpu::Limits> for PoolLimits {
    fn from(limits: &wgpu::Limits) -> Self {
        Self {
            max_texture_dimension_3d: limits.max_texture_dimension_3d,
            max_storage_buffer_binding_size: limits.max_storage_buffer_binding_size,
            max_buffer_size: limits.max_buffer_size,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PoolLayout {
    brick_size: BrickSize,
    velocity_divisor: GridDivisor,
    side: u64,
    capacity: u64,
}

impl PoolLayout {
    /// 同时考虑固体位图、压力缓冲和供体纹理；设备装不下一个砖块时返回空值。
    pub fn new(
        brick_size: BrickSize,
        velocity_divisor: GridDivisor,
        limits: PoolLimits,
    ) -> Option<Self> {
        let edge = brick_size as u64;
        let dimension = u64::from(limits.max_texture_dimension_3d);
        let velocity_edge = edge / velocity_divisor as u64;
        let apron_side = dimension / (edge + 1);
        let donor_side = if velocity_divisor == GridDivisor::Full {
            dimension / (edge * 2)
        } else {
            apron_side
        };
        let width_limit = apron_side.min(donor_side);
        let bytes_per_brick = (velocity_edge.pow(3) * 2).max(edge.pow(3) / 8);
        let slots_by_buffer = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size)
            / bytes_per_brick;
        let capacity = slots_by_buffer.min(width_limit.pow(2).saturating_mul(apron_side));
        if capacity == 0 {
            return None;
        }
        let side = capacity.div_ceil(apron_side).isqrt();
        let side = if side.pow(2) * apron_side < capacity {
            side + 1
        } else {
            side
        };
        Some(Self {
            brick_size,
            velocity_divisor,
            side: width_limit.min(side.max(4)),
            capacity,
        })
    }

    pub fn max_voxels(self) -> u64 {
        self.capacity * (self.brick_size as u64).pow(3)
    }

    pub fn initial_slots(self) -> u64 {
        self.capacity.min(128_u64.div_ceil(self.side) * self.side)
    }

    /// 槽位按行增长，超过首层后按整层增长，已有槽位坐标保持稳定。
    pub fn field_extent(self, slots: u64) -> Option<wgpu::Extent3d> {
        self.extent(slots, self.brick_size as u64 + 1)
    }

    pub fn velocity_extent(self, slots: u64) -> Option<wgpu::Extent3d> {
        self.extent(
            slots,
            self.brick_size as u64 / self.velocity_divisor as u64 + 1,
        )
    }

    fn extent(self, slots: u64, texels_per_slot: u64) -> Option<wgpu::Extent3d> {
        if slots > self.capacity {
            return None;
        }
        let rows = slots.div_ceil(self.side).max(1);
        Some(wgpu::Extent3d {
            width: u32::try_from(self.side * texels_per_slot).ok()?,
            height: u32::try_from(rows.min(self.side) * texels_per_slot).ok()?,
            depth_or_array_layers: u32::try_from(rows.div_ceil(self.side) * texels_per_slot)
                .ok()?,
        })
    }

    /// 返回标量场、速度场、供体和固体缓冲区的预计分配字节数。
    pub fn pool_bytes(self, slots: u64, scalar_correction: bool) -> Option<u64> {
        let field = self.field_extent(slots)?;
        let velocity = self.velocity_extent(slots)?;
        let texels = |size: wgpu::Extent3d| {
            u64::from(size.width)
                .checked_mul(u64::from(size.height))?
                .checked_mul(u64::from(size.depth_or_array_layers))
        };
        let edge = self.brick_size as u64;
        let velocity_cells = (edge / self.velocity_divisor as u64).pow(3);
        let rows = slots.div_ceil(self.side).max(1);
        let allocated_rows = if rows <= self.side {
            rows
        } else {
            rows.div_ceil(self.side) * self.side
        };
        let allocated_slots = allocated_rows.checked_mul(self.side)?;
        let velocity_stride = if self.velocity_divisor == GridDivisor::Full {
            24
        } else {
            40
        };
        let donor_stride =
            edge.pow(3).max(2 * velocity_cells) * if scalar_correction { 16 } else { 4 };
        texels(field)?
            .checked_mul(26)?
            .checked_add(texels(velocity)?.checked_mul(velocity_stride)?)?
            .checked_add(allocated_slots.checked_mul(donor_stride)?)?
            .checked_add(
                allocated_slots
                    .min(slots)
                    .checked_mul(4 + edge.pow(3) / 8)?,
            )?
            .checked_add(16)
    }
}
