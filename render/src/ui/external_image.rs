//! Device-owned render targets sampled at their original position in UI painter order.
//!
//! Producers must supply display-transformed, linear, premultiplied RGB with linear alpha when
//! sampled. An sRGB target performs its normal storage encoding/decoding; it does not change this
//! sampling contract. An explicitly tagged opaque sRGB-encoded Unorm producer is
//! decoded by the consumer before tint/output; it is never inferred from format alone.
//! Window-local UI layers can also preserve an Unorm window's display-space blending
//! with a separate, explicitly tagged premultiplied representation.
//! HDR lighting must be tone-mapped by the producer before UI composition.

use std::{collections::BTreeMap, sync::Arc};

use super::resources::UiResourceScope;
use crate::core::{
    device_resources::DeviceResources,
    resource_budget::{
        ConsumerLease, FramePins, ResourceBudgetError, ResourceClass, ResourceLease,
    },
};
use cell_graphics::paint_image::ExternalImageId;

/// Evidence that an exclusive producer's previous draw was queued on this device.
/// The UI samples the same target in queue order. A dropped encoder, a replacement
/// target or a device change must force a draw. This never owns the target.
pub struct QueuedImage {
    target: std::sync::Weak<ExternalImageTarget>,
    queued: Arc<std::sync::atomic::AtomicBool>,
}
impl QueuedImage {
    pub fn record(target: &Arc<ExternalImageTarget>, pins: &mut FramePins) -> Self {
        Self {
            target: Arc::downgrade(target),
            queued: pins.queued.get_or_insert_with(Default::default).clone(),
        }
    }

    pub fn matches(&self, target: &Arc<ExternalImageTarget>) -> bool {
        self.queued.load(std::sync::atomic::Ordering::Acquire)
            && self.target.ptr_eq(&Arc::downgrade(target))
    }
}

/// Color representation returned by the underlying texture fetch. Most producers
/// use linear premultiplied values (including hardware-decoded sRGB textures).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExternalImageEncoding {
    #[default]
    LinearPremultiplied,
    /// Display-encoded RGB in an RGBA/BGRA Unorm texture with alpha=1 everywhere.
    /// This narrow path preserves an opaque UI layer's gamma-space blending when
    /// the final target uses shader sRGB encoding. Not for transparent producers.
    SrgbEncodedOpaque,
    /// Premultiplied display-space RGB and linear alpha. Used by UI layers whose
    /// Unorm presentation target blends display-encoded fragments.
    SrgbEncodedPremultiplied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExternalImageLimits {
    pub max_images: usize,
    pub max_bytes: u64,
    pub max_dimension: u32,
}

impl Default for ExternalImageLimits {
    fn default() -> Self {
        Self {
            max_images: 64,
            max_bytes: 256 * 1024 * 1024,
            max_dimension: 8192,
        }
    }
}

impl ExternalImageLimits {
    fn clamped(self, device_max_dimension: u32) -> Self {
        Self {
            max_dimension: self.max_dimension.min(device_max_dimension),
            ..self
        }
    }
}

/// Logical registered capacity, charged once per image ID even when IDs share a target.
/// Excludes unregistered targets retained by callers, replacement overlap and driver overhead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExternalImageStats {
    pub images: usize,
    pub bytes: u64,
}

#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
pub enum ExternalImageError {
    #[error("external image device budget: {0}")]
    Resources(#[from] ResourceBudgetError),
    #[error("invalid external image size {width}x{height}; maximum dimension {max_dimension}")]
    InvalidSize {
        width: u32,
        height: u32,
        max_dimension: u32,
    },
    #[error("unsupported external image format {0:?}")]
    UnsupportedFormat(wgpu::TextureFormat),
    #[error("external image count {requested} exceeds limit {limit}")]
    ImageLimit { requested: usize, limit: usize },
    #[error("external image bytes {requested} exceed limit {limit}")]
    ByteLimit { requested: u64, limit: u64 },
    #[error("external image belongs to a different shared GPU device ownership domain")]
    WrongDevice,
    #[error("external image size or capacity arithmetic overflow")]
    SizeOverflow,
    #[error("external image atomic replacement contains a duplicate identity")]
    DuplicateIdentity,
}

/// A single-layer, single-sample renderable and filterable 2D texture (optionally mipmapped).
///
/// Construction is restricted to a registry/pool, preserving its device provenance. Producers may
/// render or upload through these handles; they must not destroy a target while it remains in use.
/// Holding this Arc keeps the target alive after its image ID is replaced or unregistered.
#[derive(Debug)]
pub struct ExternalImageTarget {
    device: Arc<wgpu::Device>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    render_view: wgpu::TextureView,
    size: (u32, u32),
    mip_level_count: u32,
    format: wgpu::TextureFormat,
    encoding: ExternalImageEncoding,
    estimated_bytes: u64,
    allocation: Option<ResourceLease>,
}

impl ExternalImageTarget {
    pub(crate) fn allocation(&self) -> Option<&ResourceLease> {
        self.allocation.as_ref()
    }

