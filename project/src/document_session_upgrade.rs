//! Lossless offline upgrade from `cell-document-project` v2 to v3 (`CDP3`).
//!
//! Reads the source mount strictly read-only, verifies every v2 record digest,
//! re-packs paged domain documents via registered Domain Adapters, allows an
//! optional caller-supplied raw-resource payload compactor, and emits dense
//! v3 framed segments while preserving exact project, asset, author and Saved
//! identities.

use super::resources::{CONTENT, RAW_ROLE, decode_manifest, encode_manifest, raw_key};
use super::*;
use crate::document_storage::segment_path;
use cell_storage::ByteRange;
use db::{AssetPath, BlobReference};

pub struct RawResourceUpgradeInput {
    pub asset: AssetId,
    pub kind: AssetKind,
    pub path: AssetPath,
    pub content: Vec<u8>,
    pub auxiliary: Vec<(String, Vec<u8>)>,
}

pub struct RawResourceUpgradeOutput {
    pub content: Vec<u8>,
    pub auxiliary: Vec<(String, Vec<u8>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentProjectUpgradeReport {
    pub project: ProjectId,
    pub author_assets: usize,
    pub saved_assets: usize,
    pub sequence: u64,
    pub saved_through: u64,
    pub output_segments: usize,
}

struct V2Roots {
    project: ProjectId,
    generation: u64,
    sequence: u64,
    saved_through: u64,
    author_directory: Record,
    saved_directory: Record,
    project_metadata: Record,
    saved_project_metadata: Record,
}

fn parse_v2_ref(value: &serde_json::Value) -> Result<Record> {
    let segment = value
        .get("segment")
        .and_then(|v| v.as_str())
        .ok_or_else(|| damaged("v2 record segment"))?
        .parse::<BlobId>()
        .map_err(|e| damaged(e.to_string()))?;
    let offset = value
        .get("offset")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| damaged("v2 record offset"))?;
    let length = value
        .get("length")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| damaged("v2 record length"))?;
    let digest = value
        .get("digest")
        .and_then(|v| v.as_str())
        .ok_or_else(|| damaged("v2 record digest"))?
        .parse::<BlobId>()
        .map_err(|e| damaged(e.to_string()))?;
    let rec = Record {
        segment,
        offset,
        length,
        digest,
    };
    rec.validate(PAGE_LIMIT)
        .map_err(|e| damaged(e.to_string()))?;
    Ok(rec)
}

fn parse_v2_roots(bootstrap_bytes: &[u8], head_bytes: &[u8]) -> Result<V2Roots> {
    if bootstrap_bytes.len() > DocumentStorageBootstrap::MAX_BYTES || head_bytes.len() > 8192 {
        return Err(damaged("v2 bootstrap or HEAD exceeds byte cap"));
    }
    let boot: serde_json::Value =
        serde_json::from_slice(bootstrap_bytes).map_err(|e| damaged(e.to_string()))?;
    let head: serde_json::Value =
        serde_json::from_slice(head_bytes).map_err(|e| damaged(e.to_string()))?;
    if boot.get("format").and_then(|v| v.as_str()) != Some(db::DOCUMENT_STORAGE_FORMAT)
        || boot.get("version").and_then(|v| v.as_u64()) != Some(2)
        || head.get("schema").and_then(|v| v.as_str()) != Some("cell.document-project.head")
        || head.get("version").and_then(|v| v.as_u64()) != Some(2)
    {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "source project is not cell-document-project version 2",
        ));
    }
    let project = boot
        .get("project")
        .and_then(|v| v.as_str())
        .ok_or_else(|| damaged("v2 bootstrap project"))?
        .parse::<ProjectId>()
        .map_err(|e| damaged(e.to_string()))?;
    let head_project = head
        .get("project")
        .and_then(|v| v.as_str())
        .ok_or_else(|| damaged("v2 HEAD project"))?
        .parse::<ProjectId>()
        .map_err(|e| damaged(e.to_string()))?;
    let generation = head
        .get("generation")
        .and_then(|v| v.as_u64())
        .filter(|&g| g > 0)
        .ok_or_else(|| damaged("v2 HEAD generation"))?;
    let sequence = head
        .get("sequence")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| damaged("v2 HEAD sequence"))?;
    let saved_through = head
        .get("saved_through")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| damaged("v2 HEAD saved_through"))?;
    if head_project != project || saved_through > sequence {
        return Err(damaged("v2 HEAD project or saved_through mismatch"));
    }
    Ok(V2Roots {
        project,
        generation,
        sequence,
        saved_through,
        author_directory: parse_v2_ref(&head["author_directory"])?,
        saved_directory: parse_v2_ref(&head["saved_directory"])?,
        project_metadata: parse_v2_ref(&head["project_metadata"])?,
        saved_project_metadata: parse_v2_ref(&head["saved_project_metadata"])?,
    })
}

