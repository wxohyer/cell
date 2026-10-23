//! Candidate per-glyph backend. No atlas, Fontdue object, or borrowed font bytes escape here.
//!
//! The owner bounds inputs and its own buffers. Third-party internal allocations are not a
//! hard-byte-bounded allocator; see the F1 handoff before promoting this candidate.
use super::{
    FontLoadError,
    data::{FaceBytes, FaceData},
};
use harfrust::{
    BufferClusterLevel, BufferFlags, Direction, ShapeOptions, ShaperData, UnicodeBuffer,
};
use skrifa::{
    FontRef, GlyphId, MetadataProvider,
    instance::{LocationRef, NormalizedCoord, Size},
    outline::{
        DrawError, DrawSettings, Engine, GlyphStyles, Hinting, HintingInstance, HintingOptions,
        OutlineGlyphFormat, OutlinePen, SmoothMode, Target,
    },
    raw::TableProvider,
};
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex, OnceLock, Weak},
};
use unicode_segmentation::UnicodeSegmentation;
use vello_cpu::kurbo::{Affine, BezPath, PathEl, Shape};

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(super) enum BackendError {
    #[error("font source: {0}")]
    Source(#[from] FontLoadError),
    #[error("invalid font backend input: {0}")]
    Invalid(&'static str),
    #[error("unsupported font backend input: {0}")]
    Unsupported(&'static str),
    #[error("font backend resource budget exceeded: {0}")]
    Budget(&'static str),
    #[error("font backend allocation failed")]
    Allocation,
}
pub(super) type Result<T> = std::result::Result<T, BackendError>;

#[derive(Clone, Copy, Debug)]
pub(super) struct BackendLimits {
    pub source_bytes: usize,
    pub mapped_source_bytes: usize,
    pub text_bytes: usize,
    pub glyphs: usize,
    pub path_elements: usize,
    pub draw_scratch_bytes: usize,
    pub raster_dimension: u16,
    pub raster_bytes: usize,
    /// Maximum glyph work per borrowed source scope, never simultaneous bitmaps.
    pub raster_batch_glyphs: usize,
    pub hint_instances: usize,
    pub shape_operations: u32,
    pub faces: usize,
}
impl Default for BackendLimits {
    fn default() -> Self {
        Self {
            source_bytes: 64 * 1024 * 1024,
            mapped_source_bytes: 256 * 1024 * 1024,
            text_bytes: 64 * 1024,
            glyphs: 64 * 1024,
            path_elements: 32 * 1024,
            draw_scratch_bytes: 4 * 1024 * 1024,
            raster_dimension: 4096,
            raster_bytes: 32 * 1024 * 1024,
            raster_batch_glyphs: 256,
            hint_instances: 2,
            shape_operations: 4 * 1024 * 1024,
            faces: 256,
        }
    }
}

/// No global interning: each nonempty constructor owns one immutable, bounded value.
/// A thin Arc keeps the common default location out of every key's inline Vec storage.
struct CoordinateValues {
    values: Vec<i16>,
}
#[derive(Clone, Default)]
struct Coordinates(Option<Arc<CoordinateValues>>);
impl Coordinates {
    fn new(values: &[i16]) -> Self {
        if values.is_empty() {
            Self::default()
        } else {
            Self(Some(Arc::new(CoordinateValues {
                values: values.to_vec(),
            })))
        }
    }
    fn as_slice(&self) -> &[i16] {
        self.0.as_ref().map_or(&[], |owner| owner.values.as_slice())
    }
    fn capacity(&self) -> usize {
        self.0.as_ref().map_or(0, |owner| owner.values.capacity())
    }
    fn owner_block_bytes(&self) -> Option<usize> {
        if self.0.is_none() {
            return Some(0);
        }
        // Locked Rust1.99 alloc/src/sync.rs:393-419,437-445: repr(C,align(2))
        // ArcInner has two Atomic<usize> counters then T. Native/wasm usize
        // atomics align >=2. This is requested block layout, not allocator rounding.
        let header = std::alloc::Layout::array::<std::sync::atomic::AtomicUsize>(2).ok()?;
        let (block, _) = header
            .extend(std::alloc::Layout::new::<CoordinateValues>())
            .ok()?;
        Some(block.pad_to_align().size())
    }
    fn checked_bytes(capacity: usize, owner_block: usize) -> Option<usize> {
        capacity
            .checked_mul(std::mem::size_of::<i16>())?
            .checked_add(owner_block)
    }
    fn conservative_bytes(&self) -> Option<usize> {
        Self::checked_bytes(self.capacity(), self.owner_block_bytes()?)
    }
}
impl std::ops::Deref for Coordinates {
    type Target = [i16];
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}
impl std::fmt::Debug for Coordinates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_slice(), f)
    }
}
impl PartialEq for Coordinates {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl Eq for Coordinates {}
impl std::hash::Hash for Coordinates {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(self.as_slice(), state);
    }
}

/// Coordinates are normalized F2Dot14 values in axis order, shared by all three libraries.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct InstanceKey {
    ppem_bits: u32,
    coords: Coordinates,
    hint: bool,
}
impl InstanceKey {
    fn validate(ppem: f32, coords: &[i16]) -> Result<()> {
        if !ppem.is_finite() || ppem <= 0.0 || ppem > 4096.0 {
            return Err(BackendError::Invalid(
                "ppem must be finite and in (0, 4096]",
            ));
        }
        if coords.len() > 64 || coords.iter().any(|c| !(-16384..=16384).contains(c)) {
            return Err(BackendError::Invalid("normalized variation coordinates"));
        }
        Ok(())
    }
    pub fn new(ppem: f32, coords: &[i16], hint: bool) -> Result<Self> {
        Self::validate(ppem, coords)?;
        Ok(Self {
            ppem_bits: ppem.to_bits(),
            coords: Coordinates::new(coords),
            hint,
        })
    }
    pub fn ppem(&self) -> f32 {
        f32::from_bits(self.ppem_bits)
    }
    pub fn with_ppem(&self, ppem: f32) -> Result<Self> {
        Self::validate(ppem, &self.coords)?;
        Ok(Self {
            ppem_bits: ppem.to_bits(),
            coords: self.coords.clone(),
            hint: self.hint,
        })
    }
    /// Accessible coordinate payload capacity, unchanged; excludes the shared owner block.
    pub fn coordinates_bytes(&self) -> usize {
        self.coords.capacity() * std::mem::size_of::<i16>()
    }
    /// Full requested coordinate owner block plus payload, charged per reference.
    /// Shared references may conservatively repeat the same bytes; allocator rounding is opaque.
    pub(super) fn coordinates_conservative_bytes(&self) -> Option<usize> {
        self.coords.conservative_bytes()
    }
    /// Only the original projection's all-sample capacity-zero proof permits this
    /// route. Preserve the exact instance bits; no constructor or normalization.
    pub(super) fn clone_with_proven_empty_coordinates(&self) -> Self {
        debug_assert_eq!(self.coordinates_bytes(), 0);
        Self {
            ppem_bits: self.ppem_bits,
            coords: Coordinates::default(),
            hint: self.hint,
        }
    }
    #[cfg(test)]
    pub(super) fn reserved_empty_coordinates_for_test(
        ppem: f32,
        hint: bool,
        capacity: usize,
    ) -> Self {
        let mut value = Self::new(ppem, &[], hint).unwrap();
        let mut reserved = Vec::new();
        reserved.reserve_exact(capacity);
        if reserved.capacity() != 0 {
            value.coords = Coordinates(Some(Arc::new(CoordinateValues { values: reserved })));
        }
        value
    }
    fn location(&self) -> Vec<NormalizedCoord> {
        self.coords
            .iter()
            .copied()
            .map(NormalizedCoord::from_bits)
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Bounds {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}
impl Bounds {
    pub fn translated(self, x: f32, y: f32) -> Self {
        Self {
            left: self.left + x,
            top: self.top + y,
            right: self.right + x,
            bottom: self.bottom + y,
        }
    }
    pub fn scaled(self, scale: f32) -> Self {
        Self {
            left: self.left * scale,
            top: self.top * scale,
            right: self.right * scale,
            bottom: self.bottom * scale,
        }
    }
    pub fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub(super) struct LineMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub leading: f32,
}
#[derive(Clone, Debug)]
pub(super) struct ShapedGlyph {
    pub glyph: u32,
    pub cluster: Range<usize>,
    /// Device pixels, relative to the run origin and y-down baseline.
    pub x: f32,
    pub y: f32,
    pub advance: f32,
    pub unsafe_to_break: bool,
    pub missing: bool,
}
#[derive(Clone, Debug)]
pub(super) struct ShapedRun {
    pub bytes: Range<usize>,
    pub glyphs: Vec<ShapedGlyph>,
    pub advance: f32,
    pub metrics: LineMetrics,
    pub script: RunScript,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RunScript {
    Latin,
    Han,
    Compatibility,
}
impl RunScript {
    pub fn code(self) -> &'static str {
        match self {
            Self::Latin => "Latn",
            Self::Han => "Hani",
            Self::Compatibility => "Zyyy",
        }
    }
    pub fn language_code(self) -> &'static str {
        self.language()
    }
    fn script(self) -> harfrust::Script {
        match self {
            Self::Latin => harfrust::script::LATIN,
            Self::Han => harfrust::script::HAN,
            Self::Compatibility => harfrust::script::COMMON,
        }
    }
    fn language(self) -> &'static str {
        match self {
            Self::Latin => "en",
            Self::Han => "zh",
            Self::Compatibility => "und",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct BackendStats {
    pub source_accesses: u64,
    pub shaper_builds: u64,
    pub style_builds: u64,
    pub hint_builds: u64,
    pub hint_compatibility_retries: u64,
    pub outline_draws: u64,
    pub rasterizations: u64,
    pub draw_scratch_peak: usize,
    pub rgba_peak: usize,
    pub path_peak: usize,
    pub raster_batches: u64,
    pub raster_batch_requests: u64,
    pub glyf_validation_visits: u64,
    pub glyf_validation_points: u64,
}
/// Observable residency, separate from lifetime counters and temporary high water marks.
/// Capacity payload is accessible Vec storage, not allocator size or transitive heap.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct BackendResidency {
    /// Inline FaceOwner value, excluding its Arc allocation header, source and child heaps.
    pub owner_value_bytes: usize,
    pub shaper_ready: bool,
    pub styles_ready: bool,
    pub hint_instances: usize,
    pub hint_slots_capacity: usize,
    pub hint_slots_payload_bytes: usize,
    pub hint_key_coords_capacity_bytes: usize,
    /// Includes the preceding payload capacity plus shared Arc/value block per key reference.
    /// Not unique physical bytes, and not additive to hint_key_coords_capacity_bytes.
    pub hint_key_coordinate_owner_conservative_bytes: usize,
    /// None means unobservable through locked upstream public APIs; never coerce it to zero.
    pub opaque_heap_bytes: Option<usize>,
}
/// The caller owns stable keys; a token maps a request back to its atlas key/expected bounds.
#[derive(Clone, Copy, Debug)]
pub(super) struct RasterBatchRequest<'a> {
    pub token: usize,
    pub source: uuid::Uuid,
    pub collection_index: u32,
    pub glyph: u32,
    pub instance: &'a InstanceKey,
}
/// Private bridge to atlas admission/commit. All face leases must be acquired before
/// entering the batch. Callbacks may validate catalog identity, plan placement and commit
/// pixels; they must not reenter this backend or its metadata-cache/statistics locks.
pub(super) trait RasterBatchTarget {
    type Admission;
    /// Owned allocator/key checkpoint; metadata only, never a collection of glyph bitmaps.
    type Checkpoint;
    type Error;
    fn backend_error(error: BackendError) -> Self::Error;
    /// Reserve the bounded rollback journal and snapshot allocator state before any writes.
    /// Returning Err must leave the target unchanged. Requests are unique misses; preexisting
    /// cached keys must never be included in the rollback set.
    fn begin(
        &mut self,
        requests: &[RasterBatchRequest<'_>],
    ) -> std::result::Result<Self::Checkpoint, Self::Error>;
    /// Invoked after the current glyph's path/bounds exist, before any RGBA/R8 allocation.
    fn admit(
        &mut self,
        request: &RasterBatchRequest<'_>,
        paint: Option<Bounds>,
    ) -> std::result::Result<Self::Admission, Self::Error>;
    /// Invoked with only the current glyph's bitmap. It is dropped before the next glyph.
    fn commit(
        &mut self,
        request: &RasterBatchRequest<'_>,
        admission: Self::Admission,
        bitmap: RasterGlyph,
    ) -> std::result::Result<(), Self::Error>;
    /// Only called after every source scope, including its post-callback stamp check, succeeds.
    fn finish(&mut self, checkpoint: Self::Checkpoint);
    /// Infallible, nonallocating cleanup for every Result failure after begin. Withdraw all
    /// new keys from this call, zero journaled provisional pixel rectangles, and rewind the
    /// allocator. Retain any grown atlas dimensions and its old-key UV normalization; never
    /// decrement TextureVersion or discard old GPU/in-flight resources to fake a rollback.
    fn rollback(&mut self, checkpoint: Self::Checkpoint, requests: &[RasterBatchRequest<'_>]);
}
struct RasterWork {
    rgba_bytes: usize,
}
struct FaceState {
    shaper: Option<ShaperData>,
    styles: Option<GlyphStyles>,
    hints: Vec<(InstanceKey, HintingInstance)>,
    stats: BackendStats,
}
struct FaceOwner {
    source: Arc<FaceData>,
    state: Mutex<FaceState>,
}
/// Clone shares lazy metadata and hinting with aliases of this exact immutable source.
#[derive(Clone)]
pub(super) struct BackendFace(Arc<FaceOwner>);
impl BackendFace {
    pub fn new(source: Arc<FaceData>) -> Self {
        static OWNERS: OnceLock<Mutex<HashMap<uuid::Uuid, Weak<FaceOwner>>>> = OnceLock::new();
        let mut owners = OWNERS
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        owners.retain(|_, face| face.strong_count() > 0);
        if let Some(face) = owners.get(&source.key).and_then(Weak::upgrade) {
            return Self(face);
        }
        let owner = Arc::new(FaceOwner {
            source,
            state: Mutex::new(FaceState {
                shaper: None,
                styles: None,
                hints: Vec::new(),
                stats: BackendStats::default(),
            }),
        });
        owners.insert(owner.source.key, Arc::downgrade(&owner));
        Self(owner)
    }
    pub fn source_key(&self) -> uuid::Uuid {
        self.0.source.key
    }
    pub fn collection_index(&self) -> u32 {
        self.0.source.collection_index
    }
    pub fn stats(&self) -> BackendStats {
        self.0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stats
            .clone()
    }
    pub fn resident_stats(&self) -> BackendResidency {
        let state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let shaper_ready = state.shaper.is_some();
        let styles_ready = state.styles.is_some();
        BackendResidency {
            owner_value_bytes: std::mem::size_of::<FaceOwner>(),
            shaper_ready,
            styles_ready,
            hint_instances: state.hints.len(),
            hint_slots_capacity: state.hints.capacity(),
            hint_slots_payload_bytes: state
                .hints
                .capacity()
                .saturating_mul(std::mem::size_of::<(InstanceKey, HintingInstance)>()),
            hint_key_coords_capacity_bytes: state
                .hints
                .iter()
                .map(|(key, _)| key.coordinates_bytes())
                .fold(0usize, usize::saturating_add),
            hint_key_coordinate_owner_conservative_bytes: state
                .hints
                .iter()
                .map(|(key, _)| key.coordinates_conservative_bytes().unwrap_or(usize::MAX))
                .fold(0usize, usize::saturating_add),
            opaque_heap_bytes: if shaper_ready || styles_ready || !state.hints.is_empty() {
                None
            } else {
                Some(0)
            },
        }
    }
    #[cfg(test)]
    pub fn source_manifest(&self) -> Result<serde_json::Value> {
        use sha2::{Digest, Sha256};
        let kind = match &self.0.source.bytes {
            FaceBytes::Static(_) => "bundled",
            FaceBytes::Application(_) => "application",
            #[cfg(not(target_arch = "wasm32"))]
            FaceBytes::System { .. } => "system",
        };
        let mut path = None::<String>;
        #[cfg(not(target_arch = "wasm32"))]
        if let FaceBytes::System { database, id, .. } = &self.0.source.bytes {
            if let Some((fontdb::Source::File(file) | fontdb::Source::SharedFile(file, _), _)) =
                database.face_source(*id)
            {
                path = Some(file.to_string_lossy().into_owned());
            }
        }
        self.0.source.with_bytes(|bytes| {
            let face=FontRef::from_index(bytes,self.collection_index())
                .map_err(|_|FontLoadError::Invalid("source manifest metadata"))?;
            let family=face.localized_strings(skrifa::string::StringId::FAMILY_NAME)
                .english_or_first().map(|name|name.to_string());
            let units_per_em=face.head().map_err(|_|FontLoadError::Invalid("source manifest head"))?.units_per_em();
            let sha=format!("{:x}",Sha256::digest(bytes));
            Ok(serde_json::json!({"source_uuid":self.source_key().to_string(),"source_kind":kind,
                "path":path,"bundled_identity":(kind=="bundled").then(||format!("sha256:{sha}")),
                "family":family,"collection_index":self.collection_index(),"source_bytes":bytes.len(),
                "sha256":sha,"units_per_em":units_per_em}))
        }).map_err(BackendError::Source)
    }
    pub fn trim(&self) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.shaper = None;
        state.styles = None;
        state.hints.clear();
        state.hints.shrink_to_fit();
    }
    /// The closure owns neither bytes nor a FontRef after the platform mapping closes.
    fn with_access<T>(
        &self,
        limits: BackendLimits,
        action: impl FnOnce(&FaceAccess<'_>, &mut FaceState) -> Result<T>,
    ) -> Result<T> {
        self.0
            .source
            .with_bytes(|bytes| {
                Ok((|| {
                    let byte_limit = match &self.0.source.bytes {
                        #[cfg(not(target_arch = "wasm32"))]
                        FaceBytes::System { .. } => limits.mapped_source_bytes,
                        _ => limits.source_bytes,
                    };
                    if bytes.len() > byte_limit {
                        return Err(BackendError::Budget("source bytes"));
                    }
                    let font = FontRef::from_index(bytes, self.0.source.collection_index)
                        .map_err(|_| BackendError::Invalid("font or TTC index"))?;
                    // Skrifa metrics intentionally tolerate missing tables. Our registration boundary
                    // must reject broken essentials rather than publish zero metrics as valid text.
                    let upem = font
                        .head()
                        .map_err(|_| BackendError::Invalid("head table"))?
                        .units_per_em();
                    let count = font
                        .maxp()
                        .map_err(|_| BackendError::Invalid("maxp table"))?
                        .num_glyphs();
                    if upem == 0 || count == 0 {
                        return Err(BackendError::Invalid("empty font metrics"));
                    }
                    font.hhea()
                        .map_err(|_| BackendError::Invalid("hhea table"))?;
                    font.hmtx()
                        .map_err(|_| BackendError::Invalid("hmtx table"))?;
                    font.cmap()
                        .map_err(|_| BackendError::Invalid("cmap table"))?;
                    let mut state = self
                        .0
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.stats.source_accesses += 1;
                    action(
                        &FaceAccess {
                            font,
                            upem,
                            glyph_count: count,
                        },
                        &mut state,
                    )
                })())
            })
            .map_err(BackendError::Source)?
    }
    pub fn validate(&self, limits: BackendLimits) -> Result<()> {
        self.with_access(limits, |access, _| {
            if access.font.outline_glyphs().format().is_none() {
                return Err(BackendError::Unsupported(
                    "font has no scalable outline table",
                ));
            }
            Ok(())
        })
    }
    pub fn covers(&self, text: &str, limits: BackendLimits) -> Result<bool> {
        if text.len() > limits.text_bytes {
            return Err(BackendError::Budget("text bytes"));
        }
        self.with_access(limits, |access, _| {
            let cmap = access.font.charmap();
            Ok(text
                .chars()
                .all(|ch| is_ignorable(ch) || cmap.map(ch).is_some_and(|g| g.to_u32() != 0)))
        })
    }
    pub fn covered_clusters(&self, clusters: &[&str], limits: BackendLimits) -> Result<Vec<bool>> {
        if clusters.len() > limits.glyphs
            || clusters
                .iter()
                .try_fold(0usize, |n, s| n.checked_add(s.len()))
                .is_none_or(|bytes| bytes > limits.text_bytes)
        {
            return Err(BackendError::Budget("coverage input"));
        }
        self.with_access(limits, |access, _| {
            let cmap = access.font.charmap();
            let mut covered = Vec::new();
            covered
                .try_reserve_exact(clusters.len())
                .map_err(|_| BackendError::Allocation)?;
            for text in clusters {
                covered.push(
                    text.chars().all(|ch| {
                        is_ignorable(ch) || cmap.map(ch).is_some_and(|g| g.to_u32() != 0)
                    }),
                );
            }
            Ok(covered)
        })
    }
    pub fn line_metrics(
        &self,
        instance: &InstanceKey,
        limits: BackendLimits,
    ) -> Result<LineMetrics> {
        self.with_access(limits, |access, _| access.metrics(instance))
    }
    /// Shape a complete LTR run with default kern/liga/mark features. All clusters are global
    /// UTF-8 offsets. Callers must pass a run beginning and ending at grapheme boundaries.
    pub fn shape(
        &self,
        text: &str,
        byte_start: usize,
        instance: &InstanceKey,
        script: RunScript,
        limits: BackendLimits,
    ) -> Result<ShapedRun> {
        let end = byte_start
            .checked_add(text.len())
            .ok_or(BackendError::Budget("byte offset"))?;
        if text.len() > limits.text_bytes || text.len() > u32::MAX as usize {
            return Err(BackendError::Budget("shape text bytes"));
        }
        let count = text.chars().count();
        if count > limits.glyphs {
            return Err(BackendError::Budget("shape input characters"));
        }
        self.with_access(limits, |access, state| {
            access.validate_instance(instance)?;
            if state.shaper.is_none() {
                state.shaper = Some(ShaperData::new(&access.font));
                state.stats.shaper_builds += 1;
            }
            let coords = instance.location();
            let shape_instance =
                harfrust::ShaperInstance::from_coords(&access.font, coords.iter().copied());
            let shaper = state
                .shaper
                .as_ref()
                .unwrap()
                .shaper(&access.font)
                .instance(Some(&shape_instance))
                .build();
            let mut buffer = UnicodeBuffer::new();
            if !buffer.set_shaping_limits(limits.glyphs, limits.shape_operations) {
                return Err(BackendError::Invalid(
                    "shaping limits exceed backend supported range",
                ));
            }
            if !buffer.reserve(count) {
                return Err(BackendError::Allocation);
            }
            // Seed HarfRust with the product's UAX29 grapheme clusters. In particular,
            // unsupported emoji ZWJ families still have a single editable source cluster.
            for (byte, grapheme) in text.grapheme_indices(true) {
                for ch in grapheme.chars() {
                    buffer.add(ch, byte as u32);
                }
            }
            if !buffer.successful() {
                return Err(BackendError::Budget("shaping input admission"));
            }
            buffer.set_direction(Direction::LeftToRight);
            buffer.set_script(script.script());
            buffer.set_language(
                script
                    .language()
                    .parse()
                    .map_err(|_| BackendError::Invalid("language"))?,
            );
            buffer.set_cluster_level(BufferClusterLevel::MonotoneGraphemes);
            buffer.set_flags(BufferFlags::BEGINNING_OF_TEXT | BufferFlags::END_OF_TEXT);
            let shaped = shaper.shape(buffer, ShapeOptions::default());
            if !shaped.successful() {
                return Err(BackendError::Budget("shaping output or operation budget"));
            }
            if shaped.len() > limits.glyphs || (!text.is_empty() && shaped.is_empty()) {
                return Err(BackendError::Budget(
                    "shape output glyphs or aborted shaping",
                ));
            }
            let infos = shaped.glyph_infos();
            let positions = shaped.glyph_positions();
            let mut glyphs = Vec::new();
            glyphs
                .try_reserve_exact(infos.len())
                .map_err(|_| BackendError::Allocation)?;
            let factor = instance.ppem() / access.upem as f32;
            let mut x = 0.0;
            let mut y = 0.0;
            let mut group_end = 0;
            let mut end_local = 0;
            for (i, (info, position)) in infos.iter().zip(positions).enumerate() {
                let start = info.cluster as usize;
                if i == group_end {
                    group_end = i + 1;
                    while group_end < infos.len() && infos[group_end].cluster == info.cluster {
                        group_end += 1;
                    }
                    end_local = infos
                        .get(group_end)
                        .map(|next| next.cluster as usize)
                        .unwrap_or(text.len());
                }
                if start >= end_local
                    || end_local > text.len()
                    || !text.is_char_boundary(start)
                    || !text.is_char_boundary(end_local)
                    || info.glyph_id >= access.glyph_count as u32
                {
                    return Err(BackendError::Invalid("shaper glyph or cluster"));
                }
                let missing =
                    info.glyph_id == 0 && !text[start..end_local].chars().all(is_ignorable);
                let advance = position.x_advance as f32 * factor;
                let gx = x + position.x_offset as f32 * factor;
                let gy = y - position.y_offset as f32 * factor;
                if ![advance, gx, gy].iter().all(|v| v.is_finite()) || advance < 0.0 {
                    return Err(BackendError::Invalid(
                        "nonfinite or backward LTR glyph metrics",
                    ));
                }
                glyphs.push(ShapedGlyph {
                    glyph: info.glyph_id,
                    cluster: (byte_start + start)..(byte_start + end_local),
                    x: gx,
                    y: gy,
                    advance,
                    unsafe_to_break: info.unsafe_to_break(),
                    missing,
                });
                x += advance;
                y -= position.y_advance as f32 * factor;
                if !x.is_finite() || !y.is_finite() {
                    return Err(BackendError::Budget("run advance"));
                }
            }
            Ok(ShapedRun {
                bytes: byte_start..end,
                glyphs,
                advance: x,
                metrics: access.metrics(instance)?,
                script,
            })
        })
    }
    pub fn outline(
        &self,
        glyph: u32,
        instance: &InstanceKey,
        limits: BackendLimits,
    ) -> Result<GlyphOutline> {
        self.with_access(limits, |access, state| {
            self.draw_outline(access, state, glyph, instance, limits)
        })
    }
    /// One platform mapping for a sparse set of glyph bounds. Paths retire after each glyph;
    /// callers can deduplicate metrics without retaining an outline or bitmap cache.
    pub fn outline_bounds_batch(
        &self,
        glyphs: &[u32],
        instance: &InstanceKey,
        limits: BackendLimits,
    ) -> Result<Vec<GlyphBounds>> {
        if glyphs.len() > limits.glyphs {
            return Err(BackendError::Budget("bounds batch glyphs"));
        }
        let mut bounds = Vec::new();
        bounds
            .try_reserve_exact(glyphs.len())
            .map_err(|_| BackendError::Allocation)?;
        if glyphs.is_empty() {
            return Ok(bounds);
        }
        let scope_size = limits.raster_batch_glyphs.min(256);
        if scope_size == 0 {
            return Err(BackendError::Budget("bounds source-scope batch size"));
        }
        for chunk in glyphs.chunks(scope_size) {
            self.with_access(limits, |access, state| {
                let mut validation = GlyfValidationScope::for_requests(limits, chunk.len())?;
                for glyph in chunk {
                    let outline = self.draw_outline_with_validation(
                        access,
                        state,
                        *glyph,
                        instance,
                        limits,
                        Some(&mut validation),
                    )?;
                    bounds.push(GlyphBounds {
                        glyph: *glyph,
                        ink: outline.ink,
                        paint: outline.paint,
                    });
                }
                Ok(())
            })?;
        }
        Ok(bounds)
    }
    fn draw_outline(
        &self,
        access: &FaceAccess<'_>,
        state: &mut FaceState,
        glyph: u32,
        instance: &InstanceKey,
        limits: BackendLimits,
    ) -> Result<GlyphOutline> {
        self.draw_outline_with_validation(access, state, glyph, instance, limits, None)
    }
    fn draw_outline_with_validation(
        &self,
        access: &FaceAccess<'_>,
        state: &mut FaceState,
        glyph: u32,
        instance: &InstanceKey,
        limits: BackendLimits,
        validation: Option<&mut GlyfValidationScope>,
    ) -> Result<GlyphOutline> {
        access.validate_instance(instance)?;
        if glyph >= access.glyph_count as u32 {
            return Err(BackendError::Invalid("glyph id"));
        }
        let outlines = access.font.outline_glyphs();
        if outlines.format() == Some(OutlineGlyphFormat::Glyf) {
            let (result, work) = validate_requested_glyf_work(
                &access.font,
                glyph,
                access.glyph_count,
                limits,
                validation,
            );
            state.stats.glyf_validation_visits = state
                .stats
                .glyf_validation_visits
                .saturating_add(work.visits as u64);
            state.stats.glyf_validation_points = state
                .stats
                .glyf_validation_points
                .saturating_add(work.points as u64);
            result?;
        }
        let outline = outlines
            .get(GlyphId::new(glyph))
            .ok_or(BackendError::Invalid("missing or damaged glyph outline"))?;
        let scratch_size = outline.draw_memory_size(if instance.hint {
            Hinting::Embedded
        } else {
            Hinting::None
        });
        if scratch_size > limits.draw_scratch_bytes {
            return Err(BackendError::Budget("glyph draw scratch"));
        }
        let mut scratch = zeroed(scratch_size)?;
        let coords = instance.location();
        let location = LocationRef::new(&coords);
        let mut pen = CheckedPen::new(limits.path_elements);
        if instance.hint {
            if limits.hint_instances == 0 {
                return Err(BackendError::Budget("hint instance slots"));
            }
            while state.hints.len() > limits.hint_instances {
                state.hints.remove(0);
            }
            let at = state.hints.iter().position(|(key, _)| key == instance);
            let index = if let Some(at) = at {
                at
            } else {
                // The Arc-backed style map is computed once per face, not per ppem.
                let engine = if outlines.prefer_interpreter() {
                    Engine::Interpreter
                } else {
                    if state.styles.is_none() {
                        state.styles = Some(GlyphStyles::new(&outlines));
                        state.stats.style_builds += 1;
                    }
                    Engine::Auto(state.styles.clone())
                };
                let hinter = HintingInstance::new(
                    &outlines,
                    Size::new(instance.ppem()),
                    location,
                    HintingOptions {
                        engine,
                        target: hint_target(),
                    },
                )
                .map_err(|_| BackendError::Invalid("hinting program or instance"))?;
                while state.hints.len() >= limits.hint_instances {
                    state.hints.remove(0);
                }
                state
                    .hints
                    .try_reserve(1)
                    .map_err(|_| BackendError::Allocation)?;
                state.hints.push((instance.clone(), hinter));
                state.stats.hint_builds += 1;
                state.hints.len() - 1
            };
            match outline.draw(
                DrawSettings::hinted(&state.hints[index].1, true).with_memory(Some(&mut scratch)),
                &mut pen,
            ) {
                Ok(_) => {}
                Err(DrawError::HintingFailed(error)) if error.is_invalid_cvt_index() => {
                    // A pedantic CVT reference failure can reject otherwise valid outlines
                    // (frozen Inter U+21BA at 26 ppem; FreeType DEFAULT accepts it).
                    // Retry only this glyph without bytecode. In particular, nonpedantic
                    // hinting is not used: it can swallow execution-budget failures.
                    if let Some(error) = pen.error {
                        return Err(error);
                    }
                    state.stats.hint_compatibility_retries =
                        state.stats.hint_compatibility_retries.saturating_add(1);
                    scratch.fill(0);
                    pen = CheckedPen::new(limits.path_elements);
                    outline
                        .draw(
                            DrawSettings::unhinted(Size::new(instance.ppem()), location)
                                .with_memory(Some(&mut scratch)),
                            &mut pen,
                        )
                        .map_err(|_| BackendError::Invalid("damaged compatibility glyph"))?;
                }
                Err(_) => return Err(BackendError::Invalid("damaged hinted glyph")),
            }
        } else {
            outline
                .draw(
                    DrawSettings::unhinted(Size::new(instance.ppem()), location)
                        .with_memory(Some(&mut scratch)),
                    &mut pen,
                )
                .map_err(|_| BackendError::Invalid("damaged unhinted glyph"))?;
        }
        if let Some(error) = pen.error {
            return Err(error);
        }
        state.stats.outline_draws += 1;
        state.stats.draw_scratch_peak = state.stats.draw_scratch_peak.max(scratch_size);
        state.stats.path_peak = state
            .stats
            .path_peak
            .max(pen.elements.len() * std::mem::size_of::<PathEl>());
        let path = BezPath::from_vec(pen.elements);
        if path.elements().is_empty() {
            return Ok(GlyphOutline {
                path,
                ink: None,
                paint: None,
                source: self.source_key(),
                collection_index: self.collection_index(),
                glyph,
                instance: instance.clone(),
            });
        }
        let ink = path.bounding_box();
        if ![ink.x0, ink.y0, ink.x1, ink.y1]
            .iter()
            .all(|v| v.is_finite())
        {
            return Err(BackendError::Invalid("glyph bounds"));
        }
        let bounds = Bounds {
            left: ink.x0 as f32,
            top: ink.y0 as f32,
            right: ink.x1 as f32,
            bottom: ink.y1 as f32,
        };
        let paint = Bounds {
            left: bounds.left.floor(),
            top: bounds.top.floor(),
            right: bounds.right.ceil(),
            bottom: bounds.bottom.ceil(),
        };
        Ok(GlyphOutline {
            path,
            ink: Some(bounds),
            paint: Some(paint),
            source: self.source_key(),
            collection_index: self.collection_index(),
            glyph,
            instance: instance.clone(),
        })
    }
    /// Process an already deduplicated miss list. A source scope prepares at most 256
    /// requests, but paths and bitmaps are still strictly one glyph at a time. Callback
    /// errors propagate unchanged; the caller keeps the existing whole-candidate error gate.
    pub fn rasterize_batch<T: RasterBatchTarget>(
        &self,
        requests: &[RasterBatchRequest<'_>],
        limits: BackendLimits,
        quality: bool,
        target: &mut T,
    ) -> std::result::Result<(), T::Error> {
        if requests.len() > limits.glyphs {
            return Err(T::backend_error(BackendError::Budget(
                "raster batch requests",
            )));
        }
        if requests.is_empty() {
            return Ok(());
        }
        if requests.iter().any(|request| {
            request.source != self.source_key()
                || request.collection_index != self.collection_index()
        }) {
            return Err(T::backend_error(BackendError::Invalid(
                "raster batch face identity",
            )));
        }
        let scope_size = limits.raster_batch_glyphs.min(256);
        if scope_size == 0 {
            return Err(T::backend_error(BackendError::Budget(
                "raster source-scope batch size",
            )));
        }
        // Writes stay provisional until all post-callback source checks have passed. A cheap
        // pre-commit stamp check alone cannot close the final commit -> post-check race.
        let checkpoint = target.begin(requests)?;
        let result = (|| -> std::result::Result<(), T::Error> {
            for chunk in requests.chunks(scope_size) {
                self.with_access(limits, |access, state| {
                    let mut validation = GlyfValidationScope::for_requests(limits, chunk.len())?;
                    state.stats.raster_batches = state.stats.raster_batches.saturating_add(1);
                    state.stats.raster_batch_requests = state
                        .stats
                        .raster_batch_requests
                        .saturating_add(chunk.len() as u64);
                    // Keep source errors outside and target errors inside, so atlas errors retain
                    // their own domain/type rather than masquerading as a damaged font source.
                    Ok((|| -> std::result::Result<(), T::Error> {
                        for request in chunk {
                            let outline = self
                                .draw_outline_with_validation(
                                    access,
                                    state,
                                    request.glyph,
                                    request.instance,
                                    limits,
                                    Some(&mut validation),
                                )
                                .map_err(T::backend_error)?;
                            let admission = target.admit(request, outline.paint)?;
                            let (bitmap, work) = self
                                .render_raster(&outline, limits, quality)
                                .map_err(T::backend_error)?;
                            Self::record_raster_work(state, work);
                            target.commit(request, admission, bitmap)?;
                            // outline/path, bitmap and its alpha leave this iteration. No batch-
                            // sized RGBA/path collection or second persistent glyph cache exists.
                        }
                        Ok(())
                    })())
                })
                .map_err(T::backend_error)??;
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                target.finish(checkpoint);
                Ok(())
            }
            Err(error) => {
                target.rollback(checkpoint, requests);
                Err(error)
            }
        }
    }
    pub fn rasterize(
        &self,
        outline: &GlyphOutline,
        limits: BackendLimits,
        quality: bool,
    ) -> Result<RasterGlyph> {
        let (bitmap, work) = self.render_raster(outline, limits, quality)?;
        if work.is_some() {
            let mut state = self
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Self::record_raster_work(&mut state, work);
        }
        Ok(bitmap)
    }
    fn record_raster_work(state: &mut FaceState, work: Option<RasterWork>) {
        if let Some(work) = work {
            state.stats.rasterizations = state.stats.rasterizations.saturating_add(1);
            state.stats.rgba_peak = state.stats.rgba_peak.max(work.rgba_bytes);
        }
    }
    /// Shared single/batch renderer. It never locks FaceState, so batch preparation can
    /// update counters through its existing mutable state without a reentrant mutex.
    fn render_raster(
        &self,
        outline: &GlyphOutline,
        limits: BackendLimits,
        quality: bool,
    ) -> Result<(RasterGlyph, Option<RasterWork>)> {
        if outline.source != self.source_key()
            || outline.collection_index != self.collection_index()
        {
            return Err(BackendError::Invalid(
                "outline belongs to another font source or TTC face",
            ));
        }
        let Some(bounds) = outline.paint else {
            return Ok((
                RasterGlyph {
                    bounds: None,
                    width: 0,
                    height: 0,
                    alpha: Vec::new(),
                },
                None,
            ));
        };
        let width = bounds.right as f64 - bounds.left as f64;
        let height = bounds.bottom as f64 - bounds.top as f64;
        if !width.is_finite()
            || !height.is_finite()
            || width < 0.0
            || height < 0.0
            || width > limits.raster_dimension as f64
            || height > limits.raster_dimension as f64
        {
            return Err(BackendError::Budget("glyph raster dimensions"));
        }
        let width = width as u16;
        let height = height as u16;
        let pixels = (width as usize)
            .checked_mul(height as usize)
            .ok_or(BackendError::Budget("raster multiplication"))?;
        let rgba_bytes = pixels
            .checked_mul(4)
            .ok_or(BackendError::Budget("RGBA multiplication"))?;
        if rgba_bytes
            .checked_add(pixels)
            .is_none_or(|b| b > limits.raster_bytes)
        {
            return Err(BackendError::Budget("RGBA plus R8 scratch"));
        }
        if pixels == 0 {
            return Ok((
                RasterGlyph {
                    bounds: Some(bounds),
                    width,
                    height,
                    alpha: Vec::new(),
                },
                None,
            ));
        }
        let mut rgba = zeroed(rgba_bytes)?;
        let mut alpha = zeroed(pixels)?;
        let mut context = vello_cpu::RenderContext::new(width, height);
        context.set_transform(Affine::translate((
            -(bounds.left as f64),
            -(bounds.top as f64),
        )));
        context.set_paint(vello_cpu::color::OpaqueColor::<vello_cpu::color::Srgb>::WHITE);
        context.fill_path(&outline.path);
        context.flush();
        // Per-glyph resources deliberately retire here: a large glyph cannot permanently pin
        // Vello strips/tiles in an atlas owner. Their actual internal peak remains a profiling gate.
        let mut resources = vello_cpu::Resources::new();
        let target = vello_cpu::PixmapMut::new(width, height, &mut rgba)
            .ok_or(BackendError::Invalid("RGBA target"))?;
        context.render_with(
            target,
            &mut resources,
            vello_cpu::RasterizerSettings {
                render_mode: if quality {
                    vello_cpu::RenderMode::OptimizeQuality
                } else {
                    vello_cpu::RenderMode::OptimizeSpeed
                },
                ..Default::default()
            },
        );
        for (output, pixel) in alpha.iter_mut().zip(rgba.chunks_exact(4)) {
            *output = pixel[3];
        }
        Ok((
            RasterGlyph {
                bounds: Some(bounds),
                width,
                height,
                alpha,
            },
            Some(RasterWork { rgba_bytes }),
        ))
    }
}
struct FaceAccess<'a> {
    font: FontRef<'a>,
    upem: u16,
    glyph_count: u16,
}
impl FaceAccess<'_> {
    fn validate_instance(&self, instance: &InstanceKey) -> Result<()> {
        if !instance.coords.is_empty() && instance.coords.len() != self.font.axes().len() {
            return Err(BackendError::Invalid(
                "variation coordinates do not match face axis order",
            ));
        }
        Ok(())
    }
    fn metrics(&self, instance: &InstanceKey) -> Result<LineMetrics> {
        self.validate_instance(instance)?;
        let coords = instance.location();
        let metrics = self
            .font
            .metrics(Size::new(instance.ppem()), LocationRef::new(&coords));
        if ![metrics.ascent, metrics.descent, metrics.leading]
            .iter()
            .all(|v| v.is_finite())
        {
            return Err(BackendError::Invalid("font line metrics"));
        }
        Ok(LineMetrics {
            ascent: metrics.ascent.max(0.0),
            descent: (-metrics.descent).max(0.0),
            leading: metrics.leading,
        })
    }
}
#[derive(Clone, Copy)]
pub(super) struct GlyphBounds {
    pub glyph: u32,
    pub ink: Option<Bounds>,
    pub paint: Option<Bounds>,
}
pub(super) struct GlyphOutline {
    path: BezPath,
    source: uuid::Uuid,
    collection_index: u32,
    pub glyph: u32,
    pub instance: InstanceKey,
    pub ink: Option<Bounds>,
    pub paint: Option<Bounds>,
}
pub(super) struct RasterGlyph {
    pub bounds: Option<Bounds>,
    pub width: u16,
    pub height: u16,
    pub alpha: Vec<u8>,
}
/// Validate only the requested glyf tree before forgiving Reader accessors can
/// turn malformed variable-length arrays into empty, successful outlines.
/// A header-only zero-contour glyph remains legal, including as a component.
#[derive(Default)]
struct GlyfValidationWork {
    visits: usize,
    points: usize,
}
struct GlyfValidationScope {
    remaining_visits: usize,
    remaining_points: usize,
}
impl GlyfValidationScope {
    fn for_requests(limits: BackendLimits, count: usize) -> Result<Self> {
        // Preserve F2 per-glyph capability. The source-scope ledger is the checked sum
        // of those individual quotas, bounded further by the <=256 request scope.
        Ok(Self {
            remaining_visits: limits
                .glyphs
                .min(4096)
                .checked_mul(count)
                .ok_or(BackendError::Budget("glyf batch visits multiplication"))?,
            remaining_points: limits
                .path_elements
                .checked_mul(count)
                .ok_or(BackendError::Budget("glyf batch points multiplication"))?,
        })
    }
}
fn validate_requested_glyf_work(
    font: &FontRef<'_>,
    glyph: u32,
    glyph_count: u16,
    limits: BackendLimits,
    mut scope: Option<&mut GlyfValidationScope>,
) -> (Result<()>, GlyfValidationWork) {
    let mut work = GlyfValidationWork::default();
    let result = (|| {
        let visits = limits.glyphs.min(4096).min(
            scope
                .as_ref()
                .map_or(usize::MAX, |budget| budget.remaining_visits),
        );
        let points = limits.path_elements.min(
            scope
                .as_ref()
                .map_or(usize::MAX, |budget| budget.remaining_points),
        );
        let mut check = GlyfCheck {
            loca: font
                .loca(None)
                .map_err(|_| BackendError::Invalid("glyf loca"))?,
            glyf: font
                .glyf()
                .map_err(|_| BackendError::Invalid("glyf table"))?,
            glyph_count,
            remaining_visits: visits,
            remaining_points: points,
            ancestors: [0; 33],
        };
        let result = check.visit(glyph, 0);
        work.visits = visits - check.remaining_visits;
        work.points = points - check.remaining_points;
        if let Some(budget) = scope.as_mut() {
            budget.remaining_visits = budget.remaining_visits.saturating_sub(work.visits);
            budget.remaining_points = budget.remaining_points.saturating_sub(work.points);
        }
        result
    })();
    (result, work)
}

struct GlyfCheck<'a> {
    loca: skrifa::raw::tables::loca::Loca<'a>,
    glyf: skrifa::raw::tables::glyf::Glyf<'a>,
    glyph_count: u16,
    remaining_visits: usize,
    remaining_points: usize,
    ancestors: [u32; 33],
}
impl GlyfCheck<'_> {
    fn visit(&mut self, glyph: u32, depth: usize) -> Result<()> {
        use skrifa::raw::tables::glyf::{CompositeGlyphFlags as Flags, Glyph};
        if depth > 32 {
            return Err(BackendError::Budget("glyf component depth"));
        }
        if self.remaining_visits == 0 {
            return Err(BackendError::Budget("glyf component visits"));
        }
        self.remaining_visits -= 1;
        if glyph >= u32::from(self.glyph_count) || self.ancestors[..depth].contains(&glyph) {
            return Err(BackendError::Invalid("glyf component identity or cycle"));
        }
        self.ancestors[depth] = glyph;
        let start = self
            .loca
            .get_raw(glyph as usize)
            .ok_or(BackendError::Invalid("glyf start offset"))? as usize;
        let end = self
            .loca
            .get_raw(glyph as usize + 1)
            .ok_or(BackendError::Invalid("glyf end offset"))? as usize;
        let record = self
            .glyf
            .offset_data()
            .slice(start..end)
            .ok_or(BackendError::Invalid("glyf record range"))?;
        if record.is_empty() {
            return Ok(()); // An empty loca record is a legal empty glyph.
        }
        if record.len() < 10 {
            return Err(BackendError::Invalid("glyf header"));
        }
        let declared = record
            .read_at::<i16>(0)
            .map_err(|_| BackendError::Invalid("glyf contour count"))?;
        if declared == 0 && record.len() == 10 {
            return Ok(());
        }
        let parsed = self
            .loca
            .get_glyf(GlyphId::new(glyph), &self.glyf)
            .map_err(|_| BackendError::Invalid("glyf record"))?
            .ok_or(BackendError::Invalid("missing glyf record"))?;
        match parsed {
            Glyph::Simple(simple) => {
                let endpoints = simple.end_pts_of_contours();
                if endpoints.len() != declared as usize
                    || simple.instruction_length_byte_range().end > record.len()
                    || simple.instructions_byte_range().end > record.len()
                    || simple.instructions().len() != simple.instruction_length() as usize
                    || endpoints
                        .windows(2)
                        .any(|pair| pair[0].get() >= pair[1].get())
                {
                    return Err(BackendError::Invalid("glyf contour or instruction range"));
                }
                let points = endpoints
                    .last()
                    .map_or(0, |last| usize::from(last.get()) + 1);
                if points > self.remaining_points {
                    return Err(BackendError::Budget("glyf points"));
                }
                self.remaining_points -= points;
                if points != 0 && simple.points().take(points + 1).count() != points {
                    return Err(BackendError::Invalid("glyf point data"));
                }
            }
            Glyph::Composite(composite) => {
                let data = composite.component_data();
                let mut used = 0usize;
                let mut last_flags = None;
                let mut have_instructions = false;
                for component in composite.components() {
                    let flags = component.flags;
                    let arguments = if flags.contains(Flags::ARG_1_AND_2_ARE_WORDS) {
                        4
                    } else {
                        2
                    };
                    let transform = if flags.contains(Flags::WE_HAVE_A_SCALE) {
                        2
                    } else if flags.contains(Flags::WE_HAVE_AN_X_AND_Y_SCALE) {
                        4
                    } else if flags.contains(Flags::WE_HAVE_A_TWO_BY_TWO) {
                        8
                    } else {
                        0
                    };
                    used = used
                        .checked_add(4 + arguments + transform)
                        .filter(|used| *used <= data.len())
                        .ok_or(BackendError::Invalid("glyf component record"))?;
                    have_instructions |= flags.contains(Flags::WE_HAVE_INSTRUCTIONS);
                    last_flags = Some(flags);
                    self.visit(u32::from(component.glyph.to_u16()), depth + 1)?;
                }
                if last_flags.is_none_or(|flags| flags.contains(Flags::MORE_COMPONENTS)) {
                    return Err(BackendError::Invalid("glyf component termination"));
                }
                if have_instructions {
                    let data = skrifa::raw::FontData::new(data);
                    let len = data
                        .read_at::<u16>(used)
                        .map_err(|_| BackendError::Invalid("glyf composite instruction length"))?
                        as usize;
                    if used
                        .checked_add(2)
                        .and_then(|used| used.checked_add(len))
                        .is_none_or(|end| end > data.len())
                    {
                        return Err(BackendError::Invalid("glyf composite instructions"));
                    }
                }
            }
        }
        Ok(())
    }
}

fn hint_target() -> Target {
    Target::Smooth {
        mode: SmoothMode::Normal,
        symmetric_rendering: false,
        preserve_linear_metrics: true,
    }
}
pub(super) fn is_ignorable(ch: char) -> bool {
    matches!(ch, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' |
        '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}' | '\u{00ad}' | '\u{034f}')
}
fn zeroed(length: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(length)
        .map_err(|_| BackendError::Allocation)?;
    data.resize(length, 0);
    Ok(data)
}
struct CheckedPen {
    elements: Vec<PathEl>,
    limit: usize,
    error: Option<BackendError>,
}
impl CheckedPen {
    fn new(limit: usize) -> Self {
        Self {
            elements: Vec::new(),
            limit,
            error: None,
        }
    }
    fn push(&mut self, element: PathEl, coordinates: &[f32]) {
        if self.error.is_some() {
            return;
        }
        if !coordinates
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 1_048_576.0)
        {
            self.error = Some(BackendError::Invalid(
                "nonfinite or excessive outline coordinate",
            ));
            return;
        }
        if self.elements.len() >= self.limit {
            self.error = Some(BackendError::Budget("path elements"));
            return;
        }
        if self.elements.try_reserve(1).is_err() {
            self.error = Some(BackendError::Allocation);
            return;
        }
        self.elements.push(element);
    }
}
impl OutlinePen for CheckedPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.push(PathEl::MoveTo((x as f64, -y as f64).into()), &[x, y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push(PathEl::LineTo((x as f64, -y as f64).into()), &[x, y]);
    }
    fn quad_to(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.push(
            PathEl::QuadTo(
                (x0 as f64, -y0 as f64).into(),
                (x1 as f64, -y1 as f64).into(),
            ),
            &[x0, y0, x1, y1],
        );
    }
    fn curve_to(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.push(
            PathEl::CurveTo(
                (x0 as f64, -y0 as f64).into(),
                (x1 as f64, -y1 as f64).into(),
                (x2 as f64, -y2 as f64).into(),
            ),
            &[x0, y0, x1, y1, x2, y2],
        );
    }
    fn close(&mut self) {
        self.push(PathEl::ClosePath, &[]);
    }
}

#[cfg(test)]
mod hint_compatibility_tests {
    use super::*;
    use crate::font::data::{FaceBytes, FaceData};
    use skrifa::raw::tables::glyf::Glyph;

