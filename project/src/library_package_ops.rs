//! 只读内容包（Engine Content / Starter Packs）的资产索引、子图依赖闭包提取与项目拖入自动物化去重。

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetPath, BlobId};
use sha2::{Digest, Sha256};

use super::{
    Package, PackageAsset, PackageObject, decode, encode, import_resource_package, invalid,
    is_opaque_package_kind, validate,
};
use crate::{
    ImportAssetIdentity, ProjectDocumentSessionPort, ProjectDocumentSource, ProjectEntryRef,
    ProjectRevision, ProjectSessionPort, ProjectSessionPortError,
};

/// 只读内容包内的单资产摘要信息（用于索引构建与只读浏览器展示）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageAssetSummary {
    pub asset_id: AssetId,
    pub kind: AssetKind,
    pub path: AssetPath,
    pub display_name: String,
    pub tags: BTreeSet<String>,
    pub dependency_count: usize,
}

/// 从只读内容包提取出的单资产及其完整传递依赖闭包的便携子包。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibraryAssetClosure {
    pub root_asset_id: AssetId,
    pub asset_ids: Vec<AssetId>,
    pub content_hash: String,
    pub package_bytes: Vec<u8>,
}

/// 外部库资产物化到当前项目的结果（支持重复拖入幂等去重）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MaterializedLibraryAsset {
    /// 目标项目已存在相同 `(pack_id, source_asset_id, content_hash)` 的物化副本，直接复用。
    Reused {
        asset_id: AssetId,
        path: AssetPath,
        content_hash: String,
    },
    /// 首次物化并导入到 `Imported/Library/<pack_id>/...`。
    Imported {
        imported_count: usize,
        content_hash: String,
        origin_tag: String,
    },
}

/// 构造外部库物化去重来源标记（写入根资产的 `tags`）。
pub fn library_origin_tag(pack_id: &str, root_asset_id: AssetId, content_hash: &str) -> String {
    let short = &content_hash[..content_hash.len().min(16)];
    format!("cell:library-origin={pack_id}:{root_asset_id}:{short}")
}

/// 列出 `.cellpack` 中的资产摘要（仅校验与读取清单，不修改任何项目）。
pub fn list_package_assets(
    package_bytes: &[u8],
) -> Result<Vec<PackageAssetSummary>, ProjectSessionPortError> {
    let (package, _) = decode(package_bytes)?;
    Ok(package
        .assets
        .into_iter()
        .map(|asset| PackageAssetSummary {
            asset_id: asset.source.asset,
            kind: asset.kind,
            path: asset.path,
            display_name: asset.display_name,
            tags: asset.tags,
            dependency_count: asset.references.len(),
        })
        .collect())
}

/// 从一组独立资产构造合法的 `CELLPKB1` 内容包字节流（用于构建 Engine Content / Starter Packs）。
pub fn build_standalone_resource_package(
    source_project: db::ProjectId,
    assets: Vec<db::AssetImport>,
) -> Result<Vec<u8>, ProjectSessionPortError> {
    if assets.is_empty() {
        return Err(invalid(
            "standalone resource package requires at least one asset",
        ));
    }
    let mut pkg_assets = Vec::with_capacity(assets.len());
    let mut objects: BTreeMap<BlobId, Vec<u8>> = BTreeMap::new();

    for item in assets {
        let (document, raw_content) = if is_opaque_package_kind(&item.kind) {
            let blob_id = BlobId::for_bytes(&item.bytes);
            objects.entry(blob_id).or_insert_with(|| item.bytes.clone());
            (Vec::new(), Some(blob_id))
        } else {
            (item.bytes, None)
        };
        pkg_assets.push(PackageAsset {
            source: ImportAssetIdentity {
                asset: item.id,
                revision: None,
            },
            kind: item.kind,
            path: item.path,
            display_name: item.display_name,
            tags: item.tags,
            document,
            raw_content,
            references: Vec::new(),
            blobs: Vec::new(),
            saved_images: Vec::new(),
        });
    }

    let pkg_objects = objects
        .iter()
        .map(|(id, data)| PackageObject {
            id: *id,
            len: data.len() as u64,
        })
        .collect();

    let package = Package {
        schema: 1,
        source_project: Some(source_project),
        assets: pkg_assets,
        objects: pkg_objects,
    };
    validate(&package)?;
    encode(&package, &objects)
}

