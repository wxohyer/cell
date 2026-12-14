//! 烟火求解器的参数编码和 WGSL 源码。

pub mod blackbody;
pub mod blackbody_lut;
pub mod curl_noise;
pub mod flame;
pub mod fuel;
pub mod kernel_layouts;
pub mod pool_layout;
pub mod pressure_solver;
pub mod scattering;
mod scene_geometry;
pub mod shader_sources;
pub mod sparse_fluid;
pub mod tile_directory;
pub mod volume_lighting;