    const INTER: &[u8] = include_bytes!("../../assets/fonts/inter/Inter-Regular.ttf");

    fn inter() -> BackendFace {
        BackendFace::new(FaceData::new(FaceBytes::Static(INTER), 0).unwrap())
    }

    fn glyph(face: &BackendFace, text: &str, instance: &InstanceKey) -> u32 {
        let run = face
            .shape(
                text,
                0,
                instance,
                RunScript::Latin,
                BackendLimits::default(),
            )
            .unwrap();
        assert_eq!(run.glyphs.len(), 1);
        run.glyphs[0].glyph
    }

    #[test]
    fn inter_cvt_compatibility_is_glyph_local_and_does_not_pollute_hint_instance() {
        let face = inter();
        let instance = InstanceKey::new(26.0, &[], true).unwrap();
        let a = glyph(&face, "A", &instance);
        let arrow = glyph(&face, "↺", &instance);
        assert_eq!(arrow, 1882); // Frozen Inter + independent FreeType oracle.
        let before = face
            .outline(a, &instance, BackendLimits::default())
            .unwrap();
        let before_r8 = face
            .rasterize(&before, BackendLimits::default(), false)
            .unwrap();
        let retry_before = face.stats().hint_compatibility_retries;
        let compatible = face
            .outline(arrow, &instance, BackendLimits::default())
            .unwrap();
        assert_eq!(face.stats().hint_compatibility_retries, retry_before + 1);
        let compatible_r8 = face
            .rasterize(&compatible, BackendLimits::default(), false)
            .unwrap();
        assert!(compatible.ink.is_some() && compatible.paint.is_some());
        assert!(compatible_r8.width > 0 && compatible_r8.height > 0);
        assert!(compatible_r8.alpha.iter().any(|value| *value > 0));
        let unhinted = face
            .outline(
                arrow,
                &InstanceKey::new(26.0, &[], false).unwrap(),
                BackendLimits::default(),
            )
            .unwrap();
        let unhinted_r8 = face
            .rasterize(&unhinted, BackendLimits::default(), false)
            .unwrap();
        assert_eq!(compatible.ink, unhinted.ink);
        assert_eq!(compatible.paint, unhinted.paint);
        assert_eq!(compatible_r8.alpha, unhinted_r8.alpha);
        let after = face
            .outline(a, &instance, BackendLimits::default())
            .unwrap();
        let after_r8 = face
            .rasterize(&after, BackendLimits::default(), false)
            .unwrap();
        assert_eq!(before.ink, after.ink);
        assert_eq!(before.paint, after.paint);
        assert_eq!(before_r8.alpha, after_r8.alpha);
        assert_eq!(face.stats().hint_compatibility_retries, retry_before + 1);

        // The independent test runner may request standalone QA images; no files
        // are written during ordinary tests and no production selector is added.
        if let Some(directory) = std::env::var_os("CELL_FONT_COMPAT_OUTPUT_DIR") {
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            for (name, raster) in [
                ("inter-arrow26-compat.png", &compatible_r8),
                ("inter-arrow26-unhinted.png", &unhinted_r8),
            ] {
                image::GrayImage::from_raw(
                    raster.width as u32,
                    raster.height as u32,
                    raster.alpha.clone(),
                )
                .unwrap()
                .save(directory.join(name))
                .unwrap();
            }
        }
    }

