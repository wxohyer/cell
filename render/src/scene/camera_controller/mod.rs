mod first_person;
mod free_fly;
mod orbit;
mod third_person;

pub use first_person::FirstPersonController;
pub use free_fly::FreeFlyController;
pub use orbit::OrbitController;
pub use third_person::ThirdPersonController;

use super::camera::CameraKind;
use input::InputFrame;

/// Abstraction over camera input behaviours.
pub trait CameraController: Send {
    fn update(&mut self, camera: &mut CameraKind, input: &InputFrame, dt: f32);
}
