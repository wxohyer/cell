//! Dependency-ordered surface targets prepared and consumed in one host frame.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use cell_graphics::{
    UiMesh,
    paint_image::{ExternalImageId, PaintImage},
};
use eui::{TextureVersion, UiSurfaceDependency, UiSurfacePlan};
use math::Vec2;
use wgpu::TextureFormat;

use super::{
    external_image::{ExternalImageError, ExternalImageTarget, RegisteredImage},
    mesh_renderer::{GpuVertex, ScreenUniform, UiDebugMode, UiMeshRenderer, compile_ui_mesh},
    target_pool::{UiTargetDesc, UiTargetPool},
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
            max_pixels_per_surface: 8 * 1024 * 1024,
            max_rendered_pixels_per_frame: 10 * 1024 * 1024,
        }
    }
}

/// Target texture representation requested for a UI offscreen surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiSurfaceTargetSpec {
    /// Matches the main window swapchain format with a single mip level.
    #[default]
    WindowLayer,
    /// Independent spatial/3D UI render target (linear-decoded sRGB + optional full mipmap chain).
    Spatial {
        format: TextureFormat,
        generate_mipmaps: bool,
    },
}

impl UiSurfaceTargetSpec {
    pub fn spatial_default() -> Self {
        Self::Spatial {
            format: TextureFormat::Rgba8UnormSrgb,
            generate_mipmaps: true,
        }
    }
}

#[derive(Clone, Copy)]
pub struct UiSurfaceRequest<'a> {
    pub id: ExternalImageId,
    pub generation: u64,
    /// Vertices and clip rectangles are in surface-local logical coordinates.
    pub mesh: &'a UiMesh,
    pub dependencies: &'a [UiSurfaceDependency],
    pub logical_size: Vec2,
    pub physical_size: [u32; 2],
    pub target: UiSurfaceTargetSpec,
}

impl<'a> From<&'a UiSurfacePlan> for UiSurfaceRequest<'a> {
    fn from(plan: &'a UiSurfacePlan) -> Self {
        Self {
            id: plan.image,
            generation: plan.generation,
            mesh: &plan.mesh,
            dependencies: &plan.dependencies,
            logical_size: plan.logical_size,
            physical_size: plan.physical_size,
            target: if plan.exported {
                UiSurfaceTargetSpec::spatial_default()
            } else {
                UiSurfaceTargetSpec::WindowLayer
            },
        }
    }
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
    #[error("UI surface paint does not declare its sampled UI surface sources")]
    UnsupportedPaint,
    #[error("UI surface dependency {0:?} is missing or belongs to a different generation")]
    DependencyUnavailable(ExternalImageId),
    #[error("UI surface dependency graph is recursive or exceeds its depth limit")]
    DependencyDepth,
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
    pub completed_passes: u64,
    pub completed_pixels: u64,
    pub abandoned_passes: u64,
    pub fallbacks: u64,
    pub pending_retries: u64,
    pub peak_cached_bytes: u64,
    pub peak_device_managed_bytes: u64,
    pub submission_deferrals: u64,
}

#[derive(Clone, PartialEq)]
struct SurfaceKey {
    generation: u64,
    logical_size: Vec2,
    physical_size: [u32; 2],
    format: TextureFormat,
    mip_level_count: u32,
    font: Option<(u128, u64)>,
    image: Option<(u128, u64)>,
    dependencies: Vec<(ExternalImageId, u64)>,
}

impl SurfaceKey {
    fn from_request(
        renderer: &UiMeshRenderer,
        request: &UiSurfaceRequest<'_>,
        dependencies: Vec<(ExternalImageId, u64)>,
    ) -> Self {
        let (font, image) = renderer.surface_texture_versions();
        // Both atlases append in untouched slots, and growth preserves existing pixels.
        // A changed identity or content epoch can change previously sampled pixels.
        let identity = |version: Option<TextureVersion>| {
            version.map(|version| (version.identity.as_u128(), version.content_epoch))
        };
        let (format, mip_level_count) = match request.target {
            UiSurfaceTargetSpec::WindowLayer => (renderer.surface_format(), 1),
            UiSurfaceTargetSpec::Spatial {
                format,
                generate_mipmaps,
            } => {
                let mips = if generate_mipmaps {
                    request.physical_size[0]
                        .max(request.physical_size[1])
                        .max(1)
                        .ilog2()
                        + 1
                } else {
                    1
                };
                (format, mips)
            }
        };
        Self {
            generation: request.generation,
            logical_size: request.logical_size,
            physical_size: request.physical_size,
            format,
            mip_level_count,
            font: request.mesh.font_mapping.and(identity(font)),
            image: request.mesh.image_mapping.and(identity(image)),
            dependencies,
        }
    }

    fn pixels(&self) -> u64 {
        u64::from(self.physical_size[0]) * u64::from(self.physical_size[1])
    }
}

struct ReadySurface {
    key: SurfaceKey,
    target: Arc<ExternalImageTarget>,
    revision: u64,
    depth: usize,
    ancestors: BTreeSet<ExternalImageId>,
}

