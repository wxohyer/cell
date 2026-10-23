//! Shared logical layout authority. No bitmap, texture or atlas allocation lives here.
//!
//! The Scene keeps a clone before borrowing its atlas for Renderer, so widget measurement
//! during paint never has to reborrow the atlas or silently choose another font directory.

use super::{
    FontId, FontLoadError, FontManager, FontRequest, GlyphKey, TEXT_LAYOUT_CACHE_BYTES,
    TEXT_LAYOUT_CACHE_CAPACITY, TEXT_LAYOUT_CACHE_GLYPHS, TextGeometry, TextLayoutKey,
    TextLayoutOptions,
    backend::{BackendError, BackendLimits, Bounds},
    layout::{self, LayoutOptions},
};
use math::{Rect, Vec2};
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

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
    pub fn heap_bytes(&self) -> usize {
        self.geometry.heap_bytes()
            + self.glyphs.capacity() * std::mem::size_of::<MeasuredGlyph>()
            + self
                .glyphs
                .iter()
                .map(|g| g.key.instance.coordinates_bytes())
                .sum::<usize>()
            + self.missing_clusters.capacity() * std::mem::size_of::<Range<usize>>()
            + self.compatibility_clusters.capacity() * std::mem::size_of::<Range<usize>>()
            + self.source_diagnostics.capacity() * std::mem::size_of::<MeasuredSourceDiagnostic>()
    }
    /// Each consumer may conservatively charge the complete shared payload rather than
    /// treating a retained Arc as a constant-size object.
    pub fn conservative_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + std::mem::size_of::<TextGeometry>()
            + 4 * std::mem::size_of::<usize>()
            + self.heap_bytes()
    }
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
    layouts: lru::LruCache<TextLayoutKey, CachedMeasurement>,
    bytes: usize,
    glyphs: usize,
    hits: u64,
    misses: u64,
    max_bytes: usize,
}
struct CachedMeasurement {
    value: Arc<MeasuredText>,
    bytes: usize,
    glyphs: usize,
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
                layouts: lru::LruCache::new(
                    std::num::NonZeroUsize::new(TEXT_LAYOUT_CACHE_CAPACITY).unwrap(),
                ),
                bytes: 0,
                glyphs: 0,
                hits: 0,
                misses: 0,
                max_bytes: TEXT_LAYOUT_CACHE_BYTES,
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
            let _retirement = state.manager.backend_scope();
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
            let value = Arc::new(MeasuredText {
                geometry: raw.geometry,
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(raw.width, raw.height)),
                stamp: state.stamp,
                glyphs,
                missing_clusters: raw.missing_clusters,
                compatibility_clusters: raw.compatibility_clusters,
                source_diagnostics,
            });
            state
                .manager
                .touch_backend_faces(value.glyphs.iter().map(|glyph| FontId(glyph.key.font_id)));
            drop(faces);
            drop(leases);
            let bytes = value.conservative_bytes()
                + key.text.capacity()
                + key.chain.len() * std::mem::size_of::<FontId>()
                + std::mem::size_of::<TextLayoutKey>()
                + 64;
            let count = value.glyphs.len();
            if value.is_reusable() && bytes <= state.max_bytes && count <= TEXT_LAYOUT_CACHE_GLYPHS
            {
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
    fn clear(&mut self) {
        self.layouts.clear();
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
                key,
                CachedMeasurement {
                    value: fallback.clone(),
                    bytes,
                    glyphs,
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
