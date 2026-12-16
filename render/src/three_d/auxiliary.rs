//! Immutable resources keyed by the exact static renderer ABI. Dynamic view data never enters
//! these pools. Pipeline driver sizes are opaque: zero bytes means unknown, not zero GPU cost.
use super::{SceneHighlight, StaticRenderError, StaticSceneRenderer};
use crate::core::{
    resource_budget::{DeviceBudget, PhysicalKey, ResourceClass, ResourceInfo},
    shared_gpu_pool::{SharedGpuPool, SharedGpuResource},
};
use std::sync::Arc;

pub(super) struct StaticPipeline(pub wgpu::RenderPipeline);
pub(super) struct StaticSampler(pub wgpu::Sampler);
pub(super) struct StaticAuxiliary {
    pub layouts: SharedGpuPool<super::scene::StaticLayouts>,
    pub builtins: SharedGpuPool<super::scene::Builtins>,
    pub pipelines: SharedGpuPool<StaticPipeline>,
    pub samplers: SharedGpuPool<StaticSampler>,
    pub studio: SharedGpuPool<super::studio_environment::StudioTextures>,
    pub outline: SharedGpuPool<super::outline::OutlineRenderer>,
    pub shadow: SharedGpuPool<super::shadow::ShadowShared>,
    pub transmission: SharedGpuPool<super::view::transmission::Shared>,
}
impl StaticAuxiliary {
    pub fn new(budget: DeviceBudget) -> Self {
        Self {
            layouts: SharedGpuPool::new(budget.clone()),
            builtins: SharedGpuPool::new(budget.clone()),
            pipelines: SharedGpuPool::new(budget.clone()),
            samplers: SharedGpuPool::new(budget.clone()),
            studio: SharedGpuPool::new(budget.clone()),
            outline: SharedGpuPool::new(budget.clone()),
            shadow: SharedGpuPool::new(budget.clone()),
            transmission: SharedGpuPool::new(budget),
        }
    }
}
// Versioned ABI covers fixed color/depth formats, 1x sampling, shader entry points, vertex and
// binding layouts. Different configurable formats/layouts must use a different signature.
pub(super) fn key(family: u8, variant: u64) -> PhysicalKey {
    let mut digest = [0; 32];
    digest[0] = family;
    digest[1..9].copy_from_slice(&variant.to_le_bytes());
    let mut representation = [0; 32];
    let tag = b"cell.static.aux.abi.v3";
    representation[..tag.len()].copy_from_slice(tag);
    PhysicalKey {
        digest,
        representation,
    }
}
pub(super) fn info(bytes: u64) -> ResourceInfo {
    ResourceInfo {
        class: ResourceClass::PipelineAuxiliary,
        bytes,
    }
}

pub(super) fn initialization_fits(
    budget: Option<&crate::core::frame_resources::FrameResourceBudget>,
    required: u64,
) -> Result<bool, StaticRenderError> {
    let Some(budget) = budget else {
        return Ok(true);
    };
    if budget.stats().upload_pump_calls != 0 {
        return Err(crate::core::frame_resources::FrameResourceError::AlreadyPumped.into());
    }
    if required > budget.limits().upload_bytes {
        return Err(StaticRenderError::InitializationBudgetExceeded {
            required,
            limit: budget.limits().upload_bytes,
        });
    }
    Ok(required <= budget.upload_remaining())
}
pub(super) fn reserve_initialization(
    budget: Option<&mut crate::core::frame_resources::FrameResourceBudget>,
    required: u64,
) -> Result<bool, StaticRenderError> {
    if !initialization_fits(budget.as_deref(), required)? {
        return Ok(false);
    }
    if let Some(budget) = budget {
        budget.reserve_dynamic_upload(required)?;
    }
    Ok(true)
}

