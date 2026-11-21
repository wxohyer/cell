//! Document page indexes address
//! opaque domain groups. Project never interprets a domain's chunk bytes.

use super::*;

const GROUP_INDEX_ROLE: u8 = 5;
const PROJECT_METADATA_ROLE: u8 = 6;
const ASSET_METADATA_ROLE: u8 = 7;
const GROUP_HEADER_BYTES: usize = 1 + 16 + 16 + 2;
const REFERENCE_BYTES: usize = 76;
const MAX_GROUPS: usize = 768;
const DIRECTORY_FANOUT: usize = 64;

#[derive(Clone)]
pub(super) struct GroupLocation {
    pub role: u8,
    pub first: [u8; 16],
    pub last: [u8; 16],
    chunks: Vec<Record>,
}

impl GroupLocation {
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

    pub(super) fn same_keys(&self, group: &ProjectDocumentPageGroup) -> bool {
        (self.role, self.first, self.last) == (group.role, group.first, group.last)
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

fn decode_index(project: ProjectId, asset: AssetId, bytes: &[u8]) -> Result<Vec<GroupLocation>> {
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
    let mut groups = Vec::with_capacity(locations.len());
    for location in &locations {
        let mut chunks = Vec::with_capacity(location.chunks.len());
        for chunk in &location.chunks {
            chunks.push(reader.read_record(*chunk, PAGE_LIMIT, limit).await?);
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
}

pub(super) fn encode_asset(project: ProjectId, asset: &AssetRecord) -> Result<Vec<u8>> {
    encode_metadata(project, ASSET_METADATA_ROLE, Some(asset.id), asset)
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
