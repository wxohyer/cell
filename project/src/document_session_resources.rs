//! Resolved imports and exact immutable reads over the ordinary directory and segment graph.
use super::*;
use crate::{
    ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectResourceBlob,
    ProjectResourceBlobRequest,
};
use db::{AssetRevisionId, BlobReference};

pub(super) const MAX_AUXILIARY_ROLES: usize = PROJECT_DOCUMENT_MAX_GROUPS - 2;
const MANIFEST_MAGIC: [u8; 5] = *b"CDRM\x01";
const MANIFEST_ENTRY_FIXED_BYTES: usize = 1 + 32 + 8;
const MAX_MANIFEST_BYTES: u64 = (MANIFEST_MAGIC.len()
    + 2
    + (MAX_AUXILIARY_ROLES + 1) * (MANIFEST_ENTRY_FIXED_BYTES + MAX_ROLE_BYTES))
    as u64;
const MAX_ROLE_BYTES: usize = 128;
pub(super) const MAX_REFERENCE_COUNT: usize = 4096;
pub(super) const RAW_ROLE: u8 = 0;
pub(super) const CONTENT: &str = "content";

pub(super) struct CachedRawLayout {
    image: BlobId,
    asset: AssetId,
    revision: AssetRevisionId,
    layout: Arc<RawLayout>,
}

struct RawLayout {
    manifest: Vec<BlobReference>,
    groups: Vec<GroupLocation>,
}

pub(super) fn valid_role(role: &str) -> bool {
    !role.is_empty() && role.len() <= MAX_ROLE_BYTES && !role.chars().any(char::is_control)
}

pub(super) fn raw_key(ordinal: usize) -> [u8; 16] {
    (ordinal as u128).to_be_bytes()
}

pub(super) fn encode_manifest(blobs: &[BlobReference]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend(MANIFEST_MAGIC);
    bytes.extend((blobs.len() as u16).to_le_bytes());
    for blob in blobs {
        bytes.push(blob.role.len() as u8);
        bytes.extend(blob.role.as_bytes());
        bytes.extend(blob.blob.as_bytes());
        bytes.extend(blob.len.to_le_bytes());
    }
    bytes
}

pub(super) fn decode_manifest(mut bytes: &[u8]) -> Result<Vec<BlobReference>> {
    if read_field::<5>(&mut bytes)? != MANIFEST_MAGIC {
        return Err(damaged("raw document manifest format"));
    }
    let count = usize::from(u16::from_le_bytes(read_field(&mut bytes)?));
    if count == 0
        || count > MAX_AUXILIARY_ROLES + 1
        || count > bytes.len() / MANIFEST_ENTRY_FIXED_BYTES
    {
        return Err(damaged("raw document manifest role count"));
    }
    let mut blobs = Vec::with_capacity(count);
    for _ in 0..count {
        let [length] = read_field::<1>(&mut bytes)?;
        let (role, rest) = bytes
            .split_at_checked(usize::from(length))
            .ok_or_else(|| damaged("raw document manifest role length"))?;
        bytes = rest;
        let role = std::str::from_utf8(role)
            .map_err(|_| damaged("raw document manifest role encoding"))?;
        if !valid_role(role) {
            return Err(damaged("raw document manifest role"));
        }
        blobs.push(BlobReference {
            role: role.into(),
            blob: BlobId::from_bytes(read_field(&mut bytes)?),
            len: u64::from_le_bytes(read_field(&mut bytes)?),
        });
    }
    if !bytes.is_empty()
        || blobs[0].role != CONTENT
        || blobs[1..].iter().any(|blob| blob.role == CONTENT)
        || blobs[1..]
            .windows(2)
            .any(|pair| pair[0].role >= pair[1].role)
        || blobs
            .iter()
            .try_fold(0u64, |sum, blob| sum.checked_add(blob.len))
            .is_none_or(|total| total > PROJECT_DOCUMENT_RESOURCE_MAX_BYTES as u64)
    {
        return Err(damaged("invalid exact raw document manifest"));
    }
    Ok(blobs)
}