/// Device pool statistics. Driver pipeline/sampler/layout byte sizes are not reported by wgpu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StaticAuxiliaryStats {
    pub pipeline_creations: u64,
    pub sampler_creations: u64,
    pub studio_uploads: u64,
    pub builtin_uploads: u64,
    pub layout_objects: u64,
    pub measurable_bytes: u64,
}
impl StaticSceneRenderer {
    pub fn shared_auxiliary_stats(&self) -> StaticAuxiliaryStats {
        StaticAuxiliaryStats {
            pipeline_creations: self.auxiliary.pipelines.stats().allocations
                + 2 * self.auxiliary.outline.stats().allocations
                + self.auxiliary.transmission.stats().allocations,
            sampler_creations: self.auxiliary.samplers.stats().allocations
                + self.auxiliary.builtins.stats().allocations
                + self.auxiliary.studio.stats().allocations
                + self.auxiliary.shadow.stats().allocations
                + self.auxiliary.transmission.stats().allocations,
            studio_uploads: self.auxiliary.studio.stats().allocations,
            builtin_uploads: self.auxiliary.builtins.stats().allocations,
            layout_objects: self.auxiliary.layouts.stats().allocations * 5
                + self.auxiliary.pipelines.stats().allocations
                + 2 * self.auxiliary.outline.stats().allocations
                + self.auxiliary.shadow.stats().allocations
                + 3 * self.auxiliary.transmission.stats().allocations,
            measurable_bytes: self.auxiliary.builtins.stats().bytes
                + self.auxiliary.studio.stats().bytes,
        }
    }
    pub(super) fn transmission_shared(
        &self,
    ) -> Result<Arc<SharedGpuResource<super::view::transmission::Shared>>, StaticRenderError> {
        let _transaction = self.resources.allocation_transaction();
        let acquire =
            self.auxiliary
                .transmission
                .acquire(self.consumer(), key(14, 0), info(0), || {
                    Ok::<_, StaticRenderError>(super::view::transmission::Shared::new(&self.device))
                })?;
        self.auxiliary_leases
            .lock()
            .unwrap()
            .insert(acquire.lease.key(), acquire.lease);
        Ok(acquire.resource)
    }
    pub(super) fn shadow_shared(
        &self,
    ) -> Result<Arc<SharedGpuResource<super::shadow::ShadowShared>>, StaticRenderError> {
        let _transaction = self.resources.allocation_transaction();
        let acquire =
            self.auxiliary
                .shadow
                .acquire(self.consumer(), key(11, 0), info(0), || {
                    Ok::<_, StaticRenderError>(super::shadow::ShadowShared::new(&self.device))
                })?;
        self.auxiliary_leases
            .lock()
            .unwrap()
            .insert(acquire.lease.key(), acquire.lease);
        Ok(acquire.resource)
    }
    pub(super) fn auxiliary_pipeline(
        &self,
        family: u8,
        variant: usize,
    ) -> Result<Arc<SharedGpuResource<StaticPipeline>>, StaticRenderError> {
        // Selection mask passes always use MAX blending and read-only depth; material alpha is sampled
        // in the shader. Their opaque/blend bit therefore describes the same GPU pipeline.
        let variant = if matches!(family, 3 | 4) {
            variant & 3
        } else if family == 12 {
            // Shadow coverage keeps its simple alpha shader and existing depth behavior.
            variant & !super::view::MASK_PIPELINE_BIT
        } else {
            variant
        };
        let transmission = (family == 2 && variant & 16 != 0 && variant & 32 == 0)
            .then(|| self.transmission_shared())
            .transpose()?;
        let shadow = ((family == 2 && variant & 8 != 0 && variant & 16 == 0)
            || (family == 6 && variant == 2))
            .then(|| self.shadow_shared())
            .transpose()?;
        let _transaction = self.resources.allocation_transaction();
        let acquire = self.auxiliary.pipelines.acquire(
            self.consumer(),
            key(family, variant as u64),
            info(0),
            || {
                let pipeline = match family {
                    2..=4 | 12 => super::view::pipeline_for(
                        &self.device,
                        [&self.view_layout, &self.material_layout, &self.skin_layout],
                        match family {
                            3 => Some(SceneHighlight::Selected),
                            4 => Some(SceneHighlight::Hovered),
                            _ => None,
                        },
                        variant,
                        transmission
                            .as_ref()
                            .map(|s| &s.layout)
                            .or_else(|| shadow.as_ref().map(|s| &s.layout)),
                        family == 12,
                    ),
                    5 => super::view::tonemap_pipeline(
                        &self.device,
                        &self.view_layout,
                        &self.hdr_layout,
                        variant,
                    ),
                    6 => super::environment::pipeline(
                        &self.device,
                        &self.environment_layout,
                        variant == 0,
                        shadow.as_ref().map(|s| &s.layout),
                    ),
                    7 => super::studio_environment::background_pipeline(
                        &self.device,
                        &self.view_layout,
                    ),
                    8 => super::gizmo::pipeline(&self.device),
                    13 => super::lines::pipeline(&self.device),
                    _ => unreachable!("private static pipeline family"),
                };
                Ok::<_, StaticRenderError>(StaticPipeline(pipeline))
            },
        )?;
        self.auxiliary_leases
            .lock()
            .unwrap()
            .insert(acquire.lease.key(), acquire.lease);
        Ok(acquire.resource)
    }
    pub(super) fn outline_renderer(
        &self,
    ) -> Result<Arc<SharedGpuResource<super::outline::OutlineRenderer>>, StaticRenderError> {
        let _transaction = self.resources.allocation_transaction();
        let acquire =
            self.auxiliary
                .outline
                .acquire(self.consumer(), key(9, 0), info(0), || {
                    Ok::<_, StaticRenderError>(super::outline::OutlineRenderer::new(&self.device))
                })?;
        self.auxiliary_leases
            .lock()
            .unwrap()
            .insert(acquire.lease.key(), acquire.lease);
        Ok(acquire.resource)
    }
    pub(super) fn studio_textures(
        &self,
        budget: Option<&mut crate::core::frame_resources::FrameResourceBudget>,
    ) -> Result<
        Option<Arc<SharedGpuResource<super::studio_environment::StudioTextures>>>,
        StaticRenderError,
    > {
        // Preflight before CPU convolution, but keep expensive CPU work outside the device gate.
        let needs_images = {
            let _transaction = self.resources.allocation_transaction();
            let needs_images = self.auxiliary.studio.peek(key(10, 0)).is_none();
            let bytes = if needs_images {
                super::studio_environment::IMAGE_BYTES
            } else {
                0
            };
            if !initialization_fits(budget.as_deref(), bytes)? {
                return Ok(None);
            }
            needs_images
        };
        if needs_images {
            super::studio_environment::prepare_images();
        }
        let transaction = self.resources.allocation_transaction();
        let cached = self.auxiliary.studio.peek(key(10, 0));
        let required = if cached.is_none() {
            super::studio_environment::IMAGE_BYTES
        } else {
            0
        };
        if !reserve_initialization(budget, required)? {
            return Ok(None);
        }
        let mut pins = if cached.is_none() {
            Some(transaction.new_upload_frame()?)
        } else {
            None
        };
        let acquire = self.auxiliary.studio.acquire(
            self.consumer(),
            key(10, 0),
            info(super::studio_environment::IMAGE_BYTES),
            || {
                Ok::<_, StaticRenderError>(super::studio_environment::StudioTextures::new(
                    &self.device,
                    &self.queue,
                    true,
                ))
            },
        )?;
        if let Some(pins) = &mut pins {
            pins.retain_resource(&acquire.lease)?;
        }
        self.auxiliary_leases
            .lock()
            .unwrap()
            .insert(acquire.lease.key(), acquire.lease);
        if acquire.created {
            let encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("static.studio-upload"),
                });
            transaction.submit_tracked(
                encoder.finish(),
                pins.expect("new studio upload has frame admission"),
            )?;
        }
        Ok(Some(acquire.resource))
    }
}
