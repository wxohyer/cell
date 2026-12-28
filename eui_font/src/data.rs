//! 不可变字体源与不展开轮廓的覆盖查询，和轮廓解析分离。
use super::FontLoadError;
use skrifa::{FontRef, MetadataProvider, raw::TableProvider};
use std::sync::Arc;

/// 字体字节的来源所有权：静态资源、共享应用字节或按需访问的系统数据库映射。
pub(super) enum FaceBytes {
    #[allow(dead_code)]
    Static(&'static [u8]),
    Application(Arc<[u8]>),
    #[cfg(not(target_arch = "wasm32"))]
    System {
        database: Arc<fontdb::Database>,
        id: fontdb::ID,
        stamp: Option<FileStamp>,
    },
    #[cfg(not(target_arch = "wasm32"))]
    ExternalFile {
        path: std::path::PathBuf,
        expected_sha256: Option<[u8; 32]>,
        hint_compat_loopcall: bool,
        loaded: Arc<std::sync::OnceLock<Result<Arc<[u8]>, FontLoadError>>>,
    },
}

/// 具有稳定 UUID 和集合索引的不可变字体面来源；别名共享同一身份，不缓存展开轮廓。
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

    /// 惰性登记外部后备字体：启动阶段零磁盘 I/O，首次真正命中时再校验读取。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_lazy_external(
        path: std::path::PathBuf,
        collection_index: u32,
        expected_sha256: Option<[u8; 32]>,
        hint_compat_loopcall: bool,
    ) -> Arc<Self> {
        Arc::new(Self {
            key: uuid::Uuid::new_v4(),
            collection_index,
            bytes: FaceBytes::ExternalFile {
                path,
                expected_sha256,
                hint_compat_loopcall,
                loaded: Arc::new(std::sync::OnceLock::new()),
            },
        })
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub fn is_external_loaded(&self) -> bool {
        matches!(&self.bytes, FaceBytes::ExternalFile { loaded, .. } if loaded.get().is_some())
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
                let check_stamp = |stamp: &Option<FileStamp>| -> Result<(), FontLoadError> {
                    let Some(stamp) = stamp else {
                        return Ok(());
                    };
                    if CHECKED_SYSTEM_FONTS.with(|slot| {
                        slot.borrow()
                            .as_ref()
                            .is_some_and(|set| set.contains(&stamp.path))
                    }) {
                        return Ok(());
                    }
                    stamp.check()?;
                    CHECKED_SYSTEM_FONTS.with(|slot| {
                        if let Some(set) = slot.borrow_mut().as_mut() {
                            set.insert(stamp.path.clone());
                        }
                    });
                    Ok(())
                };
                check_stamp(stamp)?;
                // fontdb 拥有平台文件映射适配器。
                // 不得为每个字体面复制整个 TTC，也不再将映射字节保存在第二份永久 CPU 缓存中。
                let result = database
                    .with_face_data(*id, |bytes, _| action(bytes))
                    .ok_or(FontLoadError::Invalid("system font data is unavailable"))?;
                check_stamp(stamp)?;
                result
            }
            #[cfg(not(target_arch = "wasm32"))]
            FaceBytes::ExternalFile {
                path,
                expected_sha256,
                loaded,
                ..
            } => {
                let entry = loaded.get_or_init(|| {
                    let raw = cell_content::read_bounded_file(path, cell_content::MAX_FONT_BYTES)
                        .map_err(|_| FontLoadError::Invalid("external fallback font file is unavailable"))?;
                    if let Some(expected) = expected_sha256 {
                        if &cell_content::sha256_digest(&raw) != expected {
                            return Err(FontLoadError::Invalid("external fallback font sha256 mismatch"));
                        }
                    }
                    validate_metadata(&raw, self.collection_index)?;
                    Ok(Arc::from(raw))
                });
                let bytes = match entry {
                    Ok(bytes) => bytes,
                    Err(error) => return Err(*error),
                };
                action(bytes)
            }
        }
    }

    /// 使用与整形/轮廓元数据相同的 Skrifa charmap，不准备轮廓。
    /// 不得扫描全部 cmap 子表并接受互相矛盾的映射。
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
    #[cfg(feature = "math-formula")]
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
                FaceBytes::System { .. } | FaceBytes::ExternalFile { .. } => false,
            }
    }
    /// 不同 TTC 字体面身份复用不可变原始字节。
    /// 调用者仍创建并校验独立 FaceData UUID/index；系统映射不变为应用字节拥有者，
    /// 此比较也不打开系统数据。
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

/// 仅供测试的 TTC，由未改动的 Inter/Mono sfnt 表组装。
/// 集合表偏移为绝对偏移，head.checkSumAdjustment 按 TTC 要求设为零。
#[cfg(test)]
pub(super) fn test_two_face_collection() -> Vec<u8> {
    let fonts: [&[u8]; 2] = [
        include_bytes!("../../cell_content/runtime/fonts/inter/Inter-Regular.ttf"),
        include_bytes!("../../cell_content/runtime/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"),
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

/// 校验必需元数据，不展开字体面，也不构造 hint/整形数据。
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

/// 系统字体文件的身份/元数据戳，在来源访问前后检测映射期间的文件变化。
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
    // 普通管理器复用同一发现数据库；各自独立的本地 FontId 注册表共享源身份，
    // 包括同一 TTC 字体面的不同别名。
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

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static CHECKED_SYSTEM_FONTS: std::cell::RefCell<Option<std::collections::HashSet<std::path::PathBuf>>> =
        const { std::cell::RefCell::new(None) };
}

/// 在单次文本布局作用域内，同一系统字体路径只执行一次 `FileStamp::check`。
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn with_checked_system_fonts<R>(f: impl FnOnce() -> R) -> R {
    let was_active = CHECKED_SYSTEM_FONTS.with(|slot| {
        let mut borrow = slot.borrow_mut();
        if borrow.is_some() {
            true
        } else {
            *borrow = Some(std::collections::HashSet::new());
            false
        }
    });
    struct Guard(bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.0 {
                CHECKED_SYSTEM_FONTS.with(|slot| {
                    *slot.borrow_mut() = None;
                });
            }
        }
    }
    let _guard = Guard(was_active);
    f()
}

#[cfg(target_arch = "wasm32")]
pub(super) fn with_checked_system_fonts<R>(f: impl FnOnce() -> R) -> R {
    f()
}
