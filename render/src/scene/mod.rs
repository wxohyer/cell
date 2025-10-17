pub mod camera;
pub mod camera_controller;
pub mod light;
pub mod material;
pub mod scene_graph;

use std::sync::Arc;

use self::camera::CameraKind;

/// Trait implemented by renderable scene primitives.
pub trait Renderable: Send + Sync {
    fn prepare(&mut self) {}
    fn draw(&self);
}

pub struct Scene {
    pub camera: CameraKind,
    pub objects: Vec<Arc<dyn Renderable>>,
}

impl Scene {
    pub fn new(camera: CameraKind) -> Self {
        Self {
            camera,
            objects: Vec::new(),
        }
    }

    pub fn add_object(&mut self, object: Arc<dyn Renderable>) {
        self.objects.push(object);
    }
}

impl Default for Scene {
    fn default() -> Self {
        Self::new(CameraKind::Perspective(Default::default()))
    }
}
