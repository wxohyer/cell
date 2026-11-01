//! Immutable original package images, validated before any destination rewrite.
use super::*;
use crate::domain_relations::{ProjectDomainAuthorDescriptor, ProjectDomainDescriptor};
pub(super) fn package_sources(
    graph: &ImportCandidateGraph,
    adapters: &[std::sync::Arc<dyn ProjectDomainAdapter>],
) -> Result<crate::ProjectDomainDescriptors, ProjectCommandError> {
    let Some(project) = graph.package_project else {
        if !graph.package_saved_images.is_empty() {
            return Err(invalid(
                "exact historical source images require a verified package source project",
            ));
        }
        return Ok(Default::default());
    };
    if graph.package_sources.len() != graph.assets.len() {
        return Err(invalid(
            "resource package requires complete original source identities",
        ));
    }
    let mut author = Vec::new();
    let mut saved = Vec::new();
    let mut exact = BTreeSet::new();
    let mut assets = BTreeSet::new();
    let mut declared = Vec::new();
    let mut total = 0usize;
    for node in &graph.assets {
        let source = graph
            .package_sources
            .get(&node.key)
            .ok_or_else(|| invalid("original package source missing"))?;
        if !assets.insert(source.asset) {
            return Err(invalid("duplicate original package asset"));
        }
        let raw = crate::resource_package::is_opaque_package_kind(&node.kind);
        let adapter = adapters.iter().find(|a| a.supports(&node.kind));
        if !raw && adapter.is_none() {
            return Err(invalid("package source requires matching domain adapter"));
        }
        if let Some(adapter) = adapter {
            adapter.validate_document(&node.document)?;
            declared.extend(adapter.referenced_assets(&node.document)?);
        }
        total = total
            .checked_add(node.document.len())
            .ok_or_else(|| budget("package source byte budget overflow"))?;
        let images = graph
            .package_saved_images
            .get(&node.key)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        for image in images {
            if BlobId::for_bytes(&image.document) != image.hash
                || !exact.insert((source.asset, image.revision))
            {
                return Err(invalid("duplicate or corrupt exact package source image"));
            }
            if let Some(adapter) = adapter {
                adapter.validate_commit(&image.document)?;
                declared.extend(adapter.referenced_assets(&image.document)?);
            }
            total = total
                .checked_add(image.document.len())
                .ok_or_else(|| budget("package source byte budget overflow"))?;
            saved.push(ProjectDomainDescriptor {
                asset: source.asset,
                revision: image.revision,
                kind: node.kind.clone(),
                hash: image.hash,
                bytes: image.document.clone().into(),
            });
        }
        if source
            .revision
            .is_some_and(|r| !exact.contains(&(source.asset, r)))
        {
            return Err(invalid("package author image has no exact saved baseline"));
        }
        let dirty = source
            .revision
            .and_then(|r| images.iter().find(|i| i.revision == r))
            .is_none_or(|i| i.document != node.document);
        author.push(ProjectDomainAuthorDescriptor {
            project,
            asset: source.asset,
            kind: node.kind.clone(),
            document_revision: 0,
            saved_revision: source.revision,
            dirty,
            hash: BlobId::for_bytes(&node.document),
            bytes: node.document.clone().into(),
        });
    }
    if total > 64 * 1024 * 1024 || declared.len() > IMPORT_GRAPH_REFERENCES {
        return Err(budget(
            "package source context exceeds 64 MiB or reference budget",
        ));
    }
    if graph
        .package_saved_images
        .keys()
        .any(|k| !graph.package_sources.contains_key(k))
    {
        return Err(invalid("historical source key is outside package"));
    }
    for reference in declared {
        if !assets.contains(&reference.asset)
            || reference
                .pinned_revision
                .is_some_and(|r| !exact.contains(&(reference.asset, r)))
        {
            return Err(invalid(
                "package source closure lacks a referenced original exact image",
            ));
        }
    }
    crate::ProjectDomainDescriptors::from_verified_package(project, author, saved)
}

/// Only the original current saved image can share a destination revision. Historical
/// identities stay distinct, including histories with coincidentally identical bodies.
pub(super) fn same_current_image(
    node: &crate::ImportCandidateAsset,
    image: &crate::ImportPackageSavedImage,
    source: &ImportAssetIdentity,
    sources: &crate::ProjectDomainDescriptors,
    seal: &dyn super::super::import_staging::ImportBlobSet,
    staged: &BTreeMap<BlobId, u64>,
) -> Result<bool, ProjectCommandError> {
    if source.revision != Some(image.revision) || image.document != node.document {
        return Ok(false);
    }
    let Some(author) = sources.get_author(source.asset) else {
        return Ok(false);
    };
    let Some(saved) = sources.get(source.asset, Some(image.revision)) else {
        return Ok(false);
    };
    if sources.project() != Some(author.project)
        || author.kind != node.kind
        || saved.kind != node.kind
        || author.saved_revision != Some(image.revision)
        || author.dirty
        || author.bytes.as_ref() != node.document
        || saved.bytes.as_ref() != image.document
        || saved.hash != image.hash
        || BlobId::for_bytes(&node.document) != author.hash
    {
        return Ok(false);
    }
    let roles = |blocks:&[crate::ImportCandidateBlob]|->Result<BTreeMap<String,(BlobId,u64)>,ProjectCommandError> {
        let mut result = BTreeMap::new();
        for block in blocks {
            if block.role=="content" || !limited_text(&block.role,128) || !seal.contains(&block.blob)
                || staged.get(&block.blob.blob_id())!=Some(&block.blob.len())
                || result.insert(block.role.clone(),(block.blob.blob_id(),block.blob.len())).is_some() {
                return Err(invalid("saved-current equivalence contains an invalid or duplicate sealed auxiliary role"));
            }
        }
        Ok(result)
    };
    Ok(roles(&node.blobs)? == roles(&image.blobs)?)
}