/// 内存中已解析的最小依赖闭包（单次解码 + BFS，避免去重检查后再重复解压重打包）。
struct ParsedClosure {
    root_asset_id: AssetId,
    source_project: Option<db::ProjectId>,
    assets: Vec<PackageAsset>,
    objects: Vec<PackageObject>,
    objects_map: BTreeMap<BlobId, Vec<u8>>,
    asset_ids: Vec<AssetId>,
    content_hash: String,
}

impl ParsedClosure {
    fn parse(
        package_bytes: &[u8],
        root_asset_id: AssetId,
    ) -> Result<Self, ProjectSessionPortError> {
        let (package, all_objects) = decode(package_bytes)?;

        let mut by_id: BTreeMap<AssetId, usize> = BTreeMap::new();
        for (idx, asset) in package.assets.iter().enumerate() {
            by_id.insert(asset.source.asset, idx);
        }
        if !by_id.contains_key(&root_asset_id) {
            return Err(invalid(format!(
                "asset {root_asset_id} not found in resource package"
            )));
        }

        // BFS 收集根资产及其全部传递依赖
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        visited.insert(root_asset_id);
        queue.push_back(root_asset_id);

        while let Some(current) = queue.pop_front() {
            if let Some(&idx) = by_id.get(&current) {
                let asset = &package.assets[idx];
                for reference in &asset.references {
                    if by_id.contains_key(&reference.asset) && visited.insert(reference.asset) {
                        queue.push_back(reference.asset);
                    }
                }
                for image in &asset.saved_images {
                    for reference in &image.references {
                        if by_id.contains_key(&reference.asset) && visited.insert(reference.asset) {
                            queue.push_back(reference.asset);
                        }
                    }
                }
            }
        }

        let mut closure_assets = Vec::new();
        let mut used_blobs = BTreeSet::new();
        let mut asset_ids = Vec::new();

        for asset in package.assets {
            if !visited.contains(&asset.source.asset) {
                continue;
            }
            if let Some(raw) = asset.raw_content {
                used_blobs.insert(raw);
            }
            for blob in &asset.blobs {
                used_blobs.insert(blob.blob);
            }
            for image in &asset.saved_images {
                for blob in &image.blobs {
                    used_blobs.insert(blob.blob);
                }
            }
            asset_ids.push(asset.source.asset);
            closure_assets.push(asset);
        }

        // 基于原始未改写路径与完整附属 Blob 计算稳定内容指纹（不受 path_prefix / extra_root_tag 影响）。
        let content_hash = compute_stable_closure_hash(&closure_assets);

        let mut objects_map = BTreeMap::new();
        let mut objects = Vec::with_capacity(used_blobs.len());
        for blob_id in used_blobs {
            let data = all_objects
                .get(&blob_id)
                .ok_or_else(|| invalid("closure references missing object block"))?;
            objects.push(PackageObject {
                id: blob_id,
                len: data.len() as u64,
            });
            objects_map.insert(blob_id, data.clone());
        }

        Ok(Self {
            root_asset_id,
            source_project: package.source_project,
            assets: closure_assets,
            objects,
            objects_map,
            asset_ids,
            content_hash,
        })
    }

