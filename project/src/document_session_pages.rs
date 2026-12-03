//! Document page indexes address
//! opaque domain groups. Project never interprets a domain's chunk bytes.

use super::*;

const GROUP_INDEX_ROLE: u8 = 5;
const PROJECT_METADATA_ROLE: u8 = 6;
const ASSET_METADATA_ROLE: u8 = 7;
const GROUP_HEADER_BYTES: usize = 1 + 16 + 16 + 2;
const REFERENCE_BYTES: usize = 76;
const MAX_GROUPS: usize = PROJECT_DOCUMENT_MAX_GROUPS;
const DIRECTORY_FANOUT: usize = 64;

#[derive(Clone)]
pub(super) struct GroupLocation {
    pub role: u8,
    pub first: [u8; 16],
    pub last: [u8; 16],
    pub(super) chunks: Vec<Record>,
}

impl GroupLocation {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn retain_segments(&self, retained: &mut BTreeSet<BlobId>) {
        retained.extend(self.chunks.iter().map(|record| record.segment));
    }

    pub(super) fn append(
        group: &ProjectDocumentPageGroup,
        segment: &mut DocumentSegment,
    ) -> Result<Self> {
        if group.first > group.last
            || group.chunks.is_empty()
            || group.chunks.len() > u16::MAX as usize
        {
            return Err(invalid("invalid document page group"));
        }
        let chunks = group
            .chunks
            .iter()
            .map(|bytes| segment.append_page(bytes))
            .collect::<Result<_>>()?;
        Ok(Self {
            role: group.role,
            first: group.first,
            last: group.last,
            chunks,
        })
    }
}

/// Domain bytes and their immutable storage index. A history entry shares
/// these structures, and replay reuses the index without rewriting its chunks.
pub(super) struct PageBody {
    pub index: Record,
    pub locations: Vec<GroupLocation>,
    pub pages: ProjectDocumentPages,
}

