//! Dedicated GPU render target pool for UI offscreen surfaces and spatial UI targets.
//!
//! Keeps UI-owned offscreen textures isolated from [`super::external_image::ExternalImageRegistry`],
//! which is reserved for external producers (3D viewports, pathtracer outputs, media, thumbnails).

use std::sync::Arc;

use cell_graphics::paint_image::ExternalImageId;

use super::external_image::{
    ExternalImageEncoding, ExternalImageError, ExternalImageLimits, ExternalImageRegistry,
    ExternalImageTarget, RegisteredImage,
};
use crate::core::{
    device_resources::DeviceResources,
    resource_budget::{ConsumerLease, FramePins, ResourceBudgetError},
};

/// Capacity limits for UI-owned offscreen render targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiTargetPoolLimits {
    pub max_targets: usize,
    pub max_bytes: u64,
    pub max_dimension: u32,
}

impl Default for UiTargetPoolLimits {
    fn default() -> Self {
        Self {
            max_targets: 64,
            max_bytes: 256 * 1024 * 1024,
            max_dimension: 8192,
        }
    }
}

/// Live occupancy statistics of [`UiTargetPool`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiTargetPoolStats {
    pub targets: usize,
    pub bytes: u64,
}

/// Allocation descriptor for a UI offscreen render target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiTargetDesc {
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
    pub encoding: ExternalImageEncoding,
    pub mip_level_count: u32,
    pub label: &'static str,
}

impl UiTargetDesc {
    pub fn window_layer(width: u32, height: u32, format: wgpu::TextureFormat) -> Self {
        let encoding = if format.is_srgb() {
            ExternalImageEncoding::LinearPremultiplied
        } else {
            ExternalImageEncoding::SrgbEncodedPremultiplied
        };
        Self {
            width,
            height,
            format,
            encoding,
            mip_level_count: 1,
            label: "render.ui.surface.target",
        }
    }

    pub fn spatial_surface(
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        generate_mipmaps: bool,
    ) -> Self {
        let mip_level_count = if generate_mipmaps {
            width.max(height).max(1).ilog2() + 1
        } else {
            1
        };
        let encoding = if format.is_srgb() {
            ExternalImageEncoding::LinearPremultiplied
        } else {
            ExternalImageEncoding::SrgbEncodedPremultiplied
        };
        Self {
            width,
            height,
            format,
            encoding,
            mip_level_count,
            label: "render.ui.spatial.target",
        }
    }
}

/// Pool and binding registry exclusively for UI offscreen render targets.
#[derive(Debug)]
pub struct UiTargetPool {
    registry: ExternalImageRegistry,
}

impl UiTargetPool {
    pub fn with_consumer(
        domain: Arc<DeviceResources>,
        consumer: ConsumerLease,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        limits: UiTargetPoolLimits,
    ) -> Result<Self, ExternalImageError> {
        let registry = ExternalImageRegistry::with_consumer(
            domain,
            consumer,
            layout,
            sampler,
            ExternalImageLimits {
                max_images: limits.max_targets,
                max_bytes: limits.max_bytes,
                max_dimension: limits.max_dimension,
            },
        )?;
        Ok(Self { registry })
    }

    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        self.registry.pin_frame(pins)
    }

    pub(crate) fn pin_target(
        &self,
        id: ExternalImageId,
        pins: &mut FramePins,
    ) -> Result<(), ResourceBudgetError> {
        self.registry.pin_image(id, pins)
    }

    pub(crate) fn create_candidate(
        &mut self,
        desc: UiTargetDesc,
    ) -> Result<Arc<ExternalImageTarget>, ExternalImageError> {
        self.registry.create_target_candidate_with_options(
            desc.width,
            desc.height,
            desc.format,
            desc.encoding,
            desc.mip_level_count,
            desc.label,
        )
    }

    pub(crate) fn stage_registration(
        &mut self,
        id: ExternalImageId,
        target: Arc<ExternalImageTarget>,
    ) -> Result<Option<RegisteredImage>, ExternalImageError> {
        self.registry.stage_registration(id, target)
    }

    pub(crate) fn restore_registration(
        &mut self,
        id: ExternalImageId,
        previous: Option<RegisteredImage>,
    ) {
        self.registry.restore_registration(id, previous);
    }

    pub fn unregister(&mut self, id: ExternalImageId) -> Option<Arc<ExternalImageTarget>> {
        self.registry.unregister(id)
    }

    pub fn get(&self, id: ExternalImageId) -> Option<&Arc<ExternalImageTarget>> {
        self.registry.get(id)
    }

    pub(crate) fn bind_group(&self, id: ExternalImageId) -> Option<&wgpu::BindGroup> {
        self.registry.bind_group(id)
    }

    pub fn stats(&self) -> UiTargetPoolStats {
        let stats = self.registry.stats();
        UiTargetPoolStats {
            targets: stats.images,
            bytes: stats.bytes,
        }
    }
}
