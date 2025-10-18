pub mod ambient;
pub mod directional;
pub mod point;
pub mod spot;

mod light_uniform;
mod scene_lights;

use ambient::AmbientLightRaw;
use directional::DirectionalLightRaw;
use point::PointLightRaw;
use spot::SpotLightRaw;

pub use ambient::{AmbientLight, HdrEnvironment};
pub use directional::DirectionalLight;
pub use light_uniform::LightUniform;
pub use point::PointLight;
pub use scene_lights::SceneLights;
pub use spot::SpotLight;

pub const MAX_DIRECTIONAL_LIGHTS: usize = 4;
pub const MAX_POINT_LIGHTS: usize = 16;
pub const MAX_SPOT_LIGHTS: usize = 8;