    #[test]
    fn inter_other_sizes_and_a_keep_native_hinting_without_retry() {
        for ppem in [13.0, 18.0, 24.0, 26.0, 28.0] {
            let face = inter();
            let instance = InstanceKey::new(ppem, &[], true).unwrap();
            for text in if ppem == 26.0 {
                &["A"][..]
            } else {
                &["A", "↺"][..]
            } {
                let outline = face
                    .outline(
                        glyph(&face, text, &instance),
                        &instance,
                        BackendLimits::default(),
                    )
                    .unwrap();
                assert!(outline.ink.is_some());
                assert_eq!(
                    face.stats().hint_compatibility_retries,
                    0,
                    "{text} at {ppem}"
                );
            }
        }
    }

    #[test]
    fn inter_compatibility_measure_and_paint_share_bounds_and_keep_budgets() {
        let face = inter();
        let measured = crate::font::layout::measure(
            "↺",
            std::slice::from_ref(&face),
            crate::font::layout::LayoutOptions {
                font_size: 26.0,
                ..Default::default()
            },
            &[],
            BackendLimits::default(),
        )
        .unwrap();
        assert_eq!(face.stats().rasterizations, 0);
        let item = &measured.glyphs[0];
        assert_eq!(item.glyph, 1882);
        let outlined = face
            .outline(item.glyph, &item.instance, BackendLimits::default())
            .unwrap();
        let raster = face
            .rasterize(&outlined, BackendLimits::default(), false)
            .unwrap();
        assert_eq!(
            item.ink,
            outlined.ink.map(|bounds| bounds.translated(item.x, item.y))
        );
        assert_eq!(
            item.paint,
            outlined
                .paint
                .map(|bounds| bounds.translated(item.x, item.y))
        );
        assert_eq!(raster.bounds, outlined.paint);
        let run = face
            .shape(
                "↺",
                0,
                &item.instance,
                RunScript::Latin,
                BackendLimits::default(),
            )
            .unwrap();
        assert_eq!(item.advance, run.glyphs[0].advance);
        for limits in [
            BackendLimits {
                path_elements: 0,
                ..Default::default()
            },
            BackendLimits {
                draw_scratch_bytes: 0,
                ..Default::default()
            },
        ] {
            assert!(matches!(
                face.outline(item.glyph, &item.instance, limits),
                Err(BackendError::Budget(_))
            ));
        }
        assert!(matches!(
            face.rasterize(
                &outlined,
                BackendLimits {
                    raster_bytes: 0,
                    ..Default::default()
                },
                false
            ),
            Err(BackendError::Budget(_))
        ));
        assert!(matches!(
            face.outline(
                item.glyph,
                &item.instance,
                BackendLimits {
                    source_bytes: 1,
                    ..Default::default()
                }
            ),
            Err(BackendError::Budget(_))
        ));
    }

