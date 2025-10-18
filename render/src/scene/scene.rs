use std::sync::Arc;

use super::Renderable;
use super::camera::CameraKind;

/// 渲染场景的根结构，管理相机与可渲染对象。
pub struct Scene {
    /// 当前使用的相机类型。
    pub camera: CameraKind,
    /// 场景中的可渲染对象集合。
    pub objects: Vec<Arc<dyn Renderable>>,
}

impl Scene {
    /// 创建新的场景，并指定初始相机。
    pub fn new(camera: CameraKind) -> Self {
        Self {
            camera,
            objects: Vec::new(),
        }
    }

    /// 向场景中添加可渲染对象。
    pub fn add_object(&mut self, object: Arc<dyn Renderable>) {
        self.objects.push(object);
    }
}

impl Default for Scene {
    fn default() -> Self {
        Self::new(CameraKind::Perspective(Default::default()))
    }
}
