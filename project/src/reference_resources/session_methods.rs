//! ProjectResourceSession 的参考资源暂存与持久化准备实现。

#[cfg(feature = "memory-first-authoring")]
use super::*;

#[cfg(feature = "memory-first-authoring")]
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(in super::super) fn stage_reference_resource(
        &self,
        input: &super::super::reference_resource_prepare::ResourcePreparationInput,
        output: super::super::reference_resource_prepare::ResourceProposalOutput,
        b: &mut refs::Budget,
    ) -> Result<ResourceStage, ProjectCommandError> {
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("resource authority missing"))?;
        if let Some(proof) = &input.clean_saved_entrypoint {
            let owner = proof.owner();
            let adapter = self.adapter_for(owner)?;
            refs::require(
                proof.matches_runtime(runtime)
                    && proof.matches_adapter(&adapter)
                    && self
                        .state
                        .working_copies
                        .get(&owner)
                        .is_some_and(|copy| proof.matches_copy(copy)),
                "Saved entrypoint original live source changed",
            )?;
        }
        let original_proposal = output
            .proposal
            .ok_or_else(|| refs::invalid("topology materialization has no proposal"))?;
        self.authorize_change_set(&input.request.command.principal, &original_proposal, false)?;
        super::super::reference_folders::reserve_state(&input.source, 4, b)?;
        super::super::reference_settings::reserve_catalog_copy(&input.source.catalog, 4, b)?;
        let mut candidate = input.source.clone();
        use db::ReversibleOperation;
        original_proposal
            .clone()
            .apply(&mut candidate)
            .map_err(operation_error)?;
        refs::require(
            candidate.catalog.assets.len() <= refs::MAX_ACTIVE_AUTHORS
                && candidate
                    .catalog
                    .assets
                    .len()
                    .checked_add(candidate.catalog.retired_assets.len())
                    .is_some_and(|n| n <= refs::MAX_KNOWN_RESOURCE_IDENTITIES),
            "resource lifecycle inventory/profile",
        )?;
        super::super::reference_dependencies::validate_catalog(&candidate.catalog, b)?;
        super::super::reference_dependencies::reserve_owner_metadata(&runtime.owners, 3, b)?;
        let mut objects = refs::ObjectBatch::default();
        objects.merge_charged(&output.verified_sources, b)?;
        let mut images = runtime.images.clone();
        let mut author = refs::Index::default();
        let mut owners = BTreeMap::new();
        let mut proofs = BTreeMap::<(AssetId, refs::ImageId), refs::ResourceImageProof>::new();
        let mut prepared_canonical_consumed = false;
        for (&owner, copy) in &mut candidate.working_copies {
            if !candidate.catalog.assets.contains_key(&owner) {
                return Err(refs::invalid("nonactive resource working copy"));
            }
            let reused = runtime
                .owners
                .get(&owner)
                .filter(|_slot| {
                    input.source.working_copies.get(&owner).is_some_and(|old| {
                        old.bytes.root_identity() == copy.bytes.root_identity()
                            && old.revision == copy.revision
                    })
                })
                .cloned()
                .or_else(|| {
                    // Only a real restoration can reuse an archived image. An active
                    // owner's changed body must receive its own original-command image.
                    if runtime.owners.contains_key(&owner) {
                        return None;
                    }
                    runtime
                        .archive_value
                        .entries
                        .iter()
                        .flat_map(|e| &e.owners)
                        .find(|old| {
                            old.author.owner == owner && old.author.revision == copy.revision
                        })
                        .map(|old| old.author.clone())
                });
            let slot = if let Some(slot) = reused {
                slot
            } else {
                let record = candidate
                    .catalog
                    .assets
                    .get(&owner)
                    .ok_or_else(|| refs::invalid("resource image record missing"))?;
                let adapter = self
                    .domain_adapters
                    .iter()
                    .find(|a| a.supports(&record.kind))
                    .ok_or_else(|| refs::invalid("resource adapter missing"))?;
                let codec = refs::descriptor(adapter.as_ref())?;
                let d = adapter
                    .persistence_descriptor()
                    .ok_or_else(|| refs::invalid("resource codec absent"))?;
                let bound = copy.bytes.size_upper_bound() as u64;
                refs::require(bound <= d.max_body_bytes, "resource full image input")?;
                let prepared = output
                    .prepared_canonical
                    .as_ref()
                    .filter(|proof| proof.owner() == owner);
                let prepared_bytes = if let Some(proof) = prepared {
                    let bytes = proof.validate(input, owner, copy, &codec)?;
                    prepared_canonical_consumed = true;
                    bytes.clone()
                } else {
                    let canonical_bound = match input.request.command.command {
                        ProjectCommand::CreateAsset { .. } => {
                            adapter.initial_document_size_upper_bound()
                        }
                        ProjectCommand::DuplicateAssets { .. } => {
                            adapter.duplicate_document_size_upper_bound(bound as usize)
                        }
                        ProjectCommand::ImportResourceGraph { .. } => {
                            crate::domain_preparation::canonical_upper(
                                adapter.as_ref(),
                                copy.bytes.materialize(d.max_body_bytes as usize)?,
                                b,
                            )?
                        }
                        ProjectCommand::ApplySemanticAction { .. } => {
                            output.resource_output_bound.map(|n| n as usize)
                        }
                        _ => None,
                    }
                    .ok_or_else(|| {
                        refs::invalid("new Full image lacks bounded original factory/remap")
                    })? as u64;
                    refs::require(
                        canonical_bound > 0 && canonical_bound <= d.max_body_bytes,
                        "resource canonical controlled output bound",
                    )?;
                    let upper = canonical_bound
                        .checked_mul(16)
                        .and_then(|n| n.checked_add(bound.checked_mul(4)?))
                        .and_then(|n| n.checked_add(65536))
                        .ok_or_else(|| refs::budget("resource canonical admission"))?;
                    b.work(upper)?;
                    b.stage(upper)?;
                    b.resident(upper)?;
                    let original = copy.bytes.materialize(d.max_body_bytes as usize)?;
                    let (working, canonical) = crate::domain_preparation::with_open_budget(
                        adapter.as_ref(),
                        owner,
                        original,
                        b,
                        |_b, original, _bounded| {
                            let (working, canonical) =
                                crate::domain_preparation::open_canonical_root(
                                    adapter.as_ref(),
                                    owner,
                                    original,
                                    canonical_bound,
                                )?;
                            let metrics = working.preparation_metrics();
                            Ok(((working, canonical), metrics))
                        },
                    )?;
                    crate::ProjectDocumentBytes::with_baseline(working, canonical)
                };
                let working = prepared_bytes
                    .working_state()
                    .ok_or_else(|| refs::invalid("resource canonical owning root missing"))?;
                refs::require(
                    working.schema() == codec.working_schema,
                    "resource full codec",
                )?;
                let canonical = prepared_bytes.materialize(d.max_body_bytes as usize)?;
                let body = objects.raw(runtime.project, Arc::from(canonical), b)?;
                if let Some(proof) = prepared {
                    proof.validate_raw(&body)?;
                }
                let image_id = resource_image_id(
                    runtime.project,
                    input.request.command.command_id,
                    owner,
                    copy.revision,
                    body.digest,
                );
                super::super::reference_dependencies::validate_current_owner(
                    &candidate.catalog,
                    owner,
                    adapter.domain().as_str(),
                    working.referenced_assets(),
                    b,
                )?;
                let auxiliary = if let Some(import) = &output.import {
                    let identity = import
                        .proof
                        .allocation
                        .values()
                        .find(|identity| identity.asset == owner)
                        .ok_or_else(|| refs::invalid("import author allocation missing"))?;
                    let revision = identity
                        .revision
                        .ok_or_else(|| refs::invalid("import exact input revision missing"))?;
                    let record = candidate
                        .catalog
                        .revisions
                        .get(&revision)
                        .ok_or_else(|| refs::invalid("import exact input revision absent"))?;
                    super::super::reference_dependencies::auxiliary(&record.blobs, b)?
                } else if let Some(package) = &output.copy {
                    let rows = package.author_auxiliary.get(&owner).ok_or_else(|| {
                        refs::invalid("copy exact target author auxiliary metadata missing")
                    })?;
                    super::super::reference_dependencies::clone_blobs(rows, b)?
                } else if let Some(previous) = runtime.owners.get(&owner) {
                    super::super::reference_dependencies::clone_blobs(&previous.auxiliary, b)?
                } else {
                    Vec::new()
                };
                let pinned_content = if let Some(closure) = output.pinned_content.get(&owner) {
                    let upper =
                        refs::encode(closure, refs::CONTROL_BYTES, b)?.len() as u64 * 16 + 4096;
                    b.work(upper)?;
                    b.stage(upper)?;
                    b.resident(upper)?;
                    closure.clone()
                } else {
                    refs::require(
                        working
                            .referenced_assets()
                            .iter()
                            .all(|reference| reference.pinned_revision.is_none()),
                        "new resource requires its complete prepared pin closure",
                    )?;
                    Vec::new()
                };
                let image = refs::Image {
                    pinned_content: super::super::reference_dependencies::clone_blobs(&pinned_content, b)?,
                    auxiliary: super::super::reference_dependencies::clone_blobs(&auxiliary, b)?,
                    author_revision: copy.revision,
                    id: image_id,
                    owner,
                    codec,
                    representation: refs::Representation::Full {
                        semantic_digest: body.digest,
                        body,
                    },
                };
                let reference = objects.put(runtime.project, refs::Role::Image, &image, b)?;
                objects.ledger_image(&reference, &image);
                images = images.put(image_id.to_string(), reference, b)?;
                copy.bytes = prepared_bytes;
                refs::AuthorOwner {
                    pinned_content,
                    auxiliary,
                    owner,
                    image: image_id,
                    revision: copy.revision,
                }
            };
            let slot_ref = objects.put(runtime.project, refs::Role::AuthorOwner, &slot, b)?;
            author = author.put(owner.to_string(), slot_ref, b)?;
            owners.insert(owner, slot);
        }
        refs::require(
            output.prepared_canonical.is_none() || prepared_canonical_consumed,
            "prepared canonical must belong to the one changed active owner",
        )?;
        refs::require(
            owners.keys().eq(candidate.catalog.assets.keys()),
            "resource active resident owner set",
        )?;
        normalize_active_from_sparse(&mut candidate, &owners, &runtime.selections)?;
        let mut changed: BTreeSet<_> = runtime
            .owners
            .keys()
            .chain(owners.keys())
            .filter(|id| runtime.owners.get(id) != owners.get(id))
            .copied()
            .collect();
        if matches!(
            input.request.command.command,
            ProjectCommand::DeleteEntries { .. }
        ) && input
            .source
            .catalog
            .assets
            .keys()
            .any(|id| !candidate.catalog.assets.contains_key(id))
        {
            changed.extend(runtime.owners.keys().copied());
        }
        if matches!(
            input.request.command.command,
            ProjectCommand::ImportResourceGraph { .. }
        ) {
            changed.extend(runtime.owners.keys().copied());
        }
        if let ProjectCommand::DuplicateAssets { assets, .. } = &input.request.command.command {
            changed.extend(assets.iter().copied());
        }
        if let ProjectCommand::SetEntrypoint {
            asset: Some(asset), ..
        } = &input.request.command.command
        {
            changed.insert(*asset);
        }
        for owner in changed {
            for slot in runtime
                .owners
                .get(&owner)
                .into_iter()
                .chain(owners.get(&owner))
            {
                let reference = images
                    .get(&slot.image.to_string(), b)?
                    .ok_or_else(|| refs::invalid("topology related image missing"))?
                    .clone();
                proofs.insert(
                    (owner, slot.image),
                    refs::ResourceImageProof {
                        owner,
                        image: slot.image,
                        reference,
                    },
                );
            }
        }
        // Canonical image installation is part of the SAME proposal; preserve every original copier/evidence field.
        let forward = original_proposal.forward_changes().to_vec();
        let reverse = original_proposal.reverse_changes().to_vec();
        let proposal = original_proposal.rebuild_resource_proposal(
            &input.source,
            &candidate,
            forward,
            reverse,
        )?;
        let mut change = finalize_reference_resource_change(
            &input.source,
            proposal,
            &runtime.owners,
            &owners,
            &runtime.selections,
            b,
        )?;
        let catalog_value = raw_resource_candidate(runtime.catalog_value.as_ref(), &candidate, b)?;
        let catalog = objects.put(
            runtime.project,
            refs::Role::Catalog,
            catalog_value.as_ref(),
            b,
        )?;
        let folder_value = super::super::reference_folders::from_state(&candidate, b)?;
        let folders = objects.put(runtime.project, refs::Role::Folders, &folder_value, b)?;
        let folders_value = Arc::new(folder_value);
        let archive_value = archive_from_state(
            &candidate,
            &runtime.owners,
            &images,
            runtime.archive_value.as_ref(),
            &input.source,
            &self.domain_adapters,
            b,
        )?;
        super::super::reference_resource_archive::validate_archive_metadata(
            &archive_value,
            &candidate.catalog,
            b,
        )?;
        let archive = objects.put(
            runtime.project,
            refs::Role::ResourceArchive,
            &archive_value,
            b,
        )?;
        objects.ledger_archive(&archive, &archive_value)?;
        let archive_value = Arc::new(archive_value);
        let settings_value = Arc::new(crate::settings::current_settings(&candidate));
        let settings = objects.put(
            runtime.project,
            refs::Role::Settings,
            settings_value.as_ref(),
            b,
        )?;
        let mut source_content = Vec::new();
        let mut output_content = Vec::new();
        if let Some(package) = &output.copy {
            for (rows, target) in [
                (&package.source_contents, &mut source_content),
                (&package.output_contents, &mut output_content),
            ] {
                for row in rows {
                    let bytes = output
                        .content_bytes
                        .get(&row.content.blob)
                        .ok_or_else(|| refs::invalid("copy exact materialized content missing"))?;
                    b.work(row.content.len)?;
                    b.stage(row.content.len)?;
                    b.resident(row.content.len)?;
                    let content = objects.raw(runtime.project, bytes.clone(), b)?;
                    refs::require(
                        content.digest == row.content.blob && content.length == row.content.len,
                        "copy actual content proof",
                    )?;
                    target.push(refs::ResourceContentProof {
                        blob_role: row.content.role.clone(),
                        owner: row.owner,
                        revision: row.revision,
                        content,
                    });
                }
            }
        }
        if let Some(import) = &output.import {
            objects.ledger_import_proof(&import.manifest, &import.proof)?;
        }
        let effect = refs::Effect::ResourceTopology {
            before: input.roots.clone(),
            after: refs::ResourceMetadataRoots {
                catalog: catalog.clone(),
                folders: folders.clone(),
                archive: archive.clone(),
                settings: settings.clone(),
            },
            before_owners: runtime.owners.values().cloned().collect(),
            after_owners: owners.values().cloned().collect(),
            source: output.witness,
            images: proofs.into_values().collect(),
            source_content,
            output_content,
            at: input.at,
            allocation: output.allocation,
            forward_diff: objects.put(
                runtime.project,
                refs::Role::Diff,
                &change.forward_changes(),
                b,
            )?,
            reverse_diff: objects.put(
                runtime.project,
                refs::Role::Diff,
                &change.reverse_changes(),
                b,
            )?,
        };
        change = change.with_fresh_entry_producer(
            crate::entry_origin::EntryProducer::from_validated_request(
                runtime.project,
                &input.request.command,
                crate::entry_origin::ProducerKind::SessionCommand,
                Some(input.request.expected.into()),
            ),
        )?;
        let original = objects.put(
            runtime.project,
            refs::Role::Request,
            &refs::RequestDataBorrowed::Author {
                value: &input.request,
            },
            b,
        )?;
        let effect_ref = objects.put(runtime.project, refs::Role::Effect, &effect, b)?;
        let wire = refs::Entry {
            logical_id: change.id,
            label: change.label.clone(),
            origin: refs::Origin::Single {
                request: original.clone(),
            },
            effect: effect_ref,
            forward_requirements: change.authorization_requirements(false).to_vec(),
            reverse_requirements: change.authorization_requirements(true).to_vec(),
            charge: change.estimated_bytes() as u64,
        };
        let stored = objects.put(runtime.project, refs::Role::HistoryEntry, &wire, b)?;
        objects.ledger_entry(&stored, &wire, &effect);
        change = change
            .with_reference_entry(refs::StoredEntry {
                reference: stored,
                effect,
                request: original,
            })
            .with_asset_path_catalogs(
                (runtime.catalog.clone(), runtime.catalog_value.clone()),
                (catalog.clone(), catalog_value.clone()),
                b,
            )?
            .with_resource_archives(
                (runtime.archive.clone(), runtime.archive_value.clone()),
                (archive.clone(), archive_value.clone()),
                b,
            )?
            .with_resource_folders(
                (runtime.folders_ref.clone(), runtime.folders_value.clone()),
                (folders.clone(), folders_value.clone()),
                b,
            )?
            .with_resource_settings(
                (runtime.settings.clone(), runtime.settings_value.clone()),
                (settings.clone(), settings_value.clone()),
                b,
            )?;
        Ok(ResourceStage {
            change,
            catalog,
            catalog_value,
            settings,
            settings_value,
            folders,
            folders_value,
            archive,
            archive_value,
            author,
            images,
            owners,
            objects,
        })
    }
}
