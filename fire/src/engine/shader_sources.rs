/// 按求解顺序拼接 WGSL，压力缓冲片段的 f16 声明放在最前。
pub const FLUID_SOURCE: &str = concat!(
    include_str!("shaders/fluid-pressure-buffers.wgsl"),
    "\n",
    include_str!("shaders/bricks.wgsl"),
    "\n",
    include_str!("shaders/pool.wgsl"),
    "\n",
    include_str!("shaders/tiles.wgsl"),
    "\n",
    include_str!("shaders/solids.wgsl"),
    "\n",
    include_str!("shaders/flame-common.wgsl"),
    "\n",
    include_str!("shaders/fluid-common.wgsl"),
    "\n",
    include_str!("shaders/fluid-sampling.wgsl"),
    "\n",
    include_str!("shaders/fluid-sources.wgsl"),
    "\n",
    include_str!("shaders/fluid-advection.wgsl"),
    "\n",
    include_str!("shaders/fluid-velocity-transport.wgsl"),
    "\n",
    include_str!("shaders/fluid-forces.wgsl"),
    "\n",
    include_str!("shaders/fluid-scalar-transport.wgsl"),
    "\n",
    include_str!("shaders/fluid-field-evolution.wgsl"),
    "\n",
    include_str!("shaders/fluid-content.wgsl"),
    "\n",
    include_str!("shaders/fluid-allocation.wgsl"),
    "\n",
    include_str!("shaders/fluid-zeroing.wgsl"),
    "\n",
    include_str!("shaders/fluid-pool-growth.wgsl"),
    "\n",
    include_str!("shaders/smoke.wgsl"),
    "\n",
    include_str!("shaders/particle-advection.wgsl"),
    "\n",
    include_str!("shaders/force-fields.wgsl"),
    "\n",
);

/// 关闭标量修正时，仅速度对流使用供体缓冲。
pub fn fluid_first_order_source() -> String {
    FLUID_SOURCE.replacen(
        "var outputScalarDonors: texture_storage_3d<rgba32uint, write>",
        "var outputScalarDonors: texture_storage_3d<r32uint, write>",
        1,
    )
}

/// Shared sparse addresses for consumers of the encoded camera volume.
pub const VOLUME_ADDRESSES: &str = concat!(
    include_str!("shaders/pool.wgsl"),
    "\n",
    include_str!("shaders/volume-bricks.wgsl"),
);
