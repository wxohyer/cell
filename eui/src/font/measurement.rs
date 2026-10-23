//! Shared logical layout authority. No bitmap, texture or atlas allocation lives here.
//! A successful paint may attach one bounded sampling projection to its original LRU entry;
//! the immutable logical result owns only a weak locator, never the sampling payload.
//!
//! The Scene keeps a clone before borrowing its atlas for Renderer, so widget measurement
//! during paint never has to reborrow the atlas or silently choose another font directory.

use super::{
    FontAtlasLimits, FontId, FontLoadError, FontManager, FontRequest, GlyphKey,
    TEXT_LAYOUT_CACHE_BYTES, TEXT_LAYOUT_CACHE_CAPACITY, TEXT_LAYOUT_CACHE_GLYPHS, TextGeometry,
    TextLayoutKey, TextLayoutOptions,
    backend::{BackendError, BackendLimits, Bounds},
    layout::{self, LayoutOptions},
};
use math::{Rect, Vec2};
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

pub(super) type SharedFontError = Arc<Mutex<Option<FontLoadError>>>;

/// Context identity, catalog generation and the physical scale used for exact hinted ink.
/// Pixel trims/resizes do not change this stamp.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MeasurementStamp {
    context: uuid::Uuid,
    catalog_revision: u64,
    scale_bits: u32,
    backend_configuration: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct MeasuredGlyph {
    pub ink_rect: Option<Rect>,
    pub paint_rect: Option<Rect>,
    pub missing: bool,
    pub(super) key: GlyphKey,
    pub(super) logical_px: f32,
}

