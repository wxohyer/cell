//! Single-layer container targets prepared and consumed in the host's frame.

use std::{collections::BTreeMap, sync::Arc};

use cell_graphics::{UiMesh, paint_image::ExternalImageId};
use eui::TextureVersion;
use math::Vec2;
use wgpu::TextureFormat;

use super::{
    external_image::{
        ExternalImageEncoding, ExternalImageError, ExternalImageTarget, RegisteredImage,
    },
    mesh_renderer::{GpuVertex, ScreenUniform, UiDebugMode, UiMeshRenderer, compile_ui_mesh},
};
use crate::core::{
    context::RenderContext,
    frame_resources::{FrameResourceBudget, FrameResourceError, RendererPreparationOutcome},
    resource_budget::{FramePins, ResourceBudgetError},
};

#[derive(Clone, Copy, Debug)]
pub struct UiSurfaceLimits {
    pub max_surfaces: usize,
    pub max_pixels_per_surface: u64,
    pub max_rendered_pixels_per_frame: u64,
}

impl Default for UiSurfaceLimits {
    fn default() -> Self {
        Self {
            max_surfaces: 16,
            max_pixels_per_surface: 4 * 1024 * 1024,
            max_rendered_pixels_per_frame: 8 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy)]
pub struct UiSurfaceRequest<'a> {
    pub id: ExternalImageId,
    pub generation: u64,
    /// Vertices and clip rectangles are in surface-local logical coordinates.
    pub mesh: &'a UiMesh,
    pub logical_size: Vec2,
    pub physical_size: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiSurfaceOutcome {
    Reused,
    Encoded,
}

#[derive(Debug, thiserror::Error)]
pub enum UiSurfaceError {
    #[error("invalid UI surface extent")]
    InvalidSize,
    #[error("UI surface content uses an independent image source")]
    UnsupportedPaint,
    #[error("UI debug rendering uses direct paint")]
    DebugMode,
    #[error("UI surface paint was produced against a different atlas mapping")]
    AtlasMapping,
    #[error("UI surface extent exceeds the cache's pixel limit")]
    SurfacePixels,
    #[error("UI surface count exceeds the cache's limit")]
    SurfaceCount,
    #[error("UI surface extent exceeds the remaining frame pixel allowance")]
    FramePixels,
    #[error("UI surface {0}")]
    FrameBudget(#[from] FrameResourceError),
    #[error("UI surface {0}")]
    Image(#[from] ExternalImageError),
    #[error("UI surface device budget: {0}")]
    Resources(#[from] ResourceBudgetError),
}

impl UiSurfaceError {
    fn resource_error(&self) -> Option<ResourceBudgetError> {
        match self {
            Self::Resources(error) | Self::Image(ExternalImageError::Resources(error)) => {
                Some(*error)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiSurfaceStats {
    pub cache_hits: u64,
    pub encoded_passes: u64,
    pub submitted_passes: u64,
    pub submitted_pixels: u64,
    pub abandoned_passes: u64,
    pub fallbacks: u64,
}

#[derive(Clone, Copy, PartialEq)]
struct SurfaceKey {
    generation: u64,
    logical_size: Vec2,
    physical_size: [u32; 2],
    format: TextureFormat,
    font: Option<(u128, u64)>,
    image: Option<(u128, u64)>,
}

impl SurfaceKey {
    fn from_request(renderer: &UiMeshRenderer, request: &UiSurfaceRequest<'_>) -> Self {
        let (font, image) = renderer.surface_texture_versions();
        // Both atlases append in untouched slots, and growth preserves existing pixels.
        // A changed identity or content epoch can change previously sampled pixels.
        let identity = |version: Option<TextureVersion>| {
            version.map(|version| (version.identity.as_u128(), version.content_epoch))
        };
        Self {
            generation: request.generation,
            logical_size: request.logical_size,
            physical_size: request.physical_size,
            format: renderer.surface_format(),
            font: request.mesh.font_mapping.and(identity(font)),
            image: request.mesh.image_mapping.and(identity(image)),
        }
    }

    fn pixels(self) -> u64 {
        u64::from(self.physical_size[0]) * u64::from(self.physical_size[1])
    }
}

struct ReadySurface {
    key: SurfaceKey,
    target: Arc<ExternalImageTarget>,
}

struct StagedSurface {
    candidate: ReadySurface,
    previous: Option<RegisteredImage>,
}

/// One cache per host renderer. IDs are owned by their paint-plan producer and
/// exclusively registered by this cache. Resolve every staging frame with
/// `finish_frame`, even when the encoder is dropped or cannot be submitted.
#[derive(Default)]
pub struct UiSurfaceCache {
    limits: UiSurfaceLimits,
    ready: BTreeMap<ExternalImageId, ReadySurface>,
    staged: BTreeMap<ExternalImageId, StagedSurface>,
    stats: UiSurfaceStats,
}

impl UiSurfaceCache {
    pub fn with_limits(limits: UiSurfaceLimits) -> Self {
        Self {
            limits,
            ..Default::default()
        }
    }

    pub fn stats(&self) -> UiSurfaceStats {
        self.stats
    }

    /// Drop allocations for surfaces that lost their window consumer. The
    /// tracked frames that sampled these targets still hold their device leases.
    pub fn retain_surfaces(
        &mut self,
        renderer: &mut UiMeshRenderer,
        mut retain: impl FnMut(ExternalImageId) -> bool,
    ) {
        debug_assert!(self.staged.is_empty());
        self.ready.retain(|id, _| {
            if retain(*id) {
                true
            } else {
                renderer.external_images_mut().unregister(*id);
                false
            }
        });
    }

    /// True only for a complete, already submitted texture matching this paint.
    pub fn is_ready(&self, renderer: &UiMeshRenderer, request: &UiSurfaceRequest<'_>) -> bool {
        !self.staged.contains_key(&request.id)
            && self.ready.get(&request.id).is_some_and(|ready| {
                ready.key == SurfaceKey::from_request(renderer, request)
                    && renderer
                        .external_images()
                        .get(request.id)
                        .is_some_and(|registered| Arc::ptr_eq(registered, &ready.target))
            })
    }

    pub fn prepare_surface(
        &mut self,
        ctx: &RenderContext,
        renderer: &mut UiMeshRenderer,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        resources: &mut FrameResourceBudget,
        request: UiSurfaceRequest<'_>,
    ) -> Result<UiSurfaceOutcome, UiSurfaceError> {
        let result = self.prepare(ctx, renderer, encoder, pins, resources, request);
        if let Err(error) = &result {
            self.stats.fallbacks = self.stats.fallbacks.saturating_add(1);
            let domain = ctx.device_resources();
            if let Some(error @ ResourceBudgetError::Busy) = error.resource_error()
                && domain.has_pending_frames()
            {
                resources.report_renderer_preparation(RendererPreparationOutcome::Deferred(error));
            }
        }
        result
    }

    fn prepare(
        &mut self,
        ctx: &RenderContext,
        renderer: &mut UiMeshRenderer,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        resources: &mut FrameResourceBudget,
        request: UiSurfaceRequest<'_>,
    ) -> Result<UiSurfaceOutcome, UiSurfaceError> {
        let budget = ctx.device_resources().budget();
        if !pins.belongs_to(budget) || !budget.owns_consumer(renderer.consumer()) {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        if !renderer.consumer().is_valid() {
            return Err(ResourceBudgetError::DeviceLost.into());
        }
        if renderer.debug_mode() != UiDebugMode::Normal {
            return Err(UiSurfaceError::DebugMode);
        }
        if self.staged.contains_key(&request.id) {
            return Err(ExternalImageError::DuplicateIdentity.into());
        }
        if self.is_ready(renderer, &request) {
            self.stats.cache_hits = self.stats.cache_hits.saturating_add(1);
            return Ok(UiSurfaceOutcome::Reused);
        }
        if !request.mesh.paint_images.is_empty() {
            return Err(UiSurfaceError::UnsupportedPaint);
        }
        if !request.logical_size.x.is_finite()
            || !request.logical_size.y.is_finite()
            || request.logical_size.x <= 0.0
            || request.logical_size.y <= 0.0
            || request.physical_size.contains(&0)
        {
            return Err(UiSurfaceError::InvalidSize);
        }
        let key = SurfaceKey::from_request(renderer, &request);
        let pixels = key.pixels();
        if pixels > self.limits.max_pixels_per_surface
            || pixels > self.limits.max_rendered_pixels_per_frame
        {
            return Err(UiSurfaceError::SurfacePixels);
        }
        let staged_pixels: u64 = self
            .staged
            .values()
            .map(|surface| surface.candidate.key.pixels())
            .sum();
        if pixels > self.limits.max_rendered_pixels_per_frame - staged_pixels {
            return Err(UiSurfaceError::FramePixels);
        }
        let new_surfaces = self
            .staged
            .keys()
            .filter(|id| !self.ready.contains_key(id))
            .count();
        if !self.ready.contains_key(&request.id)
            && self.ready.len() + new_surfaces >= self.limits.max_surfaces
        {
            return Err(UiSurfaceError::SurfaceCount);
        }
        let (font, image) = renderer.surface_texture_versions();
        for (mapping, version) in [
            (request.mesh.font_mapping, font),
            (request.mesh.image_mapping, image),
        ] {
            if let Some(mapping) = mapping
                && Some(mapping) != version.map(TextureVersion::mapping)
            {
                return Err(UiSurfaceError::AtlasMapping);
            }
        }
        let mesh_bytes = mesh_payload_bytes(request.mesh)?;
        if mesh_bytes > resources.cpu_prepare_remaining() {
            return Err(FrameResourceError::CpuBudgetExceeded.into());
        }
        resources.reserve_dynamic_upload(mesh_bytes)?;
        resources.report_cpu_prepared(mesh_bytes)?;
        let compiled = compile_ui_mesh(request.mesh);

        let encoding = if key.format.is_srgb() {
            ExternalImageEncoding::LinearPremultiplied
        } else {
            ExternalImageEncoding::SrgbEncodedPremultiplied
        };
        let [width, height] = request.physical_size;
        let target = renderer
            .external_images_mut()
            .create_target_candidate_with_encoding(width, height, key.format, encoding)?;
        let previous = renderer
            .external_images_mut()
            .stage_registration(request.id, target.clone())?;
        let encoded = renderer.encode_surface_mesh(
            ctx,
            encoder,
            pins,
            &target,
            request.logical_size,
            compiled,
        );
        if let Err(error) = encoded {
            renderer
                .external_images_mut()
                .restore_registration(request.id, previous);
            return Err(error.into());
        }
        self.staged.insert(
            request.id,
            StagedSurface {
                candidate: ReadySurface { key, target },
                previous,
            },
        );
        self.stats.encoded_passes = self.stats.encoded_passes.saturating_add(1);
        Ok(UiSurfaceOutcome::Encoded)
    }

    /// Same-frame consumers can sample staged targets. Publish cache readiness
    /// only once the command buffer enters the tracked queue, whose submission
    /// order also makes the result available to subsequent frames.
    pub fn finish_frame(&mut self, renderer: &mut UiMeshRenderer, submitted: bool) {
        for (id, surface) in std::mem::take(&mut self.staged) {
            if submitted {
                self.stats.submitted_passes = self.stats.submitted_passes.saturating_add(1);
                self.stats.submitted_pixels = self
                    .stats
                    .submitted_pixels
                    .saturating_add(surface.candidate.key.pixels());
                self.ready.insert(id, surface.candidate);
            } else {
                self.stats.abandoned_passes = self.stats.abandoned_passes.saturating_add(1);
                renderer
                    .external_images_mut()
                    .restore_registration(id, surface.previous);
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "surface_cache_tests.rs"]
mod tests;

fn mesh_payload_bytes(mesh: &UiMesh) -> Result<u64, ResourceBudgetError> {
    let bytes_per_vertex = std::mem::size_of::<GpuVertex>() as u64;
    let bytes_per_index = std::mem::size_of::<u32>() as u64;
    let vertices = (mesh.vertices.len() as u64).checked_mul(bytes_per_vertex);
    let indices = (mesh.indices.len() as u64).checked_mul(bytes_per_index);
    let glyphs = (mesh.glyphs.len() as u64).checked_mul(4 * bytes_per_vertex + 6 * bytes_per_index);
    vertices
        .and_then(|vertices| indices.and_then(|indices| vertices.checked_add(indices)))
        .and_then(|bytes| glyphs.and_then(|glyphs| bytes.checked_add(glyphs)))
        .and_then(|bytes| bytes.checked_add(std::mem::size_of::<ScreenUniform>() as u64))
        .ok_or(ResourceBudgetError::Overflow)
}
