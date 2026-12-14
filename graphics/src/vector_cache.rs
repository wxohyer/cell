//! Bounded source-coordinate geometry cache. Translation and tint are not keys.
use crate::svg::{SvgDocument, SvgError, VectorGeometry};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

#[derive(Clone, Copy, Debug, Default)]
pub struct VectorCacheStats {
    pub hits: u64,
    pub tessellations: u64,
    pub bytes: usize,
}
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Key {
    source: usize,
    lod: i32,
    symbolic: bool,
}
// Weak keeps the identity allocation stable without retaining an obsolete parsed SVG tree.
struct Entry {
    _source: Weak<SvgDocument>,
    geometry: Arc<VectorGeometry>,
    used: u64,
}
pub struct VectorCache {
    entries: HashMap<Key, Entry>,
    max_bytes: usize,
    clock: u64,
    stats: VectorCacheStats,
}
impl VectorCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            max_bytes,
            clock: 0,
            stats: VectorCacheStats::default(),
        }
    }
    pub fn stats(&self) -> VectorCacheStats {
        self.stats
    }
    pub fn prepare(
        &mut self,
        doc: &Arc<SvgDocument>,
        device_scale: f32,
        symbolic: bool,
    ) -> Result<Arc<VectorGeometry>, SvgError> {
        if !device_scale.is_finite() || device_scale <= 0.0 || device_scale > 16384.0 {
            return Err(SvgError::Invalid("device scale".into()));
        }
        let lod = device_scale.log2().ceil() as i32;
        let key = Key {
            source: Arc::as_ptr(doc) as usize,
            lod,
            symbolic,
        };
        self.clock = self.clock.saturating_add(1);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.used = self.clock;
            self.stats.hits += 1;
            return Ok(entry.geometry.clone());
        }
        let geometry = Arc::new(doc.tessellate(0.25 / 2.0_f32.powi(lod), symbolic)?);
        self.stats.tessellations += 1;
        let bytes = geometry.byte_len();
        if bytes > self.max_bytes {
            return Err(SvgError::Budget("vector cache entry".into()));
        }
        self.make_room(bytes)?;
        self.stats.bytes += bytes;
        self.entries.insert(
            key,
            Entry {
                _source: Arc::downgrade(doc),
                geometry: geometry.clone(),
                used: self.clock,
            },
        );
        Ok(geometry)
    }
    fn make_room(&mut self, bytes: usize) -> Result<(), SvgError> {
        const MAX_ENTRIES: usize = 256;
        let needed_bytes = self.stats.bytes.saturating_sub(self.max_bytes - bytes);
        let needed_entries = (self.entries.len() + 1).saturating_sub(MAX_ENTRIES);
        if needed_bytes == 0 && needed_entries == 0 {
            return Ok(());
        }
        // Select victims without mutating the cache. If pinned geometry makes
        // admission impossible, a failed miss must not destroy valid hits.
        let mut candidates: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, entry)| Arc::strong_count(&entry.geometry) == 1)
            .map(|(key, entry)| (*key, entry.used, entry.geometry.byte_len()))
            .collect();
        candidates.sort_unstable_by_key(|candidate| candidate.1);
        let mut freed = 0;
        let mut cut = 0;
        for (_, _, bytes) in &candidates {
            freed += bytes;
            cut += 1;
            if freed >= needed_bytes && cut >= needed_entries {
                break;
            }
        }
        if freed < needed_bytes || cut < needed_entries {
            return Err(SvgError::Budget(
                "vector cache pinned by active frames".into(),
            ));
        }
        for (key, _, _) in &candidates[..cut] {
            self.entries.remove(key);
        }
        self.stats.bytes -= freed;
        Ok(())
    }
    pub fn clear_unused(&mut self) {
        self.entries
            .retain(|_, e| Arc::strong_count(&e.geometry) > 1);
        self.stats.bytes = self.entries.values().map(|e| e.geometry.byte_len()).sum();
    }
}
impl Default for VectorCache {
    fn default() -> Self {
        Self::new(32 * 1024 * 1024)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn doc() -> Arc<SvgDocument> {
        Arc::new(
            SvgDocument::parse(
                br#"<svg viewBox="0 0 24 24"><path d="M0 0H24V24H0Z"/></svg>"#,
                65536,
            )
            .unwrap(),
        )
    }
    #[test]
    fn scale_bin_shares_geometry_and_pins_are_counted() {
        let doc = doc();
        let mut cache = VectorCache::new(1024);
        let a = cache.prepare(&doc, 1.1, false).unwrap();
        let b = cache.prepare(&doc, 1.9, false).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(cache.stats.hits, 1);
        cache.clear_unused();
        assert_eq!(cache.stats.bytes, a.byte_len());
        drop(a);
        drop(b);
        cache.clear_unused();
        assert_eq!(cache.stats.bytes, 0);
    }
    #[test]
    fn pinned_budget_failure_does_not_evict_successful_geometry() {
        let doc = doc();
        let mut cache = VectorCache::new(100);
        let a = cache.prepare(&doc, 1., false).unwrap();
        assert!(matches!(
            cache.prepare(&doc, 2., false),
            Err(SvgError::Budget(_))
        ));
        assert!(Arc::ptr_eq(&a, &cache.prepare(&doc, 1., false).unwrap()));
    }

    #[test]
    fn failed_multi_entry_admission_preserves_an_unpinned_hit() {
        let small = doc();
        let big = Arc::new(SvgDocument::parse(
            br#"<svg viewBox="0 0 24 24"><path d="M0 0H10V20H0Z"/><path d="M14 0H24V20H14Z"/></svg>"#,
            65536,
        ).unwrap());
        let bytes = small.tessellate(0.25, false).unwrap().byte_len();
        assert_eq!(big.tessellate(0.25, false).unwrap().byte_len(), bytes * 2);
        let mut cache = VectorCache::new(bytes * 2);
        let pinned = cache.prepare(&small, 1., false).unwrap();
        let free = Arc::downgrade(&cache.prepare(&small, 2., false).unwrap());

        assert!(matches!(
            cache.prepare(&big, 1., false),
            Err(SvgError::Budget(_))
        ));
        assert_eq!(cache.stats().bytes, bytes * 2);
        let cached = free
            .upgrade()
            .expect("failed admission must preserve the unpinned entry");
        assert!(Arc::ptr_eq(
            &cached,
            &cache.prepare(&small, 2., false).unwrap()
        ));
        drop(cached);
        drop(pinned);
        assert!(cache.prepare(&big, 1., false).is_ok());
        assert!(free.upgrade().is_none());
        assert_eq!(cache.stats().bytes, bytes * 2);
    }
    #[test]
    fn cache_does_not_retain_obsolete_normalized_source() {
        let source = doc();
        let weak = Arc::downgrade(&source);
        let mut cache = VectorCache::new(1024);
        let geometry = cache.prepare(&source, 1.0, false).unwrap();
        drop(source);
        assert!(weak.upgrade().is_none());
        assert!(!geometry.indices.is_empty());
        assert_eq!(cache.stats.bytes, geometry.byte_len());
    }
}