struct SegmentPacker {
    project: ProjectId,
    command: ProjectCommandId,
    next_ordinal: u32,
    current: DocumentSegment,
    sealed: Vec<DocumentSegment>,
    dedup: BTreeMap<BlobId, Record>,
}

impl SegmentPacker {
    fn new(project: ProjectId, command: ProjectCommandId) -> Self {
        Self {
            project,
            command,
            next_ordinal: 1,
            current: DocumentSegment::new(project, command, 0),
            sealed: Vec::new(),
            dedup: BTreeMap::new(),
        }
    }

    fn rotate(&mut self) {
        if self.current.inventory_entry().1 == 0 {
            return;
        }
        let next = DocumentSegment::new(self.project, self.command, self.next_ordinal);
        self.next_ordinal += 1;
        let finished = std::mem::replace(&mut self.current, next);
        self.sealed.push(finished);
    }

    fn ensure_contiguous(&mut self, estimated_bytes: usize) {
        const SEGMENT_MAX: usize = 8 << 20;
        if estimated_bytes <= SEGMENT_MAX && self.current.available() < estimated_bytes {
            self.rotate();
        }
    }

    fn append_fresh(&mut self, logical: &[u8]) -> Result<Record> {
        if self.current.available() < logical.len() {
            self.rotate();
        }
        self.current.append_page(logical)
    }

    fn append_dedup(&mut self, logical: &[u8]) -> Result<Record> {
        let digest = BlobId::for_bytes(logical);
        if let Some(&existing) = self.dedup.get(&digest) {
            return Ok(existing);
        }
        let rec = self.append_fresh(logical)?;
        self.dedup.insert(digest, rec);
        Ok(rec)
    }

    async fn stage_all<S: AsyncStorage>(
        mut self,
        publisher: &ProjectPublisher<S>,
        context: &OperationContext,
    ) -> Result<usize> {
        if self.current.inventory_entry().1 > 0 {
            self.sealed.push(self.current);
        }
        let count = self.sealed.len();
        for seg in &self.sealed {
            seg.stage(publisher, context)
                .await
                .map_err(|e| damaged(e.to_string()))?;
        }
        Ok(count)
    }
}

async fn read_v2_record<S: AsyncStorage>(
    storage: &S,
    record: Record,
    context: &OperationContext,
) -> Result<Vec<u8>> {
    record
        .validate(PAGE_LIMIT)
        .map_err(|e| damaged(e.to_string()))?;
    let path = segment_path(record.segment).map_err(storage_read_error)?;
    let bytes = storage
        .read_range_async(
            &path,
            ByteRange::new(record.offset, u64::from(record.length)),
            context,
        )
        .await
        .map_err(storage_read_error)?;
    if bytes.len() != record.length as usize || BlobId::for_bytes(&bytes) != record.digest {
        return Err(damaged("v2 segment record length or digest mismatch"));
    }
    Ok(bytes)
}

async fn read_v2_page_as_v3<S: AsyncStorage>(
    storage: &S,
    record: Record,
    context: &OperationContext,
) -> Result<Vec<u8>> {
    let mut bytes = read_v2_record(storage, record, context).await?;
    if bytes.get(..4) != Some(b"CDP2") {
        return Err(damaged("expected CDP2 page header"));
    }
    bytes[..4].copy_from_slice(b"CDP3");
    Ok(bytes)
}