fn check_raw_layout(manifest: &[BlobReference], groups: &[GroupLocation]) -> Result<()> {
    let expected = manifest
        .iter()
        .enumerate()
        .filter(|(_, blob)| blob.len != 0);
    if groups.len() != expected.clone().count() {
        return Err(damaged("raw document role group count"));
    }
    for ((ordinal, blob), group) in expected.zip(groups) {
        let key = raw_key(ordinal + 1);
        let mut remaining = blob.len;
        if group.role != RAW_ROLE || group.first != key || group.last != key {
            return Err(damaged("raw document role group identity"));
        }
        for chunk in &group.chunks {
            let expected = remaining.min(PAGE_LIMIT as u64);
            let max_framed =
                expected + u64::from(crate::document_storage::segment::MAX_FRAME_OVERHEAD);
            if expected == 0 || u64::from(chunk.length) > max_framed {
                return Err(damaged("raw document chunk length"));
            }
            remaining -= expected;
        }
        if remaining != 0 {
            return Err(damaged("incomplete raw document role"));
        }
    }
    Ok(())
}

fn missing_resource() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::TargetNotFound,
        "requested resource revision or role is absent",
    )
}

pub(super) async fn collect_payload<S: AsyncStorage>(
    reader: &Reader<'_, S>,
    chunks: &[Record],
    reference: Option<&BlobReference>,
    max_bytes: u64,
    read_budget: &mut DocumentStorageReadBudget,
) -> Result<Vec<u8>> {
    let logical_cap = max_bytes.min(PROJECT_DOCUMENT_RESOURCE_MAX_BYTES as u64);
    if reference.is_some_and(|reference| reference.len > logical_cap) {
        return Err(budget("raw resource payload exceeds read budget"));
    }
    let physical = chunks
        .iter()
        .map(|chunk| u64::from(chunk.length))
        .sum::<u64>();
    let overhead = (chunks.len() as u64).saturating_mul(u64::from(
        crate::document_storage::segment::MAX_FRAME_OVERHEAD,
    ));
    if physical > logical_cap.saturating_add(overhead) {
        return Err(budget("raw resource payload exceeds read budget"));
    }
    let cap_hint = reference.map_or(physical as usize, |r| r.len as usize);
    let mut bytes = Vec::with_capacity(cap_hint);
    for decoded in reader.read_records(chunks, PAGE_LIMIT, read_budget).await? {
        if (bytes.len() + decoded.len()) as u64 > logical_cap {
            return Err(budget("raw resource payload exceeds read budget"));
        }
        bytes.extend_from_slice(&decoded);
    }
    if reference.is_some_and(|reference| {
        reference.len != bytes.len() as u64 || reference.blob != BlobId::for_bytes(&bytes)
    }) {
        return Err(damaged("raw resource payload digest"));
    }
    Ok(bytes)
}

impl<S: AsyncStorage> Session<S> {
    async fn selected_resource_metadata(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        asset: AssetId,
        revision: Option<AssetRevisionId>,
        read_budget: &mut DocumentStorageReadBudget,
    ) -> Result<(DocumentDirectoryEntry, AssetRecord, Option<AssetRevisionId>)> {
        let saved = reader
            .lookup(
                DocumentDirectorySource::Saved(head.saved_directory),
                asset,
                read_budget,
            )
            .await?;
        let current = saved.and_then(|entry| entry.saved_revision);
        let entry = if let Some(revision) = revision {
            saved.filter(|_| current == Some(revision))
        } else if head.author_directory == head.saved_directory {
            saved
        } else {
            reader
                .lookup(
                    DocumentDirectorySource::Author(head.author_directory),
                    asset,
                    read_budget,
                )
                .await?
        }
        .ok_or_else(missing_resource)?;
        let bytes = reader
            .read_record(entry.metadata, PAGE_LIMIT, read_budget)
            .await?;
        let (mut asset, manifest) = decode_asset_with_manifest(self.project(), asset, &bytes)?;
        asset.current_revision = current;
        if let Some(raw_revision) = manifest
            && (current.is_some_and(|pin| pin != raw_revision)
                || entry.saved_revision != Some(raw_revision))
        {
            return Err(damaged("raw resource author and Saved revision differ"));
        }
        Ok((entry, asset, manifest))
    }