    // Preserve the real Inter tables/metadata while replacing only bounded test
    // glyph records. Rebuild loca as long offsets, without adding runtime parsing.
    fn with_records(replacements: &[(u32, Vec<u8>)]) -> BackendFace {
        fn directory(tag: &[u8; 4]) -> usize {
            let count = u16::from_be_bytes(INTER[4..6].try_into().unwrap()) as usize;
            (0..count)
                .map(|i| 12 + i * 16)
                .find(|at| &INTER[*at..*at + 4] == tag)
                .unwrap()
        }
        fn append_table(font: &mut Vec<u8>, directory: usize, table: &[u8]) {
            while font.len() % 4 != 0 {
                font.push(0);
            }
            let offset = font.len() as u32;
            font.extend_from_slice(table);
            font[directory + 8..directory + 12].copy_from_slice(&offset.to_be_bytes());
            font[directory + 12..directory + 16]
                .copy_from_slice(&(table.len() as u32).to_be_bytes());
        }
        let font = FontRef::from_index(INTER, 0).unwrap();
        let loca = font.loca(None).unwrap();
        let glyf = font.glyf().unwrap();
        let mut rebuilt_glyf = Vec::new();
        let mut rebuilt_loca = Vec::new();
        for glyph in 0..font.maxp().unwrap().num_glyphs() as u32 {
            rebuilt_loca.extend_from_slice(&(rebuilt_glyf.len() as u32).to_be_bytes());
            if let Some((_, replacement)) = replacements.iter().find(|(id, _)| *id == glyph) {
                rebuilt_glyf.extend_from_slice(replacement);
            } else {
                let start = loca.get_raw(glyph as usize).unwrap() as usize;
                let end = loca.get_raw(glyph as usize + 1).unwrap() as usize;
                rebuilt_glyf.extend_from_slice(&glyf.offset_data().as_bytes()[start..end]);
            }
        }
        rebuilt_loca.extend_from_slice(&(rebuilt_glyf.len() as u32).to_be_bytes());
        let mut data = INTER.to_vec();
        append_table(&mut data, directory(b"glyf"), &rebuilt_glyf);
        append_table(&mut data, directory(b"loca"), &rebuilt_loca);
        let head = directory(b"head");
        let offset = u32::from_be_bytes(data[head + 8..head + 12].try_into().unwrap()) as usize;
        data[offset + 50..offset + 52].copy_from_slice(&1i16.to_be_bytes());
        let face = BackendFace::new(FaceData::new(FaceBytes::Application(data.into()), 0).unwrap());
        face.validate(BackendLimits::default()).unwrap();
        face
    }