async fn collect_v2_directory<S: AsyncStorage>(
    storage: &S,
    project: ProjectId,
    root: Record,
    saved: bool,
    context: &OperationContext,
) -> Result<Vec<DocumentDirectoryEntry>> {
    let mut out = Vec::new();
    let mut stack = vec![(root, None::<(u8, AssetId, AssetId)>)];
    while let Some((page_ref, expected)) = stack.pop() {
        let bytes = read_v2_page_as_v3(storage, page_ref, context).await?;
        let page = DocumentDirectoryPage::decode(project, &bytes)?;
        if let Some((height, first, last)) = expected
            && (page.height() != height || page.bounds() != Some((first, last)))
        {
            return Err(damaged("v2 directory child bounds mismatch"));
        }
        match page {
            DocumentDirectoryPage::Leaf(entries) => {
                if saved && entries.iter().any(|e| e.saved_revision.is_none()) {
                    return Err(damaged("v2 Saved directory entry missing revision"));
                }
                out.extend(entries);
            }
            DocumentDirectoryPage::Branch { height, children } => {
                for child in children.into_iter().rev() {
                    stack.push((child.page, Some((height - 1, child.first, child.last))));
                }
            }
        }
    }
    if out.windows(2).any(|w| w[0].asset >= w[1].asset) {
        return Err(damaged("v2 directory entries out of order"));
    }
    Ok(out)
}

async fn append_chunked_payload(bytes: &[u8], packer: &mut SegmentPacker) -> Result<Vec<Record>> {
    packer.ensure_contiguous(bytes.len().saturating_add(bytes.len() / 65536 + 16));
    let mut chunks = Vec::with_capacity(bytes.len().div_ceil(PAGE_LIMIT as usize));
    for slice in bytes.chunks(PAGE_LIMIT as usize) {
        chunks.push(packer.append_dedup(slice)?);
    }
    Ok(chunks)
}

