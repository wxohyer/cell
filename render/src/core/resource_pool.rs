use std::collections::HashMap;
use std::sync::Arc;

use wgpu::{Device, ShaderModule, ShaderModuleDescriptor, ShaderSource};

/// Simple shader cache so multiple passes can reuse compiled modules.
#[derive(Default)]
pub struct ShaderPool {
    modules: HashMap<&'static str, Arc<ShaderModule>>,
}

impl ShaderPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_or_create(
        &mut self,
        device: &Device,
        label: &'static str,
        source: ShaderSource,
    ) -> Arc<ShaderModule> {
        self.modules
            .entry(label)
            .or_insert_with(|| {
                Arc::new(device.create_shader_module(ShaderModuleDescriptor {
                    label: Some(label),
                    source,
                }))
            })
            .clone()
    }
}

/// Generic handle cache (textures, buffers, etc.).
pub struct HandlePool<T> {
    items: HashMap<String, Arc<T>>,
}

impl<T> Default for HandlePool<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> HandlePool<T> {
    pub fn new() -> Self {
        Self {
            items: HashMap::new(),
        }
    }

    pub fn insert(&mut self, key: impl Into<String>, value: T) -> Arc<T> {
        let key = key.into();
        let arc = Arc::new(value);
        self.items.insert(key, arc.clone());
        arc
    }

    pub fn get(&self, key: &str) -> Option<Arc<T>> {
        self.items.get(key).cloned()
    }
}
