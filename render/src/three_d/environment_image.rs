//! Custom immutable environment images use the existing IBL bindings and device auxiliary pool.
//! CPU convolution belongs to the worker; this file only admits, uploads and swaps a view binding.
use super::{
    PreparedEnvironment, StaticRenderError, StaticSceneRenderer, StaticSceneView, StudioEnvironment,
};
use crate::core::{
    frame_resources::FrameResourceBudget, resource_budget::ResourceLease,
    shared_gpu_pool::SharedGpuResource,
};
use std::sync::Arc;

pub(super) struct EnvironmentImageBinding {
    pub resource: Arc<SharedGpuResource<super::studio_environment::StudioTextures>>,
    pub lease: ResourceLease,
    pub dominant_visibility: Option<[f32; 4]>,
    pub has_backdrop: bool,
}
impl StaticSceneView {
    pub(super) fn retire_environment_image(&mut self) {
        if let Some(old) = self.environment_image.take() {
            self.invalidate_rigid_commands();
            if self.frame_unpinned {
                self.pending_frame_leases.push(old.lease);
            }
        }
    }
}
impl StaticSceneRenderer {
    /// Bind a worker-prepared external HDR. None restores legacy ambient, as the studio API does.
    /// This performs no convolution/IO. Failed admission preserves the entire previous view.
    pub fn set_environment_image(
        &self,
        view: &mut StaticSceneView,
        image: Option<(&PreparedEnvironment, StudioEnvironment)>,
    ) -> Result<(), StaticRenderError> {
        self.set_environment_image_inner(view, image, None)
            .map(|_| ())
    }
    /// False defers without view mutation. Call before the host's single upload pump.
    /// Upload cost is charged on a miss only; identical source/profile shares across consumers.
    pub fn set_environment_image_with_budget(
        &self,
        view: &mut StaticSceneView,
        image: Option<(&PreparedEnvironment, StudioEnvironment)>,
        budget: &mut FrameResourceBudget,
    ) -> Result<bool, StaticRenderError> {
        self.set_environment_image_inner(view, image, Some(budget))
    }
    fn set_environment_image_inner(
        &self,
        view: &mut StaticSceneView,
        image: Option<(&PreparedEnvironment, StudioEnvironment)>,
        budget: Option<&mut FrameResourceBudget>,
    ) -> Result<bool, StaticRenderError> {
        view.validate_renderer(self)?;
        let Some((image, settings)) = image else {
            return self.set_studio_environment_inner(view, None, budget);
        };
        settings.validate()?;
        super::auxiliary::initialization_fits(budget.as_deref(), 0)?;
        if view.environment_image_digest() == Some(image.digest()) && view.studio == Some(settings)
        {
            return Ok(true);
        }
        let transaction = self.resources.allocation_transaction();
        let key = image.key();
        let cached = self.auxiliary.studio.peek(key);
        let bytes = if cached.is_none() {
            image.packed_bytes()
        } else {
            0
        };
        if !super::auxiliary::reserve_initialization(budget, bytes)? {
            return Ok(false);
        }
        let mut pins = if cached.is_none() {
            Some(transaction.new_upload_frame()?)
        } else {
            None
        };
        let acquire = self.auxiliary.studio.acquire(
            self.consumer(),
            key,
            super::auxiliary::info(image.packed_bytes()),
            || {
                Ok::<_, StaticRenderError>(
                    super::studio_environment::StudioTextures::from_prepared(
                        &self.device,
                        &self.queue,
                        image,
                    ),
                )
            },
        )?;
        if let Some(pins) = &mut pins {
            pins.retain_resource(&acquire.lease)?;
        }
        if acquire.created {
            let encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("static.environment-image-upload"),
                });
            transaction.submit_tracked(
                encoder.finish(),
                pins.expect("environment upload admission"),
            )?;
        }
        let binding = acquire
            .resource
            .binding(&self.device, &self.view_layout, &view.uniform);
        view.retire_environment_image();
        view.bind_group = binding;
        view.environment_image = Some(EnvironmentImageBinding {
            resource: acquire.resource,
            lease: acquire.lease,
            dominant_visibility: image.dominant_visibility(),
            has_backdrop: image.backdrop_size().is_some(),
        });
        view.studio = Some(settings);
        Ok(true)
    }
    /// All currently cached built-in/custom IBL images on this device. Active/in-flight images
    /// retain admission; unused cached images may be cleared, or evicted under physical pressure.
    pub fn environment_image_bytes(&self) -> u64 {
        self.auxiliary.studio.stats().bytes
    }
    pub fn clear_unused_environment_images(&self) -> usize {
        self.auxiliary.studio.clear_unused()
    }
}