    fn composite(children: &[(u32, u16)], instructions: Option<&[u8]>) -> Vec<u8> {
        let mut data = vec![0; 10];
        data[..2].copy_from_slice(&(-1i16).to_be_bytes());
        for (i, (child, additional_flags)) in children.iter().enumerate() {
            let flags: u16 = 3 | additional_flags | if i + 1 < children.len() { 32 } else { 0 };
            data.extend_from_slice(&flags.to_be_bytes());
            data.extend_from_slice(&(*child as u16).to_be_bytes());
            data.extend_from_slice(&[0; 4]);
        }
        if let Some(instructions) = instructions {
            data.extend_from_slice(&(instructions.len() as u16).to_be_bytes());
            data.extend_from_slice(instructions);
        }
        data
    }

    #[test]
    fn reader_header_only_zero_contour_is_valid_but_positive_truncation_is_rejected() {
        use skrifa::raw::{FontData, FontRead, tables::glyf::SimpleGlyph};
        assert!(SimpleGlyph::read(FontData::new(&[0; 9])).is_err());
        let zero = [0; 10];
        let simple = SimpleGlyph::read(FontData::new(&zero)).unwrap();
        assert_eq!(simple.number_of_contours(), 0);
        assert_eq!(simple.num_points(), 0);
        assert_eq!(simple.instruction_length(), 0);
        assert!(simple.instructions().is_empty());
        let mut positive = zero.to_vec();
        positive[..2].copy_from_slice(&1i16.to_be_bytes());
        assert_eq!(
            SimpleGlyph::read(FontData::new(&positive))
                .unwrap()
                .number_of_contours(),
            1
        );
        let instance = InstanceKey::new(26.0, &[], true).unwrap();
        let a = glyph(&inter(), "A", &instance);
        let face = with_records(&[(a, positive)]);
        assert!(matches!(
            face.outline(a, &instance, BackendLimits::default()),
            Err(BackendError::Invalid("glyf contour or instruction range"))
        ));
        assert_eq!(face.stats().hint_compatibility_retries, 0);
        assert_eq!(face.stats().rasterizations, 0);
    }