impl PageBody {
    pub fn splice(
        &self,
        project: ProjectId,
        asset: AssetId,
        splices: Vec<ProjectDocumentPageSplice>,
        segment: &mut DocumentSegment,
    ) -> Result<(Self, HistoryCharge)> {
        let mut groups = Vec::new();
        let mut locations = Vec::new();
        let mut cursor = 0;
        let mut charge = HistoryCharge::default();
        let payload_bytes = |group: &ProjectDocumentPageGroup| {
            group.chunks.iter().fold(0usize, |bytes, chunk| {
                bytes
                    .saturating_add(chunk.capacity())
                    .saturating_add(std::mem::size_of::<Vec<u8>>())
            })
        };
        for splice in splices {
            if splice
                .insert
                .windows(2)
                .any(|pair| (pair[0].role, pair[0].last) >= (pair[1].role, pair[1].first))
            {
                return Err(invalid(
                    "unordered or overlapping inserted document group ranges",
                ));
            }
            let end = splice
                .start
                .checked_add(splice.remove)
                .filter(|end| *end <= self.locations.len() && splice.start >= cursor)
                .ok_or_else(|| invalid("overlapping or out-of-range document group splice"))?;
            if splice.remove == 0 && splice.insert.is_empty() {
                return Err(invalid("empty document group splice"));
            }
            if groups
                .len()
                .saturating_add(splice.start - cursor)
                .saturating_add(splice.insert.len())
                > MAX_GROUPS
            {
                return Err(budget("document group count exceeds index limit"));
            }
            for group in &self.pages.groups[splice.start..end] {
                charge.memory = charge.memory.saturating_add(payload_bytes(group));
            }
            groups.extend_from_slice(&self.pages.groups[cursor..splice.start]);
            locations.extend_from_slice(&self.locations[cursor..splice.start]);
            let removed = &self.locations[splice.start..end];
            for location in removed {
                charge.pinned += location
                    .chunks
                    .iter()
                    .map(|r| r.length as usize)
                    .sum::<usize>();
            }
            for group in splice.insert {
                charge.memory = charge.memory.saturating_add(payload_bytes(&group));
                let key = (group.role, group.first, group.last);
                let prior = removed
                    .binary_search_by_key(&key, |loc| (loc.role, loc.first, loc.last))
                    .ok()
                    .map(|i| (&removed[i], &self.pages.groups[splice.start + i]));
                let location = if let Some((old, payload)) = prior {
                    if group.chunks.is_empty() || group.chunks.len() > u16::MAX as usize {
                        return Err(invalid("invalid group chunk count"));
                    }
                    let mut chunks = Vec::with_capacity(group.chunks.len());
                    for (i, bytes) in group.chunks.iter().enumerate() {
                        if payload.chunks.get(i) == Some(bytes) {
                            // This physical record is shared across both index versions.
                            charge.pinned -= old.chunks[i].length as usize;
                            chunks.push(old.chunks[i]);
                        } else {
                            chunks.push(segment.append_page(bytes)?);
                        }
                    }
                    GroupLocation {
                        role: group.role,
                        first: group.first,
                        last: group.last,
                        chunks,
                    }
                } else {
                    GroupLocation::append(&group, segment)?
                };
                charge.pinned += location
                    .chunks
                    .iter()
                    .enumerate()
                    .filter(|(i, record)| {
                        !prior.is_some_and(|(old, _)| old.chunks.get(*i) == Some(*record))
                    })
                    .map(|(_, r)| r.length as usize)
                    .sum::<usize>();
                groups.push(group);
                locations.push(location);
            }
            cursor = end;
        }
        groups.extend_from_slice(&self.pages.groups[cursor..]);
        locations.extend_from_slice(&self.locations[cursor..]);
        let index = append_index(project, asset, &locations, segment)?;
        let index_bytes = self.index.length as usize + index.length as usize;
        charge.pinned += index_bytes;
        let descriptor_bytes =
            |locations: &Vec<GroupLocation>, groups: &Vec<ProjectDocumentPageGroup>| {
                locations.capacity() * std::mem::size_of::<GroupLocation>()
                    + groups.capacity() * std::mem::size_of::<ProjectDocumentPageGroup>()
                    + locations
                        .iter()
                        .map(|location| location.chunks.capacity() * std::mem::size_of::<Record>())
                        .sum::<usize>()
            };
        charge.memory = charge
            .memory
            .saturating_add(descriptor_bytes(&self.locations, &self.pages.groups))
            .saturating_add(descriptor_bytes(&locations, &groups));
        Ok((
            Self {
                index,
                locations,
                pages: ProjectDocumentPages { groups },
            },
            charge,
        ))
    }
}

pub(super) fn append_index(
    project: ProjectId,
    asset: AssetId,
    groups: &[GroupLocation],
    segment: &mut DocumentSegment,
) -> Result<Record> {
    check_groups(groups)?;
    let len = groups
        .iter()
        .try_fold(18_usize, |total, group| {
            total.checked_add(GROUP_HEADER_BYTES + group.chunks.len() * REFERENCE_BYTES)
        })
        .ok_or_else(|| budget("document group index size"))?;
    if len > PAGE_LIMIT as usize - 22 {
        return Err(budget("document group index exceeds one page"));
    }
    let mut bytes = page_buffer(project, GROUP_INDEX_ROLE, len);
    bytes.extend(asset.to_bytes());
    bytes.extend((groups.len() as u16).to_le_bytes());
    for group in groups {
        bytes.push(group.role);
        bytes.extend(group.first);
        bytes.extend(group.last);
        bytes.extend((group.chunks.len() as u16).to_le_bytes());
        for chunk in &group.chunks {
            push_record(&mut bytes, *chunk);
        }
    }
    segment.append_page(&bytes)
}