    /// Producers and UI consumers pin the same physical target, so it is never charged twice.
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        if let Some(lease) = &self.allocation {
            pins.retain_resource(lease)?;
        }
        Ok(())
    }

    /// Add a consuming view's working-set charge without allocating another texture. Keep this
    /// lease as long as that view owns the target and pin it with each producer submission.
    pub fn bind_consumer(
        &self,
        domain: &DeviceResources,
        consumer: &ConsumerLease,
    ) -> Result<ResourceLease, ResourceBudgetError> {
        let allocation = self
            .allocation
            .as_ref()
            .ok_or(ResourceBudgetError::WrongDomain)?;
        if !domain.budget().owns_resource(allocation) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        domain
            .budget()
            .reserve(consumer, allocation.key(), allocation.info())?
            .commit()
    }

    pub(crate) fn belongs_to(&self, device: &Arc<wgpu::Device>) -> bool {
        Arc::ptr_eq(&self.device, device)
    }

    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Single-level mip-0 view suitable for `RenderPassColorAttachment` even on mipmapped targets.
    pub fn render_view(&self) -> &wgpu::TextureView {
        &self.render_view
    }

    /// Single-level view of mip `level` for mipmap generation passes.
    pub fn mip_view(&self, level: u32) -> wgpu::TextureView {
        debug_assert!(level < self.mip_level_count);
        self.texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("render.ui.target.mip-view"),
            base_mip_level: level,
            mip_level_count: Some(1),
            ..Default::default()
        })
    }

    pub fn mip_level_count(&self) -> u32 {
        self.mip_level_count
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn encoding(&self) -> ExternalImageEncoding {
        self.encoding
    }

    pub fn estimated_bytes(&self) -> u64 {
        self.estimated_bytes
    }
}

#[derive(Debug)]
pub(crate) struct RegisteredImage {
    bind_group: wgpu::BindGroup,
    target: Arc<ExternalImageTarget>,
    binding: Option<ResourceLease>,
}

/// Maps transient UI identities to typed targets from one shared GPU device ownership domain.
///
/// Admission errors leave existing registrations intact. Replacement subtracts the old entry
/// before admitting the new one; limits cover registered images, not a peak GPU memory ceiling.
/// GPU allocation, device loss and validation failures retain wgpu's normal error handling.
/// All registries that exchange targets must clone the same `Arc<Device>`. Independently wrapping
/// even an equivalent device handle creates a separate ownership domain and is rejected.
#[derive(Debug)]
pub struct ExternalImageRegistry {
    device: Arc<wgpu::Device>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    limits: ExternalImageLimits,
    images: BTreeMap<ExternalImageId, RegisteredImage>,
    stats: ExternalImageStats,
    revision: u64,
    scope: Option<UiResourceScope>,
}

