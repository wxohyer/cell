//! Immutable face sources and allocation-free coverage, separate from parsed outlines.
use super::FontLoadError;
use skrifa::{FontRef, MetadataProvider, raw::TableProvider};
use std::sync::Arc;

pub(super) enum FaceBytes {
    Static(&'static [u8]),
    Application(Arc<[u8]>),
    #[cfg(not(target_arch = "wasm32"))]
    System {
        database: Arc<fontdb::Database>,
        id: fontdb::ID,
        stamp: Option<FileStamp>,
    },
}

pub(super) struct FaceData {
    pub key: uuid::Uuid,
    pub collection_index: u32,
    pub bytes: FaceBytes,
}

impl FaceData {
    pub fn new(bytes: FaceBytes, collection_index: u32) -> Result<Arc<Self>, FontLoadError> {
        let source = Arc::new(Self {
            key: uuid::Uuid::new_v4(),
            bytes,
            collection_index,
        });
        source.with_bytes(|bytes| validate_metadata(bytes, collection_index).map(|_| ()))?;
        Ok(source)
    }

    pub fn with_bytes<T>(
        &self,
        action: impl FnOnce(&[u8]) -> Result<T, FontLoadError>,
    ) -> Result<T, FontLoadError> {
        match &self.bytes {
            FaceBytes::Static(bytes) => action(bytes),
            FaceBytes::Application(bytes) => action(bytes),
            #[cfg(not(target_arch = "wasm32"))]
            FaceBytes::System {
                database,
                id,
                stamp,
            } => {
                if let Some(stamp) = stamp {
                    stamp.check()?;
                }
                // fontdb owns its platform file mapping adapter. Do not duplicate a whole TTC
                // for each face, or keep mapped bytes in a second permanent CPU cache.
                let result = database
                    .with_face_data(*id, |bytes, _| action(bytes))
                    .ok_or(FontLoadError::Invalid("system font data is unavailable"))?;
                if let Some(stamp) = stamp {
                    stamp.check()?;
                }
                result
            }
        }
    }

    /// The exact Skrifa charmap selected by shaping/outline metadata, with no outline
    /// preparation. Do not scan all cmap subtables and accept conflicting mappings.
    pub fn covered(&self, characters: &[char]) -> Result<Vec<bool>, FontLoadError> {
        if characters.len() > super::backend::BackendLimits::default().glyphs {
            return Err(FontLoadError::AtlasCapacity);
        }
        self.with_bytes(|bytes| {
            let font = validate_metadata(bytes, self.collection_index)?;
            let cmap = font.charmap();
            let mut result = Vec::new();
            result
                .try_reserve_exact(characters.len())
                .map_err(|_| FontLoadError::Allocation)?;
            for &ch in characters {
                result.push(
                    super::backend::is_ignorable(ch)
                        || cmap.map(ch).is_some_and(|g| g.to_u32() != 0),
                );
            }
            Ok(result)
        })
    }
    pub fn covered_clusters(&self, clusters: &[&str]) -> Result<Vec<bool>, FontLoadError> {
        let limits = super::backend::BackendLimits::default();
        if clusters.len() > limits.glyphs
            || clusters
                .iter()
                .try_fold(0usize, |n, s| n.checked_add(s.len()))
                .is_none_or(|n| n > limits.text_bytes)
        {
            return Err(FontLoadError::AtlasCapacity);
        }
        self.with_bytes(|bytes| {
            let font = validate_metadata(bytes, self.collection_index)?;
            let cmap = font.charmap();
            let mut result = Vec::new();
            result
                .try_reserve_exact(clusters.len())
                .map_err(|_| FontLoadError::Allocation)?;
            for text in clusters {
                result.push(text.chars().all(|ch| {
                    super::backend::is_ignorable(ch)
                        || cmap.map(ch).is_some_and(|g| g.to_u32() != 0)
                }));
            }
            Ok(result)
        })
    }

