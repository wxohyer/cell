pub mod camera;
pub mod camera_controller;
pub mod light;
pub mod material;
pub mod scene_graph;

#[allow(clippy::module_inception)]
mod scene;

/// Trait implemented by renderable scene primitives.
pub trait Renderable: Send + Sync {
    fn prepare(&mut self) {}
    fn draw(&self);
}

pub use scene::Scene;