    #[test]
    fn glyf_structure_keeps_legal_spaces_and_zero_contour_records() {
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], true).unwrap();
        let space = glyph(&clean, " ", &instance);
        assert!(
            clean
                .outline(space, &instance, BackendLimits::default())
                .unwrap()
                .paint
                .is_none()
        );
        let a = glyph(&clean, "A", &instance);
        for record in [
            vec![0; 10],
            vec![0; 12],
            [vec![0; 10], vec![0, 1, 0]].concat(),
        ] {
            let face = with_records(&[(a, record)]);
            let outline = face
                .outline(a, &instance, BackendLimits::default())
                .unwrap();
            assert!(outline.ink.is_none() && outline.paint.is_none());
            let raster = face
                .rasterize(&outline, BackendLimits::default(), false)
                .unwrap();
            assert!(raster.alpha.is_empty());
            assert_eq!(face.stats().hint_compatibility_retries, 0);
        }
    }

    fn zero_contour_padding_case(bytes: usize, child: bool) {
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], false).unwrap();
        let a = glyph(&clean, "A", &instance);
        let b = glyph(&clean, "B", &instance);
        let mut replacements = vec![(a, vec![0; bytes])];
        if child {
            replacements.push((b, composite(&[(a, 0)], None)));
        }
        let face = with_records(&replacements);
        for hint in [false, true] {
            let instance = InstanceKey::new(26.0, &[], hint).unwrap();
            let outline = face
                .outline(
                    if child { b } else { a },
                    &instance,
                    BackendLimits::default(),
                )
                .unwrap();
            assert!(outline.ink.is_none() && outline.paint.is_none());
            let raster = face
                .rasterize(&outline, BackendLimits::default(), false)
                .unwrap();
            assert!(raster.alpha.is_empty());
        }
        assert_eq!(face.stats().hint_compatibility_retries, 0);
    }
    #[test]
    fn zero_contour_padding14_root_is_legal() {
        zero_contour_padding_case(14, false);
    }
    #[test]
    fn zero_contour_padding16_root_is_legal() {
        zero_contour_padding_case(16, false);
    }
    #[test]
    fn zero_contour_padding14_composite_child_is_legal() {
        zero_contour_padding_case(14, true);
    }
    #[test]
    fn zero_contour_padding16_composite_child_is_legal() {
        zero_contour_padding_case(16, true);
    }

    #[test]
    fn zero_contour_padding_reader_fast_and_iterator_keep_empty_buffer_contract() {
        use skrifa::raw::{
            FontData, FontRead, ReadError,
            tables::glyf::{PointFlags, SimpleGlyph},
            types::Point,
        };
        for record in [
            vec![0; 14],
            vec![0; 16],
            [vec![0; 10], vec![0, 1, 0, 0]].concat(),
        ] {
            let simple = SimpleGlyph::read(FontData::new(&record)).unwrap();
            assert_eq!(simple.num_points(), 0);
            assert_eq!(simple.points().count(), 0);
            simple.read_points_fast::<i32>(&mut [], &mut []).unwrap();
            let mut point = [Point::<i32>::default()];
            let mut flag = [PointFlags::default()];
            assert!(matches!(
                simple.read_points_fast::<i32>(&mut point, &mut []),
                Err(ReadError::InvalidArrayLen)
            ));
            assert!(matches!(
                simple.read_points_fast::<i32>(&mut [], &mut flag),
                Err(ReadError::InvalidArrayLen)
            ));
            assert!(matches!(
                simple.read_points_fast::<i32>(&mut point, &mut flag),
                Err(ReadError::InvalidArrayLen)
            ));
        }
    }
    fn zero_contour_phantom_instruction_padding_case(child: bool) {
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], false).unwrap();
        let a = glyph(&clean, "A", &instance);
        let b = glyph(&clean, "B", &instance);
        // Header10 + instructionLength2 + SVTCA[y]1 + short-loca even-byte pad1.
        // This is not a requirement that every glyph use four-byte alignment.
        let record = [vec![0; 10], vec![0, 1, 0, 0]].concat();
        let mut replacements = vec![(a, record)];
        if child {
            replacements.push((b, composite(&[(a, 0)], None)));
        }
        let face = with_records(&replacements);
        for hint in [false, true] {
            let instance = InstanceKey::new(26.0, &[], hint).unwrap();
            let outline = face
                .outline(
                    if child { b } else { a },
                    &instance,
                    BackendLimits::default(),
                )
                .unwrap();
            assert!(outline.ink.is_none() && outline.paint.is_none());
        }
        assert_eq!(face.stats().hint_compatibility_retries, 0);
    }
    #[test]
    fn zero_contour_padding_phantom_instruction_root_is_legal() {
        zero_contour_phantom_instruction_padding_case(false);
    }
    #[test]
    fn zero_contour_padding_phantom_instruction_composite_child_is_legal() {
        zero_contour_phantom_instruction_padding_case(true);
    }

    #[test]
    fn glyf_composite_bad_child_is_rejected_and_empty_child_is_legal() {
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], false).unwrap();
        let a = glyph(&clean, "A", &instance);
        let b = glyph(&clean, "B", &instance);
        let raw = FontRef::from_index(INTER, 0).unwrap();
        let record = raw
            .loca(None)
            .unwrap()
            .get_glyf(GlyphId::new(a), &raw.glyf().unwrap())
            .unwrap()
            .unwrap();
        let mut broken = record.offset_data().as_bytes().to_vec();
        broken[..2].copy_from_slice(&i16::MAX.to_be_bytes());
        let face = with_records(&[(a, broken), (b, composite(&[(a, 0)], None))]);
        assert!(matches!(
            face.outline(b, &instance, BackendLimits::default()),
            Err(BackendError::Invalid(_))
        ));
        assert_eq!(face.stats().hint_compatibility_retries, 0);
        assert_eq!(face.stats().rasterizations, 0);
        for size in [10, 12] {
            let face = with_records(&[
                (a, vec![0; size]),
                (b, composite(&[(a, 0x100), (a, 0)], Some(&[]))),
            ]);
            assert!(
                face.outline(b, &instance, BackendLimits::default())
                    .unwrap()
                    .paint
                    .is_none()
            );
        }
    }

    #[test]
    fn glyf_cycles_depth_visits_and_repeated_point_work_are_bounded() {
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], false).unwrap();
        let a = glyph(&clean, "A", &instance);
        let b = glyph(&clean, "B", &instance);
        let cyclic = with_records(&[(b, composite(&[(b, 0)], None))]);
        assert!(matches!(
            cyclic.outline(b, &instance, BackendLimits::default()),
            Err(BackendError::Invalid("glyf component identity or cycle"))
        ));
        let face = with_records(&[(b, composite(&[(a, 0)], None))]);
        assert!(matches!(
            face.outline(
                b,
                &instance,
                BackendLimits {
                    glyphs: 1,
                    ..Default::default()
                }
            ),
            Err(BackendError::Budget("glyf component visits"))
        ));
        let mut records: Vec<_> = (0..33)
            .map(|gid| (gid, composite(&[(gid + 1, 0)], None)))
            .collect();
        records.push((33, vec![0; 12]));
        let deep = with_records(&records);
        assert!(matches!(
            deep.outline(0, &instance, BackendLimits::default()),
            Err(BackendError::Budget("glyf component depth"))
        ));
        let mut boundary: Vec<_> = (0..32)
            .map(|gid| (gid, composite(&[(gid + 1, 0)], None)))
            .collect();
        boundary.push((32, vec![0; 10]));
        assert!(
            with_records(&boundary)
                .outline(0, &instance, BackendLimits::default())
                .unwrap()
                .paint
                .is_none()
        );
        let mut branching: Vec<_> = (0..12)
            .map(|gid| (gid, composite(&[(gid + 1, 0), (gid + 1, 0)], None)))
            .collect();
        branching.push((12, vec![0; 10]));
        assert!(matches!(
            with_records(&branching).outline(0, &instance, BackendLimits::default()),
            Err(BackendError::Budget("glyf component visits"))
        ));
        let raw = FontRef::from_index(INTER, 0).unwrap();
        let Glyph::Simple(simple) = raw
            .loca(None)
            .unwrap()
            .get_glyf(GlyphId::new(a), &raw.glyf().unwrap())
            .unwrap()
            .unwrap()
        else {
            panic!("expected frozen simple A")
        };
        let points = simple.num_points();
        let mut maximum_endpoint = simple.offset_data().as_bytes().to_vec();
        let last = simple.end_pts_of_contours_byte_range().end - 2;
        maximum_endpoint[last..last + 2].copy_from_slice(&u16::MAX.to_be_bytes());
        assert!(matches!(
            with_records(&[(a, maximum_endpoint)]).outline(a, &instance, BackendLimits::default()),
            Err(BackendError::Budget("glyf points"))
        ));
        let repeated = with_records(&[(b, composite(&[(a, 0), (a, 0)], None))]);
        assert!(matches!(
            repeated.outline(
                b,
                &instance,
                BackendLimits {
                    path_elements: points,
                    ..Default::default()
                }
            ),
            Err(BackendError::Budget("glyf points"))
        ));
        assert_eq!(repeated.stats().hint_compatibility_retries, 0);
    }

    #[test]
    fn glyf_truncated_points_and_instructions_do_not_become_blank_success() {
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], true).unwrap();
        let a = glyph(&clean, "A", &instance);
        let raw = FontRef::from_index(INTER, 0).unwrap();
        let Glyph::Simple(simple) = raw
            .loca(None)
            .unwrap()
            .get_glyf(GlyphId::new(a), &raw.glyf().unwrap())
            .unwrap()
            .unwrap()
        else {
            panic!("expected frozen simple A")
        };
        let data = simple.offset_data().as_bytes();
        let mut bad_instruction = data.to_vec();
        let at = simple.instruction_length_byte_range().start;
        bad_instruction[at..at + 2].copy_from_slice(&u16::MAX.to_be_bytes());
        let bad_points = data[..simple.glyph_data_byte_range().start].to_vec();
        for replacement in [bad_instruction, bad_points, vec![0; 8]] {
            let face = with_records(&[(a, replacement)]);
            assert!(matches!(
                face.outline(a, &instance, BackendLimits::default()),
                Err(BackendError::Invalid(_))
            ));
            assert_eq!(face.stats().hint_compatibility_retries, 0);
            assert_eq!(face.stats().rasterizations, 0);
        }
    }

    #[test]
    fn damaged_glyf_contour_data_is_not_a_hint_compatibility_success() {
        fn u16_at(bytes: &[u8], at: usize) -> u16 {
            u16::from_be_bytes(bytes[at..at + 2].try_into().unwrap())
        }
        fn u32_at(bytes: &[u8], at: usize) -> u32 {
            u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
        }
        fn table(bytes: &[u8], tag: &[u8; 4]) -> usize {
            (0..u16_at(bytes, 4) as usize)
                .map(|i| 12 + i * 16)
                .find_map(|at| (&bytes[at..at + 4] == tag).then(|| u32_at(bytes, at + 8) as usize))
                .unwrap()
        }
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], true).unwrap();
        let a = glyph(&clean, "A", &instance) as usize;
        let mut damaged = INTER.to_vec();
        let loca = table(&damaged, b"loca");
        let glyf = table(&damaged, b"glyf");
        let head = table(&damaged, b"head");
        let offset = if u16_at(&damaged, head + 50) == 0 {
            u16_at(&damaged, loca + a * 2) as usize * 2
        } else {
            u32_at(&damaged, loca + a * 4) as usize
        };
        // Keep all registration metadata valid but make this glyph claim more
        // contour endpoints than its bounded glyf record contains.
        damaged[glyf + offset..glyf + offset + 2].copy_from_slice(&i16::MAX.to_be_bytes());
        let face =
            BackendFace::new(FaceData::new(FaceBytes::Application(damaged.into()), 0).unwrap());
        face.validate(BackendLimits::default()).unwrap();
        let result = face.outline(a as u32, &instance, BackendLimits::default());
        eprintln!(
            "DAMAGED_GLYF_DIAGNOSTIC glyph={a} head={head} loca={loca} glyf={glyf} glyph_offset={offset} original_contours={} mutated_contours={} result={:?} retries={} rasters={}",
            u16_at(INTER, glyf + offset),
            i16::MAX,
            result.as_ref().map(|outline| (outline.ink, outline.paint)),
            face.stats().hint_compatibility_retries,
            face.stats().rasterizations,
        );
        assert!(matches!(result, Err(BackendError::Invalid(_))));
        assert_eq!(face.stats().hint_compatibility_retries, 0);
        assert_eq!(face.stats().rasterizations, 0);
    }
}

