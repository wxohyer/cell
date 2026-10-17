use crate::{
    ColorMode, IconDescriptor, IconError, IconPack, IconRef, SourceKind,
    raster::{self, Document},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::Arc,
};

// Pixel bytes alone do not bound HashMap/LRU/Arc metadata for small raster sizes.
// This complements the caller's byte budget without changing RegistryLimits.
const MAX_RASTER_CACHE_ENTRIES: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub struct RegistryLimits {
    pub source_bytes: usize,
    pub raster_bytes: usize,
    pub max_dimension: u32,
    pub max_icons: usize,
}
impl Default for RegistryLimits {
    fn default() -> Self {
        Self {
            source_bytes: 16 * 1024 * 1024,
            raster_bytes: 16 * 1024 * 1024,
            max_dimension: 512,
            max_icons: 4096,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IconStats {
    pub parses: u64,
    pub rasterizations: u64,
    pub cache_hits: u64,
    pub raster_bytes: usize,
    pub source_bytes: usize,
    pub icons: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RasterKey {
    pub digest: [u8; 32],
    pub width: u32,
    pub height: u32,
    pub color_mode: ColorMode,
}
#[derive(Clone, Debug)]
pub struct RasterizedIcon {
    pub key: RasterKey,
    pub pixels: Arc<[u8]>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SourceKey {
    digest: [u8; 32],
    kind: SourceKind,
}
struct NormalizedSource {
    key: SourceKey,
    doc: Document,
    bytes: Arc<[u8]>,
    cost: usize,
}
struct Source {
    normalized: Arc<NormalizedSource>,
    logical_size: u16,
}
struct Entry {
    descriptor: IconDescriptor,
    sources: Vec<Source>,
}

/// One authoritative source registry; GPU bindings are deliberately outside this crate.
pub struct IconRegistry {
    limits: RegistryLimits,
    entries: BTreeMap<IconRef, Entry>,
    aliases: BTreeMap<IconRef, IconRef>,
    packages: BTreeMap<String, u64>,
    revision: u64,
    stats: IconStats,
    normalized: HashMap<SourceKey, Arc<NormalizedSource>>,
    cache: HashMap<RasterKey, Arc<RasterizedIcon>>,
    lru: VecDeque<RasterKey>,
}
impl Default for IconRegistry {
    fn default() -> Self {
        Self::new(RegistryLimits::default())
    }
}
impl IconRegistry {
    pub fn new(limits: RegistryLimits) -> Self {
        Self {
            limits,
            entries: BTreeMap::new(),
            aliases: BTreeMap::new(),
            packages: BTreeMap::new(),
            revision: 0,
            stats: IconStats::default(),
            normalized: HashMap::new(),
            cache: HashMap::new(),
            lru: VecDeque::new(),
        }
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn package_revision(&self, namespace: &str) -> Option<u64> {
        self.packages.get(namespace).copied()
    }
    pub fn stats(&self) -> IconStats {
        self.stats
    }
    pub fn list(&self) -> impl Iterator<Item = &IconDescriptor> {
        self.entries.values().map(|e| &e.descriptor)
    }
    pub fn search(&self, query: &str, category: Option<&str>) -> Vec<&IconDescriptor> {
        let q = query.to_lowercase();
        self.list()
            .filter(|d| {
                category.is_none_or(|c| c == d.category)
                    && (d.key.as_str().contains(&q)
                        || d.description.to_lowercase().contains(&q)
                        || d.tags.iter().any(|t| t.to_lowercase().contains(&q)))
            })
            .collect()
    }
    fn resolve(&self, key: &IconRef) -> Result<&Entry, IconError> {
        let resolved = self.aliases.get(key).unwrap_or(key);
        self.entries
            .get(resolved)
            .ok_or_else(|| IconError::Missing(key.to_string()))
    }
    pub fn get(&self, key: &IconRef) -> Option<&IconDescriptor> {
        self.resolve(key).ok().map(|e| &e.descriptor)
    }
    /// Returns the normalized design source, independent of optical UI size variants.
    /// The returned Arc pins this revision; replacing a pack cannot mutate old frames.
    pub fn vector_source(
        &self,
        key: &IconRef,
    ) -> Result<(Arc<cell_graphics::svg::SvgDocument>, ColorMode), IconError> {
        let entry = self.resolve(key)?;
        let source = entry
            .sources
            .iter()
            .find(|s| s.logical_size == 0)
            .unwrap_or(&entry.sources[0]);
        match &source.normalized.doc {
            Document::Svg(doc) => Ok((doc.clone(), entry.descriptor.color_mode)),
            Document::Png(_) => Err(IconError::Unsupported("NoVectorRepresentation".into())),
        }
    }

    pub fn register_pack(&mut self, pack: IconPack) -> Result<u64, IconError> {
        if self.packages.contains_key(&pack.namespace) {
            return Err(IconError::Duplicate(pack.namespace));
        }
        self.commit_pack(pack, None)
    }
    pub fn replace_pack(
        &mut self,
        pack: IconPack,
        expected_revision: u64,
    ) -> Result<u64, IconError> {
        if self.package_revision(&pack.namespace) != Some(expected_revision) {
            return Err(IconError::StaleRevision);
        }
        self.commit_pack(pack, Some(expected_revision))
    }
    fn commit_pack(&mut self, pack: IconPack, replacing: Option<u64>) -> Result<u64, IconError> {
        if pack.namespace.contains('/') {
            return Err(IconError::Invalid("package namespace".into()));
        }
        IconRef::parse(format!("{}/check", pack.namespace))?;
        let prefix = format!("{}/", pack.namespace);
        let old_count = self
            .entries
            .keys()
            .filter(|k| k.as_str().starts_with(&prefix))
            .count();
        let old_alias_count = self
            .aliases
            .keys()
            .filter(|k| k.as_str().starts_with(&prefix))
            .count();
        let count = (self.entries.len() - old_count)
            .saturating_add(self.aliases.len() - old_alias_count)
            .saturating_add(pack.icons.len())
            .saturating_add(pack.aliases.len());
        if count > self.limits.max_icons
            || self
                .packages
                .len()
                .saturating_add(usize::from(replacing.is_none()))
                > self.limits.max_icons
        {
            return Err(IconError::Budget("icon/package count".into()));
        }
        // Stage only live sources. Replacement may reuse its old source, but removed
        // sources must neither occupy the new budget nor remain permanently cached.
        let mut normalized = HashMap::new();
        for (key, entry) in &self.entries {
            if !key.as_str().starts_with(&prefix) {
                for source in &entry.sources {
                    normalized
                        .entry(source.normalized.key)
                        .or_insert_with(|| source.normalized.clone());
                }
            }
        }
        let mut total: usize = normalized.values().map(|s| s.cost).sum();
        let mut pending = BTreeMap::new();
        let mut parses = 0;
        for mut descriptor in pack.icons {
            let key = descriptor.key.clone();
            if !key.as_str().starts_with(&prefix)
                || descriptor.default_size == 0
                || descriptor.default_size > 512
                || descriptor.license.is_empty()
            {
                return Err(IconError::Invalid(format!("descriptor {key}")));
            }
            if pending.contains_key(&key)
                || (replacing.is_none() && self.entries.contains_key(&key))
            {
                return Err(IconError::Duplicate(key.to_string()));
            }
            let mut sources = Vec::new();
            let mut variant_sizes = std::collections::HashSet::new();
            let base_kind = descriptor.source.kind;
            for (source, logical_size) in std::iter::once((&mut descriptor.source, 0)).chain(
                descriptor
                    .variants
                    .iter_mut()
                    .map(|v| (&mut v.source, v.logical_size)),
            ) {
                if logical_size > 512 || !variant_sizes.insert(logical_size) {
                    return Err(IconError::Invalid("variant size".into()));
                }
                if source.kind != base_kind {
                    return Err(IconError::Invalid("mixed SVG/PNG variants".into()));
                }
                if source.bytes.len() > 1024 * 1024 {
                    return Err(IconError::Budget("source exceeds 1 MiB".into()));
                }
                let source_key = SourceKey {
                    digest: Sha256::digest(&source.bytes).into(),
                    kind: source.kind,
                };
                let shared = if let Some(existing) = normalized.get(&source_key) {
                    existing.clone()
                } else {
                    let available = self.limits.source_bytes.saturating_sub(total);
                    let shared = if let Some(existing) = self.normalized.get(&source_key) {
                        if existing.cost > available {
                            return Err(IconError::Budget("normalized sources".into()));
                        }
                        existing.clone()
                    } else {
                        let doc = raster::parse(source, available)?;
                        let cost = doc.cost(source.bytes.len());
                        parses += 1;
                        Arc::new(NormalizedSource {
                            key: source_key,
                            doc,
                            bytes: source.bytes.clone(),
                            cost,
                        })
                    };
                    total += shared.cost;
                    normalized.insert(source_key, shared.clone());
                    shared
                };
                // Validation belongs to each descriptor, even when its source was
                // normalized for another key or color mode earlier.
                shared.doc.validate(
                    descriptor.color_mode,
                    if logical_size == 0 {
                        descriptor.expected_view_box
                    } else {
                        None
                    },
                )?;
                source.bytes = shared.bytes.clone();
                sources.push(Source {
                    normalized: shared,
                    logical_size,
                });
            }
            pending.insert(
                key,
                Entry {
                    descriptor,
                    sources,
                },
            );
        }
        let mut aliases = BTreeMap::new();
        for (a, b) in pack.aliases {
            if !a.as_str().starts_with(&prefix)
                || !b.as_str().starts_with(&prefix)
                || pending.contains_key(&a)
                || aliases.insert(a.clone(), b).is_some()
            {
                return Err(IconError::Invalid(format!("alias {a}")));
            }
        }
        let mut resolved = BTreeMap::new();
        for alias in aliases.keys() {
            let mut key = alias;
            let mut visited = std::collections::HashSet::new();
            while let Some(next) = aliases.get(key) {
                if !visited.insert(key) || visited.len() > 16 {
                    return Err(IconError::Invalid("alias cycle/depth".into()));
                }
                key = next;
            }
            if !pending.contains_key(key) {
                return Err(IconError::Missing(key.to_string()));
            }
            resolved.insert(alias.clone(), key.clone());
        }
        // All fallible work precedes mutation. Existing successful packages survive any error.
        self.entries.retain(|k, _| !k.as_str().starts_with(&prefix));
        self.aliases.retain(|k, _| !k.as_str().starts_with(&prefix));
        self.entries.extend(pending);
        self.aliases.extend(resolved);
        self.revision += 1;
        self.normalized = normalized;
        self.packages.insert(pack.namespace, self.revision);
        self.stats.parses += parses;
        self.stats.source_bytes = total;
        self.stats.icons = self.entries.len();
        Ok(self.revision)
    }
    fn select(
        &self,
        key: &IconRef,
        width: u32,
        height: u32,
        logical_size: u16,
    ) -> Result<&Source, IconError> {
        let e = self.resolve(key)?;
        if matches!(e.sources[0].normalized.doc, Document::Svg { .. }) {
            return Ok(e
                .sources
                .iter()
                .find(|s| s.logical_size == logical_size)
                .unwrap_or(&e.sources[0]));
        }
        Ok(e.sources
            .iter()
            .filter(|s| {
                let (w, h) = s.normalized.doc.size();
                w >= width && h >= height
            })
            .min_by_key(|s| {
                let (w, h) = s.normalized.doc.size();
                u64::from(w) * u64::from(h)
            })
            .unwrap_or_else(|| {
                e.sources
                    .iter()
                    .max_by_key(|s| {
                        let (w, h) = s.normalized.doc.size();
                        u64::from(w) * u64::from(h)
                    })
                    .unwrap()
            }))
    }
    pub fn raster_key(
        &self,
        key: &IconRef,
        width: u32,
        height: u32,
        logical_size: u16,
    ) -> Result<RasterKey, IconError> {
        if width == 0
            || height == 0
            || width > self.limits.max_dimension.min(512)
            || height > self.limits.max_dimension.min(512)
        {
            return Err(IconError::Budget("raster dimensions".into()));
        }
        let source = self.select(key, width, height, logical_size)?;
        Ok(RasterKey {
            digest: source.normalized.key.digest,
            width,
            height,
            color_mode: self.resolve(key)?.descriptor.color_mode,
        })
    }
    pub fn prepare_raster(
        &mut self,
        key: &IconRef,
        width: u32,
        height: u32,
        logical_size: u16,
    ) -> Result<Arc<RasterizedIcon>, IconError> {
        let raster_key = self.raster_key(key, width, height, logical_size)?;
        if let Some(result) = self.cache.get(&raster_key) {
            self.stats.cache_hits += 1;
            self.lru.retain(|k| *k != raster_key);
            self.lru.push_back(raster_key);
            return Ok(result.clone());
        }
        let bytes = (width as usize) * (height as usize) * 4;
        if bytes > self.limits.raster_bytes {
            return Err(IconError::Budget("CPU raster cache".into()));
        }
        let pixels = raster::render(
            &self
                .select(key, width, height, logical_size)?
                .normalized
                .doc,
            width,
            height,
            raster_key.color_mode,
        )?;
        while self.stats.raster_bytes.saturating_add(bytes) > self.limits.raster_bytes
            || self.cache.len() >= MAX_RASTER_CACHE_ENTRIES
        {
            if let Some(old) = self.lru.pop_front() {
                if let Some(old) = self.cache.remove(&old) {
                    self.stats.raster_bytes -= old.pixels.len();
                }
            } else {
                break;
            }
        }
        let result = Arc::new(RasterizedIcon {
            key: raster_key,
            pixels: pixels.into(),
        });
        self.stats.rasterizations += 1;
        self.stats.raster_bytes += bytes;
        self.lru.push_back(raster_key);
        self.cache.insert(raster_key, result.clone());
        Ok(result)
    }
}