pub(super) fn decode_index(
    project: ProjectId,
    asset: AssetId,
    bytes: &[u8],
) -> Result<Vec<GroupLocation>> {
    let mut payload = page_payload(project, GROUP_INDEX_ROLE, bytes)?;
    if read_field::<16>(&mut payload)? != asset.to_bytes() {
        return Err(damaged("document group index asset identity"));
    }
    let count = u16::from_le_bytes(read_field(&mut payload)?) as usize;
    if count > MAX_GROUPS || count > payload.len() / (GROUP_HEADER_BYTES + REFERENCE_BYTES) {
        return Err(damaged("invalid document group count"));
    }
    let mut groups = Vec::with_capacity(count);
    for _ in 0..count {
        let [role] = read_field(&mut payload)?;
        let first = read_field(&mut payload)?;
        let last = read_field(&mut payload)?;
        let chunk_count = u16::from_le_bytes(read_field(&mut payload)?) as usize;
        if chunk_count == 0 || chunk_count > payload.len() / REFERENCE_BYTES {
            return Err(damaged("invalid document group chunk count"));
        }
        let chunks = (0..chunk_count)
            .map(|_| {
                let chunk = read_record(&mut payload)?;
                validate_page_ref(chunk)?;
                Ok(chunk)
            })
            .collect::<Result<_>>()?;
        groups.push(GroupLocation {
            role,
            first,
            last,
            chunks,
        });
    }
    if !payload.is_empty() {
        return Err(damaged("trailing document group index bytes"));
    }
    check_groups(&groups)?;
    Ok(groups)
}

fn check_groups(groups: &[GroupLocation]) -> Result<()> {
    if groups.len() > MAX_GROUPS
        || groups
            .iter()
            .any(|group| group.first > group.last || group.chunks.is_empty())
        || groups
            .windows(2)
            .any(|pair| (pair[0].role, pair[0].last) >= (pair[1].role, pair[1].first))
    {
        return Err(damaged("invalid document group ranges"));
    }
    Ok(())
}

pub(super) async fn read_groups<S: AsyncStorage>(
    reader: &Reader<'_, S>,
    project: ProjectId,
    asset: AssetId,
    index: Record,
    limit: &mut DocumentStorageReadBudget,
) -> Result<(Vec<GroupLocation>, ProjectDocumentPages)> {
    let bytes = reader.read_record(index, PAGE_LIMIT, limit).await?;
    let locations = decode_index(project, asset, &bytes)?;
    let all_records: Vec<Record> = locations
        .iter()
        .flat_map(|loc| loc.chunks.iter().copied())
        .collect();
    let mut all_chunks = reader
        .read_records(&all_records, PAGE_LIMIT, limit)
        .await?
        .into_iter();
    let mut groups = Vec::with_capacity(locations.len());
    for location in &locations {
        let mut chunks = Vec::with_capacity(location.chunks.len());
        for _ in 0..location.chunks.len() {
            chunks.push(all_chunks.next().expect("decoded chunk count matches"));
        }
        groups.push(ProjectDocumentPageGroup {
            role: location.role,
            first: location.first,
            last: location.last,
            chunks: chunks.into(),
        });
    }
    Ok((locations, ProjectDocumentPages { groups }))
}

pub(super) fn append_directory(
    project: ProjectId,
    entries: Vec<DocumentDirectoryEntry>,
    segment: &mut DocumentSegment,
) -> Result<Record> {
    if entries.len() <= DIRECTORY_FANOUT {
        return segment.append_page(&DocumentDirectoryPage::Leaf(entries).encode(project)?);
    }
    let mut height = 1;
    let mut children = Vec::new();
    for batch in entries.chunks(DIRECTORY_FANOUT) {
        let page = DocumentDirectoryPage::Leaf(batch.to_vec());
        children.push(append_child(project, page, segment)?);
    }
    while children.len() > DIRECTORY_FANOUT {
        children = children
            .chunks(DIRECTORY_FANOUT)
            .map(|batch| {
                append_child(
                    project,
                    DocumentDirectoryPage::Branch {
                        height,
                        children: batch.to_vec(),
                    },
                    segment,
                )
            })
            .collect::<Result<_>>()?;
        height += 1;
    }
    segment.append_page(&DocumentDirectoryPage::Branch { height, children }.encode(project)?)
}