    fn into_encoded(
        mut self,
        extra_root_tag: Option<String>,
        path_prefix: Option<&str>,
    ) -> Result<LibraryAssetClosure, ProjectSessionPortError> {
        let trimmed_prefix = path_prefix
            .map(|p| p.trim_matches('/'))
            .filter(|p| !p.is_empty());

        for asset in &mut self.assets {
            if asset.source.asset == self.root_asset_id
                && let Some(tag) = extra_root_tag.as_ref()
            {
                asset.tags.insert(tag.clone());
            }
            if let Some(prefix) = trimmed_prefix {
                asset.path = AssetPath::new(format!("{prefix}/{}", asset.path.as_str()))
                    .map_err(|e| invalid(e.to_string()))?;
            }
        }

        let sub_package = Package {
            schema: 1,
            source_project: self.source_project,
            assets: self.assets,
            objects: self.objects,
        };
        validate(&sub_package)?;
        let encoded = encode(&sub_package, &self.objects_map)?;

        Ok(LibraryAssetClosure {
            root_asset_id: self.root_asset_id,
            asset_ids: self.asset_ids,
            content_hash: self.content_hash,
            package_bytes: encoded,
        })
    }
}

fn compute_stable_closure_hash(assets: &[PackageAsset]) -> String {
    let mut ordered: Vec<&PackageAsset> = assets.iter().collect();
    ordered.sort_by_key(|a| a.source.asset);

    let mut hasher = Sha256::new();
    for asset in ordered {
        hasher.update(b"A\0");
        hasher.update(asset.source.asset.to_string().as_bytes());
        hasher.update(b"\0");
        hasher.update(asset.path.as_str().as_bytes());
        hasher.update(b"\0");
        hasher.update((asset.document.len() as u64).to_le_bytes());
        hasher.update(&asset.document);
        if let Some(raw) = asset.raw_content {
            hasher.update(b"R\0");
            hasher.update(raw.to_string().as_bytes());
        }
        let mut blob_ids: BTreeSet<String> = asset
            .blobs
            .iter()
            .map(|b| b.blob.to_string())
            .collect();
        for image in &asset.saved_images {
            for b in &image.blobs {
                blob_ids.insert(b.blob.to_string());
            }
        }
        for bid in blob_ids {
            hasher.update(b"B\0");
            hasher.update(bid.as_bytes());
        }
    }
    hex_encode(&hasher.finalize())
}

fn safe_library_dest_prefix(pack_id: &str) -> String {
    let safe_pack_dir: String = pack_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let dir = if safe_pack_dir.is_empty() {
        "pack".to_owned()
    } else {
        safe_pack_dir
    };
    format!("Imported/Library/{dir}")
}

/// 从 `.cellpack` 中按 `root_asset_id` 提取其传递依赖闭包并重打包为最小合法 `CELLPKB1` 子包。
pub fn extract_asset_closure_from_package(
    package_bytes: &[u8],
    root_asset_id: AssetId,
    extra_root_tag: Option<String>,
    path_prefix: Option<&str>,
) -> Result<LibraryAssetClosure, ProjectSessionPortError> {
    ParsedClosure::parse(package_bytes, root_asset_id)?.into_encoded(extra_root_tag, path_prefix)
}

/// 将只读外部库中的指定资产及其依赖闭包物化到当前项目，并按 `(pack_id, asset_id, content_hash)` 自动去重。
///
/// 若当前项目已存在相同来源指纹的物化副本，直接返回 `Reused` 而不重复导入；
/// 否则导入到 `Imported/Library/<pack_id>` 并写入来源标记。
pub async fn materialize_library_asset_dedup(
    session: &dyn ProjectSessionPort,
    pack_id: &str,
    package_bytes: &[u8],
    root_asset_id: AssetId,
    expected_revision: ProjectRevision,
    context: OperationContext,
) -> Result<MaterializedLibraryAsset, ProjectSessionPortError> {
    // 1. 单次解码 + BFS，并计算稳定的内容指纹
    let parsed = ParsedClosure::parse(package_bytes, root_asset_id)?;
    let origin_tag = library_origin_tag(pack_id, root_asset_id, &parsed.content_hash);

    // 2. 在当前项目检查是否已物化过相同来源资产
    if let Some((existing_id, existing_path)) = find_existing_by_tag(session, &origin_tag).await? {
        return Ok(MaterializedLibraryAsset::Reused {
            asset_id: existing_id,
            path: existing_path,
            content_hash: parsed.content_hash,
        });
    }

    // 3. 首次物化：直接基于内存中的闭包附带 origin_tag 与路径前缀编码并导入
    let dest_prefix = safe_library_dest_prefix(pack_id);
    let tagged_closure = parsed.into_encoded(Some(origin_tag.clone()), Some(&dest_prefix))?;
    let _ = import_resource_package(
        session,
        &tagged_closure.package_bytes,
        ProjectEntryRef::Project {
            id: session.manifest().project_id,
        },
        expected_revision,
        context,
    )
    .await?;

    Ok(MaterializedLibraryAsset::Imported {
        imported_count: tagged_closure.asset_ids.len(),
        content_hash: tagged_closure.content_hash,
        origin_tag,
    })
}

