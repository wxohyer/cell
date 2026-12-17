//! Resolve a verified .cellpack against the registered domains of a v3 session.
//! Only the existing ImportDocumentResources command owns publication, permissions,
//! revision checks and the result ticket. A v3 directory retains one Saved image.
use super::*;
use cell_id::NamespacedIdGenerator;
use std::sync::Arc;

type Result<T> = std::result::Result<T, ProjectSessionPortError>;
type Domains = [Arc<dyn ProjectDomainAdapter>];
type Imports = BTreeMap<CandidateAssetKey, ImportAssetIdentity>;

fn unsupported(message: &str) -> ProjectSessionPortError {
    ProjectSessionPortError::new(ProjectSessionErrorCode::Unsupported, OPERATION, message)
}

fn conflict() -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::RevisionConflict,
        OPERATION,
        "project changed while preparing resource package",
    )
}

pub(crate) async fn prepare(
    session: &dyn ProjectDocumentSessionPort,
    domains: &Domains,
    bytes: &[u8],
    destination: ProjectEntryRef,
    expected: ProjectRevision,
    command_id: ProjectCommandId,
    context: OperationContext,
) -> Result<ProjectPreparedCommand> {
    check(&context, bytes.len() as u64)?;
    if session.current_revision()? != expected {
        return Err(conflict());
    }
    let project = session.manifest().project_id;
    let folder = import_folder(session, destination, expected, &context).await?;
    let (resources, identities) = resolve(bytes, project, command_id, &folder, domains, &context)?;
    check(&context, 0)?;
    let mut plan = session
        .prepare_project_command(
            expected,
            command_id,
            ProjectCommand::ImportDocumentResources { resources },
        )
        .await?;
    check(&context, 0)?;
    plan.preview.imported_assets = identities;
    Ok(plan)
}

// A browser projection can be partial. Check both roots without opening any
// edit view, and let the command recheck all actual paths, including hidden ones.
async fn import_folder(
    session: &dyn ProjectDocumentSessionPort,
    destination: ProjectEntryRef,
    expected: ProjectRevision,
    context: &OperationContext,
) -> Result<String> {
    let (prefix, children) = destination_children(session, destination, expected, context).await?;
    for i in 1..=10_000 {
        let name = if i == 1 {
            "Imported Package".to_owned()
        } else {
            format!("Imported Package ({i})")
        };
        if !children.contains(&name) {
            return Ok(format!("{prefix}{name}"));
        }
    }
    Err(invalid("no available package destination folder"))
}

async fn destination_children(
    session: &dyn ProjectDocumentSessionPort,
    destination: ProjectEntryRef,
    expected: ProjectRevision,
    context: &OperationContext,
) -> Result<(String, BTreeSet<String>)> {
    let prefix = match destination {
        ProjectEntryRef::Project { id } if id == session.manifest().project_id => String::new(),
        ProjectEntryRef::Folder { path } => format!("{}/", path.as_str()),
        _ => {
            return Err(invalid(
                "package destination must be this project or a folder",
            ));
        }
    };
    let mut found = prefix.is_empty();
    let mut children = BTreeSet::new();
    for source in [ProjectDocumentSource::Author, ProjectDocumentSource::Saved] {
        let mut consider = |path: &AssetPath, folder: bool| {
            let path = path.as_str();
            if source == ProjectDocumentSource::Author
                && folder
                && path == prefix.trim_end_matches('/')
            {
                found = true;
            }
            if let Some(child) = path.strip_prefix(&prefix) {
                found |= source == ProjectDocumentSource::Author;
                children.insert(child.split('/').next().unwrap().to_owned());
            }
        };
        for path in session
            .project_manifest(source)?
            .document_folder_paths()
            .map_err(invalid)?
        {
            consider(&path, true);
        }
        let mut after = None;
        loop {
            check(context, 0)?;
            let page = session.list_project_documents(source, after, 128).await?;
            if source == ProjectDocumentSource::Author && page.revision != expected {
                return Err(conflict());
            }
            for asset in &page.assets {
                consider(&asset.path, false);
            }
            let Some(next) = page.next_after else { break };
            if Some(next) <= after {
                return Err(invalid("package destination directory did not advance"));
            }
            after = Some(next);
        }
    }
    if !found {
        return Err(invalid("package destination folder not found"));
    }
    Ok((prefix, children))
}