fn append_child(
    project: ProjectId,
    page: DocumentDirectoryPage,
    segment: &mut DocumentSegment,
) -> Result<DocumentDirectoryChild> {
    let (first, last) = page
        .bounds()
        .ok_or_else(|| damaged("empty document directory child"))?;
    Ok(DocumentDirectoryChild {
        first,
        last,
        page: segment.append_page(&page.encode(project)?)?,
    })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProjectMetadata {
    pub manifest: ProjectManifest,
    pub policies: PolicySet,
}

impl ProjectMetadata {
    pub(super) fn encode(&self) -> Result<Vec<u8>> {
        encode_metadata(self.manifest.project_id, PROJECT_METADATA_ROLE, None, self)
    }

    pub(super) fn decode(project: ProjectId, bytes: &[u8]) -> Result<Self> {
        let decoded: Self = decode_metadata(project, PROJECT_METADATA_ROLE, None, bytes)?;
        let manifest = &decoded.manifest;
        if manifest.project_id != project
            || manifest.format != db::DOCUMENT_STORAGE_FORMAT
            || manifest.format_version != db::DOCUMENT_STORAGE_VERSION
        {
            return Err(damaged("document project metadata identity"));
        }
        manifest.document_folder_paths().map_err(damaged)?;
        // The shared manifest validator currently recognizes the packed bootstrap.
        // Validate its settings and entrypoint contract, after checking the new
        // format and project identity above.
        let mut standard = manifest.clone();
        standard.format = db::PROJECT_FORMAT.into();
        standard.format_version = db::PROJECT_FORMAT_VERSION;
        standard
            .validate()
            .map_err(|error| damaged(error.to_string()))?;
        Ok(decoded)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn decode_v2_and_upgrade(project: ProjectId, bytes: &[u8]) -> Result<Self> {
        let mut decoded: Self = decode_metadata(project, PROJECT_METADATA_ROLE, None, bytes)?;
        if decoded.manifest.project_id != project
            || decoded.manifest.format != db::DOCUMENT_STORAGE_FORMAT
            || decoded.manifest.format_version != 2
        {
            return Err(damaged("v2 document project metadata identity"));
        }
        decoded.manifest.format_version = db::DOCUMENT_STORAGE_VERSION;
        let mut standard = decoded.manifest.clone();
        standard.format = db::PROJECT_FORMAT.into();
        standard.format_version = db::PROJECT_FORMAT_VERSION;
        standard
            .validate()
            .map_err(|error| damaged(error.to_string()))?;
        Ok(decoded)
    }
}

pub(super) fn encode_asset(project: ProjectId, asset: &AssetRecord) -> Result<Vec<u8>> {
    encode_metadata(project, ASSET_METADATA_ROLE, Some(asset.id), asset)
}

#[derive(Serialize, Deserialize)]
struct AssetMetadata {
    #[serde(flatten)]
    record: AssetRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    raw_revision: Option<db::AssetRevisionId>,
}

pub(super) fn encode_raw_asset(
    project: ProjectId,
    record: AssetRecord,
    raw_revision: db::AssetRevisionId,
) -> Result<Vec<u8>> {
    encode_metadata(
        project,
        ASSET_METADATA_ROLE,
        Some(record.id),
        &AssetMetadata {
            record,
            raw_revision: Some(raw_revision),
        },
    )
}

pub(super) fn decode_asset(
    project: ProjectId,
    asset: AssetId,
    bytes: &[u8],
) -> Result<AssetRecord> {
    let record: AssetRecord = decode_metadata(project, ASSET_METADATA_ROLE, Some(asset), bytes)?;
    if record.id != asset || record.current_revision.is_some() {
        return Err(damaged("document asset metadata identity"));
    }
    Ok(record)
}

pub(super) fn decode_asset_with_manifest(
    project: ProjectId,
    asset: AssetId,
    bytes: &[u8],
) -> Result<(AssetRecord, Option<db::AssetRevisionId>)> {
    let page: AssetMetadata = decode_metadata(project, ASSET_METADATA_ROLE, Some(asset), bytes)?;
    if page.record.id != asset || page.record.current_revision.is_some() {
        return Err(damaged("document asset metadata identity"));
    }
    Ok((page.record, page.raw_revision))
}

fn encode_metadata<T: Serialize>(
    project: ProjectId,
    role: u8,
    asset: Option<AssetId>,
    metadata: &T,
) -> Result<Vec<u8>> {
    let payload = serde_json::to_vec(metadata).map_err(|error| invalid(error.to_string()))?;
    let mut bytes = page_buffer(
        project,
        role,
        u64::from(asset.is_some()) as usize * 16 + payload.len(),
    );
    if let Some(asset) = asset {
        bytes.extend(asset.to_bytes());
    }
    bytes.extend(payload);
    Ok(bytes)
}

fn decode_metadata<T: serde::de::DeserializeOwned>(
    project: ProjectId,
    role: u8,
    asset: Option<AssetId>,
    bytes: &[u8],
) -> Result<T> {
    let mut payload = page_payload(project, role, bytes)?;
    if let Some(asset) = asset
        && read_field::<16>(&mut payload)? != asset.to_bytes()
    {
        return Err(damaged("asset metadata page binding"));
    }
    serde_json::from_slice(payload).map_err(|error| damaged(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(key: u8, chunks: &[&[u8]]) -> ProjectDocumentPageGroup {
        ProjectDocumentPageGroup {
            role: 7,
            first: [key; 16],
            last: [key; 16],
            chunks: chunks
                .iter()
                .map(|chunk| chunk.to_vec())
                .collect::<Vec<_>>()
                .into(),
        }
    }

    #[test]
    fn sparse_splices_reuse_unchanged_records_and_reject_ambiguous_ranges() {
        let project = SystemIdGenerator.generate();
        let asset = SystemIdGenerator.generate();
        let mut initial = DocumentSegment::new(project, SystemIdGenerator.generate(), 0);
        let pages = ProjectDocumentPages {
            groups: vec![
                group(1, &[b"keep", b"before"]),
                group(3, &[b"remove"]),
                group(5, &[b"shared"]),
            ],
        };
        let locations = pages
            .groups
            .iter()
            .map(|group| GroupLocation::append(group, &mut initial))
            .collect::<Result<Vec<_>>>()
            .unwrap();
        let index = append_index(project, asset, &locations, &mut initial).unwrap();
        let body = PageBody {
            index,
            pages,
            locations,
        };
        let after = ProjectDocumentPages {
            groups: vec![
                group(1, &[b"keep", b"after"]),
                group(2, &[b"insert"]),
                group(5, &[b"shared"]),
            ],
        };
        let splices = ProjectDocumentPageSplice::between(&body.pages, after);
        assert_eq!(splices.len(), 1);
        assert_eq!(
            (splices[0].start, splices[0].remove, splices[0].insert.len()),
            (0, 2, 2)
        );
        let mut edit = DocumentSegment::new(project, SystemIdGenerator.generate(), 0);
        let (result, charge) = body.splice(project, asset, splices, &mut edit).unwrap();
        assert_eq!(result.locations[0].chunks[0], body.locations[0].chunks[0]);
        assert_ne!(result.locations[0].chunks[1], body.locations[0].chunks[1]);
        assert_eq!(result.locations[2].chunks, body.locations[2].chunks);
        assert_eq!(
            charge.pinned,
            (body.index.length
                + result.index.length
                + body.locations[0].chunks[1].length
                + result.locations[0].chunks[1].length
                + body.locations[1].chunks[0].length
                + result.locations[1].chunks[0].length) as usize
        );
        let no_changes = ProjectDocumentPageSplice::between(&result.pages, result.pages.clone());
        assert!(no_changes.is_empty());

        let duplicated = ProjectDocumentPageSplice {
            start: 0,
            remove: 1,
            insert: vec![group(1, &[b"keep"]), group(1, &[b"keep"])],
        };
        assert!(
            body.splice(project, asset, vec![duplicated], &mut edit)
                .is_err()
        );
        assert!(
            body.splice(
                project,
                asset,
                vec![ProjectDocumentPageSplice {
                    start: 1,
                    remove: usize::MAX,
                    insert: vec![]
                }],
                &mut edit
            )
            .is_err()
        );
    }
}