#[cfg(test)]
mod f3_batch_tests {
    use super::*;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum TargetError {
        Backend(BackendError),
        Admission,
        Commit,
    }
    struct Target {
        admitted: Vec<usize>,
        committed: Vec<usize>,
        reject_admission: Option<usize>,
        reject_commit: Option<usize>,
        expected: Vec<(u16, u16, Vec<u8>)>,
        allocator: usize,
        rollbacks: usize,
        finishes: usize,
        mutate_file_after: Option<(usize, std::path::PathBuf)>,
    }
    impl RasterBatchTarget for Target {
        type Admission = usize;
        type Checkpoint = (usize, usize);
        type Error = TargetError;
        fn backend_error(error: BackendError) -> Self::Error {
            TargetError::Backend(error)
        }
        fn begin(
            &mut self,
            requests: &[RasterBatchRequest<'_>],
        ) -> std::result::Result<Self::Checkpoint, Self::Error> {
            self.committed
                .try_reserve(requests.len())
                .map_err(|_| TargetError::Backend(BackendError::Allocation))?;
            self.admitted
                .try_reserve(requests.len())
                .map_err(|_| TargetError::Backend(BackendError::Allocation))?;
            Ok((self.committed.len(), self.allocator))
        }
        fn admit(
            &mut self,
            request: &RasterBatchRequest<'_>,
            _paint: Option<Bounds>,
        ) -> std::result::Result<Self::Admission, Self::Error> {
            self.admitted.push(request.token);
            if self.reject_admission == Some(request.token) {
                return Err(TargetError::Admission);
            }
            Ok(request.token)
        }
        fn commit(
            &mut self,
            request: &RasterBatchRequest<'_>,
            admission: usize,
            bitmap: RasterGlyph,
        ) -> std::result::Result<(), Self::Error> {
            assert_eq!(admission, request.token);
            if let Some((width, height, alpha)) = self.expected.get(request.token) {
                assert_eq!((bitmap.width, bitmap.height), (*width, *height));
                assert_eq!(&bitmap.alpha, alpha);
            }
            self.committed.push(request.token);
            self.allocator += 1;
            // Exercise rollback even when a fallible commit already changed provisional state.
            if self.reject_commit == Some(request.token) {
                return Err(TargetError::Commit);
            }
            if self
                .mutate_file_after
                .as_ref()
                .is_some_and(|(token, _)| *token == request.token)
            {
                use std::io::Write;
                let (_, path) = self.mutate_file_after.take().unwrap();
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(path)
                    .and_then(|mut file| file.write_all(&[0]))
                    .map_err(|_| TargetError::Commit)?;
            }
            Ok(())
        }
        fn finish(&mut self, _checkpoint: Self::Checkpoint) {
            self.finishes += 1;
        }
        fn rollback(&mut self, checkpoint: Self::Checkpoint, _requests: &[RasterBatchRequest<'_>]) {
            self.committed.truncate(checkpoint.0);
            self.allocator = checkpoint.1;
            self.rollbacks += 1;
        }
    }
    fn face_and_glyphs() -> (BackendFace, InstanceKey, Vec<u32>) {
        let source = FaceData::new(
            FaceBytes::Static(super::super::manager::test_font_bytes()),
            0,
        )
        .unwrap();
        let face = BackendFace::new(source);
        let key = InstanceKey::new(24.0, &[], true).unwrap();
        let glyphs = face
            .shape("AB", 0, &key, RunScript::Latin, BackendLimits::default())
            .unwrap()
            .glyphs
            .into_iter()
            .map(|g| g.glyph)
            .collect();
        (face, key, glyphs)
    }
    fn target() -> Target {
        Target {
            admitted: Vec::new(),
            committed: Vec::new(),
            reject_admission: None,
            reject_commit: None,
            expected: Vec::new(),
            allocator: 0,
            rollbacks: 0,
            finishes: 0,
            mutate_file_after: None,
        }
    }

    #[test]
    fn batch_uses_one_source_scope_and_the_identical_single_glyph_rasterizer() {
        let (face, key, glyphs) = face_and_glyphs();
        let mut target = target();
        let validation_before = face.stats();
        for glyph in &glyphs {
            let outline = face
                .outline(*glyph, &key, BackendLimits::default())
                .unwrap();
            let bitmap = face
                .rasterize(&outline, BackendLimits::default(), true)
                .unwrap();
            target
                .expected
                .push((bitmap.width, bitmap.height, bitmap.alpha));
        }
        let individual_work = face.stats();
        let individual_visits =
            individual_work.glyf_validation_visits - validation_before.glyf_validation_visits;
        let individual_points =
            individual_work.glyf_validation_points - validation_before.glyf_validation_points;
        assert!(individual_visits > 0 && individual_points > 0);
        let requests: Vec<_> = glyphs
            .iter()
            .enumerate()
            .map(|(token, glyph)| RasterBatchRequest {
                token,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: *glyph,
                instance: &key,
            })
            .collect();
        let before = face.stats();
        face.rasterize_batch(&requests, BackendLimits::default(), true, &mut target)
            .unwrap();
        let after = face.stats();
        assert_eq!(after.source_accesses - before.source_accesses, 1);
        assert_eq!(after.rasterizations - before.rasterizations, 2);
        assert_eq!(
            after.glyf_validation_visits - before.glyf_validation_visits,
            individual_visits
        );
        assert_eq!(
            after.glyf_validation_points - before.glyf_validation_points,
            individual_points
        );
        assert_eq!(after.raster_batches - before.raster_batches, 1);
        assert_eq!(target.admitted, vec![0, 1]);
        assert_eq!(target.committed, vec![0, 1]);
        assert_eq!(target.finishes, 1);
        assert_eq!(target.rollbacks, 0);
    }

    #[test]
    fn admission_and_commit_errors_stop_without_rendering_ahead_or_changing_error_domain() {
        let (face, key, glyphs) = face_and_glyphs();
        let requests = [
            RasterBatchRequest {
                token: 0,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyphs[0],
                instance: &key,
            },
            RasterBatchRequest {
                token: 1,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyphs[1],
                instance: &key,
            },
        ];
        let mut reject_first = target();
        reject_first.reject_admission = Some(0);
        let before = face.stats();
        assert_eq!(
            face.rasterize_batch(&requests, BackendLimits::default(), true, &mut reject_first),
            Err(TargetError::Admission)
        );
        assert_eq!(face.stats().rasterizations, before.rasterizations);
        assert!(reject_first.committed.is_empty());
        assert_eq!(reject_first.admitted, vec![0]);

        let mut reject_second = target();
        reject_second.reject_admission = Some(1);
        let before = face.stats();
        assert_eq!(
            face.rasterize_batch(
                &requests,
                BackendLimits::default(),
                true,
                &mut reject_second
            ),
            Err(TargetError::Admission)
        );
        assert_eq!(face.stats().rasterizations - before.rasterizations, 1);
        assert!(reject_second.committed.is_empty());
        assert_eq!(reject_second.allocator, 0);
        assert_eq!(reject_second.rollbacks, 1);

        let mut commit_failure = target();
        commit_failure.reject_commit = Some(0);
        let before = face.stats();
        assert_eq!(
            face.rasterize_batch(
                &requests,
                BackendLimits::default(),
                true,
                &mut commit_failure
            ),
            Err(TargetError::Commit)
        );
        assert_eq!(face.stats().rasterizations - before.rasterizations, 1);
        assert_eq!(commit_failure.admitted, vec![0]);
        assert!(commit_failure.committed.is_empty());
        assert_eq!(commit_failure.allocator, 0);
        assert_eq!(commit_failure.rollbacks, 1);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    #[ignore = "real post-callback file-stamp failure; EUI_F3_MUTABLE_FONT_DIR must be a new artifact directory"]
    fn post_callback_source_stamp_failure_rolls_back_all_new_keys_and_allocator() {
        let root = std::path::PathBuf::from(
            std::env::var_os("EUI_F3_MUTABLE_FONT_DIR")
                .expect("a new absolute artifact directory is required"),
        );
        assert!(root.is_absolute());
        std::fs::create_dir_all(root.parent().unwrap()).unwrap();
        std::fs::create_dir(&root).expect("mutable-font artifact directory must be new");
        let path = root.join("Mutable.ttf");
        std::fs::write(&path, super::super::manager::test_font_bytes()).unwrap();
        let load_face = || {
            let mut database = fontdb::Database::new();
            database.load_font_file(&path).unwrap();
            let id = database.faces().next().unwrap().id;
            BackendFace::new(super::super::data::system_data(Arc::new(database), id).unwrap())
        };
        let face = load_face();
        let key = InstanceKey::new(24.0, &[], true).unwrap();
        let shaped = face
            .shape("AB", 0, &key, RunScript::Latin, BackendLimits::default())
            .unwrap();
        let requests: Vec<_> = shaped
            .glyphs
            .iter()
            .enumerate()
            .map(|(token, glyph)| RasterBatchRequest {
                token,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyph.glyph,
                instance: &key,
            })
            .collect();
        let mut target = target();
        target.committed.push(99);
        target.allocator = 41;
        // Appending after the last commit safely changes the expected file length without
        // invalidating the mapped prefix. Only the outer post-callback stamp detects it.
        target.mutate_file_after = Some((1, path.clone()));
        let before = face.stats();
        assert!(matches!(
            face.rasterize_batch(&requests, BackendLimits::default(), true, &mut target),
            Err(TargetError::Backend(BackendError::Source(
                FontLoadError::Invalid(_)
            )))
        ));
        assert_eq!(face.stats().rasterizations - before.rasterizations, 2);
        assert_eq!(target.committed, vec![99]);
        assert_eq!(target.allocator, 41);
        assert_eq!(target.rollbacks, 1);
        assert_eq!(target.finishes, 0);
        let fresh = load_face();
        assert_ne!(fresh.source_key(), face.source_key());
        let fresh_requests: Vec<_> = requests
            .iter()
            .map(|request| RasterBatchRequest {
                source: fresh.source_key(),
                collection_index: fresh.collection_index(),
                ..*request
            })
            .collect();
        fresh
            .rasterize_batch(&fresh_requests, BackendLimits::default(), true, &mut target)
            .unwrap();
        assert_eq!(target.committed, vec![99, 0, 1]);
        assert_eq!(target.allocator, 43);
        assert_eq!(target.finishes, 1);
    }

    #[test]
    fn source_scope_chunks_are_bounded_and_empty_work_has_no_source_access() {
        let (face, key, glyphs) = face_and_glyphs();
        let requests = [
            RasterBatchRequest {
                token: 0,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyphs[0],
                instance: &key,
            },
            RasterBatchRequest {
                token: 1,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyphs[1],
                instance: &key,
            },
        ];
        let mut target = target();
        let before = face.stats();
        let mut foreign = requests[0];
        foreign.source = uuid::Uuid::new_v4();
        assert_eq!(
            face.rasterize_batch(&[foreign], BackendLimits::default(), false, &mut target),
            Err(TargetError::Backend(BackendError::Invalid(
                "raster batch face identity"
            )))
        );
        assert_eq!(face.stats().source_accesses, before.source_accesses);
        face.rasterize_batch(&[], BackendLimits::default(), false, &mut target)
            .unwrap();
        assert_eq!(face.stats().source_accesses, before.source_accesses);
        face.rasterize_batch(
            &requests,
            BackendLimits {
                raster_batch_glyphs: 1,
                ..Default::default()
            },
            false,
            &mut target,
        )
        .unwrap();
        assert_eq!(face.stats().source_accesses - before.source_accesses, 2);
        assert_eq!(face.stats().raster_batches - before.raster_batches, 2);
    }

    #[test]
    fn batch_validation_overflow_and_a_late_bad_glyph_rollback_before_reuse() {
        let (face, key, glyphs) = face_and_glyphs();
        let requests = [
            RasterBatchRequest {
                token: 0,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyphs[0],
                instance: &key,
            },
            RasterBatchRequest {
                token: 1,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyphs[1],
                instance: &key,
            },
        ];
        let mut target = target();
        let before = face.stats();
        assert_eq!(
            face.rasterize_batch(
                &requests,
                BackendLimits {
                    path_elements: usize::MAX,
                    ..Default::default()
                },
                true,
                &mut target
            ),
            Err(TargetError::Backend(BackendError::Budget(
                "glyf batch points multiplication"
            )))
        );
        assert_eq!(face.stats().rasterizations, before.rasterizations);
        assert_eq!(face.stats().outline_draws, before.outline_draws);
        assert!(target.admitted.is_empty());
        assert!(target.committed.is_empty());
        assert_eq!(target.allocator, 0);
        assert_eq!(target.rollbacks, 1);
        assert_eq!(target.finishes, 0);
        let mut malformed = requests;
        malformed[1].glyph = u32::MAX;
        assert_eq!(
            face.rasterize_batch(&malformed, BackendLimits::default(), true, &mut target),
            Err(TargetError::Backend(BackendError::Invalid("glyph id")))
        );
        assert_eq!(face.stats().rasterizations - before.rasterizations, 1);
        assert!(target.committed.is_empty());
        assert_eq!(target.allocator, 0);
    }

    #[test]
    fn batch_retains_typed_cvt_compatibility_without_skipping_structure_validation() {
        let source = FaceData::new(
            FaceBytes::Static(super::super::manager::test_font_bytes()),
            0,
        )
        .unwrap();
        let face = BackendFace::new(source);
        let key = InstanceKey::new(26.0, &[], true).unwrap();
        let run = face
            .shape("↺A", 0, &key, RunScript::Latin, BackendLimits::default())
            .unwrap();
        let mut target = target();
        for glyph in &run.glyphs {
            let outline = face
                .outline(glyph.glyph, &key, BackendLimits::default())
                .unwrap();
            let bitmap = face
                .rasterize(&outline, BackendLimits::default(), true)
                .unwrap();
            target
                .expected
                .push((bitmap.width, bitmap.height, bitmap.alpha));
        }
        let before = face.stats();
        let requests: Vec<_> = run
            .glyphs
            .iter()
            .enumerate()
            .map(|(token, glyph)| RasterBatchRequest {
                token,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyph.glyph,
                instance: &key,
            })
            .collect();
        face.rasterize_batch(&requests, BackendLimits::default(), true, &mut target)
            .unwrap();
        assert_eq!(
            face.stats().hint_compatibility_retries - before.hint_compatibility_retries,
            1
        );
        assert!(face.stats().glyf_validation_visits > before.glyf_validation_visits);
        assert_eq!(target.committed, vec![0, 1]);
    }

    #[test]
    fn residency_distinguishes_known_slot_storage_from_opaque_heap_and_lifetime_counts() {
        let (face, key, glyphs) = face_and_glyphs();
        for ppem in [24.0, 32.0, 40.0] {
            face.outline(
                glyphs[0],
                &key.with_ppem(ppem).unwrap(),
                BackendLimits::default(),
            )
            .unwrap();
        }
        let resident = face.resident_stats();
        assert!(resident.shaper_ready);
        assert_eq!(resident.hint_instances, 2);
        assert!(resident.hint_slots_capacity >= resident.hint_instances);
        assert!(resident.hint_slots_payload_bytes > 0);
        assert_eq!(resident.opaque_heap_bytes, None);
        let lifetime = face.stats();
        face.trim();
        let retired = face.resident_stats();
        assert!(!retired.shaper_ready && !retired.styles_ready);
        assert_eq!(retired.hint_instances, 0);
        assert_eq!(retired.hint_slots_capacity, 0);
        assert_eq!(retired.opaque_heap_bytes, Some(0));
        assert_eq!(face.stats().hint_builds, lifetime.hint_builds);
    }
}

#[cfg(test)]
mod empty_coordinate_copy_tests {
    use super::*;
    #[test]
    fn proven_empty_instance_copy_preserves_raw_ppem_and_both_hint_values() {
        use std::hash::{Hash, Hasher};
        for ppem in [0.25_f32, 18.25, 31.5, 4096.0] {
            for hint in [false, true] {
                let original = InstanceKey::new(ppem, &[], hint).unwrap();
                let copied = original.clone_with_proven_empty_coordinates();
                assert_eq!(copied.ppem_bits, original.ppem_bits);
                assert_eq!(copied.hint, original.hint);
                assert!(copied.coords.is_empty());
                assert_eq!(copied.coords.capacity(), 0);
                assert_eq!(copied, original.clone());
                let hash = |key: &InstanceKey| {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    key.hash(&mut h);
                    h.finish()
                };
                assert_eq!(hash(&copied), hash(&original));
            }
        }
    }
}

#[cfg(test)]
mod coordinate_owner_tests {
    use super::*;
    use std::hash::{Hash, Hasher};

    fn hash(value: &impl Hash) -> u64 {
        let mut state = std::collections::hash_map::DefaultHasher::new();
        value.hash(&mut state);
        state.finish()
    }
    #[test]
    fn none_and_reserved_empty_keep_slice_identity_but_distinct_capacity_and_charge() {
        for hint in [false, true] {
            for ppem in [0.25, 18.25, 4096.0] {
                let empty = InstanceKey::new(ppem, &[], hint).unwrap();
                assert!(empty.coords.0.is_none()); // There is no Arc on this path.
                assert!(empty.clone().coords.0.is_none());
                assert!(empty.with_ppem(ppem).unwrap().coords.0.is_none());
                assert_eq!(empty.coordinates_bytes(), 0);
                assert_eq!(empty.coordinates_conservative_bytes(), Some(0));
                let reserved = InstanceKey::reserved_empty_coordinates_for_test(ppem, hint, 8);
                assert!(reserved.coords.0.is_some());
                assert!(reserved.coords.is_empty());
                assert!(reserved.coordinates_bytes() >= 16);
                assert_eq!(empty, reserved);
                assert_eq!(hash(&empty), hash(&reserved));
                assert_eq!(
                    hash(&reserved),
                    hash(&(reserved.ppem_bits, &[] as &[i16], hint))
                );
                let charged = reserved.coordinates_conservative_bytes().unwrap();
                assert!(charged > reserved.coordinates_bytes());
                // Intentional conservative retention: unlike old Vec::clone(empty),
                // cloning/with_ppem preserve the actual reserved owner capacity.
                for shared in [reserved.clone(), reserved.with_ppem(ppem).unwrap()] {
                    assert_eq!(shared, empty);
                    assert_eq!(shared.coordinates_bytes(), reserved.coordinates_bytes());
                    assert_eq!(shared.coordinates_conservative_bytes(), Some(charged));
                    assert!(Arc::ptr_eq(
                        shared.coords.0.as_ref().unwrap(),
                        reserved.coords.0.as_ref().unwrap()
                    ));
                }
            }
        }
    }
    #[test]
    fn shared_and_independent_values_hash_by_axis_content_and_release_after_last_strong() {
        for coords in [&[0, 0][..], &[8192, -4096][..], &[8192, -4095][..]] {
            let key = InstanceKey::new(18.25, coords, false).unwrap();
            let independent = InstanceKey::new(18.25, coords, false).unwrap();
            assert!(!Arc::ptr_eq(
                key.coords.0.as_ref().unwrap(),
                independent.coords.0.as_ref().unwrap()
            ));
            assert_eq!(key, independent);
            assert_eq!(hash(&key), hash(&independent));
            assert_eq!(hash(&key), hash(&(18.25f32.to_bits(), coords, false)));
            assert_ne!(key, InstanceKey::new(18.25, &[], false).unwrap());
            assert_ne!(key, InstanceKey::new(18.25, coords, true).unwrap());
            let shared = key.clone();
            let resized = key.with_ppem(31.5).unwrap();
            assert_eq!(resized.ppem_bits, 31.5f32.to_bits());
            assert_eq!(resized.hint, key.hint);
            assert_eq!(resized.coords.as_slice(), coords);
            assert!(Arc::ptr_eq(
                key.coords.0.as_ref().unwrap(),
                shared.coords.0.as_ref().unwrap()
            ));
            assert!(Arc::ptr_eq(
                key.coords.0.as_ref().unwrap(),
                resized.coords.0.as_ref().unwrap()
            ));
            let observer = Arc::downgrade(key.coords.0.as_ref().unwrap());
            drop(key);
            assert!(observer.upgrade().is_some());
            drop(shared);
            assert_eq!(observer.strong_count(), 1);
            drop(resized);
            assert_eq!(observer.strong_count(), 0);
            assert!(observer.upgrade().is_none());
            // Last strong drops CoordinateValues/Vec payload (Rust Arc drop_slow).
            // This live Weak can still retain the control allocation: no claim of
            // complete allocator/OS deallocation follows from upgrade(None).
            assert!(independent.coords.0.is_some());
        }
        assert_ne!(
            InstanceKey::new(18.25, &[8192, -4096], true).unwrap(),
            InstanceKey::new(18.25, &[8192, -4095], true).unwrap()
        );
    }
    #[test]
    fn owner_block_layout_and_checked_capacity_charge_match_locked_arc_contract() {
        #[allow(dead_code)]
        #[repr(C, align(2))]
        struct LockedArcInner {
            strong: std::sync::atomic::AtomicUsize,
            weak: std::sync::atomic::AtomicUsize,
            data: CoordinateValues,
        }
        let key = InstanceKey::new(26.0, &[8192, 0], true).unwrap();
        assert_eq!(
            key.coords.owner_block_bytes(),
            Some(std::mem::size_of::<LockedArcInner>())
        );
        assert_eq!(
            key.coordinates_conservative_bytes(),
            key.coordinates_bytes()
                .checked_add(std::mem::size_of::<LockedArcInner>())
        );
        assert_eq!(Coordinates::checked_bytes(usize::MAX, 0), None);
        assert_eq!(Coordinates::checked_bytes(1, usize::MAX), None);
        assert_eq!(Coordinates::checked_bytes(0, 0), Some(0));
        assert_eq!(Coordinates::checked_bytes(0, usize::MAX), Some(usize::MAX));
    }
    #[test]
    fn input_errors_and_with_ppem_validation_keep_the_original_bounds_and_order() {
        let key = InstanceKey::new(18.25, &[8192], true).unwrap();
        for ppem in [f32::NAN, f32::INFINITY, -1.0, 0.0, 4096.25] {
            let expected = BackendError::Invalid("ppem must be finite and in (0, 4096]");
            assert_eq!(
                InstanceKey::new(ppem, &[20000; 65], false).unwrap_err(),
                expected
            );
            assert_eq!(key.with_ppem(ppem).unwrap_err(), expected);
        }
        for coords in [&[0; 65][..], &[16385][..], &[-16385][..]] {
            assert_eq!(
                InstanceKey::new(18.25, coords, true).unwrap_err(),
                BackendError::Invalid("normalized variation coordinates")
            );
        }
        assert_eq!(key.coords.as_slice(), &[8192]);
        assert_eq!(key.ppem_bits, 18.25f32.to_bits());
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires the existing pinned EUI_F1_VARIABLE_FONT real variable fixture"]
    fn real_variable_shared_and_independent_locations_keep_shape_r8_hint_cache_and_retirement() {
        let path = std::path::PathBuf::from(
            std::env::var_os("EUI_F1_VARIABLE_FONT")
                .expect("set the existing pinned variable fixture"),
        );
        assert!(path.is_absolute());
        assert!(std::fs::metadata(&path).unwrap().len() <= 64 * 1024 * 1024);
        let source = FaceData::new(
            FaceBytes::Application(Arc::from(std::fs::read(path).unwrap())),
            0,
        )
        .unwrap();
        let axes = source
            .with_bytes(|bytes| {
                FontRef::from_index(bytes, 0)
                    .map(|font| font.axes().len())
                    .map_err(|_| FontLoadError::Invalid("coordinate-owner variable fixture"))
            })
            .unwrap();
        assert!(axes > 0 && axes <= 64);
        let face = BackendFace::new(source);
        let mut coords = vec![0i16; axes];
        coords[0] = 8192;
        for hint in [false, true] {
            let key = InstanceKey::new(18.25, &coords, hint).unwrap();
            let independent = InstanceKey::new(18.25, &coords, hint).unwrap();
            let resized = key.with_ppem(26.0).unwrap();
            assert!(Arc::ptr_eq(
                key.coords.0.as_ref().unwrap(),
                resized.coords.0.as_ref().unwrap()
            ));
            let first = face
                .shape("A", 0, &key, RunScript::Latin, BackendLimits::default())
                .unwrap();
            let other = face
                .shape(
                    "A",
                    0,
                    &independent,
                    RunScript::Latin,
                    BackendLimits::default(),
                )
                .unwrap();
            assert_eq!(first.advance, other.advance);
            assert_eq!(first.glyphs[0].glyph, other.glyphs[0].glyph);
            let outline = face
                .outline(first.glyphs[0].glyph, &key, BackendLimits::default())
                .unwrap();
            let builds = face.stats().hint_builds;
            let second = face
                .outline(
                    other.glyphs[0].glyph,
                    &independent,
                    BackendLimits::default(),
                )
                .unwrap();
            assert_eq!(face.stats().hint_builds, builds);
            let a = face
                .rasterize(&outline, BackendLimits::default(), false)
                .unwrap();
            let b = face
                .rasterize(&second, BackendLimits::default(), false)
                .unwrap();
            assert_eq!(a.bounds, b.bounds);
            assert_eq!(a.alpha, b.alpha);
            let grown = face
                .outline(first.glyphs[0].glyph, &resized, BackendLimits::default())
                .unwrap();
            assert_eq!(grown.instance.coords.as_slice(), coords.as_slice());
            let observer = Arc::downgrade(key.coords.0.as_ref().unwrap());
            drop(outline);
            drop(second);
            drop(grown);
            drop(key);
            drop(resized);
            if hint {
                assert!(observer.upgrade().is_some()); // the hint slot holds the original owner
            }
            face.trim();
            assert!(observer.upgrade().is_none());
            assert_eq!(
                face.resident_stats()
                    .hint_key_coordinate_owner_conservative_bytes,
                0
            );
            assert_eq!(face.resident_stats().hint_key_coords_capacity_bytes, 0);
        }
    }
}