struct ResolvedDependencies {
    revisions: Vec<(ExternalImageId, u64)>,
    depth: usize,
    ancestors: BTreeSet<ExternalImageId>,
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
    completions: Arc<SurfaceCompletions>,
    revision: u64,
}

#[derive(Default)]
struct SurfaceCompletions {
    passes: AtomicU64,
    pixels: AtomicU64,
}

impl UiSurfaceCache {
    pub fn with_limits(limits: UiSurfaceLimits) -> Self {
        Self {
            limits,
            ..Default::default()
        }
    }

    /// Logical producer slots, not a promise of physical GPU memory or pixels.
    pub fn max_resident_surfaces(&self) -> usize {
        self.limits.max_surfaces
    }

    pub fn stats(&self) -> UiSurfaceStats {
        UiSurfaceStats {
            completed_passes: self.completions.passes.load(Ordering::Relaxed),
            completed_pixels: self.completions.pixels.load(Ordering::Relaxed),
            ..self.stats
        }
    }

    pub fn record_graph_rejection(&mut self) {
        self.stats.fallbacks = self.stats.fallbacks.saturating_add(1);
    }

    pub fn record_submission_deferred(&mut self) {
        self.stats.submission_deferrals = self.stats.submission_deferrals.saturating_add(1);
    }

    /// Attach only after the shared encoder has entered the tracked queue.
    pub fn mark_submitted(&mut self, renderer: &mut UiMeshRenderer, ctx: &RenderContext) {
        if !self.ready.is_empty() || !self.staged.is_empty() {
            self.stats.peak_device_managed_bytes =
                ctx.device_resources().budget().peaks().physical_bytes;
        }
        if !self.staged.is_empty() {
            let passes = self.staged.len() as u64;
            let pixels = self
                .staged
                .values()
                .map(|surface| surface.candidate.key.pixels())
                .sum::<u64>();
            self.finish_frame(renderer, true);
            let completions = self.completions.clone();
            let consumer = renderer.consumer().downgrade();
            ctx.queue().on_submitted_work_done(move || {
                if consumer
                    .upgrade()
                    .is_some_and(|consumer| consumer.is_valid())
                {
                    completions.passes.fetch_add(passes, Ordering::Relaxed);
                    completions.pixels.fetch_add(pixels, Ordering::Relaxed);
                }
            });
        }
    }

    /// The last completely submitted output for this exact producer generation.
    pub fn output(
        &self,
        renderer: &UiMeshRenderer,
        image: ExternalImageId,
        generation: u64,
    ) -> Option<&Arc<ExternalImageTarget>> {
        if self.staged.contains_key(&image) {
            return None;
        }
        self.frame_output(renderer.surface_targets(), image, generation)
    }

    /// An exact output for a later pass in this frame, including its staged producer.
    pub fn frame_output(
        &self,
        targets: &UiTargetPool,
        image: ExternalImageId,
        generation: u64,
    ) -> Option<&Arc<ExternalImageTarget>> {
        let surface = self.current_surface(image)?;
        (surface.key.generation == generation
            && targets
                .get(image)
                .is_some_and(|target| Arc::ptr_eq(target, &surface.target))
            && surface.key.dependencies.iter().all(|&(id, revision)| {
                self.current_surface(id).is_some_and(|child| {
                    child.revision == revision
                        && targets
                            .get(id)
                            .is_some_and(|target| Arc::ptr_eq(target, &child.target))
                })
            }))
        .then_some(&surface.target)
    }

    fn current_surface(&self, image: ExternalImageId) -> Option<&ReadySurface> {
        self.staged
            .get(&image)
            .map(|surface| &surface.candidate)
            .or_else(|| self.ready.get(&image))
    }