    pub(super) async fn resource_locations(
        &self,
        reader: &Reader<'_, S>,
        entry: DocumentDirectoryEntry,
        read_budget: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<GroupLocation>> {
        let root = reader.read_document_root(entry, read_budget).await?;
        let bytes = reader
            .read_record(root.first_page, PAGE_LIMIT, read_budget)
            .await?;
        decode_index(self.project(), entry.asset, &bytes)
    }

    pub(super) async fn read_raw_manifest(
        &self,
        reader: &Reader<'_, S>,
        groups: &[GroupLocation],
        read_budget: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<BlobReference>> {
        let Some(manifest) = groups.first() else {
            return Err(damaged("missing raw resource manifest group"));
        };
        if manifest.role != RAW_ROLE || manifest.first != raw_key(0) || manifest.last != raw_key(0)
        {
            return Err(damaged("invalid raw resource manifest group"));
        }
        let index = collect_payload(
            reader,
            &manifest.chunks,
            None,
            MAX_MANIFEST_BYTES,
            read_budget,
        )
        .await?;
        let manifest = decode_manifest(&index)?;
        check_raw_layout(&manifest, &groups[1..])?;
        Ok(manifest)
    }

    async fn exact_raw_layout(
        &self,
        reader: &Reader<'_, S>,
        source: (&DocumentStorageHead, BlobId),
        asset: AssetId,
        revision: AssetRevisionId,
        read_budget: &mut DocumentStorageReadBudget,
    ) -> Result<Option<Arc<RawLayout>>> {
        let (head, image) = source;
        if let Ok(cache) = self.raw_layout_cache.lock()
            && let Some(cached) = cache.as_ref()
            && (cached.image, cached.asset, cached.revision) == (image, asset, revision)
        {
            return Ok(Some(Arc::clone(&cached.layout)));
        }
        let (entry, _, raw_revision) = self
            .selected_resource_metadata(reader, head, asset, Some(revision), read_budget)
            .await?;
        if raw_revision.is_none() {
            return Ok(None);
        }
        let groups = self.resource_locations(reader, entry, read_budget).await?;
        let manifest = self.read_raw_manifest(reader, &groups, read_budget).await?;
        let layout = Arc::new(RawLayout { manifest, groups });
        if let Ok(mut cache) = self.raw_layout_cache.lock() {
            *cache = Some(CachedRawLayout {
                image,
                asset,
                revision,
                layout: Arc::clone(&layout),
            });
        }
        Ok(Some(layout))
    }

    // A V3 project retains one Saved revision per asset. Before accepting or publishing an
    // imported document's first edit, ensure no descriptor would lose an exact
    // target. Views, texture pixels, mesh buffers and other auxiliary roles are
    // never loaded. The caller supplies one bounded read budget for the scan.
    pub(super) async fn verify_import_replacements(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        replaced: &BTreeSet<(AssetId, AssetRevisionId)>,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<()> {
        self.verify_remaining_references(reader, head, replaced, &BTreeSet::new(), limit).await
    }

    pub(super) async fn verify_resource_removal(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        removed: &BTreeSet<AssetId>,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<()> {
        self.verify_remaining_references(reader, head, &BTreeSet::new(), removed, limit).await
    }

    async fn verify_remaining_references(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        replaced: &BTreeSet<(AssetId, AssetRevisionId)>,
        removed: &BTreeSet<AssetId>,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<()> {
        let mut after = None;
        loop {
            let rows = reader
                .directory_entries(
                    DocumentDirectorySource::Author(head.author_directory),
                    after,
                    128,
                    limit,
                )
                .await?;
            let last = rows.last().map(|row| row.asset);
            let done = rows.len() < 128;
            for row in rows {
                if removed.contains(&row.asset) { continue; }
                let bytes = reader.read_record(row.metadata, PAGE_LIMIT, limit).await?;
                let record = decode_asset(self.project(), row.asset, &bytes)?;
                let Some(adapter) = self
                    .domains
                    .iter()
                    .find(|adapter| adapter.supports(&record.kind))
                else {
                    continue;
                };
                let permission = requirement(self.project(), Some(row.asset), "asset.view")?;
                authorize(&self.metadata.policies, &self.principal, &permission)?;
                let request = ProjectAuthorDocumentRequest {
                    project: self.project(),
                    asset: row.asset,
                    expected_project_revision: ProjectRevision::new(head.sequence),
                    max_bytes: OPEN_BYTES,
                };
                let cached = self.lock().map_err(|e| invalid(e.to_string()))?.opened.get(&row.asset)
                    .filter(|v| v.opened.source == row).map(|v| Arc::clone(&v.opened));
                let references = if let Some(doc) = cached {
                    doc.working.referenced_assets().to_vec()
                } else if let Some(raw) = self
                    .read_raw_execution_source(reader, head, &request, None, limit)
                    .await?
                {
                    raw.references
                } else if adapter.supports_document_pages_for_kind(&record.kind) {
                    self.read_document(reader, head, row.asset, false, None, limit)
                        .await?
                        .working
                        .referenced_assets()
                        .to_vec()
                } else {
                    return Err(unsupported(
                        "cannot verify exact references of this descriptor",
                    ));
                };
                if references.iter().any(|r| removed.contains(&r.asset)) {
                    return Err(invalid(format!("{} 仍在引用待删除的资源，请先解除引用。", record.path.as_str())));
                }
                if references.iter().any(|reference| {
                    reference
                        .pinned_revision
                        .is_some_and(|revision| replaced.contains(&(reference.asset, revision)))
                }) {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::RevisionConflict,
                        format!(
                            "{} 固定引用了导入资源的原始版本，无法替换该保存版本。",
                            record.path.as_str()
                        ),
                    ));
                }
            }
            if done {
                return Ok(());
            }
            after = last;
        }
    }

    /// The single Saved root can safely acquire pins to immutable imports.
    /// Editable documents need a version index before new pins can outlive edits.
    async fn immutable_import(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        asset: AssetId,
        revision: AssetRevisionId,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<AssetKind> {
        let required = requirement(self.project(), Some(asset), "asset.view")?;
        authorize(&self.metadata.policies, &self.principal, &required)?;
        let (_, record, raw) = self
            .selected_resource_metadata(reader, head, asset, Some(revision), limit)
            .await?;
        if raw != Some(revision)
            || !self.domains.iter().any(|domain| {
                domain.supports(&record.kind) && !domain.supports_document_pages_for_kind(&record.kind)
            })
        {
            return Err(unsupported(
                "exact input requires an immutable imported resource",
            ));
        }
        Ok(record.kind)
    }

    pub(super) async fn document_action_sources(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        references: &[crate::ProjectDomainAssetReference],
        requirements: &mut BTreeSet<AuthorizationRequirement>,
    ) -> Result<crate::ProjectDomainDescriptors> {
        if references.len() > MAX_REFERENCE_COUNT {
            return Err(budget("document action source count"));
        }
        let mut limit = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
        let mut saved = Vec::new();
        for reference in references {
            let asset = reference.asset;
            let revision = reference
                .pinned_revision
                .ok_or_else(|| invalid("resource action requires an exact input"))?;
            let kind = self
                .immutable_import(reader, head, asset, revision, &mut limit)
                .await?;
            if reference
                .expected_kind
                .as_ref()
                .is_some_and(|expected| *expected != kind)
            {
                return Err(invalid("document action source kind mismatch"));
            }
            requirements.insert(requirement(self.project(), Some(asset), "asset.view")?);
            let request = ProjectAuthorDocumentRequest {
                project: self.project(),
                asset,
                expected_project_revision: ProjectRevision::new(head.sequence),
                max_bytes: OPEN_BYTES,
            };
            let source = self
                .read_raw_execution_source(reader, head, &request, Some(revision), &mut limit)
                .await?
                .ok_or_else(|| invalid("missing immutable action source"))?;
            let bytes: Arc<[u8]> = source.document.bytes.to_vec().into();
            saved.push(crate::ProjectDomainDescriptor {
                asset,
                revision,
                kind,
                hash: BlobId::for_bytes(&bytes),
                bytes,
            });
        }
        crate::ProjectDomainDescriptors::from_verified_package(self.project(), Vec::new(), saved)
    }

    pub(super) async fn check_new_pins(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        before: &[crate::ProjectDomainAssetReference],
        after: &[crate::ProjectDomainAssetReference],
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<()> {
        let pins = |refs: &[crate::ProjectDomainAssetReference]| {
            refs.iter()
                .filter_map(|r| r.pinned_revision.map(|pin| (r.asset, pin)))
                .collect::<BTreeSet<_>>()
        };
        for &(asset, revision) in pins(after).difference(&pins(before)) {
            self.immutable_import(reader, head, asset, revision, limit)
                .await?;
        }
        Ok(())
    }

    pub(super) async fn read_imported_document_content(
        &self,
        reader: &Reader<'_, S>,
        entry: DocumentDirectoryEntry,
        limit: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<u8>> {
        let groups = self.resource_locations(reader, entry, limit).await?;
        let manifest = self.read_raw_manifest(reader, &groups, limit).await?;
        if manifest.len() != 1 {
            return Err(unsupported(
                "paged author documents do not accept auxiliary roles",
            ));
        }
        let chunks = groups
            .get(1)
            .map_or(&[][..], |group| group.chunks.as_slice());
        collect_payload(reader, chunks, Some(&manifest[0]), OPEN_BYTES, limit).await
    }

    pub(super) async fn read_raw_execution_source(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        request: &ProjectAuthorDocumentRequest,
        pin: Option<AssetRevisionId>,
        read_budget: &mut DocumentStorageReadBudget,
    ) -> Result<Option<ProjectAuthorDocument>> {
        let (entry, asset, raw_revision) = self
            .selected_resource_metadata(reader, head, request.asset, pin, read_budget)
            .await?;
        let adapter = self
            .domains
            .iter()
            .find(|adapter| adapter.supports(&asset.kind));
        if raw_revision.is_none()
            && adapter.is_some_and(|adapter| adapter.supports_document_pages_for_kind(&asset.kind))
        {
            return Ok(None);
        }
        let groups = self.resource_locations(reader, entry, read_budget).await?;
        let manifest = if raw_revision.is_some() {
            Some(self.read_raw_manifest(reader, &groups, read_budget).await?)
        } else {
            None
        };
        let (chunks, reference) = if let Some(manifest) = &manifest {
            let reference = &manifest[0];
            let chunks = if reference.len == 0 {
                &[]
            } else {
                groups[1].chunks.as_slice()
            };
            (chunks, Some(reference))
        } else {
            // Initialization stores nonpaged content in a
            // single role-0 group with zero bounds, or an empty index.
            let chunks = match groups.as_slice() {
                [] => &[][..],
                [group]
                    if group.role == RAW_ROLE
                        && group.first == raw_key(0)
                        && group.last == raw_key(0) =>
                {
                    &group.chunks
                }
                _ => return Ok(None),
            };
            (chunks, None)
        };
        let bytes =
            collect_payload(reader, chunks, reference, request.max_bytes, read_budget).await?;
        let references = if let Some(adapter) = adapter {
            let mut domain_budget = crate::reference_format::Budget::cold();
            crate::domain_preparation::prepare_environment(adapter.as_ref(), &mut domain_budget)?;
            domain_budget.work(bytes.len() as u64)?;
            domain_budget.resident(bytes.len() as u64)?;
            let auxiliary = manifest.as_ref().map_or(&[][..], |manifest| &manifest[1..]);
            adapter.validate_resolved_import_manifest(&asset.kind, &bytes, auxiliary)?;
            let references = adapter.referenced_assets(&bytes)?;
            if references.len() > MAX_REFERENCE_COUNT {
                return Err(budget("document dependency count"));
            }
            self.check_asset_references(reader, head, &references, pin.is_some(), read_budget)
                .await?;
            references
        } else {
            Vec::new()
        };
        Ok(Some(ProjectAuthorDocument {
            project: request.project,
            project_revision: request.expected_project_revision,
            asset: request.asset,
            saved_revision: asset.current_revision,
            references,
            document: crate::ProjectWorkingCopy {
                domain: adapter.map_or_else(
                    || "cell.opaque".into(),
                    |adapter| adapter.domain().to_string(),
                ),
                revision: entry.author_revision,
                bytes: bytes.into(),
                dirty: false,
            },
        }))
    }

    fn exact_blob_selection(
        &self,
        project: ProjectId,
        asset: AssetId,
        expected: Option<ProjectRevision>,
    ) -> PortResult<(DocumentStorageHead, BlobId, ProjectRevision)> {
        if project != self.project() {
            return Err(conflict("resource source belongs to another project"));
        }
        self.authorize_asset_view(asset)?;
        let state = self.lock()?;
        let revision = ProjectRevision::new(state.author.sequence);
        if expected.is_some_and(|expected| expected != revision) {
            return Err(conflict("resource source project revision changed"));
        }
        if state
            .pending
            .as_ref()
            .is_some_and(|pending| pending.relocating)
        {
            return Err(busy());
        }
        Ok((state.durable.clone(), state.durable_image, revision))
    }

    pub(super) async fn exact_blob_manifest(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: AssetRevisionId,
        expected: ProjectRevision,
        context: OperationContext,
    ) -> PortResult<Option<Vec<BlobReference>>> {
        const OP: &str = "read document resource manifest";
        context
            .check(0)
            .map_err(|error| port(OP, storage_read_error(error)))?;
        let _generation = self.read_generation()?;
        let (head, image, _) = self.exact_blob_selection(project, asset, Some(expected))?;
        self.verify_view_image(image, &context).await?;
        let reader = Reader::new(self.publisher.storage(), project, &context);
        let mut read_budget = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
        let layout = self
            .exact_raw_layout(&reader, (&head, image), asset, revision, &mut read_budget)
            .await
            .map_err(|error| port(OP, error))?;
        self.verify_view_image(image, &context).await?;
        if self.exact_blob_selection(project, asset, Some(expected))?.1 != image {
            return Err(conflict("resource manifest changed during read"));
        }
        Ok(layout.map(|layout| layout.manifest.clone()))
    }

    pub(super) async fn exact_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> PortResult<ProjectResourceBlob> {
        const OP: &str = "read exact document resource blob";
        context
            .check(0)
            .map_err(|error| port(OP, storage_read_error(error)))?;
        let _generation = self.read_generation()?;
        let (head, image, project_revision) = self.exact_blob_selection(
            request.project,
            request.asset,
            request.expected_project_revision,
        )?;
        if !valid_role(&request.role) {
            return Err(port(OP, invalid("invalid document resource role")));
        }
        // The public read is charged in returned role bytes. Its storage lookup also
        // reads authenticated HEAD, directory and index pages, even for a one-byte role.
        let payload_limit = request
            .max_bytes
            .min(context.byte_budget.unwrap_or(u64::MAX));
        let io_limit = OPEN_BYTES + PAGE_LIMIT as u64 * 16;
        let io_context = context.clone().with_budget(io_limit);
        self.verify_view_image(image, &io_context).await?;
        let reader = Reader::new(self.publisher.storage(), request.project, &io_context);
        let mut read_budget = DocumentStorageReadBudget::new(io_limit, OPEN_RANGES);
        let layout = self
            .exact_raw_layout(
                &reader,
                (&head, image),
                request.asset,
                request.revision,
                &mut read_budget,
            )
            .await
            .map_err(|error| port(OP, error))?
            .ok_or_else(|| port(OP, missing_resource()))?;
        let (ordinal, reference) = if request.role == CONTENT {
            (0, &layout.manifest[0])
        } else {
            let found = layout.manifest[1..]
                .binary_search_by(|blob| blob.role.cmp(&request.role))
                .map_err(|_| port(OP, missing_resource()))?;
            (found + 1, &layout.manifest[found + 1])
        };
        if reference.len > payload_limit {
            return Err(port(OP, budget("raw resource payload exceeds read budget")));
        }
        let key = raw_key(ordinal + 1);
        let chunks = layout
            .groups
            .binary_search_by_key(&key, |group| group.first)
            .ok()
            .map_or(&[][..], |found| layout.groups[found].chunks.as_slice());
        let bytes = collect_payload(
            &reader,
            chunks,
            Some(reference),
            payload_limit,
            &mut read_budget,
        )
        .await
        .map_err(|error| port(OP, error))?;
        self.verify_view_image(image, &io_context).await?;
        if self
            .exact_blob_selection(request.project, request.asset, Some(project_revision))?
            .1
            != image
        {
            return Err(conflict("resource source changed during read"));
        }
        Ok(ProjectResourceBlob {
            project: request.project,
            project_revision,
            asset: request.asset,
            revision: request.revision,
            role: request.role,
            blob: reference.blob,
            bytes,
        })
    }
}
