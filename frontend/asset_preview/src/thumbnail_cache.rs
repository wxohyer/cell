//! 尽力缓存派生缩略图字节，不属于 ProjectSession 作者状态。
//! 调用方提供当前已授权 Catalog 后才接受读取结果。
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicU64, Ordering},
};

use cell_storage::{AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath};
use db::{AssetId, AssetRevisionId, ProjectId, ResourceCatalog};
use scene_editor::AssetResourceSnapshot;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    asset_thumbnail::{THUMBNAIL_EDGE, THUMBNAIL_PROFILE, ThumbnailRequestKey},
    image_decode::ImageRaster,
};

pub const THUMBNAIL_CACHE_SCHEMA_VERSION: u32 = 1;
const VERSION: u32 = THUMBNAIL_CACHE_SCHEMA_VERSION;
const INDEX_SCHEMA_ID: &str = "cell.thumbnail_index";
const OBJECT_SCHEMA_ID: &str = "cell.thumbnail_object";
const GENERATOR: u32 = 2;
const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_DEPENDENCIES: usize = 256;
static WRITES: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 派生缩略图缓存的项目、资产修订及生成 profile 身份。
pub struct ThumbnailIdentity {
    pub project: ProjectId,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub profile: u32,
}
/// Exact source of derived pixels. A floating reference also follows its asset's head.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ThumbnailDependency {
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub follows_head: bool,
}

impl ThumbnailDependency {
    pub fn matches(&self, catalog: &ResourceCatalog) -> bool {
        catalog.assets.get(&self.asset).is_some_and(|entry| {
            entry.id == self.asset
                && (!self.follows_head || entry.current_revision == Some(self.revision))
        }) && catalog
            .revisions
            .get(&self.revision)
            .is_some_and(|entry| entry.id == self.revision && entry.asset_id == self.asset)
    }
}

pub type ThumbnailDependencies = BTreeSet<ThumbnailDependency>;

pub fn snapshot_dependencies(snapshot: &AssetResourceSnapshot) -> ThumbnailDependencies {
    snapshot
        .models
        .keys()
        .chain(snapshot.materials.keys())
        .chain(snapshot.textures.keys())
        .chain(snapshot.effects.keys())
        .filter(|version| **version != snapshot.root)
        .map(|version| ThumbnailDependency {
            asset: version.asset,
            revision: version.revision,
            follows_head: snapshot.current_versions.get(&version.asset) == Some(version),
        })
        .collect()
}

/// 缓存命中的像素及精确依赖清单，仍须调用方复核当前资格。
pub struct ThumbnailCacheHit {
    pub raster: ImageRaster,
    pub dependencies: ThumbnailDependencies,
}
impl From<&ThumbnailRequestKey> for ThumbnailIdentity {
    fn from(key: &ThumbnailRequestKey) -> Self {
        Self {
            project: key.project,
            asset: key.asset,
            revision: key.revision,
            profile: key.profile,
        }
    }
}

