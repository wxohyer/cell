//! Immutable face sources and allocation-free coverage, separate from parsed outlines.
use super::FontLoadError;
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
        source.with_bytes(|bytes| {
            ttf_parser::Face::parse(bytes, collection_index)
                .map(|_| ())
                .map_err(|_| FontLoadError::Invalid("font metadata or collection index is invalid"))
        })?;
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

    /// Matches fontdue's nonzero cmap mappings without compiling any glyph outlines.
    /// The callback consumes all requested characters while the source mapping is open once.
    pub fn covered(&self, characters: &[char]) -> Result<Vec<bool>, FontLoadError> {
        self.with_bytes(|bytes| {
            let face = ttf_parser::Face::parse(bytes, self.collection_index)
                .map_err(|_| FontLoadError::Invalid("font metadata is no longer valid"))?;
            Ok(characters
                .iter()
                .map(|character| {
                    face.tables().cmap.is_some_and(|table| {
                        table.subtables.into_iter().any(|subtable| {
                            subtable
                                .glyph_index(*character as u32)
                                .is_some_and(|glyph| glyph.0 != 0)
                        })
                    })
                })
                .collect())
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