pub(crate) async fn upgrade_v2_storage<Src: AsyncStorage, Dst: AsyncStorage>(
    source: &Src,
    publisher: &ProjectPublisher<Dst>,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    transform_raw: &mut dyn FnMut(RawResourceUpgradeInput) -> Result<RawResourceUpgradeOutput>,
) -> Result<DocumentProjectUpgradeReport> {
    let context = OperationContext::default();
    let boot_bytes = source
        .read_async(
            &VirtualPath::new(StorageScheme::Project, "project.json")
                .map_err(storage_read_error)?,
            &context,
        )
        .await
        .map_err(storage_read_error)?;
    let head_bytes = source
        .read_async(
            &VirtualPath::new(StorageScheme::Project, PROJECT_HEAD_PATH)
                .map_err(storage_read_error)?,
            &context,
        )
        .await
        .map_err(storage_read_error)?;
    let v2 = parse_v2_roots(&boot_bytes, &head_bytes)?;
    let project = v2.project;

    let mut domain_budget = crate::reference_format::Budget::cold();
    for adapter in domains {
        crate::domain_preparation::prepare_environment(adapter.as_ref(), &mut domain_budget)?;
    }

    let command: ProjectCommandId = SystemIdGenerator.generate();
    let mut packer = SegmentPacker::new(project, command);

    let saved_v2_entries =
        collect_v2_directory(source, project, v2.saved_directory, true, &context).await?;
    let author_v2_entries = if v2.author_directory == v2.saved_directory {
        saved_v2_entries.clone()
    } else {
        collect_v2_directory(source, project, v2.author_directory, false, &context).await?
    };

    let mut converted_cache: BTreeMap<(AssetId, BlobId, BlobId), (Record, Record)> =
        BTreeMap::new();

    async fn convert_entry<Src: AsyncStorage>(
        source: &Src,
        project: ProjectId,
        entry: DocumentDirectoryEntry,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        packer: &mut SegmentPacker,
        cache: &mut BTreeMap<(AssetId, BlobId, BlobId), (Record, Record)>,
        transform_raw: &mut dyn FnMut(RawResourceUpgradeInput) -> Result<RawResourceUpgradeOutput>,
        context: &OperationContext,
    ) -> Result<DocumentDirectoryEntry> {
        let cache_key = (entry.asset, entry.metadata.digest, entry.root.digest);
        if let Some(&(meta_ref, root_ref)) = cache.get(&cache_key) {
            return Ok(DocumentDirectoryEntry {
                metadata: meta_ref,
                root: root_ref,
                ..entry
            });
        }

        let meta_v3_header = read_v2_page_as_v3(source, entry.metadata, context).await?;
        let (record, raw_revision) =
            decode_asset_with_manifest(project, entry.asset, &meta_v3_header)?;
        let root_v3_header = read_v2_page_as_v3(source, entry.root, context).await?;
        let doc_root = DocumentRootPage::decode(project, &root_v3_header)?;
        if doc_root.asset != entry.asset || doc_root.author_revision != entry.author_revision {
            return Err(damaged("v2 document root identity mismatch"));
        }
        let idx_v3_header = read_v2_page_as_v3(source, doc_root.first_page, context).await?;
        let locations = decode_index(project, entry.asset, &idx_v3_header)?;

        let adapter = domains.iter().find(|a| a.supports(&record.kind));

        let (new_locations, new_meta_bytes) = if let Some(raw_rev) = raw_revision {
            if entry.saved_revision != Some(raw_rev) {
                return Err(damaged("v2 raw_revision disagrees with directory entry"));
            }
            let Some(manifest_group) = locations.first() else {
                return Err(damaged("v2 raw resource missing manifest group"));
            };
            if manifest_group.role != RAW_ROLE
                || manifest_group.first != raw_key(0)
                || manifest_group.last != raw_key(0)
            {
                return Err(damaged("v2 raw resource manifest group header"));
            }
            let mut manifest_bytes = Vec::new();
            for &chunk in &manifest_group.chunks {
                manifest_bytes.extend(read_v2_record(source, chunk, context).await?);
            }
            let v2_manifest = decode_manifest(&manifest_bytes)?;
            let mut role_groups = locations[1..].iter();
            let mut content = Vec::new();
            let mut auxiliary = Vec::new();
            for (idx, blob_ref) in v2_manifest.iter().enumerate() {
                let mut payload = Vec::with_capacity(blob_ref.len as usize);
                if blob_ref.len > 0 {
                    let group = role_groups
                        .next()
                        .ok_or_else(|| damaged("v2 raw role group count"))?;
                    if group.role != RAW_ROLE
                        || group.first != raw_key(idx + 1)
                        || group.last != raw_key(idx + 1)
                    {
                        return Err(damaged("v2 raw role group key"));
                    }
                    for &chunk in &group.chunks {
                        payload.extend(read_v2_record(source, chunk, context).await?);
                    }
                }
                if payload.len() as u64 != blob_ref.len
                    || BlobId::for_bytes(&payload) != blob_ref.blob
                {
                    return Err(damaged("v2 raw role digest mismatch"));
                }
                if idx == 0 {
                    content = payload;
                } else {
                    auxiliary.push((blob_ref.role.clone(), payload));
                }
            }
            if role_groups.next().is_some() {
                return Err(damaged("v2 trailing raw role group"));
            }

            let mut upgraded = transform_raw(RawResourceUpgradeInput {
                asset: entry.asset,
                kind: record.kind.clone(),
                path: record.path.clone(),
                content,
                auxiliary,
            })?;
            upgraded.auxiliary.sort_by(|a, b| a.0.cmp(&b.0));

            let mut v3_manifest = Vec::with_capacity(1 + upgraded.auxiliary.len());
            v3_manifest.push(BlobReference {
                role: CONTENT.into(),
                blob: BlobId::for_bytes(&upgraded.content),
                len: upgraded.content.len() as u64,
            });
            for (role, bytes) in &upgraded.auxiliary {
                v3_manifest.push(BlobReference {
                    role: role.clone(),
                    blob: BlobId::for_bytes(bytes),
                    len: bytes.len() as u64,
                });
            }
            if let Some(adapter) = adapter {
                adapter.validate_resolved_import_manifest(
                    &record.kind,
                    &upgraded.content,
                    &v3_manifest[1..],
                )?;
            }

            let manifest_encoded = encode_manifest(&v3_manifest);
            let _ = decode_manifest(&manifest_encoded)?;
            let mut groups_out = Vec::new();
            groups_out.push(GroupLocation {
                role: RAW_ROLE,
                first: raw_key(0),
                last: raw_key(0),
                chunks: append_chunked_payload(&manifest_encoded, packer).await?,
            });
            if !upgraded.content.is_empty() {
                groups_out.push(GroupLocation {
                    role: RAW_ROLE,
                    first: raw_key(1),
                    last: raw_key(1),
                    chunks: append_chunked_payload(&upgraded.content, packer).await?,
                });
            }
            for (i, (_, bytes)) in upgraded.auxiliary.iter().enumerate() {
                if !bytes.is_empty() {
                    groups_out.push(GroupLocation {
                        role: RAW_ROLE,
                        first: raw_key(i + 2),
                        last: raw_key(i + 2),
                        chunks: append_chunked_payload(bytes, packer).await?,
                    });
                }
            }
            (groups_out, encode_raw_asset(project, record, raw_rev)?)
        } else if let Some(adapter) = adapter.filter(|a| a.supports_document_project_creation()) {
            let mut v2_groups = Vec::with_capacity(locations.len());
            for loc in &locations {
                let mut chunks = Vec::with_capacity(loc.chunks.len());
                for &chunk in &loc.chunks {
                    chunks.push(read_v2_record(source, chunk, context).await?);
                }
                v2_groups.push(ProjectDocumentPageGroup {
                    role: loc.role,
                    first: loc.first,
                    last: loc.last,
                    chunks: chunks.into(),
                });
            }
            let v2_pages = ProjectDocumentPages { groups: v2_groups };
            let canonical_bytes = adapter
                .open_document_pages(entry.asset, &record.kind, &v2_pages)?
                .encode();
            let v3_pages =
                adapter.encode_document_pages(entry.asset, &record.kind, &canonical_bytes)?;
            let _ = adapter.open_document_pages(entry.asset, &record.kind, &v3_pages)?;

            let total_est: usize = v3_pages
                .groups
                .iter()
                .flat_map(|g| g.chunks.iter())
                .map(|c| c.len() + 8)
                .sum();
            packer.ensure_contiguous(total_est);

            let mut groups_out = Vec::with_capacity(v3_pages.groups.len());
            for group in &v3_pages.groups {
                let mut chunks = Vec::with_capacity(group.chunks.len());
                for chunk in group.chunks.iter() {
                    chunks.push(packer.append_dedup(chunk)?);
                }
                groups_out.push(GroupLocation {
                    role: group.role,
                    first: group.first,
                    last: group.last,
                    chunks,
                });
            }
            (groups_out, encode_asset(project, &record)?)
        } else {
            let mut groups_out = Vec::with_capacity(locations.len());
            for loc in &locations {
                let mut chunks = Vec::with_capacity(loc.chunks.len());
                for &chunk in &loc.chunks {
                    let bytes = read_v2_record(source, chunk, context).await?;
                    chunks.push(packer.append_dedup(&bytes)?);
                }
                groups_out.push(GroupLocation {
                    role: loc.role,
                    first: loc.first,
                    last: loc.last,
                    chunks,
                });
            }
            (groups_out, encode_asset(project, &record)?)
        };

        let first_page = append_index_with_packer(project, entry.asset, &new_locations, packer)?;
        let root_bytes = DocumentRootPage {
            asset: entry.asset,
            author_revision: entry.author_revision,
            first_page,
        }
        .encode(project)?;
        let root_ref = packer.append_dedup(&root_bytes)?;
        let meta_ref = packer.append_dedup(&new_meta_bytes)?;
        cache.insert(cache_key, (meta_ref, root_ref));
        Ok(DocumentDirectoryEntry {
            metadata: meta_ref,
            root: root_ref,
            ..entry
        })
    }

    let mut saved_v3_entries = Vec::with_capacity(saved_v2_entries.len());
    for entry in saved_v2_entries {
        saved_v3_entries.push(
            convert_entry(
                source,
                project,
                entry,
                domains,
                &mut packer,
                &mut converted_cache,
                transform_raw,
                &context,
            )
            .await?,
        );
    }

    let author_v3_entries = if v2.author_directory == v2.saved_directory {
        saved_v3_entries.clone()
    } else {
        let mut list = Vec::with_capacity(author_v2_entries.len());
        for entry in author_v2_entries {
            list.push(
                convert_entry(
                    source,
                    project,
                    entry,
                    domains,
                    &mut packer,
                    &mut converted_cache,
                    transform_raw,
                    &context,
                )
                .await?,
            );
        }
        list
    };

    let saved_meta_v2 = read_v2_page_as_v3(source, v2.saved_project_metadata, &context).await?;
    let saved_meta = ProjectMetadata::decode_v2_and_upgrade(project, &saved_meta_v2)?;
    let saved_meta_ref = packer.append_dedup(&saved_meta.encode()?)?;

    let author_meta_ref = if v2.project_metadata == v2.saved_project_metadata {
        saved_meta_ref
    } else {
        let author_meta_v2 = read_v2_page_as_v3(source, v2.project_metadata, &context).await?;
        let author_meta = ProjectMetadata::decode_v2_and_upgrade(project, &author_meta_v2)?;
        packer.append_dedup(&author_meta.encode()?)?
    };

    packer.ensure_contiguous(256 << 10);
    let saved_dir_ref =
        append_directory_with_packer(project, saved_v3_entries.clone(), &mut packer)?;
    let author_dir_ref = if author_v3_entries == saved_v3_entries {
        saved_dir_ref
    } else {
        append_directory_with_packer(project, author_v3_entries.clone(), &mut packer)?
    };

    let result_root = if v2.sequence == 0 {
        None
    } else {
        let page = crate::document_storage::results::ResultIndex::retired_at(v2.sequence)
            .encode_index_page(project)?;
        Some(packer.append_fresh(&page)?)
    };

    let checkpoint_state = Checkpoint {
        sequence: v2.sequence,
        saved_through: v2.saved_through,
        author: author_dir_ref,
        saved: saved_dir_ref,
        metadata: author_meta_ref,
        saved_metadata: saved_meta_ref,
        result_root,
    };
    let checkpoint_ref = packer.append_fresh(&checkpoint_state.encode(project)?)?;
    let head = DocumentStorageHead::at_checkpoint(
        project,
        v2.generation,
        checkpoint_state,
        checkpoint_ref,
    )?;

    let output_segments = packer.stage_all(publisher, &context).await?;
    publisher
        .storage()
        .write_atomic_async(
            &VirtualPath::new(StorageScheme::Project, PROJECT_HEAD_PATH)
                .map_err(storage_read_error)?,
            &head.bytes()?,
            &context,
        )
        .await
        .map_err(storage_read_error)?;
    publisher
        .storage()
        .write_atomic_async(
            &VirtualPath::new(StorageScheme::Project, "project.json")
                .map_err(storage_read_error)?,
            &DocumentStorageBootstrap { project }
                .encode()
                .map_err(|e| damaged(e.to_string()))?,
            &context,
        )
        .await
        .map_err(storage_read_error)?;

    Ok(DocumentProjectUpgradeReport {
        project,
        author_assets: author_v3_entries.len(),
        saved_assets: saved_v3_entries.len(),
        sequence: v2.sequence,
        saved_through: v2.saved_through,
        output_segments,
    })
}