// Reuse the portable verifier and each domain's own remapper, not its import
// policy: only selected rows get new identities and paths. Companion blobs
// carried by a selected descriptor are private; outside references are not.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn copy_selection(
    session: &dyn ProjectDocumentSessionPort,
    domains: &Domains,
    bytes: &[u8],
    destination: ProjectEntryRef,
    expected: ProjectRevision,
    command: ProjectCommandId,
    selected: &BTreeSet<AssetId>,
    context: &OperationContext,
) -> Result<Vec<ProjectDocumentResourceImport>> {
    let (prefix, mut occupied) =
        destination_children(session, destination, expected, context).await?;
    let (mut resources, _) = resolve_selected(
        bytes,
        session.manifest().project_id,
        command,
        "",
        domains,
        context,
        Some(selected),
    )?;
    if resources.len() != selected.len() {
        return Err(invalid("incomplete copy selection"));
    }
    for resource in &mut resources {
        let next = crate::transaction::next_available_copy_path(
            prefix.strip_suffix('/'),
            &resource.asset.path,
            |candidate| !occupied.contains(candidate.as_str().rsplit('/').next().unwrap()),
        )
        .map_err(convert)?;
        let leaf = next.as_str().rsplit('/').next().unwrap().to_owned();
        occupied.insert(leaf.clone());
        resource.asset.display_name = leaf;
        resource.asset.path = next;
        resource.asset.message = "复制资源".into();
    }
    Ok(resources)
}

fn adapter<'a>(
    domains: &'a Domains,
    kind: &AssetKind,
) -> Result<Option<&'a dyn ProjectDomainAdapter>> {
    if is_opaque_package_kind(kind) {
        return Ok(None);
    }
    let mut matches = domains.iter().filter(|a| a.supports(kind));
    let matched = matches
        .next()
        .ok_or_else(|| unsupported("missing package domain adapter"))?;
    if matches.next().is_some() {
        return Err(unsupported("ambiguous package domain adapter"));
    }
    Ok(Some(matched.as_ref()))
}

fn same_roles(a: &[BlobReference], b: &[BlobReference]) -> bool {
    // decode already checked unique roles and every sealed object's length/hash.
    let keys = |values: &[BlobReference]| {
        values
            .iter()
            .map(|r| (r.role.clone(), r.blob, r.len))
            .collect::<BTreeSet<_>>()
    };
    keys(a) == keys(b)
}

// Match the exact *typed* set regardless of the ordering chosen by a domain
// after remapping IDs. All edges must terminate inside this package, never in
// an existing document with an accidentally matching identifier.
fn references(
    input: &[ProjectDomainAssetReference],
    sources: &ProjectDomainDescriptors,
    identities: Option<&ProjectDocumentIdentityMap>,
) -> Result<BTreeSet<(AssetId, Option<db::AssetRevisionId>, bool)>> {
    input
        .iter()
        .map(|r| {
            let owner = sources
                .get_author(r.asset)
                .ok_or_else(|| invalid("package document references an absent asset"))?;
            if r.expected_kind
                .as_ref()
                .is_some_and(|kind| *kind != owner.kind)
                || r.pinned_revision
                    .is_some_and(|pin| Some(pin) != owner.saved_revision)
            {
                return Err(invalid(
                    "package dependency kind or exact revision mismatch",
                ));
            }
            let mut id = ImportAssetIdentity {
                asset: r.asset,
                revision: r.pinned_revision,
            };
            if let Some(map) = identities {
                id = map.remap(id).map_err(convert)?;
            }
            Ok((id.asset, id.revision, r.expected_kind.is_some()))
        })
        .collect()
}

#[derive(Default)]
struct Images {
    authors: Vec<ProjectDomainAuthorDescriptor>,
    saved: Vec<ProjectDomainDescriptor>,
    bytes: usize,
}