    fn dependencies(
        &self,
        renderer: &UiMeshRenderer,
        request: &UiSurfaceRequest<'_>,
    ) -> Result<ResolvedDependencies, UiSurfaceError> {
        const MAX_DEPTH: usize = 8;
        let mut depth = 1;
        let mut revisions = Vec::with_capacity(request.dependencies.len());
        let mut ancestors = BTreeSet::new();
        let external_images: Vec<ExternalImageId> = request
            .mesh
            .paint_images
            .iter()
            .filter_map(|image| match image {
                PaintImage::External(id) => Some(*id),
                PaintImage::Vector(_) | PaintImage::Raster { .. } => None,
            })
            .collect();
        if external_images.len() != request.dependencies.len() {
            return Err(UiSurfaceError::UnsupportedPaint);
        }
        for (image, dependency) in external_images.iter().zip(request.dependencies) {
            if *image == request.id {
                return Err(UiSurfaceError::DependencyDepth);
            }
            if dependency.image != *image {
                return Err(UiSurfaceError::DependencyUnavailable(*image));
            }
            let child = self
                .current_surface(*image)
                .filter(|_| {
                    self.frame_output(renderer.surface_targets(), *image, dependency.generation)
                        .is_some()
                })
                .ok_or(UiSurfaceError::DependencyUnavailable(*image))?;
            if child.ancestors.contains(&request.id) {
                return Err(UiSurfaceError::DependencyDepth);
            }
            depth = depth.max(child.depth + 1);
            revisions.push((*image, child.revision));
            ancestors.insert(*image);
            ancestors.extend(child.ancestors.iter().copied());
        }
        if depth > MAX_DEPTH {
            return Err(UiSurfaceError::DependencyDepth);
        }
        Ok(ResolvedDependencies {
            revisions,
            depth,
            ancestors,
        })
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
                renderer.surface_targets_mut().unregister(*id);
                false
            }
        });
    }

    /// True only for a complete, already submitted texture matching this paint.
    pub fn is_ready(&self, renderer: &UiMeshRenderer, request: &UiSurfaceRequest<'_>) -> bool {
        !self.staged.contains_key(&request.id)
            && self.ready.get(&request.id).is_some_and(|ready| {
                self.dependencies(renderer, request)
                    .is_ok_and(|dependencies| {
                        ready.key
                            == SurfaceKey::from_request(renderer, request, dependencies.revisions)
                    })
                    && renderer
                        .surface_targets()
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
                self.stats.pending_retries = self.stats.pending_retries.saturating_add(1);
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
        let dependencies = self.dependencies(renderer, &request)?;
        let key = SurfaceKey::from_request(renderer, &request, dependencies.revisions);
        if self.ready.get(&request.id).is_some_and(|ready| {
            ready.key == key
                && self
                    .output(renderer, request.id, request.generation)
                    .is_some()
        }) {
            self.stats.cache_hits = self.stats.cache_hits.saturating_add(1);
            return Ok(UiSurfaceOutcome::Reused);
        }
        if !request.logical_size.x.is_finite()
            || !request.logical_size.y.is_finite()
            || request.logical_size.x <= 0.0
            || request.logical_size.y <= 0.0
            || request.physical_size.contains(&0)
        {
            return Err(UiSurfaceError::InvalidSize);
        }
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

        let [width, height] = request.physical_size;
        let desc = match request.target {
            UiSurfaceTargetSpec::WindowLayer => {
                UiTargetDesc::window_layer(width, height, key.format)
            }
            UiSurfaceTargetSpec::Spatial {
                format,
                generate_mipmaps,
            } => UiTargetDesc::spatial_surface(width, height, format, generate_mipmaps),
        };
        let target = renderer.surface_targets_mut().create_candidate(desc)?;
        let previous = renderer
            .surface_targets_mut()
            .stage_registration(request.id, target.clone())?;
        let encoded = renderer.encode_surface_mesh(
            ctx,
            encoder,
            pins,
            &target,
            request.logical_size,
            compiled,
            &request.mesh.paint_images,
        );
        if let Err(error) = encoded {
            renderer
                .surface_targets_mut()
                .restore_registration(request.id, previous);
            return Err(error.into());
        }
        self.revision = self
            .revision
            .checked_add(1)
            .expect("UI surface revisions exhausted");
        self.staged.insert(
            request.id,
            StagedSurface {
                candidate: ReadySurface {
                    key,
                    target,
                    revision: self.revision,
                    depth: dependencies.depth,
                    ancestors: dependencies.ancestors,
                },
                previous,
            },
        );
        let cached_bytes = self
            .ready
            .values()
            .map(|surface| surface.target.estimated_bytes())
            .sum::<u64>();
        let staged_bytes = self
            .staged
            .values()
            .map(|surface| surface.candidate.target.estimated_bytes())
            .sum::<u64>();
        self.stats.peak_cached_bytes = self
            .stats
            .peak_cached_bytes
            .max(cached_bytes.saturating_add(staged_bytes));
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
                    .surface_targets_mut()
                    .restore_registration(id, surface.previous);
            }
        }
    }
}


fn mesh_payload_bytes(mesh: &UiMesh) -> Result<u64, ResourceBudgetError> {
    let bytes_per_vertex = std::mem::size_of::<GpuVertex>() as u64;
    let bytes_per_index = std::mem::size_of::<u32>() as u64;
    let vertices = (mesh.vertices.len() as u64).checked_mul(bytes_per_vertex);
    let indices = (mesh.indices.len() as u64).checked_mul(bytes_per_index);
    let glyphs = (mesh.glyphs.len() as u64).checked_mul(4 * bytes_per_vertex + 6 * bytes_per_index);
    let effects = (mesh.effect_params.len() as u64)
        .checked_mul(std::mem::size_of::<cell_graphics::UiEffectParam>() as u64);
    vertices
        .and_then(|vertices| indices.and_then(|indices| vertices.checked_add(indices)))
        .and_then(|bytes| glyphs.and_then(|glyphs| bytes.checked_add(glyphs)))
        .and_then(|bytes| effects.and_then(|effects| bytes.checked_add(effects)))
        .and_then(|bytes| bytes.checked_add(std::mem::size_of::<ScreenUniform>() as u64))
        .ok_or(ResourceBudgetError::Overflow)
}