#[derive(Clone, Copy)]
/// 缩略图派生磁盘缓存的字节与条目上限，不扩大作者资源预算。
pub struct CacheLimits {
    pub max_bytes: u64,
    pub max_entries: usize,
}
impl CacheLimits {
    pub const NATIVE: Self = Self {
        max_bytes: 512 * 1024 * 1024,
        max_entries: 20_000,
    };
    pub const WEB: Self = Self {
        max_bytes: 128 * 1024 * 1024,
        max_entries: 5_000,
    };
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// 派生缩略图索引 wire 数据，记录格式、身份和对象位置。
struct Index {
    schema_id: String,
    version: u32,
    generator: u32,
    project: String,
    asset: String,
    revision: String,
    profile: u32,
    dependencies: ThumbnailDependencies,
    content_key: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// 派生缩略图像素对象头，记录格式、尺寸、内容键和像素 hash。
struct ObjectHeader {
    schema_id: String,
    version: u32,
    content_key: String,
    width: u32,
    height: u32,
    pixel_hash: String,
}
fn digest(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn index_path(key: ThumbnailIdentity) -> Result<VirtualPath, StorageError> {
    let name = digest(format!(
        "cell.thumbnail.index.v1:{}:{}:{}:{}",
        key.project, key.asset, key.revision, key.profile
    ));
    VirtualPath::new(
        StorageScheme::Cache,
        format!("thumbnails/v1/index/{name}.json"),
    )
}
fn object_path(key: &str) -> Result<VirtualPath, StorageError> {
    VirtualPath::new(
        StorageScheme::Cache,
        format!("thumbnails/v1/objects/{key}.cthumb"),
    )
}
fn invalid(operation: &'static str, message: impl ToString) -> StorageError {
    StorageError::Io {
        operation,
        message: message.to_string(),
    }
}
fn content_key(identity: ThumbnailIdentity, dependencies: &ThumbnailDependencies) -> String {
    let mut value = format!(
        "cell.thumbnail.rgba.v1:{}:{}:{}:{}:{}:{}",
        VERSION, GENERATOR, identity.project, identity.asset, identity.revision, identity.profile
    );
    for dep in dependencies {
        use std::fmt::Write;
        write!(
            value,
            ":{}={}:{}",
            dep.asset, dep.revision, dep.follows_head
        )
        .unwrap();
    }
    digest(value)
}
fn validated_raster(width: u32, height: u32, bytes: Vec<u8>) -> Option<ImageRaster> {
    (width == THUMBNAIL_EDGE
        && height == THUMBNAIL_EDGE
        && bytes.len() == (THUMBNAIL_EDGE * THUMBNAIL_EDGE * 4) as usize)
        .then(|| ImageRaster {
            pixels: bytes.into(),
            width,
            height,
        })
}

/// 热命中只读小索引及一张派生图，不读模型/纹理载荷。
/// 返回像素前校验每个依赖的精确版本与授权目录归属，浮动依赖还需匹配当前 head。
pub async fn load<S: AsyncStorage + ?Sized>(
    store: &S,
    identity: ThumbnailIdentity,
    catalog: &ResourceCatalog,
    context: &OperationContext,
) -> Result<Option<ThumbnailCacheHit>, StorageError> {
    if identity.profile != THUMBNAIL_PROFILE || catalog.project_id != identity.project {
        return Ok(None);
    }
    let Some(root) = catalog.assets.get(&identity.asset) else {
        return Ok(None);
    };
    if root.id != identity.asset
        || root.current_revision != Some(identity.revision)
        || catalog
            .revisions
            .get(&identity.revision)
            .is_none_or(|revision| {
                revision.id != identity.revision || revision.asset_id != identity.asset
            })
    {
        return Ok(None);
    }
    let path = index_path(identity)?;
    let index_bytes = match store.read_async(&path, context).await {
        Ok(bytes) => bytes,
        Err(StorageError::NotFound(_)) => return Ok(None),
        Err(error) => return Err(error),
    };
    if index_bytes.len() > MAX_FILE_BYTES {
        return Ok(None);
    }
    let Ok(index) = serde_json::from_slice::<Index>(&index_bytes) else {
        return Ok(None);
    };
    if index.schema_id != INDEX_SCHEMA_ID
        || index.version != VERSION
        || index.generator != GENERATOR
        || index.project != identity.project.to_string()
        || index.asset != identity.asset.to_string()
        || index.revision != identity.revision.to_string()
        || index.profile != identity.profile
        || index.dependencies.len() > MAX_DEPENDENCIES
        || index.content_key != content_key(identity, &index.dependencies)
    {
        return Ok(None);
    }
    if !index
        .dependencies
        .iter()
        .all(|dependency| dependency.matches(catalog))
    {
        return Ok(None);
    }
    let dependencies = index.dependencies;
    let path = object_path(&index.content_key)?;
    let bytes = match store.read_async(&path, context).await {
        Ok(bytes) => bytes,
        Err(StorageError::NotFound(_)) => return Ok(None),
        Err(error) => return Err(error),
    };
    if bytes.len() > MAX_FILE_BYTES || bytes.len() < 4 {
        return Ok(None);
    }
    let len = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
    if len > 16 * 1024 || bytes.len() < 4 + len {
        return Ok(None);
    }
    let Ok(header) = serde_json::from_slice::<ObjectHeader>(&bytes[4..4 + len]) else {
        return Ok(None);
    };
    let pixels = &bytes[4 + len..];
    if header.schema_id != OBJECT_SCHEMA_ID
        || header.version != VERSION
        || header.content_key != index.content_key
        || header.pixel_hash != digest(pixels)
    {
        return Ok(None);
    }
    Ok(
        validated_raster(header.width, header.height, pixels.to_vec()).map(|raster| {
            ThumbnailCacheHit {
                raster,
                dependencies,
            }
        }),
    )
}

/// 先写对象再发布索引；两步之间崩溃只留下孤立派生对象，
/// 不会产生指向不完整像素的有效索引。
pub async fn save<S: AsyncStorage + ?Sized>(
    store: &S,
    identity: ThumbnailIdentity,
    dependencies: &ThumbnailDependencies,
    raster: &ImageRaster,
    context: &OperationContext,
    limits: CacheLimits,
) -> Result<(), StorageError> {
    if identity.profile != THUMBNAIL_PROFILE
        || dependencies.len() > MAX_DEPENDENCIES
        || raster.width != THUMBNAIL_EDGE
        || raster.height != THUMBNAIL_EDGE
        || raster.pixels.len() != (THUMBNAIL_EDGE * THUMBNAIL_EDGE * 4) as usize
    {
        return Err(invalid(
            "write thumbnail cache",
            "invalid profile, dependency count or pixels",
        ));
    }
    let content_key = content_key(identity, dependencies);
    let header = ObjectHeader {
        schema_id: OBJECT_SCHEMA_ID.into(),
        version: VERSION,
        content_key: content_key.clone(),
        width: raster.width,
        height: raster.height,
        pixel_hash: digest(&raster.pixels),
    };
    let header = serde_json::to_vec(&header).map_err(|e| invalid("encode thumbnail cache", e))?;
    let mut object = Vec::with_capacity(4 + header.len() + raster.pixels.len());
    object.extend_from_slice(&(header.len() as u32).to_le_bytes());
    object.extend_from_slice(&header);
    object.extend_from_slice(&raster.pixels);
    store
        .write_atomic_async(&object_path(&content_key)?, &object, context)
        .await?;
    let index = Index {
        schema_id: INDEX_SCHEMA_ID.into(),
        version: VERSION,
        generator: GENERATOR,
        project: identity.project.to_string(),
        asset: identity.asset.to_string(),
        revision: identity.revision.to_string(),
        profile: identity.profile,
        dependencies: dependencies.clone(),
        content_key,
    };
    let index = serde_json::to_vec(&index).map_err(|e| invalid("encode thumbnail index", e))?;
    store
        .write_atomic_async(&index_path(identity)?, &index, context)
        .await?;
    if WRITES.fetch_add(1, Ordering::Relaxed).is_multiple_of(32) {
        prune(store, limits).await?;
    }
    Ok(())
}

async fn prune<S: AsyncStorage + ?Sized>(
    store: &S,
    limits: CacheLimits,
) -> Result<(), StorageError> {
    let objects = VirtualPath::new(StorageScheme::Cache, "thumbnails/v1/objects")?;
    let mut entries = match store.list_async(&objects).await {
        Ok(value) => value
            .into_iter()
            .filter(|m| !m.is_directory)
            .collect::<Vec<_>>(),
        Err(StorageError::NotFound(_)) => return Ok(()),
        Err(error) => return Err(error),
    };
    entries.sort_by(|a, b| a.path.path().cmp(b.path.path()));
    // 为索引预留 5%；即使对象淘汰而小索引仍在，两个集合也保持有界。
    let mut bytes: u64 = entries.iter().map(|e| e.len).sum();
    let object_budget = limits.max_bytes.saturating_mul(95) / 100;
    let mut count = entries.len();
    for entry in entries {
        if bytes <= object_budget && count <= limits.max_entries {
            break;
        }
        store.remove_async(&entry.path).await?;
        bytes = bytes.saturating_sub(entry.len);
        count -= 1;
    }
    let indices = VirtualPath::new(StorageScheme::Cache, "thumbnails/v1/index")?;
    let mut entries = match store.list_async(&indices).await {
        Ok(value) => value
            .into_iter()
            .filter(|m| !m.is_directory)
            .collect::<Vec<_>>(),
        Err(StorageError::NotFound(_)) => return Ok(()),
        Err(error) => return Err(error),
    };
    entries.sort_by(|a, b| a.path.path().cmp(b.path.path()));
    let mut bytes: u64 = entries.iter().map(|e| e.len).sum();
    let mut count = entries.len();
    for entry in entries {
        if bytes <= limits.max_bytes.saturating_sub(object_budget) && count <= limits.max_entries {
            break;
        }
        store.remove_async(&entry.path).await?;
        bytes = bytes.saturating_sub(entry.len);
        count -= 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_permission::PrincipalId;
    use cell_storage::{AsyncStorage, MemoryStorage};
    use db::{AssetKind, AssetPath, AssetRecord, AssetRevision};

    fn fixture() -> (ThumbnailIdentity, ResourceCatalog, AssetId, AssetRevisionId) {
        let project = ProjectId::from_bytes(1_u128.to_be_bytes()).unwrap();
        let asset = AssetId::from_bytes(2_u128.to_be_bytes()).unwrap();
        let revision = AssetRevisionId::from_bytes(3_u128.to_be_bytes()).unwrap();
        let dependency = AssetId::from_bytes(4_u128.to_be_bytes()).unwrap();
        let dep_revision = AssetRevisionId::from_bytes(5_u128.to_be_bytes()).unwrap();
        let mut catalog = ResourceCatalog::new(project, "cache-test");
        let author = PrincipalId::from_bytes(6_u128.to_be_bytes()).unwrap();
        for (id, rev, kind, path) in [
            (asset, revision, AssetKind::Model, "Model.glb"),
            (dependency, dep_revision, AssetKind::Texture, "Texture.png"),
        ] {
            catalog.assets.insert(
                id,
                AssetRecord {
                    id,
                    kind,
                    path: AssetPath::new(path).unwrap(),
                    display_name: path.into(),
                    tags: Default::default(),
                    current_revision: Some(rev),
                    created_at: catalog.created_at,
                    updated_at: catalog.updated_at,
                },
            );
            catalog.revisions.insert(
                rev,
                AssetRevision {
                    id: rev,
                    asset_id: id,
                    parent: None,
                    author,
                    created_at: catalog.created_at,
                    message: "fixture".into(),
                    blobs: Vec::new(),
                },
            );
        }
        (
            ThumbnailIdentity {
                project,
                asset,
                revision,
                profile: THUMBNAIL_PROFILE,
            },
            catalog,
            dependency,
            dep_revision,
        )
    }
    fn raster() -> ImageRaster {
        ImageRaster {
            pixels: vec![27_u8; (THUMBNAIL_EDGE * THUMBNAIL_EDGE * 4) as usize].into(),
            width: THUMBNAIL_EDGE,
            height: THUMBNAIL_EDGE,
        }
    }

    #[test]
    fn warm_hit_survives_unrelated_catalog_change_and_rejects_dependency_change_or_corruption() {
        pollster::block_on(async {
            let (identity, mut catalog, dependency, dep_revision) = fixture();
            let store = MemoryStorage::default();
            let context = OperationContext::default();
            let deps = ThumbnailDependencies::from([ThumbnailDependency {
                asset: dependency,
                revision: dep_revision,
                follows_head: true,
            }]);
            save(
                &store,
                identity,
                &deps,
                &raster(),
                &context,
                CacheLimits::NATIVE,
            )
            .await
            .unwrap();
            let hit = load(&store, identity, &catalog, &context)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(hit.raster.pixels.as_ref(), raster().pixels.as_ref());
            catalog.project_name.push_str("-edited");
            assert!(
                load(&store, identity, &catalog, &context)
                    .await
                    .unwrap()
                    .is_some()
            );
            let newer = AssetRevisionId::from_bytes(7_u128.to_be_bytes()).unwrap();
            catalog
                .assets
                .get_mut(&dependency)
                .unwrap()
                .current_revision = Some(newer);
            assert!(
                load(&store, identity, &catalog, &context)
                    .await
                    .unwrap()
                    .is_none()
            );
            catalog
                .assets
                .get_mut(&dependency)
                .unwrap()
                .current_revision = Some(dep_revision);
            let key = content_key(identity, &deps);
            store
                .write_atomic_async(&object_path(&key).unwrap(), b"corrupt", &context)
                .await
                .unwrap();
            assert!(
                load(&store, identity, &catalog, &context)
                    .await
                    .unwrap()
                    .is_none()
            );
        });
    }

    #[test]
    fn pinned_dependency_survives_head_change_but_requires_its_exact_authorized_version() {
        pollster::block_on(async {
            let (identity, mut catalog, asset, revision) = fixture();
            let store = MemoryStorage::default();
            let context = OperationContext::default();
            let dependencies = ThumbnailDependencies::from([ThumbnailDependency {
                asset,
                revision,
                follows_head: false,
            }]);
            save(
                &store,
                identity,
                &dependencies,
                &raster(),
                &context,
                CacheLimits::NATIVE,
            )
            .await
            .unwrap();
            catalog.assets.get_mut(&asset).unwrap().current_revision = None;
            let hit = load(&store, identity, &catalog, &context)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(hit.dependencies, dependencies);
            catalog.revisions.remove(&revision);
            assert!(
                load(&store, identity, &catalog, &context)
                    .await
                    .unwrap()
                    .is_none()
            );
        });
    }

    #[test]
    fn index_and_object_headers_reject_missing_wrong_and_future_identity_without_writes() {
        pollster::block_on(async {
            let (identity, catalog, _, _) = fixture();
            let store = MemoryStorage::default();
            let ctx = OperationContext::default();
            save(
                &store,
                identity,
                &ThumbnailDependencies::new(),
                &raster(),
                &ctx,
                CacheLimits::NATIVE,
            )
            .await
            .unwrap();
            let ip = index_path(identity).unwrap();
            let index = store.read_async(&ip, &ctx).await.unwrap();
            let decoded: Index = serde_json::from_slice(&index).unwrap();
            let op = object_path(&decoded.content_key).unwrap();
            let object = store.read_async(&op, &ctx).await.unwrap();
            for is_index in [true, false] {
                let header_len = u32::from_le_bytes(object[..4].try_into().unwrap()) as usize;
                let header = if is_index {
                    serde_json::from_slice::<serde_json::Value>(&index).unwrap()
                } else {
                    serde_json::from_slice(&object[4..4 + header_len]).unwrap()
                };
                let mut invalid = Vec::new();
                for field in ["schema_id", "version"] {
                    let mut value = header.clone();
                    value.as_object_mut().unwrap().remove(field);
                    invalid.push(value);
                }
                for (field, value) in [
                    (
                        "schema_id",
                        serde_json::json!(if is_index {
                            OBJECT_SCHEMA_ID
                        } else {
                            INDEX_SCHEMA_ID
                        }),
                    ),
                    ("version", serde_json::json!(2)),
                ] {
                    let mut value_header = header.clone();
                    value_header[field] = value;
                    invalid.push(value_header);
                }
                for value in invalid {
                    let json = serde_json::to_vec(&value).unwrap();
                    let bad = if is_index {
                        json
                    } else {
                        let mut result = (json.len() as u32).to_le_bytes().to_vec();
                        result.extend(json);
                        result.extend(&object[4 + header_len..]);
                        result
                    };
                    let path = if is_index { &ip } else { &op };
                    store.write_atomic_async(path, &bad, &ctx).await.unwrap();
                    assert!(
                        load(&store, identity, &catalog, &ctx)
                            .await
                            .unwrap()
                            .is_none()
                    );
                    assert_eq!(store.read_async(path, &ctx).await.unwrap(), bad);
                }
                store.write_atomic_async(&ip, &index, &ctx).await.unwrap();
                store.write_atomic_async(&op, &object, &ctx).await.unwrap();
            }
            assert!(
                load(&store, identity, &catalog, &ctx)
                    .await
                    .unwrap()
                    .is_some()
            );
        });
    }
    #[test]
    fn old_thumbnail_namespace_is_never_read_or_removed_by_current_cache() {
        pollster::block_on(async {
            let (identity, catalog, _, _) = fixture();
            let store = MemoryStorage::default();
            let ctx = OperationContext::default();
            let old =
                VirtualPath::new(StorageScheme::Cache, "thumbnails/v1/index/old.json").unwrap();
            store
                .write_atomic_async(&old, b"old-cache", &ctx)
                .await
                .unwrap();
            assert!(
                load(&store, identity, &catalog, &ctx)
                    .await
                    .unwrap()
                    .is_none()
            );
            save(
                &store,
                identity,
                &ThumbnailDependencies::new(),
                &raster(),
                &ctx,
                CacheLimits::NATIVE,
            )
            .await
            .unwrap();
            assert_eq!(store.read_async(&old, &ctx).await.unwrap(), b"old-cache");
        });
    }

    #[test]
    fn generator_version_mismatch_is_a_cache_miss() {
        pollster::block_on(async {
            let (identity, catalog, dependency, dep_revision) = fixture();
            let store = MemoryStorage::default();
            let context = OperationContext::default();
            let deps = ThumbnailDependencies::from([ThumbnailDependency {
                asset: dependency,
                revision: dep_revision,
                follows_head: true,
            }]);
            save(
                &store,
                identity,
                &deps,
                &raster(),
                &context,
                CacheLimits::NATIVE,
            )
            .await
            .unwrap();
            let path = index_path(identity).unwrap();
            let bytes = store.read_async(&path, &context).await.unwrap();
            let mut index: Index = serde_json::from_slice(&bytes).unwrap();
            index.generator += 1;
            let bytes = serde_json::to_vec(&index).unwrap();
            store
                .write_atomic_async(&path, &bytes, &context)
                .await
                .unwrap();
            assert!(
                load(&store, identity, &catalog, &context)
                    .await
                    .unwrap()
                    .is_none()
            );
        });
    }

    #[test]
    fn disk_objects_and_indices_obey_capacity_limits() {
        pollster::block_on(async {
            let (first, _, _, _) = fixture();
            let second = ThumbnailIdentity {
                asset: AssetId::from_bytes(8_u128.to_be_bytes()).unwrap(),
                ..first
            };
            let store = MemoryStorage::default();
            let context = OperationContext::default();
            let limits = CacheLimits {
                max_bytes: 200_000,
                max_entries: 1,
            };
            save(
                &store,
                first,
                &ThumbnailDependencies::new(),
                &raster(),
                &context,
                limits,
            )
            .await
            .unwrap();
            save(
                &store,
                second,
                &ThumbnailDependencies::new(),
                &raster(),
                &context,
                limits,
            )
            .await
            .unwrap();
            prune(&store, limits).await.unwrap();
            for path in ["thumbnails/v1/objects", "thumbnails/v1/index"] {
                let entries = store
                    .list_async(&VirtualPath::new(StorageScheme::Cache, path).unwrap())
                    .await
                    .unwrap();
                assert!(entries.iter().filter(|entry| !entry.is_directory).count() <= 1);
            }
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn desktop_cache_survives_store_reopen_outside_the_project() {
        pollster::block_on(async {
            let temporary = tempfile::tempdir().unwrap();
            let root = temporary.path().join("derived-only");
            let (identity, catalog, dependency, dep_revision) = fixture();
            let deps = ThumbnailDependencies::from([ThumbnailDependency {
                asset: dependency,
                revision: dep_revision,
                follows_head: true,
            }]);
            let context = OperationContext::default();
            let store = cell_storage::DesktopFsStorage::builder()
                .mount(StorageScheme::Cache, &root)
                .build()
                .unwrap();
            save(
                &store,
                identity,
                &deps,
                &raster(),
                &context,
                CacheLimits::NATIVE,
            )
            .await
            .unwrap();
            drop(store);
            let reopened = cell_storage::DesktopFsStorage::builder()
                .mount(StorageScheme::Cache, &root)
                .build()
                .unwrap();
            assert_eq!(
                load(&reopened, identity, &catalog, &context)
                    .await
                    .unwrap()
                    .unwrap()
                    .raster
                    .pixels
                    .as_ref(),
                raster().pixels.as_ref()
            );
            assert!(root.join("thumbnails/v1/index").is_dir());
            assert!(root.join("thumbnails/v1/objects").is_dir());
        });
    }
}