impl Images {
    fn add(
        &mut self,
        project: db::ProjectId,
        id: ImportAssetIdentity,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<()> {
        // Charge both images before copying, even if several raw assets name
        // the same object. ProjectDomainDescriptors verifies this bound again.
        self.bytes = self
            .bytes
            .checked_add(bytes.len() * (1 + usize::from(id.revision.is_some())))
            .ok_or_else(budget)?;
        if self.bytes > 64 << 20 {
            return Err(budget());
        }
        let bytes: Arc<[u8]> = bytes.into();
        let hash = BlobId::for_bytes(&bytes);
        self.authors.push(ProjectDomainAuthorDescriptor {
            project,
            asset: id.asset,
            kind: kind.clone(),
            document_revision: 0,
            saved_revision: id.revision,
            dirty: id.revision.is_none(),
            hash,
            bytes: bytes.clone(),
        });
        if let Some(revision) = id.revision {
            self.saved.push(ProjectDomainDescriptor {
                asset: id.asset,
                revision,
                kind: kind.clone(),
                hash,
                bytes,
            });
        }
        Ok(())
    }

    fn finish(self, project: db::ProjectId) -> Result<ProjectDomainDescriptors> {
        ProjectDomainDescriptors::from_verified_package(project, self.authors, self.saved)
            .map_err(convert)
    }
}

fn resolve(
    bytes: &[u8],
    project: db::ProjectId,
    command: ProjectCommandId,
    folder: &str,
    domains: &Domains,
    context: &OperationContext,
) -> Result<(Vec<ProjectDocumentResourceImport>, Imports)> {
    resolve_selected(bytes, project, command, folder, domains, context, None)
}

fn resolve_selected(
    bytes: &[u8],
    project: db::ProjectId,
    command: ProjectCommandId,
    folder: &str,
    domains: &Domains,
    context: &OperationContext,
    selected: Option<&BTreeSet<AssetId>>,
) -> Result<(Vec<ProjectDocumentResourceImport>, Imports)> {
    let (package, objects) = decode(bytes)?;
    if package.assets.len() > PROJECT_DOCUMENT_IMPORT_MAX_ASSETS {
        return Err(budget());
    }
    let origin = package
        .source_project
        .ok_or_else(|| invalid("missing package origin"))?;
    if selected.is_some() && origin != project {
        return Err(invalid("cannot copy from a different project"));
    }
    let copying = |asset: &AssetId| selected.is_none_or(|ids| ids.contains(asset));
    let names = NamespacedIdGenerator::new(*command.as_raw());
    let mut mapping = ProjectDocumentIdentityMap {
        destination_project: Some(project),
        ..Default::default()
    };
    let mut imports = Imports::new();
    let mut sources = Images::default();
    let mut expanded = 0usize;
    let mut domain_budget = crate::reference_format::Budget::cold();
    for entry in &package.assets {
        check(context, 0)?;
        let source = entry.source;
        let body = entry
            .raw_content
            .map_or(entry.document.as_slice(), |hash| objects[&hash].as_slice());
        match (source.revision, entry.saved_images.as_slice()) {
            (None, []) => {}
            (Some(pin), [image])
                if image.revision == pin
                    && image.document == body
                    && same_roles(&image.blobs, &entry.blobs) => {}
            _ => {
                return Err(unsupported(
                    "v3 需要每项资源只有一个精确版本；请保存修改并移除历史版本引用后重新导出",
                ));
            }
        }
        let size = entry
            .blobs
            .iter()
            .try_fold(body.len(), |sum, b| sum.checked_add(b.len as usize))
            .ok_or_else(budget)?;
        expanded = expanded.checked_add(size).ok_or_else(budget)?;
        if size > PROJECT_DOCUMENT_RESOURCE_MAX_BYTES
            || expanded > PROJECT_DOCUMENT_IMPORT_MAX_BYTES
        {
            return Err(budget());
        }
        check(context, expanded as u64)?;
        if let Some(domain) = adapter(domains, &entry.kind)? {
            crate::domain_preparation::prepare_environment(domain, &mut domain_budget)
                .map_err(convert)?;
            domain.validate_document(body).map_err(convert)?;
            domain.validate_commit(body).map_err(convert)?;
        }
        sources.add(origin, source, &entry.kind, body)?;
        if !copying(&source.asset) {
            continue;
        }
        let asset = names.derive(format!("import/asset/{}", source.asset));
        let revision = names.derive(format!("import/revision/{}", source.asset));
        mapping.assets.insert(source.asset, asset);
        if let Some(pin) = source.revision {
            mapping.revisions.insert((source.asset, pin), revision);
        }
        imports.insert(
            CandidateAssetKey::new(source.asset.to_string()).map_err(convert)?,
            ImportAssetIdentity {
                asset,
                revision: Some(revision),
            },
        );
    }
    let sources = sources.finish(origin)?;
    let mut destinations = Images::default();
    let mut resources = Vec::with_capacity(package.assets.len());
    let mut canonical_bytes = 0usize;
    for entry in &package.assets {
        check(context, 0)?;
        let source = entry.source.asset;
        if !copying(&source) {
            let body = entry
                .raw_content
                .map_or(entry.document.as_slice(), |hash| objects[&hash].as_slice());
            destinations.add(project, entry.source, &entry.kind, body)?;
            continue;
        }
        let key = CandidateAssetKey::new(source.to_string()).map_err(convert)?;
        let identity = imports[&key];
        let path = if selected.is_some() {
            entry.path.clone()
        } else {
            AssetPath::new(format!("{folder}/{}", entry.path.as_str()))
                .map_err(|e| invalid(e.to_string()))?
        };
        if path.as_str().chars().any(char::is_control)
            || path.as_str().split('/').count() > 32
            || entry.display_name.chars().any(char::is_control)
        {
            return Err(invalid("invalid resource package metadata"));
        }
        let declared = references(&entry.references, &sources, None)?;
        if let Some(image) = entry.saved_images.first()
            && references(&image.references, &sources, None)? != declared
        {
            return Err(invalid("package Saved and author dependencies differ"));
        }
        let body = if let Some(domain) = adapter(domains, &entry.kind)? {
            let actual = domain.referenced_assets(&entry.document).map_err(convert)?;
            if references(&actual, &sources, None)? != declared {
                return Err(invalid(
                    "package dependencies differ from original domain references",
                ));
            }
            let bindings = references(&actual, &sources, Some(&mapping))?
                .into_iter()
                .enumerate()
                .map(|(i, (asset, revision, _))| {
                    (
                        format!("source.{i}"),
                        ImportAssetIdentity { asset, revision },
                    )
                })
                .collect();
            let import = ImportDocumentContext {
                destination_project: Some(project),
                identity,
                kind: &entry.kind,
                blobs: &entry.blobs,
                bindings: &bindings,
            };
            // A local duplicate intentionally shares assets outside the
            // selection. Package import, by contrast, requires a complete
            // remap: it cannot retain foreign project references.
            let canonical = if selected.is_some() {
                domain.duplicate_document_with_sources(
                    source,
                    identity.asset,
                    &entry.document,
                    &mapping,
                    &sources,
                )
            } else {
                domain.prepare_package_document_with_sources(
                    source,
                    &entry.document,
                    &import,
                    &mapping,
                    &sources,
                )
            }
            .map_err(convert)?;
            canonical_bytes = canonical_bytes
                .checked_add(canonical.len())
                .ok_or_else(budget)?;
            if canonical.len() > IMPORT_DESCRIPTOR_BYTES
                || canonical_bytes > IMPORT_GRAPH_DESCRIPTOR_BYTES
            {
                return Err(budget());
            }
            domain.validate_commit(&canonical).map_err(convert)?;
            canonical
        } else {
            objects[&entry.raw_content.expect("verified byte-only resource")].clone()
        };
        destinations.add(project, identity, &entry.kind, &body)?;
        resources.push(ProjectDocumentResourceImport {
            asset: db::AssetImport {
                id: identity.asset,
                kind: entry.kind.clone(),
                path,
                display_name: entry.display_name.clone(),
                tags: entry.tags.clone(),
                message: "导入资源包".into(),
                bytes: body,
            },
            revision: identity.revision.expect("allocated package revision"),
            blobs: entry
                .blobs
                .iter()
                .map(|b| ProjectDocumentBlobImport {
                    reference: b.clone(),
                    bytes: objects[&b.blob].clone(),
                })
                .collect(),
        });
    }
    let destinations = destinations.finish(project)?;
    for (entry, resource) in package
        .assets
        .iter()
        .filter(|entry| copying(&entry.source.asset))
        .zip(&resources)
    {
        check(context, 0)?;
        let Some(domain) = adapter(domains, &entry.kind)? else {
            continue;
        };
        let asset = &resource.asset;
        let actual = domain.referenced_assets(&asset.bytes).map_err(convert)?;
        if references(&actual, &destinations, None)?
            != references(&entry.references, &sources, Some(&mapping))?
        {
            return Err(invalid(
                "remapped domain dependencies differ from package identities",
            ));
        }
        if domain.validates_relations()
            && domain.validates_relations_for_kind(&entry.kind)
            && domain
                .validate_relations(asset.id, &asset.bytes, &destinations)
                .map_err(convert)?
                != ProjectDomainRelationCheck::Complete
        {
            return Err(invalid("unresolved package domain relations"));
        }
    }
    Ok((resources, imports))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "document_package_import_tests.rs"]
mod tests;