async fn find_existing_in_document(
    doc: &dyn ProjectDocumentSessionPort,
    origin_tag: &str,
) -> Result<Option<(AssetId, AssetPath)>, ProjectSessionPortError> {
    let mut after = None;
    loop {
        let page = doc
            .list_project_documents(ProjectDocumentSource::Author, after, 128)
            .await?;
        for asset in &page.assets {
            if asset.tags.contains(origin_tag) {
                return Ok(Some((asset.id, asset.path.clone())));
            }
        }
        if let Some(next) = page.next_after {
            after = Some(next);
        } else {
            break;
        }
    }
    Ok(None)
}

async fn find_existing_by_tag(
    session: &dyn ProjectSessionPort,
    origin_tag: &str,
) -> Result<Option<(AssetId, AssetPath)>, ProjectSessionPortError> {
    if let Some(doc) = session.document_session() {
        return find_existing_in_document(doc, origin_tag).await;
    }

    let catalog = session.current_catalog()?;
    for record in catalog.assets.values() {
        if record.tags.contains(origin_tag) {
            return Ok(Some((record.id, record.path.clone())));
        }
    }
    Ok(None)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// 直接面向 V3 `ProjectDocumentSessionPort` 的外部库资产自动物化与去重接口。
pub async fn materialize_library_asset_dedup_document(
    doc: &dyn ProjectDocumentSessionPort,
    pack_id: &str,
    package_bytes: &[u8],
    root_asset_id: AssetId,
    expected_revision: ProjectRevision,
    context: OperationContext,
) -> Result<MaterializedLibraryAsset, ProjectSessionPortError> {
    let parsed = ParsedClosure::parse(package_bytes, root_asset_id)?;
    let origin_tag = library_origin_tag(pack_id, root_asset_id, &parsed.content_hash);

    if let Some((existing_id, existing_path)) = find_existing_in_document(doc, &origin_tag).await? {
        return Ok(MaterializedLibraryAsset::Reused {
            asset_id: existing_id,
            path: existing_path,
            content_hash: parsed.content_hash,
        });
    }

    let dest_prefix = safe_library_dest_prefix(pack_id);
    let tagged_closure = parsed.into_encoded(Some(origin_tag.clone()), Some(&dest_prefix))?;
    let plan = doc
        .prepare_portable_package_import(
            &tagged_closure.package_bytes,
            ProjectEntryRef::Project {
                id: doc
                    .project_manifest(ProjectDocumentSource::Author)?
                    .project_id,
            },
            expected_revision,
            cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
            context,
        )
        .await?;
    let _ = doc.apply_prepared_project_command(plan).await?;

    Ok(MaterializedLibraryAsset::Imported {
        imported_count: tagged_closure.asset_ids.len(),
        content_hash: tagged_closure.content_hash,
        origin_tag,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    #[test]
    fn closure_hash_is_prefix_invariant_and_prunes_unrelated_assets_and_blobs() {
        let mut id_gen = SystemIdGenerator;
        let project_id: db::ProjectId = id_gen.generate();
        let a_id: AssetId = id_gen.generate();
        let b_id: AssetId = id_gen.generate();
        let unrelated_id: AssetId = id_gen.generate();

        let b_bytes = b"texture-bytes-for-b".to_vec();
        let b_blob = BlobId::for_bytes(&b_bytes);
        let unrelated_bytes = b"unrelated-blob-should-be-pruned".to_vec();
        let unrelated_blob = BlobId::for_bytes(&unrelated_bytes);

        let mut objects = BTreeMap::new();
        objects.insert(b_blob, b_bytes.clone());
        objects.insert(unrelated_blob, unrelated_bytes.clone());

        let package = Package {
            schema: 1,
            source_project: Some(project_id),
            assets: vec![
                PackageAsset {
                    source: ImportAssetIdentity {
                        asset: a_id,
                        revision: None,
                    },
                    kind: AssetKind::Material,
                    path: AssetPath::new("Materials/steel.mat").unwrap(),
                    display_name: "Steel".to_owned(),
                    tags: BTreeSet::new(),
                    document: b"{\"albedo\":\"ref_b\"}".to_vec(),
                    raw_content: None,
                    references: vec![crate::ProjectDomainAssetReference {
                        asset: b_id,
                        expected_kind: Some(AssetKind::Image),
                        pinned_revision: None,
                    }],
                    blobs: Vec::new(),
                    saved_images: Vec::new(),
                },
                PackageAsset {
                    source: ImportAssetIdentity {
                        asset: b_id,
                        revision: None,
                    },
                    kind: AssetKind::Image,
                    path: AssetPath::new("Textures/steel_albedo.png").unwrap(),
                    display_name: "Steel Albedo".to_owned(),
                    tags: BTreeSet::new(),
                    document: Vec::new(),
                    raw_content: Some(b_blob),
                    references: Vec::new(),
                    blobs: Vec::new(),
                    saved_images: Vec::new(),
                },
                PackageAsset {
                    source: ImportAssetIdentity {
                        asset: unrelated_id,
                        revision: None,
                    },
                    kind: AssetKind::Image,
                    path: AssetPath::new("Textures/unrelated.png").unwrap(),
                    display_name: "Unrelated".to_owned(),
                    tags: BTreeSet::new(),
                    document: Vec::new(),
                    raw_content: Some(unrelated_blob),
                    references: Vec::new(),
                    blobs: Vec::new(),
                    saved_images: Vec::new(),
                },
            ],
            objects: vec![
                PackageObject {
                    id: b_blob,
                    len: b_bytes.len() as u64,
                },
                PackageObject {
                    id: unrelated_blob,
                    len: unrelated_bytes.len() as u64,
                },
            ],
        };
        validate(&package).unwrap();
        let pkg_bytes = encode(&package, &objects).unwrap();

        let plain = extract_asset_closure_from_package(&pkg_bytes, a_id, None, None).unwrap();
        let prefixed = extract_asset_closure_from_package(
            &pkg_bytes,
            a_id,
            Some("cell:library-origin=test".to_owned()),
            Some("Imported/Library/starter_materials"),
        )
        .unwrap();

        // 1. 加不加路径前缀和标签，content_hash 必须严格一致
        assert_eq!(plain.content_hash, prefixed.content_hash);
        // 2. 仅保留传递依赖闭包 {a_id, b_id}，剪掉 unrelated_id 与 unrelated_blob
        assert_eq!(plain.asset_ids.len(), 2);
        assert!(plain.asset_ids.contains(&a_id));
        assert!(plain.asset_ids.contains(&b_id));
        assert!(!plain.asset_ids.contains(&unrelated_id));

        let (decoded_sub, decoded_objs) = decode(&prefixed.package_bytes).unwrap();
        assert_eq!(decoded_sub.assets.len(), 2);
        assert_eq!(decoded_objs.len(), 1);
        assert!(decoded_objs.contains_key(&b_blob));
        assert!(!decoded_objs.contains_key(&unrelated_blob));
    }
}