    pub fn same_application(&self, bytes: &[u8], collection_index: u32) -> bool {
        self.collection_index == collection_index
            && match &self.bytes {
                FaceBytes::Static(existing) => *existing == bytes,
                FaceBytes::Application(existing) => existing.as_ref() == bytes,
                #[cfg(not(target_arch = "wasm32"))]
                FaceBytes::System { .. } => false,
            }
    }
    /// Reuse immutable raw bytes across different TTC face identities. The caller still
    /// creates/validates a distinct FaceData UUID/index; system mappings never become an
    /// application byte owner and this comparison does not open their data.
    pub fn shared_application_bytes(&self, bytes: &[u8]) -> Option<FaceBytes> {
        match &self.bytes {
            FaceBytes::Static(existing) if *existing == bytes => Some(FaceBytes::Static(*existing)),
            FaceBytes::Application(existing) if existing.as_ref() == bytes => {
                Some(FaceBytes::Application(existing.clone()))
            }
            _ => None,
        }
    }
}

/// Test-only TTC assembled from the existing unmodified Inter/Mono sfnt tables. Collection
/// table offsets are absolute, and head.checkSumAdjustment is zero as required for TTC.
#[cfg(test)]
pub(super) fn test_two_face_collection() -> Vec<u8> {
    let fonts: [&[u8]; 2] = [
        include_bytes!("../../assets/fonts/inter/Inter-Regular.ttf"),
        include_bytes!("../../assets/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"),
    ];
    let mut collection = vec![0u8; 20];
    collection[0..4].copy_from_slice(b"ttcf");
    collection[4..8].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    collection[8..12].copy_from_slice(&2u32.to_be_bytes());
    for (index, font) in fonts.iter().enumerate() {
        while collection.len() % 4 != 0 {
            collection.push(0);
        }
        let base = collection.len();
        collection[12 + index * 4..16 + index * 4]
            .copy_from_slice(&u32::try_from(base).unwrap().to_be_bytes());
        collection.extend_from_slice(font);
        assert!(font.len() >= 12);
        let count = u16::from_be_bytes(font[4..6].try_into().unwrap()) as usize;
        assert!(12 + count * 16 <= font.len());
        for record in 0..count {
            let entry = 12 + record * 16;
            let offset =
                u32::from_be_bytes(font[entry + 8..entry + 12].try_into().unwrap()) as usize;
            let len = u32::from_be_bytes(font[entry + 12..entry + 16].try_into().unwrap()) as usize;
            assert!(offset.checked_add(len).is_some_and(|end| end <= font.len()));
            let absolute = base.checked_add(offset).unwrap();
            collection[base + entry + 8..base + entry + 12]
                .copy_from_slice(&u32::try_from(absolute).unwrap().to_be_bytes());
            if &font[entry..entry + 4] == b"head" {
                assert!(len >= 12);
                collection[absolute + 8..absolute + 12].fill(0);
            }
        }
    }
    collection
}

#[cfg(test)]
mod shared_byte_tests {
    use super::*;
    #[test]
    fn distinct_collection_faces_share_one_application_byte_owner_and_retire_together() {
        let bytes: Arc<[u8]> = Arc::from(test_two_face_collection());
        let weak = Arc::downgrade(&bytes);
        let a = FaceData::new(FaceBytes::Application(bytes.clone()), 0).unwrap();
        let b = FaceData::new(a.shared_application_bytes(&bytes).unwrap(), 1).unwrap();
        assert_ne!(a.key, b.key);
        assert_ne!(a.collection_index, b.collection_index);
        let (FaceBytes::Application(a_bytes), FaceBytes::Application(b_bytes)) =
            (&a.bytes, &b.bytes)
        else {
            panic!("application byte ownership changed");
        };
        assert!(Arc::ptr_eq(a_bytes, b_bytes));
        let units = |face: &FaceData| {
            face.with_bytes(|bytes| {
                Ok(validate_metadata(bytes, face.collection_index)?
                    .head()
                    .unwrap()
                    .units_per_em())
            })
            .unwrap()
        };
        assert_ne!(
            units(&a),
            units(&b),
            "the fixture faces must actually read different sfnt metadata"
        );
        drop(bytes);
        drop(a);
        assert!(weak.upgrade().is_some());
        drop(b);
        assert!(weak.upgrade().is_none());
    }
    #[test]
    fn raw_owner_reuse_does_not_alias_a_distinct_face_or_accept_different_bytes() {
        let bytes = test_two_face_collection();
        let face = FaceData::new(FaceBytes::Application(Arc::from(bytes.clone())), 0).unwrap();
        assert!(face.same_application(&bytes, 0));
        assert!(!face.same_application(&bytes, 1));
        assert!(face.shared_application_bytes(&bytes).is_some());
        let mut changed = bytes;
        changed.push(0);
        assert!(face.shared_application_bytes(&changed).is_none());
    }
}

/// Validate mandatory metadata without expanding a face or constructing hint/shaper data.
fn validate_metadata(bytes: &[u8], index: u32) -> Result<FontRef<'_>, FontLoadError> {
    let font = FontRef::from_index(bytes, index)
        .map_err(|_| FontLoadError::Invalid("font metadata or collection index is invalid"))?;
    let head = font
        .head()
        .map_err(|_| FontLoadError::Invalid("head table"))?;
    let maxp = font
        .maxp()
        .map_err(|_| FontLoadError::Invalid("maxp table"))?;
    if head.units_per_em() == 0 || maxp.num_glyphs() == 0 {
        return Err(FontLoadError::Invalid("empty font metrics"));
    }
    font.hhea()
        .map_err(|_| FontLoadError::Invalid("hhea table"))?;
    font.hmtx()
        .map_err(|_| FontLoadError::Invalid("hmtx table"))?;
    font.cmap()
        .map_err(|_| FontLoadError::Invalid("cmap table"))?;
    Ok(font)
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, PartialEq, Eq)]
pub(super) struct FileStamp {
    path: std::path::PathBuf,
    length: u64,
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    device_inode: (u64, u64),
}