impl ExternalImageRegistry {
    pub fn with_consumer(
        domain: Arc<DeviceResources>,
        consumer: ConsumerLease,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        limits: ExternalImageLimits,
    ) -> Result<Self, ExternalImageError> {
        let scope = UiResourceScope::new(domain.clone(), consumer)?;
        let mut result = Self::with_limits(domain.shared_device(), layout, sampler, limits);
        result.scope = Some(scope);
        Ok(result)
    }
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        for image in self.images.values() {
            image.target.pin_frame(pins)?;
            if let Some(binding) = &image.binding {
                pins.retain_resource(binding)?;
            }
        }
        Ok(())
    }

    pub(crate) fn pin_image(
        &self,
        id: ExternalImageId,
        pins: &mut FramePins,
    ) -> Result<(), ResourceBudgetError> {
        if let Some(image) = self.images.get(&id) {
            image.target.pin_frame(pins)?;
            if let Some(binding) = &image.binding {
                pins.retain_resource(binding)?;
            }
        }
        Ok(())
    }

    /// Use the host's shared `Arc<Device>`; device-handle equality alone cannot establish ownership
    /// across wgpu instances. `layout` and `sampler` must belong to this device. The layout uses a
    /// filterable float 2D texture at binding 0 and a filtering sampler at binding 1, matching the
    /// UI image layout.
    pub fn new(
        device: Arc<wgpu::Device>,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> Self {
        Self::with_limits(device, layout, sampler, ExternalImageLimits::default())
    }

    /// Uses the same binding contract as [`Self::new`], clamping the dimension limit to the
    /// device's enabled maximum. Zero limits intentionally disable the corresponding capacity.
    pub fn with_limits(
        device: Arc<wgpu::Device>,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        limits: ExternalImageLimits,
    ) -> Self {
        let limits = limits.clamped(device.limits().max_texture_dimension_2d);
        Self {
            device,
            layout: layout.clone(),
            sampler: sampler.clone(),
            limits,
            images: BTreeMap::new(),
            stats: ExternalImageStats::default(),
            revision: 0,
            scope: None,
        }
    }

    /// Monotonically incremented whenever a binding is inserted, replaced, or removed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Creates and registers a target. Size, format and replacement budgets are checked before
    /// allocating GPU resources; any prior registration remains available if admission fails.
    pub fn create_target(
        &mut self,
        id: ExternalImageId,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Result<Arc<ExternalImageTarget>, ExternalImageError> {
        self.create_target_with_encoding(
            id,
            width,
            height,
            format,
            ExternalImageEncoding::LinearPremultiplied,
        )
    }

    /// Explicit producer representation. Legacy create/register calls remain linear;
    /// tagged opaque UI targets are decoded at draw time, including late replacements.
    pub fn create_target_with_encoding(
        &mut self,
        id: ExternalImageId,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        encoding: ExternalImageEncoding,
    ) -> Result<Arc<ExternalImageTarget>, ExternalImageError> {
        self.create_target_inner(
            Some(id),
            width,
            height,
            format,
            encoding,
            1,
            "render.ui.external-image.target",
        )
    }
    /// Allocate a detached candidate, charged to the physical device budget.
    /// Registered-image limits apply at register/register_pair publication;
    /// allocating or dropping a candidate leaves all current registrations intact.
    pub fn create_target_candidate(
        &mut self,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Result<Arc<ExternalImageTarget>, ExternalImageError> {
        self.create_target_candidate_with_encoding(
            width,
            height,
            format,
            ExternalImageEncoding::LinearPremultiplied,
        )
    }

    pub(crate) fn create_target_candidate_with_encoding(
        &mut self,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        encoding: ExternalImageEncoding,
    ) -> Result<Arc<ExternalImageTarget>, ExternalImageError> {
        self.create_target_inner(
            None,
            width,
            height,
            format,
            encoding,
            1,
            "render.ui.external-image.target",
        )
    }

    pub(crate) fn create_target_candidate_with_options(
        &mut self,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        encoding: ExternalImageEncoding,
        mip_level_count: u32,
        label: &'static str,
    ) -> Result<Arc<ExternalImageTarget>, ExternalImageError> {
        self.create_target_inner(
            None,
            width,
            height,
            format,
            encoding,
            mip_level_count,
            label,
        )
    }

    fn create_target_inner(
        &mut self,
        id: Option<ExternalImageId>,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        encoding: ExternalImageEncoding,
        mip_level_count: u32,
        label: &'static str,
    ) -> Result<Arc<ExternalImageTarget>, ExternalImageError> {
        if encoding != ExternalImageEncoding::LinearPremultiplied
            && !matches!(
                format,
                wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
            )
        {
            return Err(ExternalImageError::UnsupportedFormat(format));
        }
        let max_mips = width.max(height).max(1).ilog2() + 1;
        let mip_level_count = mip_level_count.clamp(1, max_mips);
        let estimated_bytes = checked_size_with_mips(
            width,
            height,
            mip_level_count,
            format,
            self.limits.max_dimension,
        )?;
        let stats = id
            .map(|id| self.preflight(id, estimated_bytes))
            .transpose()?;
        let allocation = self
            .scope
            .as_ref()
            .map(|scope| scope.allocate(ResourceClass::ViewTarget, estimated_bytes))
            .transpose()?;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let render_view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some(label),
            base_mip_level: 0,
            mip_level_count: Some(1),
            ..Default::default()
        });
        let target = Arc::new(ExternalImageTarget {
            device: Arc::clone(&self.device),
            texture,
            view,
            render_view,
            size: (width, height),
            mip_level_count,
            format,
            encoding,
            estimated_bytes,
            allocation,
        });
        if let Some(id) = id {
            self.insert(id, Arc::clone(&target), stats.expect("publish admission"))?;
        }
        Ok(target)
    }

    /// Registers a typed target from this shared device ownership domain, including one created
    /// by another registry holding a clone of the same `Arc<Device>`.
    /// The receiving registry's dimension and capacity limits apply before replacing an entry.
    pub fn register(
        &mut self,
        id: ExternalImageId,
        target: Arc<ExternalImageTarget>,
    ) -> Result<(), ExternalImageError> {
        self.stage_registration(id, target).map(|_| ())
    }

    pub(crate) fn stage_registration(
        &mut self,
        id: ExternalImageId,
        target: Arc<ExternalImageTarget>,
    ) -> Result<Option<RegisteredImage>, ExternalImageError> {
        if !Arc::ptr_eq(&target.device, &self.device) {
            return Err(ExternalImageError::WrongDevice);
        }
        let bytes = checked_size_with_mips(
            target.size.0,
            target.size.1,
            target.mip_level_count,
            target.format,
            self.limits.max_dimension,
        )?;
        let stats = self.preflight(id, bytes)?;
        let image = self.prepare_registration(target)?;
        self.stats = stats;
        self.revision = self.revision.wrapping_add(1);
        Ok(self.images.insert(id, image))
    }

    /// Restore an admitted binding without a second device or registry budget check.
    /// The original binding remained owned by the staging frame throughout.
    pub(crate) fn restore_registration(
        &mut self,
        id: ExternalImageId,
        previous: Option<RegisteredImage>,
    ) {
        self.unregister(id);
        if let Some(image) = previous {
            self.stats.images += 1;
            self.stats.bytes += image.target.estimated_bytes;
            self.images.insert(id, image);
            self.revision = self.revision.wrapping_add(1);
        }
    }
    /// Validate and prepare both bindings before mutating either registration.
    /// Device/size/budget errors preserve the complete previous comparison.
    pub fn register_pair(
        &mut self,
        first: (ExternalImageId, Arc<ExternalImageTarget>),
        second: (ExternalImageId, Arc<ExternalImageTarget>),
    ) -> Result<(), ExternalImageError> {
        if first.0 == second.0 {
            return Err(ExternalImageError::DuplicateIdentity);
        }
        let mut stats = self.stats;
        for id in [first.0, second.0] {
            if let Some(old) = self.images.get(&id) {
                stats.images -= 1;
                stats.bytes -= old.target.estimated_bytes;
            }
        }
        for (_, target) in [&first, &second] {
            if !Arc::ptr_eq(&target.device, &self.device) {
                return Err(ExternalImageError::WrongDevice);
            }
            let bytes = checked_size(
                target.size.0,
                target.size.1,
                target.format,
                self.limits.max_dimension,
            )?;
            stats = checked_budget(stats, None, bytes, self.limits)?;
        }
        let first_image = self.prepare_registration(first.1)?;
        let second_image = self.prepare_registration(second.1)?;
        self.images.insert(first.0, first_image);
        self.images.insert(second.0, second_image);
        self.stats = stats;
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    pub fn unregister(&mut self, id: ExternalImageId) -> Option<Arc<ExternalImageTarget>> {
        let image = self.images.remove(&id)?;
        self.stats.images -= 1;
        self.stats.bytes -= image.target.estimated_bytes;
        self.revision = self.revision.wrapping_add(1);
        Some(image.target)
    }

    pub fn get(&self, id: ExternalImageId) -> Option<&Arc<ExternalImageTarget>> {
        self.images.get(&id).map(|image| &image.target)
    }

    pub(crate) fn bind_group(&self, id: ExternalImageId) -> Option<&wgpu::BindGroup> {
        self.images.get(&id).map(|image| &image.bind_group)
    }

    pub fn stats(&self) -> ExternalImageStats {
        self.stats
    }

    fn preflight(
        &self,
        id: ExternalImageId,
        bytes: u64,
    ) -> Result<ExternalImageStats, ExternalImageError> {
        checked_budget(
            self.stats,
            self.images
                .get(&id)
                .map(|image| image.target.estimated_bytes),
            bytes,
            self.limits,
        )
    }

    fn insert(
        &mut self,
        id: ExternalImageId,
        target: Arc<ExternalImageTarget>,
        stats: ExternalImageStats,
    ) -> Result<(), ExternalImageError> {
        let image = self.prepare_registration(target)?;
        self.images.insert(id, image);
        self.stats = stats;
        Ok(())
    }
    fn prepare_registration(
        &self,
        target: Arc<ExternalImageTarget>,
    ) -> Result<RegisteredImage, ExternalImageError> {
        let binding = match (&self.scope, &target.allocation) {
            (Some(scope), Some(lease)) => Some(
                scope
                    .domain
                    .budget()
                    .reserve(&scope.consumer, lease.key(), lease.info())?
                    .commit()?,
            ),
            // A legacy allocation has no globally trustworthy physical ownership record.
            (Some(_), None) => return Err(ExternalImageError::WrongDevice),
            _ => None,
        };
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.external-image.bind-group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&target.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Ok(RegisteredImage {
            target,
            bind_group,
            binding,
        })
    }
}

fn checked_size(
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    max_dimension: u32,
) -> Result<u64, ExternalImageError> {
    checked_size_with_mips(width, height, 1, format, max_dimension)
}

fn checked_size_with_mips(
    width: u32,
    height: u32,
    mip_level_count: u32,
    format: wgpu::TextureFormat,
    max_dimension: u32,
) -> Result<u64, ExternalImageError> {
    if width == 0 || height == 0 || width > max_dimension || height > max_dimension {
        return Err(ExternalImageError::InvalidSize {
            width,
            height,
            max_dimension,
        });
    }
    // WebGPU guarantees renderability and float filtering for these formats without optional
    // device features, including Rgba16Float. Sampled colors follow the linear premultiplied contract.
    let bytes_per_pixel = match format {
        wgpu::TextureFormat::Rgba8Unorm
        | wgpu::TextureFormat::Rgba8UnormSrgb
        | wgpu::TextureFormat::Bgra8Unorm
        | wgpu::TextureFormat::Bgra8UnormSrgb => 4,
        wgpu::TextureFormat::Rgba16Float => 8,
        _ => return Err(ExternalImageError::UnsupportedFormat(format)),
    };
    let mut total = 0u64;
    for level in 0..mip_level_count.max(1) {
        let w = (width >> level).max(1);
        let h = (height >> level).max(1);
        let level_bytes = u64::from(w)
            .checked_mul(u64::from(h))
            .and_then(|pixels| pixels.checked_mul(bytes_per_pixel))
            .ok_or(ExternalImageError::SizeOverflow)?;
        total = total
            .checked_add(level_bytes)
            .ok_or(ExternalImageError::SizeOverflow)?;
    }
    Ok(total)
}

fn checked_budget(
    current: ExternalImageStats,
    replaced_bytes: Option<u64>,
    added_bytes: u64,
    limits: ExternalImageLimits,
) -> Result<ExternalImageStats, ExternalImageError> {
    let images = current
        .images
        .checked_sub(usize::from(replaced_bytes.is_some()))
        .and_then(|images| images.checked_add(1))
        .ok_or(ExternalImageError::SizeOverflow)?;
    if images > limits.max_images {
        return Err(ExternalImageError::ImageLimit {
            requested: images,
            limit: limits.max_images,
        });
    }
    let bytes = current
        .bytes
        .checked_sub(replaced_bytes.unwrap_or(0))
        .and_then(|bytes| bytes.checked_add(added_bytes))
        .ok_or(ExternalImageError::SizeOverflow)?;
    if bytes > limits.max_bytes {
        return Err(ExternalImageError::ByteLimit {
            requested: bytes,
            limit: limits.max_bytes,
        });
    }
    Ok(ExternalImageStats { images, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions_formats_and_overflow_are_checked_before_allocation() {
        use wgpu::TextureFormat::*;
        for format in [Rgba8Unorm, Rgba8UnormSrgb, Bgra8Unorm, Bgra8UnormSrgb] {
            assert_eq!(checked_size(128, 64, format, 128).unwrap(), 32_768);
            assert!(
                format
                    .guaranteed_format_features(wgpu::Features::empty())
                    .flags
                    .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE)
            );
        }
        assert_eq!(checked_size(128, 64, Rgba16Float, 128).unwrap(), 65_536);
        assert!(
            Rgba16Float
                .guaranteed_format_features(wgpu::Features::empty())
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE)
        );
        for (width, height, limit) in [
            (0, 1, 128),
            (1, 0, 128),
            (129, 1, 128),
            (1, 129, 128),
            (1, 1, 0),
        ] {
            assert!(matches!(
                checked_size(width, height, Rgba8Unorm, limit),
                Err(ExternalImageError::InvalidSize { .. })
            ));
        }
        for format in [R8Unorm, Rgba32Float, Rgba8Uint, Depth32Float, Bc1RgbaUnorm] {
            assert_eq!(
                checked_size(1, 1, format, 128),
                Err(ExternalImageError::UnsupportedFormat(format))
            );
        }
        assert_eq!(
            checked_size(u32::MAX, u32::MAX, Rgba16Float, u32::MAX),
            Err(ExternalImageError::SizeOverflow)
        );
    }

    #[test]
    fn replacement_removes_old_capacity_before_admitting_new_capacity() {
        let limits = ExternalImageLimits {
            max_images: 2,
            max_bytes: 100,
            max_dimension: 8192,
        };
        let full = ExternalImageStats {
            images: 2,
            bytes: 100,
        };
        assert_eq!(checked_budget(full, Some(40), 40, limits).unwrap(), full);
        assert_eq!(
            checked_budget(full, Some(40), 20, limits).unwrap(),
            ExternalImageStats {
                images: 2,
                bytes: 80
            }
        );
        assert_eq!(
            checked_budget(full, Some(40), 41, limits),
            Err(ExternalImageError::ByteLimit {
                requested: 101,
                limit: 100
            })
        );
        assert_eq!(
            checked_budget(full, None, 1, limits),
            Err(ExternalImageError::ImageLimit {
                requested: 3,
                limit: 2
            })
        );
        let near_full = ExternalImageStats {
            images: 1,
            bytes: 96,
        };
        assert_eq!(checked_budget(near_full, None, 4, limits).unwrap(), full);
        assert_eq!(
            checked_budget(near_full, None, 5, limits),
            Err(ExternalImageError::ByteLimit {
                requested: 101,
                limit: 100
            })
        );
    }

    #[test]
    fn limits_allow_explicit_zero_and_use_the_enabled_device_dimension_ceiling() {
        let defaults = ExternalImageLimits::default();
        assert_eq!(defaults.max_images, 64);
        assert_eq!(defaults.max_bytes, 256 * 1024 * 1024);
        assert_eq!(defaults.clamped(4096).max_dimension, 4096);
        assert_eq!(defaults.clamped(16_384).max_dimension, 8192);
        let disabled = ExternalImageLimits {
            max_images: 0,
            ..defaults
        };
        assert!(matches!(
            checked_budget(ExternalImageStats::default(), None, 4, disabled),
            Err(ExternalImageError::ImageLimit { .. })
        ));
        let no_bytes = ExternalImageLimits {
            max_bytes: 0,
            ..defaults
        };
        assert!(matches!(
            checked_budget(ExternalImageStats::default(), None, 4, no_bytes),
            Err(ExternalImageError::ByteLimit { .. })
        ));
        let unbounded = ExternalImageLimits {
            max_images: usize::MAX,
            max_bytes: u64::MAX,
            max_dimension: u32::MAX,
        };
        assert_eq!(
            checked_budget(
                ExternalImageStats {
                    images: usize::MAX,
                    bytes: 0
                },
                None,
                0,
                unbounded
            ),
            Err(ExternalImageError::SizeOverflow)
        );
        assert_eq!(
            checked_budget(
                ExternalImageStats {
                    images: 1,
                    bytes: u64::MAX
                },
                None,
                1,
                unbounded
            ),
            Err(ExternalImageError::SizeOverflow)
        );
    }
}