/// Origin-independent geometry, retained by the one logical LRU and its consumers.
/// It deliberately has no UV or pixel-atlas version and is never a public TextLayout.
#[derive(Clone, Debug)]
pub(crate) struct MeasuredText {
    pub geometry: Arc<TextGeometry>,
    pub bounds: Rect,
    pub stamp: MeasurementStamp,
    pub glyphs: Vec<MeasuredGlyph>,
    pub missing_clusters: Vec<Range<usize>>,
    pub compatibility_clusters: Vec<Range<usize>>,
    pub source_diagnostics: Vec<MeasuredSourceDiagnostic>,
    cache_locator: Option<MeasurementLocator>,
}
/// A weak capability back to the original LRU entry, never an owner of its paint data.
#[derive(Clone, Debug)]
struct MeasurementLocator {
    key: Weak<TextLayoutKey>,
    serial: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PaintQualification {
    pub stamp: MeasurementStamp,
    pub atlas: uuid::Uuid,
    pub content_epoch: u64,
    pub limits: FontAtlasLimits,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct PaintSample {
    pub glyph: usize,
    pub pixel_min: Vec2,
    pub pixel_max: Vec2,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PaintSource {
    pub font: FontId,
    pub source: uuid::Uuid,
    pub collection_index: u32,
}
/// One optional payload of the existing logical entry. No geometry/key/bitmap copy.
pub(super) struct PaintProjection {
    pub qualification: PaintQualification,
    pub samples: Vec<PaintSample>,
    pub sources: Vec<PaintSource>,
    /// Inline slot metadata, charged by size_of<CachedMeasurement> at logical
    /// admission. Only samples actually emitted contribute to this proof.
    pub all_sample_coordinates_empty: bool,
}
impl PaintProjection {
    pub(super) fn include_sample_coordinates(all_empty: &mut bool, key: &GlyphKey) {
        *all_empty = *all_empty && key.instance.coordinates_bytes() == 0;
    }
    fn checked_payload_bytes(samples_capacity: usize, sources_capacity: usize) -> Option<usize> {
        samples_capacity
            .checked_mul(std::mem::size_of::<PaintSample>())?
            .checked_add(sources_capacity.checked_mul(std::mem::size_of::<PaintSource>())?)
    }
    pub(super) fn payload_bytes(&self) -> Option<usize> {
        Self::checked_payload_bytes(self.samples.capacity(), self.sources.capacity())
    }
}
/// A field-level guard preserves FontAtlas's existing field-move/struct-update APIs.
/// It owns no atlas or strong service reference; a retained service alone is notified.
pub(super) struct PaintProjectionOwner {
    state: Weak<Mutex<State>>,
    atlas: uuid::Uuid,
}
impl Drop for PaintProjectionOwner {
    fn drop(&mut self) {
        if let Some(state) = self.state.upgrade() {
            lock(&state).retire_projections(self.atlas);
        }
    }
}
#[derive(Clone, Debug)]
pub(crate) struct MeasuredSourceDiagnostic {
    pub font: FontId,
    pub source: uuid::Uuid,
    pub error: FontLoadError,
}
impl MeasuredText {
    /// A successful fallback can be used for this candidate, but a temporarily
    /// unavailable source must be reconsidered even when text and catalog stamp match.
    pub(crate) fn is_reusable(&self) -> bool {
        self.source_diagnostics.is_empty()
    }
    fn checked_heap_bytes(&self, include_coordinate_owners: bool) -> Option<usize> {
        let coordinates = self.glyphs.iter().try_fold(0usize, |bytes, glyph| {
            let next = if include_coordinate_owners {
                glyph.key.instance.coordinates_conservative_bytes()?
            } else {
                glyph.key.instance.coordinates_bytes()
            };
            bytes.checked_add(next)
        })?;
        self.geometry
            .heap_bytes()
            .checked_add(
                self.glyphs
                    .capacity()
                    .checked_mul(std::mem::size_of::<MeasuredGlyph>())?,
            )?
            .checked_add(coordinates)?
            .checked_add(
                self.missing_clusters
                    .capacity()
                    .checked_mul(std::mem::size_of::<Range<usize>>())?,
            )?
            .checked_add(
                self.compatibility_clusters
                    .capacity()
                    .checked_mul(std::mem::size_of::<Range<usize>>())?,
            )?
            .checked_add(
                self.source_diagnostics
                    .capacity()
                    .checked_mul(std::mem::size_of::<MeasuredSourceDiagnostic>())?,
            )
    }
    /// Accessible vector payload capacities, repeated per coordinate reference;
    /// excludes the new shared coordinate owner block, as the original field did.
    pub fn heap_bytes(&self) -> usize {
        self.checked_heap_bytes(false).unwrap_or(usize::MAX)
    }
    fn coordinate_owner_conservative_bytes(&self) -> Option<usize> {
        self.glyphs.iter().try_fold(0usize, |bytes, glyph| {
            bytes.checked_add(glyph.key.instance.coordinates_conservative_bytes()?)
        })
    }
    fn checked_conservative_bytes(&self) -> Option<usize> {
        std::mem::size_of::<Self>()
            .checked_add(std::mem::size_of::<TextGeometry>())?
            .checked_add(4 * std::mem::size_of::<usize>())?
            .checked_add(self.checked_heap_bytes(true)?)
    }
    /// Each consumer conservatively charges the complete shared payload and
    /// coordinate owner blocks per reference rather than treating Arcs as constant-size.
    pub fn conservative_bytes(&self) -> usize {
        self.checked_conservative_bytes().unwrap_or(usize::MAX)
    }
}

/// Budget accounting for the single logical LRU. Internal lru map
/// buckets/nodes remain opaque through the locked crate's public API.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LogicalMeasurementResidency {
    pub entries: usize,
    pub accounted_entry_bytes: usize,
    /// Subset of accounted_entry_bytes: coordinate payload plus shared owner blocks
    /// charged per glyph reference, not deduplicated physical heap or an extra budget.
    pub coordinate_owner_conservative_bytes: usize,
    pub glyphs: usize,
    pub entry_limit: usize,
    pub byte_limit: usize,
    pub sparse: bool,
    pub opaque_bookkeeping_bytes: Option<usize>,
    /// Included in accounted_entry_bytes, not an additional independent cache budget.
    pub paint_projection_entries: usize,
    pub paint_projection_samples: usize,
    pub paint_projection_payload_bytes: usize,
}

#[derive(Clone)]
pub(crate) struct LogicalMeasurementService {
    state: Arc<Mutex<State>>,
    error: SharedFontError,
}
struct State {
    manager: FontManager,
    stamp: MeasurementStamp,
    catalog_stale: bool,
    layouts: lru::LruCache<Arc<TextLayoutKey>, CachedMeasurement>,
    bytes: usize,
    glyphs: usize,
    hits: u64,
    misses: u64,
    max_bytes: usize,
    next_serial: u64,
}
struct CachedMeasurement {
    value: Arc<MeasuredText>,
    bytes: usize,
    glyphs: usize,
    serial: u64,
    projection: Option<PaintProjection>,
}
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl LogicalMeasurementService {
    pub(super) fn new(manager: FontManager, identity: uuid::Uuid, error: SharedFontError) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                manager,
                stamp: MeasurementStamp {
                    context: identity,
                    catalog_revision: 0,
                    scale_bits: 1.0f32.to_bits(),
                    // Fixed F2 kern/liga/mark + strict hinted grayscale, with a
                    // glyph-local unhinted retry only for typed invalid CVT indices.
                    backend_configuration: 2,
                },
                catalog_stale: false,
                layouts: lru::LruCache::sparse(
                    std::num::NonZeroUsize::new(TEXT_LAYOUT_CACHE_CAPACITY).unwrap(),
                ),
                bytes: 0,
                glyphs: 0,
                hits: 0,
                misses: 0,
                max_bytes: TEXT_LAYOUT_CACHE_BYTES,
                next_serial: 1,
            })),
            error,
        }
    }
    /// One shared default for measurement, options and editing. No default FontAtlas.
    pub fn platform_default() -> Self {
        static DEFAULT: OnceLock<LogicalMeasurementService> = OnceLock::new();
        DEFAULT
            .get_or_init(|| {
                let service = Self::new(
                    FontManager::platform_default(),
                    uuid::Uuid::new_v4(),
                    Default::default(),
                );
                lock(&service.state).max_bytes = 2 * 1024 * 1024;
                service
            })
            .clone()
    }
    /// Author validation enters its existing no-font scope with no pixel resources.
    pub fn empty() -> Self {
        Self::new(
            FontManager::empty(),
            uuid::Uuid::new_v4(),
            Default::default(),
        )
    }
    pub fn measurement_stamp(&self) -> MeasurementStamp {
        lock(&self.state).stamp
    }
    pub fn is_empty(&self) -> bool {
        lock(&self.state).manager.database().is_empty()
    }
    pub fn scale_factor(&self) -> f32 {
        f32::from_bits(lock(&self.state).stamp.scale_bits)
    }
    pub fn last_error(&self) -> Option<FontLoadError> {
        *lock(&self.error)
    }
    pub fn take_error(&self) -> Option<FontLoadError> {
        lock(&self.error).take()
    }
    /// Formula content validation uses the exact catalog snapshot used by atom measurement.
    /// A stale source error remains distinguishable through the shared error latch.
    pub fn formula_text_supported(&self, text: &str, request: &FontRequest) -> bool {
        let state = lock(&self.state);
        if state.catalog_stale {
            drop(state);
            self.record_error(FontLoadError::Invalid(
                "font measurement catalog snapshot is stale",
            ));
            return false;
        }
        let result = state.manager.try_formula_text_supported(text, request);
        drop(state);
        match result {
            Ok(supported) => supported,
            Err(error) => {
                self.record_error(error);
                false
            }
        }
    }
    pub fn record_error(&self, error: FontLoadError) {
        let mut pending = lock(&self.error);
        if pending.is_none() {
            *pending = Some(error);
        }
    }
    pub(super) fn invalidate_catalog(&self, revision: u64) {
        let mut state = lock(&self.state);
        state.stamp.catalog_revision = revision;
        state.catalog_stale = true;
        state.clear();
    }
    pub(super) fn sync_catalog(&self, manager: &FontManager) {
        let mut state = lock(&self.state);
        if state.catalog_stale {
            state.manager = manager.clone();
            state.catalog_stale = false;
        }
    }
    pub(super) fn set_scale(&self, scale: f32) {
        let mut state = lock(&self.state);
        if state.stamp.scale_bits != scale.to_bits() {
            state.stamp.scale_bits = scale.to_bits();
            state.clear();
        }
    }
    pub(super) fn cache_stats(&self) -> (u64, u64, usize) {
        let state = lock(&self.state);
        (state.hits, state.misses, state.layouts.len())
    }
    pub(super) fn cache_memory(&self) -> (usize, usize) {
        let state = lock(&self.state);
        (state.bytes, state.glyphs)
    }
    pub(super) fn trim_cache(&self) {
        lock(&self.state).clear();
    }
    pub(super) fn residency(&self) -> LogicalMeasurementResidency {
        let state = lock(&self.state);
        let mut projection_entries = 0;
        let mut projection_samples = 0;
        let mut projection_bytes = 0;
        for (_, entry) in state.layouts.iter() {
            if let Some(projection) = &entry.projection {
                projection_entries += 1;
                projection_samples += projection.samples.len();
                projection_bytes += projection
                    .payload_bytes()
                    .expect("admitted projection byte size");
            }
        }
        LogicalMeasurementResidency {
            entries: state.layouts.len(),
            accounted_entry_bytes: state.bytes,
            coordinate_owner_conservative_bytes: state
                .layouts
                .iter()
                .map(|(_, entry)| {
                    entry
                        .value
                        .coordinate_owner_conservative_bytes()
                        .unwrap_or(usize::MAX)
                })
                .fold(0usize, usize::saturating_add),
            glyphs: state.glyphs,
            entry_limit: TEXT_LAYOUT_CACHE_CAPACITY,
            byte_limit: state.max_bytes,
            sparse: true,
            // Locked lru exposes its entry limit, not its current hash bucket
            // capacity or node allocation. Empty sparse still owns sentinels.
            opaque_bookkeeping_bytes: None,
            paint_projection_entries: projection_entries,
            paint_projection_samples: projection_samples,
            paint_projection_payload_bytes: projection_bytes,
        }
    }
    pub(super) fn projection_owner(&self, atlas: uuid::Uuid) -> PaintProjectionOwner {
        PaintProjectionOwner {
            state: Arc::downgrade(&self.state),
            atlas,
        }
    }
    pub(super) fn retire_projections(&self, atlas: uuid::Uuid) {
        lock(&self.state).retire_projections(atlas);
    }
    /// Error-latch and backend operations stay outside this state guard. The callback
    /// may only build local output from this immutable payload and measured value.
    pub(super) fn with_paint_projection<T>(
        &self,
        measured: &MeasuredText,
        qualification: PaintQualification,
        manager: &FontManager,
        output: impl FnOnce(&PaintProjection) -> Result<T, FontLoadError>,
    ) -> Result<Option<T>, FontLoadError> {
        let Some(locator) = &measured.cache_locator else {
            return Ok(None);
        };
        let Some(key) = locator.key.upgrade() else {
            return Ok(None);
        };
        let mut state = lock(&self.state);
        if state.catalog_stale || state.stamp != measured.stamp {
            return Err(FontLoadError::Invalid("measured text stamp is stale"));
        }
        // Borrow the same LRU's current head only for its canonical key allocation.
        // The boolean ends this borrow before the unchanged non-MRU promote path.
        let is_canonical_mru = state
            .layouts
            .peek_mru()
            .is_some_and(|(head_key, _)| Arc::ptr_eq(head_key, &key));
        let entry: Option<&CachedMeasurement> = if is_canonical_mru {
            state.layouts.peek_mru().map(|(_, entry)| entry)
        } else {
            state.layouts.get_mut(key.as_ref()).map(|entry| &*entry)
        };
        let Some(entry) = entry else {
            return Ok(None);
        };
        if entry.serial != locator.serial || !std::ptr::eq(entry.value.as_ref(), measured) {
            return Ok(None);
        }
        let Some(projection) = &entry.projection else {
            return Ok(None);
        };
        if projection.qualification != qualification {
            return Ok(None);
        }
        for source in &projection.sources {
            if !manager.matches_source(source.font, source.source, source.collection_index) {
                return Err(FontLoadError::Invalid(
                    "retained glyph font source identity changed",
                ));
            }
        }
        output(projection).map(Some)
    }
    /// None also means this exact payload is already present. Large/uncached/clone
    /// results receive no temporary projection allocations.
    pub(super) fn projection_budget(
        &self,
        measured: &MeasuredText,
        qualification: PaintQualification,
    ) -> Option<usize> {
        let locator = measured.cache_locator.as_ref()?;
        let key = locator.key.upgrade()?;
        let state = lock(&self.state);
        if state.catalog_stale || state.stamp != measured.stamp {
            return None;
        }
        let entry = state.layouts.peek(key.as_ref())?;
        if entry.serial != locator.serial || !std::ptr::eq(entry.value.as_ref(), measured) {
            return None;
        }
        if entry
            .projection
            .as_ref()
            .is_some_and(|p| p.qualification == qualification)
        {
            return None;
        }
        let old = entry
            .projection
            .as_ref()
            .and_then(PaintProjection::payload_bytes)
            .unwrap_or(0);
        state.max_bytes.checked_sub(entry.bytes.checked_sub(old)?)
    }
    /// Optional admission never changes a successful paint into an error. Build and
    /// source scopes finished before entering this lock; no callback escapes it.
    pub(super) fn publish_projection(&self, measured: &MeasuredText, projection: PaintProjection) {
        // Fixed lock order: pin the error latch before taking State, never acquire
        // it from a State callback. A concurrently reported failure cannot race publication.
        let error = lock(&self.error);
        if error.is_some() || !measured.is_reusable() {
            return;
        }
        let Some(extra) = projection.payload_bytes() else {
            return;
        };
        let Some(locator) = &measured.cache_locator else {
            return;
        };
        let Some(key) = locator.key.upgrade() else {
            return;
        };
        let mut state = lock(&self.state);
        if state.catalog_stale
            || state.stamp != measured.stamp
            || projection.qualification.stamp != state.stamp
        {
            return;
        }
        let Some(entry) = state.layouts.peek(key.as_ref()) else {
            return;
        };
        if entry.serial != locator.serial || !std::ptr::eq(entry.value.as_ref(), measured) {
            return;
        }
        let old_extra = entry
            .projection
            .as_ref()
            .and_then(PaintProjection::payload_bytes)
            .unwrap_or(0);
        let Some(base) = entry.bytes.checked_sub(old_extra) else {
            return;
        };
        let Some(new_bytes) = base.checked_add(extra) else {
            return;
        };
        if new_bytes > state.max_bytes {
            return;
        }
        let Some(total) = state
            .bytes
            .checked_sub(entry.bytes)
            .and_then(|n| n.checked_add(new_bytes))
        else {
            return;
        };
        state.layouts.promote(key.as_ref());
        let mut total = total;
        while total > state.max_bytes {
            // The target is MRU and fits alone, so only other entries can be victims.
            let Some((_, old)) = state.layouts.pop_lru() else {
                return;
            };
            state.bytes -= old.bytes;
            state.glyphs -= old.glyphs;
            total -= old.bytes;
        }
        let entry = state
            .layouts
            .peek_mut(key.as_ref())
            .expect("projection target remains MRU");
        entry.bytes = new_bytes;
        entry.projection = Some(projection);
        state.bytes = total;
    }
    pub fn try_measure_text_with_request_and_options(
        &self,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> Result<Arc<MeasuredText>, FontLoadError> {
        let chain = lock(&self.state).manager.resolve_chain(request);
        self.try_measure_text_with_chain(text, font_size, options, &chain)
    }
    pub(super) fn try_measure_text_with_chain(
        &self,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        chain: &[FontId],
    ) -> Result<Arc<MeasuredText>, FontLoadError> {
        let result = (|| {
            if let Some(error) = *lock(&self.error) {
                return Err(error);
            }
            let mut state = lock(&self.state);
            if state.catalog_stale {
                return Err(FontLoadError::Invalid(
                    "font measurement catalog snapshot is stale",
                ));
            }
            let chain = chain.to_vec();
            if text.is_empty() || state.manager.database().is_empty() || chain.is_empty() {
                return Ok(Arc::new(MeasuredText {
                    geometry: Default::default(),
                    bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                    stamp: state.stamp,
                    glyphs: Vec::new(),
                    missing_clusters: Vec::new(),
                    compatibility_clusters: Vec::new(),
                    source_diagnostics: Vec::new(),
                    cache_locator: None,
                }));
            }
            let font_size = super::finite_non_negative(font_size);
            let limits = BackendLimits::default();
            let physical_px = font_size * f32::from_bits(state.stamp.scale_bits);
            if text.len() > limits.text_bytes
                || chain.len() > limits.faces
                || !physical_px.is_finite()
                || physical_px > limits.raster_dimension as f32
            {
                return Err(FontLoadError::AtlasCapacity);
            }
            // Match public compatibility treatment while never forwarding NaN to a backend.
            let max_width = options.max_width.map(super::finite_non_negative);
            let line_height = if options.line_height.is_finite() {
                options.line_height.max(0.1)
            } else {
                TextLayoutOptions::default().line_height
            };
            if font_size == 0.0 {
                return Ok(Arc::new(MeasuredText {
                    geometry: Default::default(),
                    bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                    stamp: state.stamp,
                    glyphs: Vec::new(),
                    missing_clusters: Vec::new(),
                    compatibility_clusters: Vec::new(),
                    source_diagnostics: Vec::new(),
                    cache_locator: None,
                }));
            }
            let key = TextLayoutKey {
                text: text.to_owned(),
                font_size_bits: font_size.to_bits(),
                max_width_bits: max_width.map(f32::to_bits),
                line_height_bits: line_height.to_bits(),
                chain: chain.clone().into(),
            };
            if let Some(cached) = state.layouts.get(&key) {
                let value = cached.value.clone();
                state.hits = state.hits.saturating_add(1);
                return Ok(value);
            }
            state.misses = state.misses.saturating_add(1);
            // Logical hits do not acquire backend leases or request a retirement sweep.
            let _retirement = state.manager.backend_scope();
            let scale = f32::from_bits(state.stamp.scale_bits);
            // Face list preserves the manager's exact request/fallback order. Backend coverage
            // chooses complete graphemes; metadata is shared by immutable source identity.
            let mut valid_ids = Vec::new();
            let mut leases = Vec::new();
            let mut source_diagnostics = Vec::new();
            let mut last_source_error = FontLoadError::Invalid("no usable font face is registered");
            for id in &chain {
                match state.manager.backend_face(*id) {
                    Ok(face) => {
                        valid_ids.push(*id);
                        leases.push(face);
                    }
                    Err(error @ FontLoadError::Invalid(_)) => {
                        last_source_error = error;
                        if let Some(source) = state.manager.source_identity(*id) {
                            source_diagnostics.push(MeasuredSourceDiagnostic {
                                font: *id,
                                source,
                                error,
                            });
                        }
                    }
                    Err(error) => return Err(error),
                }
            }
            if leases.is_empty() {
                return Err(last_source_error);
            }
            let faces = leases
                .iter()
                .map(|face| (**face).clone())
                .collect::<Vec<_>>();
            let raw = layout::measure(
                text,
                &faces,
                LayoutOptions {
                    font_size,
                    scale,
                    line_height,
                    max_width,
                    ..Default::default()
                },
                &[],
                BackendLimits::default(),
            )
            .map_err(backend_error)?;
            let mut glyphs = Vec::new();
            glyphs
                .try_reserve_exact(raw.glyphs.len())
                .map_err(|_| FontLoadError::Allocation)?;
            for glyph in raw.glyphs {
                let id = *valid_ids
                    .get(glyph.face)
                    .ok_or(FontLoadError::Invalid("measured font identity"))?;
                glyphs.push(MeasuredGlyph {
                    ink_rect: glyph.ink.map(bounds_rect),
                    paint_rect: glyph.paint.map(bounds_rect),
                    missing: glyph.missing,
                    logical_px: glyph.instance.ppem() / scale,
                    key: GlyphKey {
                        font_id: id.0,
                        source: glyph.source,
                        collection_index: glyph.collection_index,
                        glyph_index: glyph.glyph as usize,
                        instance: glyph.instance,
                    },
                });
            }
            source_diagnostics
                .try_reserve(raw.source_diagnostics.len())
                .map_err(|_| FontLoadError::Allocation)?;
            for diagnostic in raw.source_diagnostics {
                let font = *valid_ids
                    .get(diagnostic.face)
                    .ok_or(FontLoadError::Invalid("source diagnostic identity"))?;
                source_diagnostics.push(MeasuredSourceDiagnostic {
                    font,
                    source: diagnostic.source,
                    error: backend_error(diagnostic.error),
                });
            }
            let mut value = MeasuredText {
                geometry: raw.geometry,
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(raw.width, raw.height)),
                stamp: state.stamp,
                glyphs,
                missing_clusters: raw.missing_clusters,
                compatibility_clusters: raw.compatibility_clusters,
                source_diagnostics,
                cache_locator: None,
            };
            state
                .manager
                .touch_backend_faces(value.glyphs.iter().map(|glyph| FontId(glyph.key.font_id)));
            drop(faces);
            drop(leases);
            // The optional inline projection slot and locator/key ownership are charged
            // at logical admission. Dynamic Vec capacities are charged only on paint.
            let bytes = value
                .checked_conservative_bytes()
                .and_then(|n| n.checked_add(key.text.capacity()))
                .and_then(|n| {
                    key.chain
                        .len()
                        .checked_mul(std::mem::size_of::<FontId>())
                        .and_then(|b| n.checked_add(b))
                })
                .and_then(|n| n.checked_add(std::mem::size_of::<TextLayoutKey>()))
                .and_then(|n| n.checked_add(std::mem::size_of::<CachedMeasurement>()))
                .and_then(|n| n.checked_add(2 * std::mem::size_of::<usize>() + 64));
            let count = value.glyphs.len();
            let admission = bytes
                .filter(|bytes| {
                    value.is_reusable()
                        && *bytes <= state.max_bytes
                        && count <= TEXT_LAYOUT_CACHE_GLYPHS
                })
                .zip(state.next_serial.checked_add(1));
            let admission = admission.map(|(bytes, next)| {
                let serial = state.next_serial;
                state.next_serial = next;
                let key = Arc::new(key);
                value.cache_locator = Some(MeasurementLocator {
                    key: Arc::downgrade(&key),
                    serial,
                });
                (key, bytes, serial)
            });
            let value = Arc::new(value);
            if let Some((key, bytes, serial)) = admission {
                while state.layouts.len() >= TEXT_LAYOUT_CACHE_CAPACITY
                    || state.bytes.saturating_add(bytes) > state.max_bytes
                    || state.glyphs.saturating_add(count) > TEXT_LAYOUT_CACHE_GLYPHS
                {
                    let Some((_, old)) = state.layouts.pop_lru() else {
                        break;
                    };
                    state.bytes -= old.bytes;
                    state.glyphs -= old.glyphs;
                }
                state.bytes += bytes;
                state.glyphs += count;
                state.layouts.put(
                    key,
                    CachedMeasurement {
                        value: value.clone(),
                        bytes,
                        glyphs: count,
                        serial,
                        projection: None,
                    },
                );
            }
            Ok(value)
        })();
        if let Err(error) = result {
            self.record_error(error);
        }
        result
    }
}
impl State {
    fn retire_projections(&mut self, atlas: uuid::Uuid) {
        for (_, entry) in self.layouts.iter_mut() {
            if entry
                .projection
                .as_ref()
                .is_some_and(|p| p.qualification.atlas == atlas)
            {
                let projection = entry.projection.take().unwrap();
                let bytes = projection
                    .payload_bytes()
                    .expect("admitted projection byte size");
                entry.bytes -= bytes;
                self.bytes -= bytes;
            }
        }
    }
    fn clear(&mut self) {
        // clear() preserves the map buckets. Retirement replaces the one LRU
        // so the old buckets/nodes retire, while the new empty LRU grows lazily.
        self.layouts =
            lru::LruCache::sparse(std::num::NonZeroUsize::new(TEXT_LAYOUT_CACHE_CAPACITY).unwrap());
        self.bytes = 0;
        self.glyphs = 0;
    }
}
pub(super) fn bounds_rect(b: Bounds) -> Rect {
    Rect::from_min_max(Vec2::new(b.left, b.top), Vec2::new(b.right, b.bottom))
}
pub(super) fn backend_error(error: BackendError) -> FontLoadError {
    match error {
        BackendError::Source(error) => error,
        BackendError::Invalid(message) | BackendError::Unsupported(message) => {
            FontLoadError::Invalid(message)
        }
        BackendError::Budget(_) => FontLoadError::AtlasCapacity,
        BackendError::Allocation => FontLoadError::Allocation,
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn legacy_admission_control_retains_fallback_after_the_same_source_file_is_restored() {
        let fixture =
            crate::font::FontSourceRecoveryFixture::new("legacy-logical-admission-control");
        let mut atlas = crate::FontAtlas::with_manager(fixture.manager.clone());
        let service = atlas.measurement_service();
        let stamp = service.measurement_stamp();
        fixture.hide();
        let options = TextLayoutOptions::default();
        let request = FontRequest::default();
        let fallback = service
            .try_measure_text_with_request_and_options("iiiiWW", 19.0, options, &request)
            .unwrap();
        assert!(!fallback.is_reusable());
        {
            // Freeze the removed admission rule as a control, rather than switching the
            // production backend or calling a new helper that already rejects the entry.
            let mut state = lock(&service.state);
            let key = TextLayoutKey {
                text: "iiiiWW".into(),
                font_size_bits: 19.0f32.to_bits(),
                max_width_bits: None,
                line_height_bits: options.line_height.to_bits(),
                chain: state.manager.resolve_chain(&request).into(),
            };
            let bytes = fallback.conservative_bytes();
            let glyphs = fallback.glyphs.len();
            state.bytes = bytes;
            state.glyphs = glyphs;
            state.layouts.put(
                Arc::new(key),
                CachedMeasurement {
                    value: fallback.clone(),
                    bytes,
                    glyphs,
                    serial: 0,
                    projection: None,
                },
            );
        }
        fixture.restore();
        assert_eq!(
            fixture.manager.resolve_fallback(&request, 'i').font,
            Some(fixture.primary)
        );
        let stale = service
            .try_measure_text_with_request_and_options("iiiiWW", 19.0, options, &request)
            .unwrap();
        assert_eq!(service.measurement_stamp(), stamp);
        assert!(Arc::ptr_eq(&fallback, &stale));
        assert!(!stale.source_diagnostics.is_empty());
        assert!(
            stale
                .glyphs
                .iter()
                .all(|glyph| glyph.key.font_id == fixture.fallback.0)
        );
    }
}

#[cfg(test)]
#[path = "paint_projection_tests.rs"]
mod paint_projection_tests;