fn append_index_with_packer(
    project: ProjectId,
    asset: AssetId,
    groups: &[GroupLocation],
    packer: &mut SegmentPacker,
) -> Result<Record> {
    packer.ensure_contiguous(PAGE_LIMIT as usize);
    append_index(project, asset, groups, &mut packer.current)
}

fn append_directory_with_packer(
    project: ProjectId,
    entries: Vec<DocumentDirectoryEntry>,
    packer: &mut SegmentPacker,
) -> Result<Record> {
    packer.ensure_contiguous(512 << 10);
    append_directory(project, entries, &mut packer.current)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{
        DesktopProjectStoreProvider, ProjectAccessMode, ProjectLocator, ProjectStoreProvider,
    };
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    #[test]
    fn upgrade_v2_nonzero_sequence_retires_result_index_and_reopens_dirty_author_state() {
        pollster::block_on(async {
            let temp = tempfile::tempdir().unwrap();
            let v2_root = temp.path().join("LegacyV2.cell");
            let v3_root = temp.path().join("UpgradedV3.cell");
            std::fs::create_dir_all(v2_root.join(".cell/document-storage/segments")).unwrap();

            let project: ProjectId = SystemIdGenerator.generate();
            let seg_id = BlobId::for_bytes(b"v2-upgrade-test-segment");
            let mut seg_bytes = Vec::new();
            let mut push_v2 = |mut data: Vec<u8>| -> serde_json::Value {
                if data.get(..4) == Some(b"CDP3") {
                    data[..4].copy_from_slice(b"CDP2");
                }
                let offset = seg_bytes.len() as u64;
                let length = data.len() as u32;
                let digest = BlobId::for_bytes(&data);
                seg_bytes.extend_from_slice(&data);
                serde_json::json!({
                    "segment": seg_id.to_string(),
                    "offset": offset,
                    "length": length,
                    "digest": digest.to_string(),
                })
            };

            let mut manifest = ProjectManifest::new(project, "V2 Nonzero Sequence");
            manifest.format = db::DOCUMENT_STORAGE_FORMAT.into();
            manifest.format_version = 2;
            let mut policies = cell_permission::PolicySet::default();
            let principal =
                crate::host::local_principal(project, crate::host::DOCUMENT_OWNER_NAMESPACE);
            crate::host::bootstrap_local_policy(
                project,
                &mut policies,
                &principal,
                crate::host::DOCUMENT_OWNER_NAMESPACE,
            )
            .unwrap();
            let saved_meta = ProjectMetadata {
                manifest: manifest.clone(),
                policies: policies.clone(),
            };
            manifest.name = "V2 Nonzero Sequence (Dirty)".into();
            let author_meta = ProjectMetadata { manifest, policies };
            let saved_meta_ref = push_v2(saved_meta.encode().unwrap());
            let author_meta_ref = push_v2(author_meta.encode().unwrap());
            let dir_ref = push_v2(
                DocumentDirectoryPage::Leaf(Vec::new())
                    .encode(project)
                    .unwrap(),
            );
            let dummy_ref = push_v2(b"checkpoint".to_vec());

            std::fs::write(
                v2_root.join(format!(
                    ".cell/document-storage/segments/{}.dat",
                    seg_id.hex()
                )),
                &seg_bytes,
            )
            .unwrap();
            std::fs::write(
                v2_root.join("project.json"),
                serde_json::to_vec(&serde_json::json!({
                    "format": db::DOCUMENT_STORAGE_FORMAT,
                    "version": 2,
                    "project": project.to_string(),
                }))
                .unwrap(),
            )
            .unwrap();
            std::fs::write(
                v2_root.join(".cell/HEAD.json"),
                serde_json::to_vec(&serde_json::json!({
                    "schema": "cell.document-project.head",
                    "version": 2,
                    "project": project.to_string(),
                    "generation": 5,
                    "sequence": 17,
                    "saved_through": 12,
                    "checkpoint_through": 17,
                    "checkpoint": dummy_ref,
                    "wal_tail": dummy_ref,
                    "author_directory": dir_ref,
                    "saved_directory": dir_ref,
                    "project_metadata": author_meta_ref,
                    "saved_project_metadata": saved_meta_ref,
                    "result_root": null,
                }))
                .unwrap(),
            )
            .unwrap();

            let provider =
                DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
            let report = provider
                .upgrade_v2_document_project(&v2_root, &v3_root, |input| {
                    Ok(RawResourceUpgradeOutput {
                        content: input.content,
                        auxiliary: input.auxiliary,
                    })
                })
                .await
                .unwrap();
            assert_eq!((report.sequence, report.saved_through), (17, 12));

            let reopened = provider
                .open_document_project(
                    ProjectLocator::DesktopPath(v3_root),
                    ProjectAccessMode::Writable,
                )
                .await
                .unwrap();
            let state = reopened.state().unwrap();
            assert_eq!(state.author, 17);
            assert_eq!(state.saved_through, 12);
            assert!(state.dirty);
        });
    }
}