#[cfg(not(target_arch = "wasm32"))]
impl FileStamp {
    fn read(path: &std::path::Path) -> Result<Self, FontLoadError> {
        let metadata = std::fs::metadata(path)
            .map_err(|_| FontLoadError::Invalid("system font file is unavailable"))?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            path: path.to_owned(),
            length: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            device_inode: (metadata.dev(), metadata.ino()),
        })
    }
    fn check(&self) -> Result<(), FontLoadError> {
        if Self::read(&self.path)? == *self {
            Ok(())
        } else {
            Err(FontLoadError::Invalid(
                "system font source changed; recreate its catalog",
            ))
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn system_data(
    database: Arc<fontdb::Database>,
    id: fontdb::ID,
) -> Result<Arc<FaceData>, FontLoadError> {
    // All normal managers use the same discovered database. Share the source identity across
    // their independent local FontId registries, including different aliases of one TTC face.
    type Sources = std::collections::HashMap<(usize, fontdb::ID), std::sync::Weak<FaceData>>;
    static SOURCES: std::sync::OnceLock<std::sync::Mutex<Sources>> = std::sync::OnceLock::new();
    let sources = SOURCES.get_or_init(|| std::sync::Mutex::new(Sources::new()));
    let key = (Arc::as_ptr(&database) as usize, id);
    {
        let mut cache = sources
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.retain(|_, source| source.strong_count() != 0);
        if let Some(source) = cache.get(&key).and_then(std::sync::Weak::upgrade) {
            return Ok(source);
        }
    }
    let (source, index) = database
        .face_source(id)
        .ok_or(FontLoadError::Invalid("system font face is unavailable"))?;
    let stamp = match source {
        fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => {
            Some(FileStamp::read(&path)?)
        }
        fontdb::Source::Binary(_) => None,
    };
    let source = FaceData::new(
        FaceBytes::System {
            database,
            id,
            stamp,
        },
        index,
    )?;
    let mut cache = sources
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(existing) = cache.get(&key).and_then(std::sync::Weak::upgrade) {
        return Ok(existing);
    }
    cache.insert(key, Arc::downgrade(&source));
    Ok(source)
}
