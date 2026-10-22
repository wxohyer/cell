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
        DrawSettings, Engine, GlyphStyles, Hinting, HintingInstance, HintingOptions, OutlinePen,
        SmoothMode, Target,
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
            hint_instances: 2,
            shape_operations: 4 * 1024 * 1024,
            faces: 256,
        }
    }
}

/// Coordinates are normalized F2Dot14 values in axis order, shared by all three libraries.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct InstanceKey {
    ppem_bits: u32,
    coords: Vec<i16>,
    hint: bool,
}
impl InstanceKey {
    pub fn new(ppem: f32, coords: &[i16], hint: bool) -> Result<Self> {
        if !ppem.is_finite() || ppem <= 0.0 || ppem > 4096.0 {
            return Err(BackendError::Invalid(
                "ppem must be finite and in (0, 4096]",
            ));
        }
        if coords.len() > 64 || coords.iter().any(|c| !(-16384..=16384).contains(c)) {
            return Err(BackendError::Invalid("normalized variation coordinates"));
        }
        Ok(Self {
            ppem_bits: ppem.to_bits(),
            coords: coords.to_vec(),
            hint,
        })
    }
    pub fn ppem(&self) -> f32 {
        f32::from_bits(self.ppem_bits)
    }
    pub fn with_ppem(&self, ppem: f32) -> Result<Self> {
        Self::new(ppem, &self.coords, self.hint)
    }
    pub fn coordinates_bytes(&self) -> usize {
        self.coords.capacity() * std::mem::size_of::<i16>()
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
    pub outline_draws: u64,
    pub rasterizations: u64,
    pub draw_scratch_peak: usize,
    pub rgba_peak: usize,
    pub path_peak: usize,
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
        self.with_access(limits, |access, state| {
            let mut bounds = Vec::new();
            bounds
                .try_reserve_exact(glyphs.len())
                .map_err(|_| BackendError::Allocation)?;
            for glyph in glyphs {
                let outline = self.draw_outline(access, state, *glyph, instance, limits)?;
                bounds.push(GlyphBounds {
                    glyph: *glyph,
                    ink: outline.ink,
                    paint: outline.paint,
                });
            }
            Ok(bounds)
        })
    }
    fn draw_outline(
        &self,
        access: &FaceAccess<'_>,
        state: &mut FaceState,
        glyph: u32,
        instance: &InstanceKey,
        limits: BackendLimits,
    ) -> Result<GlyphOutline> {
        access.validate_instance(instance)?;
        if glyph >= access.glyph_count as u32 {
            return Err(BackendError::Invalid("glyph id"));
        }
        let outlines = access.font.outline_glyphs();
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
            outline
                .draw(
                    DrawSettings::hinted(&state.hints[index].1, true)
                        .with_memory(Some(&mut scratch)),
                    &mut pen,
                )
                .map_err(|_| BackendError::Invalid("damaged hinted glyph"))?;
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
    pub fn rasterize(
        &self,
        outline: &GlyphOutline,
        limits: BackendLimits,
        quality: bool,
    ) -> Result<RasterGlyph> {
        if outline.source != self.source_key()
            || outline.collection_index != self.collection_index()
        {
            return Err(BackendError::Invalid(
                "outline belongs to another font source or TTC face",
            ));
        }
        let Some(bounds) = outline.paint else {
            return Ok(RasterGlyph {
                bounds: None,
                width: 0,
                height: 0,
                alpha: Vec::new(),
            });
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
            return Ok(RasterGlyph {
                bounds: Some(bounds),
                width,
                height,
                alpha: Vec::new(),
            });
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
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.stats.rasterizations += 1;
        state.stats.rgba_peak = state.stats.rgba_peak.max(rgba_bytes);
        Ok(RasterGlyph {
            bounds: Some(bounds),
            width,
            height,
            alpha,
        })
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
