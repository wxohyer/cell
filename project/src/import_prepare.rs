//! Candidate graph preparation; all writes are deferred to existing ChangeSet publication.
use super::*;
use crate::{
    CandidateAssetKey, IMPORT_DESCRIPTOR_BYTES, IMPORT_GRAPH_ASSETS, IMPORT_GRAPH_DESCRIPTOR_BYTES,
    IMPORT_GRAPH_REFERENCES, ImportAssetIdentity, ImportAssetTarget, ImportCandidateGraph,
    ImportDocumentContext, ProjectWorkingCopy,
};
use cell_id::NamespacedIdGenerator;
use cell_storage::{OperationContext, StorageError};
use db::{AssetId, AssetPath, AssetRevisionId, BlobId, BlobReference};
use std::collections::{BTreeMap, BTreeSet};
#[path = "import_package_sources.rs"]
mod import_package_sources;

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
fn budget(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, message)
}
pub(super) fn import_error(error: ProjectResourceSessionError) -> ProjectCommandError {
    match error {
        ProjectResourceSessionError::Command(error) => error,
        ProjectResourceSessionError::Storage(error)
        | ProjectResourceSessionError::Commit(crate::ProjectCommitError::Storage(error)) => {
            storage_error(error)
        }
        error => persistence_error(error),
    }
}
fn storage_error(error: StorageError) -> ProjectCommandError {
    let code = match error {
        StorageError::Cancelled => ProjectErrorCode::Cancelled,
        StorageError::BudgetExceeded { .. } | StorageError::SizeLimitExceeded { .. } => {
            ProjectErrorCode::BudgetExceeded
        }
        _ => ProjectErrorCode::OperationFailed,
    };
    ProjectCommandError::new(code, error.to_string())
}
fn limited_text(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Allocate identities once, validate a complete sealed graph and return an opaque plan.
    /// Reads only: no manifest, CAS, Content, Catalog, Head or history writes occur here.
    pub async fn prepare_import_graph(
        &self,
        request: &ProjectCommandRequest,
        seal: SealedImport,
        graph: ImportCandidateGraph,
        context: &OperationContext,
    ) -> Result<crate::PreparedProjectCommand<G>, ProjectCommandError> {
        self.validate_request(request)?;
        let ProjectCommand::ImportResourceGraph { destination } = &request.command else {
            return Err(invalid(
                "candidate graph requires ImportResourceGraph command",
            ));
        };
        if !limited_text(&request.label, 1024) {
            return Err(budget(
                "import label must contain at most 1024 bytes without control characters",
            ));
        }
        if request.dry_run || request.merge_key.is_some() {
            return Err(invalid(
                "graph preparation requires dry_run=false and no merge key",
            ));
        }
        if graph.assets.is_empty() || graph.assets.len() > IMPORT_GRAPH_ASSETS {
            return Err(budget("candidate graph requires 1..2048 assets"));
        }
        context.check(0).map_err(storage_error)?;
        let (head, staged) = self
            .validate_import_seal(&seal, &request.principal, context)
            .await
            .map_err(import_error)?;
        let destination = crate::transaction::destination_folder(&self.state, destination)?;
        let names = NamespacedIdGenerator::new(*request.command_id.as_raw());
        let mut identities = BTreeMap::<CandidateAssetKey, ImportAssetIdentity>::new();
        let mut input_bytes = 0usize;
        let mut references = 0usize;
        let mut metadata_bytes = 0usize;
        let mut raw_bytes = 0usize;
        for node in &graph.assets {
            let raw = graph.package_sources.contains_key(&node.key)
                && crate::resource_package::is_opaque_package_kind(&node.kind);
            if raw {
                raw_bytes = raw_bytes
                    .checked_add(node.document.len())
                    .ok_or_else(|| budget("raw package byte budget overflow"))?;
                if raw_bytes as u64 > crate::RESOURCE_PACKAGE_MAX_BYTES {
                    return Err(budget("raw package exceeds 512 MiB"));
                }
            } else if node.document.len() > IMPORT_DESCRIPTOR_BYTES {
                return Err(budget("candidate descriptor exceeds 2 MiB"));
            }
            input_bytes = input_bytes
                .checked_add(if raw { 0 } else { node.document.len() })
                .ok_or_else(|| budget("descriptor budget overflow"))?;
            references = references
                .checked_add(node.blobs.len())
                .and_then(|n| n.checked_add(node.bindings.len()))
                .ok_or_else(|| budget("reference budget overflow"))?;
            if input_bytes > IMPORT_GRAPH_DESCRIPTOR_BYTES || references > IMPORT_GRAPH_REFERENCES {
                return Err(budget(
                    "candidate graph exceeds descriptor or reference budget",
                ));
            }
            metadata_bytes = metadata_bytes
                .checked_add(
                    node.path.as_str().len() + node.display_name.len() + node.key.as_str().len(),
                )
                .and_then(|n| {
                    node.tags
                        .iter()
                        .try_fold(n, |n, tag| n.checked_add(tag.len()))
                })
                .and_then(|n| {
                    node.blobs
                        .iter()
                        .try_fold(n, |n, blob| n.checked_add(blob.role.len()))
                })
                .and_then(|n| {
                    node.bindings
                        .keys()
                        .try_fold(n, |n, slot| n.checked_add(slot.len()))
                })
                .ok_or_else(|| budget("candidate metadata budget overflow"))?;
            if metadata_bytes > 4 * 1024 * 1024
                || !limited_text(node.path.as_str(), 1024)
                || node.path.as_str().split('/').count() > 32
            {
                return Err(budget(
                    "candidate metadata exceeds 4 MiB or path depth exceeds 32",
                ));
            }
            if !limited_text(&node.display_name, 1024)
                || node.tags.len() > 64
                || node.tags.iter().any(|tag| !limited_text(tag, 256))
                || matches!(&node.kind, db::AssetKind::Custom(kind) if !limited_text(kind, 128))
            {
                return Err(invalid("invalid candidate name, tags or kind"));
            }
            let asset: AssetId = names.derive(format!("import/asset/{}", node.key.as_str()));
            let revision: AssetRevisionId =
                names.derive(format!("import/revision/{}", node.key.as_str()));
            if self.state.catalog.assets.contains_key(&asset)
                || self.state.catalog.retired_assets.contains_key(&asset)
                || self.state.catalog.revisions.contains_key(&revision)
                || identities
                    .insert(
                        node.key.clone(),
                        ImportAssetIdentity {
                            asset,
                            revision: Some(revision),
                        },
                    )
                    .is_some()
            {
                return Err(invalid(
                    "candidate key or persistent import identity was already used",
                ));
            }
        }
        // Source evidence is verified before deciding whether a saved-current image
        // can share the destination current identity with its identical author image.
        let package_sources =
            import_package_sources::package_sources(&graph, &self.domain_adapters)?;
        let mut package_identities = crate::ProjectDocumentIdentityMap {
            destination_project: Some(self.state.catalog.project_id),
            ..Default::default()
        };
        if !graph.package_sources.is_empty() {
            if graph.package_sources.len() != graph.assets.len() {
                return Err(invalid(
                    "package source identities must cover the whole graph",
                ));
            }
            for (key, images) in &graph.package_saved_images {
                let source = graph
                    .package_sources
                    .get(key)
                    .ok_or_else(|| invalid("historical package source key missing"))?;
                for image in images {
                    let node = graph
                        .assets
                        .iter()
                        .find(|node| &node.key == key)
                        .ok_or_else(|| invalid("historical source candidate missing"))?;
                    let revision: AssetRevisionId = if import_package_sources::same_current_image(
                        node,
                        image,
                        source,
                        &package_sources,
                        &seal,
                        &staged,
                    )? {
                        identities[key]
                            .revision
                            .ok_or_else(|| invalid("current package identity missing"))?
                    } else {
                        names.derive(format!(
                            "import/package/revision/{}/{}",
                            key.as_str(),
                            image.revision
                        ))
                    };
                    if self.state.catalog.revisions.contains_key(&revision) {
                        return Err(invalid(
                            "historical import revision identity was already used",
                        ));
                    }
                    package_identities
                        .revisions
                        .insert((source.asset, image.revision), revision);
                }
            }
            for (key, source) in &graph.package_sources {
                let identity = identities
                    .get(key)
                    .ok_or_else(|| invalid("unknown package source key"))?;
                if package_identities
                    .assets
                    .insert(source.asset, identity.asset)
                    .is_some()
                {
                    return Err(invalid("duplicate package source asset"));
                }
                if let Some(revision) = source.revision.filter(|r| {
                    !graph
                        .package_saved_images
                        .get(key)
                        .is_some_and(|images| images.iter().any(|i| i.revision == *r))
                }) {
                    package_identities.revisions.insert(
                        (source.asset, revision),
                        identity
                            .revision
                            .ok_or_else(|| invalid("package destination has no revision"))?,
                    );
                }
            }
        }
        let mut after = self.state.clone();
        let now = chrono::Utc::now();
        let mut folder_bytes = 0usize;
        let mut new_folders = 0usize;
        // Register the entire candidate identity set before resolving cross-asset references.
        for node in &graph.assets {
            let path = match &destination {
                Some(folder) => AssetPath::new(format!("{folder}/{}", node.path.as_str())),
                None => Ok(node.path.clone()),
            }
            .map_err(|error| invalid(error.to_string()))?;
            if !after.path_is_available(&path) {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::PathConflict,
                    format!("import path already exists: {}", path.as_str()),
                ));
            }
            let parts: Vec<_> = path.as_str().split('/').collect();
            if parts.len() > 32 {
                return Err(budget("import destination makes path deeper than 32"));
            }
            for count in 1..parts.len() {
                let folder = AssetPath::new(parts[..count].join("/"))
                    .map_err(|error| invalid(error.to_string()))?;
                if after.catalog.asset_by_path(&folder).is_some() {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::PathConflict,
                        "import folder conflicts with an asset",
                    ));
                }
                if !after.folders.contains(&folder) {
                    new_folders += 1;
                    folder_bytes = folder_bytes
                        .checked_add(folder.as_str().len())
                        .ok_or_else(|| budget("folder byte budget overflow"))?;
                    if new_folders > 4096 || folder_bytes > 4 * 1024 * 1024 {
                        return Err(budget(
                            "import expands beyond 4096 folders or 4 MiB folder paths",
                        ));
                    }
                    after.folders.insert(folder);
                }
            }
            let identity = identities[&node.key];
            after.catalog.assets.insert(
                identity.asset,
                db::AssetRecord {
                    id: identity.asset,
                    kind: node.kind.clone(),
                    path,
                    display_name: node.display_name.clone(),
                    tags: node.tags.clone(),
                    current_revision: identity.revision,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let mut new_objects = BTreeMap::new();
        let mut used = BTreeMap::new();
        let mut output_bytes = 0usize;
        let mut validation_bytes = 0u64;
        let mut canonical_reference_count = 0usize;
        for node in &graph.assets {
            context.check(0).map_err(storage_error)?;
            if graph.package_sources.contains_key(&node.key)
                && crate::resource_package::is_opaque_package_kind(&node.kind)
            {
                if !node.blobs.is_empty() || !node.bindings.is_empty() {
                    return Err(invalid(
                        "byte-only package resource cannot have domain bindings or auxiliary roles",
                    ));
                }
                let identity = identities[&node.key];
                let content = BlobId::for_bytes(&node.document);
                after.catalog.revisions.insert(
                    identity.revision.unwrap(),
                    db::AssetRevision {
                        id: identity.revision.unwrap(),
                        asset_id: identity.asset,
                        parent: None,
                        author: request.principal.principal(),
                        created_at: now,
                        message: request.label.clone(),
                        blobs: vec![BlobReference {
                            role: "content".into(),
                            blob: content,
                            len: node.document.len() as u64,
                        }],
                    },
                );
                new_objects.insert(content, node.document.clone());
                continue;
            }
            let mut adapters = self
                .domain_adapters
                .iter()
                .filter(|adapter| adapter.supports(&node.kind));
            let adapter = adapters.next().ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "no domain adapter supports this import kind",
                )
            })?;
            if adapters.next().is_some() {
                return Err(invalid("import kind has ambiguous domain adapters"));
            }
            let identity = identities[&node.key];
            let mut bindings = BTreeMap::new();
            for (slot, target) in &node.bindings {
                if !limited_text(slot, 256) {
                    return Err(invalid("invalid import binding slot"));
                }
                let target = match target {
                    ImportAssetTarget::Candidate { key, pinned } => {
                        let mut identity = *identities
                            .get(key)
                            .ok_or_else(|| invalid("binding references an absent candidate"))?;
                        if !pinned {
                            identity.revision = None;
                        }
                        identity
                    }
                    ImportAssetTarget::Existing(identity) => {
                        let record = self
                            .state
                            .catalog
                            .assets
                            .get(&identity.asset)
                            .ok_or_else(|| invalid("binding references an inactive asset"))?;
                        if identity.revision.is_some_and(|revision| {
                            !self
                                .state
                                .catalog
                                .revisions
                                .get(&revision)
                                .is_some_and(|r| r.asset_id == record.id)
                        }) {
                            return Err(invalid(
                                "existing binding revision has a wrong owner or is absent",
                            ));
                        }
                        *identity
                    }
                    ImportAssetTarget::CandidateRevision {
                        key,
                        source_revision,
                    } => {
                        if graph.package_project.is_none() {
                            return Err(invalid(
                                "exact candidate history requires a verified current resource package source project",
                            ));
                        }
                        let source = graph
                            .package_sources
                            .get(key)
                            .ok_or_else(|| invalid("exact package candidate source missing"))?;
                        package_identities.remap(ImportAssetIdentity {
                            asset: source.asset,
                            revision: Some(*source_revision),
                        })?
                    }
                };
                bindings.insert(slot.clone(), target);
            }
            let mut roles = BTreeSet::new();
            let mut blobs = Vec::new();
            for input in &node.blobs {
                if !limited_text(&input.role, 128)
                    || input.role == "content"
                    || !roles.insert(&input.role)
                    || !seal.contains(&input.blob)
                    || staged.get(&input.blob.blob_id()) != Some(&input.blob.len())
                {
                    return Err(invalid(
                        "invalid, duplicate, primary, or foreign staged blob role",
                    ));
                }
                validation_bytes = validation_bytes
                    .checked_add(input.blob.len())
                    .ok_or_else(|| budget("validation byte budget overflow"))?;
                if validation_bytes > 16 * 1024 * 1024 * 1024 {
                    return Err(budget("graph block validation exceeds 16 GiB"));
                }
                blobs.push(BlobReference {
                    role: input.role.clone(),
                    blob: input.blob.blob_id(),
                    len: input.blob.len(),
                });
                used.insert(input.blob.blob_id(), input.blob.len());
            }
            let import_context = ImportDocumentContext {
                destination_project: Some(self.state.catalog.project_id),
                identity,
                kind: &node.kind,
                blobs: &blobs,
                bindings: &bindings,
            };
            let bytes = if let Some(source) = graph.package_sources.get(&node.key) {
                // Validate every declared pin before dispatch, including adapters
                // overriding the new entry point. Never substitute current/latest.
                for reference in adapter.referenced_assets(&node.document)? {
                    package_identities.remap(ImportAssetIdentity {
                        asset: reference.asset,
                        revision: reference.pinned_revision,
                    })?;
                }
                adapter.prepare_package_document_with_sources(
                    source.asset,
                    &node.document,
                    &import_context,
                    &package_identities,
                    &package_sources,
                )?
            } else {
                adapter.prepare_import_document(&node.document, &import_context)?
            };
            output_bytes = output_bytes
                .checked_add(bytes.len())
                .ok_or_else(|| budget("canonical descriptor budget overflow"))?;
            if bytes.len() > IMPORT_DESCRIPTOR_BYTES || output_bytes > IMPORT_GRAPH_DESCRIPTOR_BYTES
            {
                return Err(budget("canonical import descriptors exceed budget"));
            }
            adapter.validate_commit(&bytes)?;
            let actual = adapter.referenced_assets(&bytes)?;
            canonical_reference_count = canonical_reference_count
                .checked_add(actual.len())
                .ok_or_else(|| budget("canonical reference budget overflow"))?;
            if canonical_reference_count > IMPORT_GRAPH_REFERENCES {
                return Err(budget("canonical references exceed graph budget"));
            }
            let actual: BTreeSet<_> = actual
                .into_iter()
                .map(|r| (r.asset, r.pinned_revision))
                .collect();
            if bindings
                .values()
                .any(|binding| !actual.contains(&(binding.asset, binding.revision)))
            {
                return Err(invalid(
                    "domain import omitted or changed a resolved binding",
                ));
            }
            let mut blob_validator =
                adapter.begin_import_blob_validation(&node.kind, &bytes, &import_context)?;
            for blob in &blobs {
                let data = publisher
                    .object_bounded(blob.blob, blob.len, context)
                    .await
                    .map_err(|error| import_error(error.into()))?;
                adapter.validate_import_blob(&node.kind, &bytes, &blob.role, &data)?;
                if let Some(validator) = &mut blob_validator {
                    validator.push(blob, &data)?;
                }
            }
            context.check(0).map_err(storage_error)?;
            if let Some(validator) = blob_validator {
                validator.finish()?;
            }
            let content = BlobId::for_bytes(&bytes);
            blobs.insert(
                0,
                BlobReference {
                    role: "content".into(),
                    blob: content,
                    len: bytes.len() as u64,
                },
            );
            after.catalog.revisions.insert(
                identity.revision.expect("allocated revision"),
                db::AssetRevision {
                    id: identity.revision.unwrap(),
                    asset_id: identity.asset,
                    parent: None,
                    author: request.principal.principal(),
                    created_at: now,
                    message: request.label.clone(),
                    blobs,
                },
            );
            after.working_copies.insert(
                identity.asset,
                ProjectWorkingCopy {
                    domain: adapter.domain().to_string(),
                    revision: 0,
                    bytes: bytes.clone().into(),
                    dirty: false,
                },
            );
            new_objects.insert(content, bytes);
        }
        // Exact source revisions are separate immutable destination revisions;
        // the candidate's author image remains its current revision above.
        for node in &graph.assets {
            let Some(images) = graph.package_saved_images.get(&node.key) else {
                continue;
            };
            let source = graph
                .package_sources
                .get(&node.key)
                .ok_or_else(|| invalid("historical source identity missing"))?;
            let asset = identities[&node.key].asset;
            for image in images {
                context.check(0).map_err(storage_error)?;
                let revision = package_identities.revisions[&(source.asset, image.revision)];
                let raw = crate::resource_package::is_opaque_package_kind(&node.kind);
                let mut roles = BTreeSet::new();
                let mut blobs = Vec::new();
                for block in &image.blobs {
                    if block.role == "content"
                        || !limited_text(&block.role, 128)
                        || !roles.insert(&block.role)
                        || !seal.contains(&block.blob)
                        || staged.get(&block.blob.blob_id()) != Some(&block.blob.len())
                    {
                        return Err(invalid(
                            "historical image references an invalid staged role",
                        ));
                    }
                    blobs.push(BlobReference {
                        role: block.role.clone(),
                        blob: block.blob.blob_id(),
                        len: block.blob.len(),
                    });
                    used.insert(block.blob.blob_id(), block.blob.len());
                }
                let bytes = if raw {
                    if !blobs.is_empty() {
                        return Err(invalid("historical byte-only resource has auxiliary roles"));
                    }
                    image.document.clone()
                } else {
                    let adapter = self
                        .domain_adapters
                        .iter()
                        .find(|a| a.supports(&node.kind))
                        .ok_or_else(|| invalid("historical domain adapter missing"))?;
                    let bindings: BTreeMap<_, _> = adapter
                        .referenced_assets(&image.document)?
                        .into_iter()
                        .enumerate()
                        .map(|(i, r)| {
                            Ok((
                                format!("source.{i}"),
                                package_identities.remap(ImportAssetIdentity {
                                    asset: r.asset,
                                    revision: r.pinned_revision,
                                })?,
                            ))
                        })
                        .collect::<Result<_, ProjectCommandError>>()?;
                    let ctx = ImportDocumentContext {
                        destination_project: Some(after.catalog.project_id),
                        identity: ImportAssetIdentity {
                            asset,
                            revision: Some(revision),
                        },
                        kind: &node.kind,
                        blobs: &blobs,
                        bindings: &bindings,
                    };
                    let bytes = adapter.prepare_package_document_with_sources(
                        source.asset,
                        &image.document,
                        &ctx,
                        &package_identities,
                        &package_sources,
                    )?;
                    adapter.validate_commit(&bytes)?;
                    output_bytes = output_bytes
                        .checked_add(bytes.len())
                        .ok_or_else(|| budget("historical descriptor budget overflow"))?;
                    if bytes.len() > IMPORT_DESCRIPTOR_BYTES
                        || output_bytes > IMPORT_GRAPH_DESCRIPTOR_BYTES
                    {
                        return Err(budget("historical canonical descriptors exceed budget"));
                    }
                    let mut blob_validator =
                        adapter.begin_import_blob_validation(&node.kind, &bytes, &ctx)?;
                    for blob in &blobs {
                        let data = publisher
                            .object_bounded(blob.blob, blob.len, context)
                            .await
                            .map_err(|e| import_error(e.into()))?;
                        adapter.validate_import_blob(&node.kind, &bytes, &blob.role, &data)?;
                        if let Some(validator) = &mut blob_validator {
                            validator.push(blob, &data)?;
                        }
                    }
                    context.check(0).map_err(storage_error)?;
                    if let Some(validator) = blob_validator {
                        validator.finish()?;
                    }
                    bytes
                };
                let content = BlobId::for_bytes(&bytes);
                blobs.insert(
                    0,
                    BlobReference {
                        role: "content".into(),
                        blob: content,
                        len: bytes.len() as u64,
                    },
                );
                if identities[&node.key].revision == Some(revision) {
                    // Reuse is provisional until the official domain remapping and all
                    // auxiliary-role validations above produce the same complete image.
                    let current = after
                        .catalog
                        .revisions
                        .get(&revision)
                        .ok_or_else(|| invalid("shared current revision missing"))?;
                    let role_map = |values: &[BlobReference]| {
                        values
                            .iter()
                            .map(|b| (b.role.clone(), (b.blob, b.len)))
                            .collect::<BTreeMap<_, _>>()
                    };
                    if current.asset_id != asset
                        || role_map(&current.blobs) != role_map(&blobs)
                        || new_objects
                            .get(&content)
                            .is_none_or(|current_bytes| current_bytes != &bytes)
                    {
                        return Err(invalid(
                            "saved-current reuse lacks an identical canonical body and complete auxiliary roles",
                        ));
                    }
                    continue;
                }
                after.catalog.revisions.insert(
                    revision,
                    db::AssetRevision {
                        id: revision,
                        asset_id: asset,
                        parent: None,
                        author: request.principal.principal(),
                        created_at: now,
                        message: format!("{}（历史来源 {}）", request.label, image.revision),
                        blobs,
                    },
                );
                new_objects.insert(content, bytes);
            }
        }
        if new_objects.keys().any(|hash| staged.contains_key(hash)) {
            return Err(invalid(
                "primary descriptor must not also be staged as a data block",
            ));
        }
        if used != staged {
            return Err(invalid("sealed import contains unreferenced blocks"));
        }
        // Discover authoritative references from canonical bytes only, including exact revisions.
        let mut final_reference_count = 0usize;
        for node in &graph.assets {
            let asset = identities[&node.key].asset;
            if graph.package_sources.contains_key(&node.key)
                && crate::resource_package::is_opaque_package_kind(&node.kind)
            {
                continue;
            }
            let adapter = self
                .domain_adapters
                .iter()
                .find(|adapter| adapter.supports(&node.kind))
                .expect("validated adapter");
            let references = crate::transaction::validate_domain_reference_details(
                &after,
                &request.principal,
                adapter.as_ref(),
                &after.working_copies[&asset].bytes,
            )?;
            final_reference_count = final_reference_count
                .checked_add(references.len())
                .ok_or_else(|| budget("canonical reference budget overflow"))?;
            if final_reference_count > IMPORT_GRAPH_REFERENCES {
                return Err(budget("canonical references exceed graph budget"));
            }
            let targets: BTreeSet<_> = references
                .into_iter()
                .map(|r| (r.asset, r.pinned_revision))
                .collect();
            after
                .catalog
                .dependencies
                .extend(
                    targets
                        .into_iter()
                        .map(|(target, revision)| db::DependencyEdge {
                            source: asset,
                            target,
                            pinned_revision: revision,
                            role: format!("domain:{}", adapter.domain()),
                        }),
                );
        }
        // Package edges include ordinary runtime/interface references, including
        // legitimate references to the owning asset. They are not containment.
        // Canonical domain relation validation below owns composition recursion.
        // Converter candidates retain their original topological constraint.
        if graph.package_sources.is_empty() {
            validate_candidate_dag(&after, &identities)?;
        }
        after.validate().map_err(operation_error)?;
        // A pinned historical version may have different blocks from current.
        // Verify canonical storage now; publication records these same dependencies
        // as read-only journal guards and checks them again on apply/recovery.
        let candidates: BTreeSet<_> = identities.values().map(|identity| identity.asset).collect();
        let mut versions = BTreeSet::new();
        let mut retained_references = 0usize;
        for edge in &after.catalog.dependencies {
            if !candidates.contains(&edge.source) || candidates.contains(&edge.target) {
                continue;
            }
            if let Some(revision) = edge.pinned_revision.or_else(|| {
                after
                    .catalog
                    .assets
                    .get(&edge.target)
                    .and_then(|asset| asset.current_revision)
            }) && versions.insert(revision)
            {
                retained_references = retained_references
                    .checked_add(after.catalog.revisions[&revision].blobs.len())
                    .ok_or_else(|| budget("referenced version block budget overflow"))?;
                if retained_references > IMPORT_GRAPH_REFERENCES {
                    return Err(budget("referenced versions exceed block reference budget"));
                }
            }
        }
        let retained =
            crate::staging::newly_referenced_objects(&self.state, &after, &new_objects, &staged)
                .map_err(|error| import_error(error.into()))?;
        let retained_bytes = retained
            .values()
            .try_fold(0u64, |total, len| total.checked_add(*len));
        if retained.len() > IMPORT_GRAPH_REFERENCES
            || retained.values().any(|len| *len > 64 * 1024 * 1024)
            || retained_bytes.is_none_or(|total| total > 16 * 1024 * 1024 * 1024)
        {
            return Err(budget(
                "referenced versions exceed import validation budget",
            ));
        }
        for (hash, len) in retained {
            context.check(len).map_err(storage_error)?;
            let path = crate::publication::resource_object_path(hash).map_err(storage_error)?;
            let metadata = self
                .storage
                .metadata_async(&path)
                .await
                .map_err(storage_error)?;
            if metadata.is_directory || metadata.len != len {
                return Err(invalid("referenced version object length mismatch"));
            }
            let bounded = context.clone().with_budget(len);
            let bytes = self
                .storage
                .read_async(&path, &bounded)
                .await
                .map_err(storage_error)?;
            if bytes.len() as u64 != len || BlobId::for_bytes(&bytes) != hash {
                return Err(invalid("referenced version object hash mismatch"));
            }
            context.check(len).map_err(storage_error)?;
        }
        let mut forward = Vec::new();
        let mut reverse = Vec::new();
        for folder in after.folders.difference(&self.state.folders) {
            let entry =
                crate::transaction::folder_snapshot(after.catalog.project_id, folder.clone());
            reverse.push(ProjectChange::EntryRemoved {
                target: entry.key.clone(),
            });
            forward.push(ProjectChange::EntryCreated {
                entry: Box::new(entry),
            });
        }
        for identity in identities.values() {
            let entry = crate::transaction::asset_snapshot(
                after.catalog.project_id,
                &after.catalog.assets[&identity.asset],
            );
            forward.push(ProjectChange::EntryCreated {
                entry: Box::new(entry.clone()),
            });
            forward.push(ProjectChange::AssetRevisionChanged {
                asset: identity.asset,
                before: None,
                after: identity.revision,
            });
            reverse.push(ProjectChange::AssetRevisionChanged {
                asset: identity.asset,
                before: identity.revision,
                after: None,
            });
            reverse.push(ProjectChange::EntryRemoved { target: entry.key });
            let edges: Vec<_> = after
                .catalog
                .dependencies
                .iter()
                .filter(|edge| edge.source == identity.asset)
                .cloned()
                .collect();
            if !edges.is_empty() {
                forward.push(ProjectChange::AssetDependenciesChanged {
                    asset: identity.asset,
                    before: vec![],
                    after: edges.clone(),
                });
                reverse.push(ProjectChange::AssetDependenciesChanged {
                    asset: identity.asset,
                    before: edges,
                    after: vec![],
                });
            }
        }
        let mut change = ProjectChangeSet::from_states(
            names.derive("import/change"),
            request.label.clone(),
            None,
            &self.state,
            &after,
            forward,
            reverse,
            "project.resource.import",
            crate::ProjectDependencyImpact {
                affected_assets: identities.values().map(|i| i.asset).collect(),
                blocking_dependents: vec![],
            },
        )
        .with_new_objects(new_objects);
        change.staged_objects = Arc::new(staged);
        let change = self.complete_domain_dependencies(&request.principal, change)?;
        let change = self
            .complete_domain_relations(&request.principal, change, context)
            .await?;
        self.authorize_change_set(&request.principal, &change, false)?;
        if db::ReversibleOperation::<ProjectResourceState>::estimated_bytes(&change)
            > self.history.limits().max_bytes()
        {
            return Err(budget("prepared graph exceeds project history budget"));
        }
        self.validate_change_documents(&change).await?;
        self.validate_import_seal(&seal, &request.principal, context)
            .await
            .map_err(import_error)?;
        Ok(crate::PreparedProjectCommand {
            outcome_ticket: self
                .prepared_outcomes
                .ticket(self.state.catalog.project_id, request),
            request: request.clone(),
            change,
            next_ids: self.ids.clone(),
            head,
            state_epoch: self.state_epoch,
            adapter_count: self.domain_adapters.len(),
            import: Some(crate::import_graph::PreparedImport {
                seal,
                assets: identities,
                context: context.clone(),
            }),
        })
    }
}

fn validate_candidate_dag(
    state: &ProjectResourceState,
    identities: &BTreeMap<CandidateAssetKey, ImportAssetIdentity>,
) -> Result<(), ProjectCommandError> {
    let mut remaining: BTreeMap<AssetId, BTreeSet<AssetId>> = identities
        .values()
        .map(|i| (i.asset, BTreeSet::new()))
        .collect();
    for edge in &state.catalog.dependencies {
        if remaining.contains_key(&edge.target)
            && let Some(targets) = remaining.get_mut(&edge.source)
        {
            targets.insert(edge.target);
        }
    }
    while !remaining.is_empty() {
        let ready: BTreeSet<_> = remaining
            .iter()
            .filter(|(_, targets)| targets.is_empty())
            .map(|(asset, _)| *asset)
            .collect();
        if ready.is_empty() {
            return Err(invalid("candidate dependency graph contains a cycle"));
        }
        for asset in &ready {
            remaining.remove(asset);
        }
        for targets in remaining.values_mut() {
            targets.retain(|asset| !ready.contains(asset));
        }
    }
    Ok(())
}

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "session_import_accept_tests.rs"]
mod session_import_accept_tests;
