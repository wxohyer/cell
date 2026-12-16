//! 资源拓扑与保存检查点历史条目校验模块：验证 ResourceTopology 与 SavedSelection 的完整来源与证明。

use super::*;

impl<S: AsyncStorage> Images<'_, S> {
    pub(super) async fn topology_entry(
        &mut self,
        reference: &ObjectRef,
        entry: Entry,
        effect: Effect,
        request: RequestData,
        b: &mut Budget,
    ) -> Result<crate::ProjectChangeSet> {
        use db::ReversibleOperation;
        let RequestData::Author { value: original } = request else {
            return Err(invalid("topology original author request missing"));
        };
        let Effect::ResourceTopology {
            before,
            after,
            before_owners,
            after_owners,
            source,
            images: proofs,
            source_content,
            output_content,
            at,
            allocation,
            forward_diff,
            reverse_diff,
        } = &effect
        else {
            return Err(invalid("topology effect kind"));
        };
        require(
            !original.command.dry_run
                && original.command.merge_key.is_none()
                && entry.label == original.command.label,
            "topology original request flags/label",
        )?;
        let tables = save_witness::verify_resource_source(
            self.storage,
            &ObjectBatch::default(),
            self.project,
            source,
            b,
        )
        .await?;
        require(
            source.header.cursor == original.expected
                && before.catalog == source.header.catalog
                && source.header.folders.as_ref() == Some(&before.folders)
                && before.archive == source.header.archive
                && before.settings == source.header.settings
                && before_owners.len() == tables.owners.len()
                && before_owners.iter().all(|o| {
                    tables
                        .owners
                        .get(&o.owner)
                        .is_some_and(|a| same_owner(o, a))
                }),
            "topology exact frozen original source",
        )?;
        let after_catalog: db::ResourceCatalog =
            codec::read(self.storage, &after.catalog, self.project, Role::Catalog, b).await?;
        let after_settings: db::ProjectSettings = codec::read(
            self.storage,
            &after.settings,
            self.project,
            Role::Settings,
            b,
        )
        .await?;
        verify_settings_catalog_source(tables.catalog.as_ref(), &self.state.catalog)?;
        verify_settings_catalog_source(&after_catalog, &self.state.catalog)?;
        require(
            after_owners.len() <= MAX_ACTIVE_AUTHORS
                && after_owners.windows(2).all(|w| w[0].owner < w[1].owner),
            "topology after owner table bound",
        )?;
        let target_owners: BTreeMap<_, _> =
            after_owners.iter().map(|o| (o.owner, o.clone())).collect();
        require(
            target_owners.keys().eq(after_catalog.assets.keys()),
            "topology after complete inventory",
        )?;
        if let crate::ProjectCommand::ApplySemanticAction { asset, .. } = &original.command.command
        {
            require(
                allocation.is_none()
                    && target_owners.keys().eq(tables.owners.keys())
                    && tables.owners.iter().all(|(owner, slot)| {
                        owner == asset || target_owners.get(owner) == Some(slot)
                    })
                    && tables
                        .owners
                        .get(asset)
                        .zip(target_owners.get(asset))
                        .is_some_and(|(before, after)| {
                            before.revision.checked_add(1) == Some(after.revision)
                                && before.auxiliary == after.auxiliary
                        }),
                "resource action exact existing owner transition",
            )?;
        }
        let mut changed: BTreeSet<_> = tables
            .owners
            .keys()
            .chain(target_owners.keys())
            .filter(|id| tables.owners.get(id) != target_owners.get(id))
            .copied()
            .collect();
        if matches!(
            original.command.command,
            crate::ProjectCommand::DeleteEntries { .. }
        ) && tables
            .owners
            .keys()
            .any(|id| !target_owners.contains_key(id))
        {
            changed.extend(tables.owners.keys().copied());
        }
        if let crate::ProjectCommand::SetEntrypoint {
            asset: Some(owner), ..
        } = &original.command.command
        {
            changed.insert(*owner);
        }
        if matches!(allocation, Some(ResourceAllocation::Import { .. })) {
            changed.extend(tables.owners.keys().copied());
        }
        if let Some(ResourceAllocation::Copy { assets, .. }) = allocation {
            changed.extend(assets.iter().map(|(owner, _)| *owner));
        }
        let mut required = BTreeSet::new();
        for owner in changed {
            for slot in tables
                .owners
                .get(&owner)
                .into_iter()
                .chain(target_owners.get(&owner))
            {
                required.insert((owner, slot.image));
            }
        }
        require(
            proofs
                .windows(2)
                .all(|w| (w[0].owner, w[0].image) < (w[1].owner, w[1].image))
                && proofs
                    .iter()
                    .map(|p| (p.owner, p.image))
                    .collect::<BTreeSet<_>>()
                    == required,
            "topology exact related image footprint",
        )?;
        let mut related = BTreeMap::new();
        let expected_original: BTreeSet<_> = required
            .iter()
            .filter_map(|(_, id)| tables.related.contains_key(id).then_some(*id))
            .collect();
        require(
            expected_original.len() == tables.related.len(),
            "topology related source membership exact footprint",
        )?;
        for proof in proofs {
            if let Some((source_ref, original_image)) = tables.related.get(&proof.image) {
                require(
                    original_image.owner == proof.owner,
                    "topology original member owner",
                )?;
                if *source_ref != proof.reference {
                    require(
                        tables
                            .archive
                            .entries
                            .iter()
                            .flat_map(|e| &e.owners)
                            .any(|a| {
                                a.author.owner == proof.owner
                                    && a.author.image == proof.image
                                    && a.image == proof.reference
                            }),
                        "only real Archive member may use a different explicit source representation",
                    )?;
                    self.get_exact(source_ref, proof.image, proof.owner, b)
                        .await?;
                }
            } else {
                require(
                    (!tables.catalog.assets.contains_key(&proof.owner)
                        && !tables.catalog.retired_assets.contains_key(&proof.owner))
                        || matches!(&original.command.command,
                            crate::ProjectCommand::ApplySemanticAction { asset, .. }
                                if *asset == proof.owner
                                    && allocation.is_none()
                                    && tables.owners.contains_key(asset)
                                    && target_owners.get(asset).is_some_and(|slot| slot.image == proof.image)
                                    && tables.owners.get(asset).is_some_and(|slot| slot.image != proof.image)),
                    "existing related image lacks original source membership",
                )?;
            }
            let image = self
                .get_exact(&proof.reference, proof.image, proof.owner, b)
                .await?;
            require(
                image.record.id == proof.image && image.record.owner == proof.owner,
                "topology related typed image",
            )?;
            related.insert((proof.owner, proof.image), image);
        }
        let (_, tombstones) = self
            .hydrate_archive(&before.archive, tables.catalog.as_ref(), b)
            .await?;
        let (after_archive, target_tombstones) = self
            .hydrate_archive(&after.archive, &after_catalog, b)
            .await?;
        let selected_layer = crate::history::reference_resources::project_resource_metadata(
            tables.catalog.as_ref(),
            tables.selected_catalog.as_ref(),
            b,
        )?;
        self.hydrate_archive(&source.header.selected_archive, selected_layer.as_ref(), b)
            .await?;
        let mut source_state = ProjectResourceState {
            catalog: tables.catalog.as_ref().clone(),
            folders: tables.folders.paths.iter().cloned().collect(),
            tombstones,
            entrypoints: tables
                .settings
                .main
                .map(|id| ("main".into(), id))
                .into_iter()
                .collect(),
            working_copies: BTreeMap::new(),
        };
        for (owner, slot) in &tables.owners {
            if let Some(image) = related.get(&(*owner, slot.image)) {
                source_state.working_copies.insert(
                    *owner,
                    crate::ProjectWorkingCopy {
                        domain: image_record::copy_domain(image.record.as_ref(), b)?,
                        revision: slot.revision,
                        bytes: image.body.clone(),
                        dirty: tables
                            .saved
                            .get(owner)
                            .is_none_or(|s| s.image != slot.image),
                    },
                );
            }
        }
        crate::history::reference_resources::normalize_active_from_sparse(
            &mut source_state,
            &tables.owners,
            &tables.saved,
        )?;
        source_state.validate().map_err(io)?;
        for row in source_content.iter().chain(output_content) {
            row.content.check(self.project, Role::RawBody)?;
            let _ = super::resource_archive::read_mixed_raw(
                self.storage,
                &ObjectBatch::default(),
                &row.content,
                self.project,
                b,
            )
            .await?;
            self.ledger.ledger_leaf(&row.content);
        }
        let computed_id = if matches!(
            original.command.command,
            crate::ProjectCommand::DuplicateAssets { .. }
        ) {
            entry.logical_id
        } else {
            let actual = crate::history::reference_resources::resource_change_id(
                self.project,
                &original,
                &before.catalog,
                b,
            )?;
            require(
                actual == entry.logical_id,
                "topology independently derived original logical id",
            )?;
            actual
        };
        if let Some(ResourceAllocation::Import { manifest }) = allocation {
            let proof: crate::history::reference_import_proof::ImportProof =
                codec::read(self.storage, manifest, self.project, Role::ImportProof, b).await?;
            proof.validate(self.project, &original, b)?;
            // 所有子引用在同一planner重建时实际读取/校验；此处登记完整强邻接而非leaf。
            self.ledger.ledger_import_proof(manifest, &proof)?;
        }
        let proposal = crate::history::reference_resources::rebuild_reference_topology(
            self.storage,
            &ObjectBatch::default(),
            &source_state,
            &original.command,
            self.domains,
            *at,
            allocation,
            computed_id,
            Some(&original),
            Some(&tables.owners),
            Some(&target_owners),
            source_content,
            output_content,
            b,
        )
        .await?;
        require(
            proposal.id == entry.logical_id && proposal.label == entry.label,
            "topology original producer identity",
        )?;
        crate::history::reference_folders::reserve_state(&source_state, 2, b)?;
        crate::history::reference_settings::reserve_catalog_copy(&source_state.catalog, 2, b)?;
        let mut candidate = source_state.clone();
        proposal.clone().apply(&mut candidate).map_err(io)?;
        for (owner, slot) in &target_owners {
            if let Some(actual) = candidate.working_copies.get_mut(owner) {
                if let Some(image) = related.get(&(*owner, slot.image)) {
                    require(
                        actual.revision == slot.revision
                            && image.record.author_revision == slot.revision
                            && image.record.auxiliary == slot.auxiliary
                            && image.record.pinned_content == slot.pinned_content,
                        "topology target author revision",
                    )?;
                    let adapter = runtime::adapter(self.state, *owner, self.domains)?;
                    let max = adapter
                        .persistence_descriptor()
                        .ok_or_else(|| invalid("topology target codec missing"))?
                        .max_body_bytes;
                    let bound = actual.bytes.size_upper_bound() as u64;
                    require(bound <= max, "topology target byte bound")?;
                    let upper = bound
                        .checked_mul(16)
                        .and_then(|n| n.checked_add(65536))
                        .ok_or_else(|| budget("topology canonical bound"))?;
                    b.work(upper)?;
                    b.stage(upper)?;
                    b.resident(upper)?;
                    let canonical = canonical_author_content(
                        adapter.as_ref(),
                        *owner,
                        actual.bytes.materialize(max as usize)?,
                    )?;
                    let expected = image.body.materialize(max as usize)?;
                    require(
                        canonical.as_slice() == expected,
                        "topology exact canonical candidate image",
                    )?;
                    if !tables.owners.contains_key(owner)
                        || matches!(&original.command.command,
                            crate::ProjectCommand::ApplySemanticAction { asset, .. } if asset == owner)
                    {
                        let restored =
                            (!tables.owners.contains_key(owner))
                                .then(|| {
                                    tables.archive.entries.iter().flat_map(|e| &e.owners).find(
                                        |a| {
                                            a.author.owner == *owner
                                                && a.author.revision == slot.revision
                                        },
                                    )
                                })
                                .flatten();
                        if let Some(archived) = restored {
                            require(
                                slot.image == archived.author.image,
                                "topology Restore original image identity",
                            )?;
                        } else {
                            b.work(canonical.len() as u64)?;
                            let digest = BlobId::for_bytes(&canonical);
                            let expected =
                                cell_id::NamespacedIdGenerator::new(self.project.into_raw())
                                    .derive::<ImageId>(format!(
                                        "resource-image/1/{}/{}/{}/{}",
                                        original.command.command_id, owner, slot.revision, digest
                                    ));
                            require(
                                slot.image == expected,
                                "topology new canonical image allocation",
                            )?;
                        }
                    }
                    actual.bytes = image.body.clone();
                }
            }
        }
        crate::history::reference_resources::normalize_active_from_sparse(
            &mut candidate,
            &target_owners,
            &tables.saved,
        )?;
        // Keep the verified endpoints for Undo/Redo after a cold open.
        let after_folders: Folders =
            codec::read(self.storage, &after.folders, self.project, Role::Folders, b).await?;
        let target_directories =
            crate::history::reference_folders::validate_state(&after_folders, &after_catalog, b)?;
        require(
            candidate.folders == target_directories.folders
                && candidate.tombstones == target_tombstones
                && crate::settings::current_settings(&candidate) == after_settings,
            "topology full original metadata candidate",
        )?;
        let raw = crate::history::reference_resources::raw_resource_candidate(
            tables.catalog.as_ref(),
            &candidate,
            b,
        )?;
        codec::expected_reference(self.project, Role::Catalog, raw.as_ref(), &after.catalog, b)
            .map_err(|error| exact_context(error, "cold load.rs original L4484: "))?;
        let mut change = crate::history::reference_resources::rebuild_and_finalize_owned_candidate(
            &source_state,
            proposal,
            candidate,
            &tables.owners,
            &target_owners,
            &tables.saved,
            b,
        )?;
        require(
            change.authorization_requirements(false) == entry.forward_requirements
                && change.authorization_requirements(true) == entry.reverse_requirements
                && change.estimated_bytes() as u64 == entry.charge,
            "topology exact requirements/charge",
        )?;
        authorize_entry(&source_state, &original.command.principal, &change, false)?;
        codec::read_raw(self.storage, forward_diff, self.project, Role::Diff, b).await?;
        codec::read_raw(self.storage, reverse_diff, self.project, Role::Diff, b).await?;
        codec::expected_reference(
            self.project,
            Role::Diff,
            &change.forward_changes(),
            forward_diff,
            b,
        )
        .map_err(|error| exact_context(error, "cold load.rs original L4506: "))?;
        codec::expected_reference(
            self.project,
            Role::Diff,
            &change.reverse_changes(),
            reverse_diff,
            b,
        )
        .map_err(|error| exact_context(error, "cold load.rs original L4513: "))?;
        change = change.with_fresh_entry_producer(
            crate::entry_origin::EntryProducer::from_validated_request(
                self.project,
                &original.command,
                crate::entry_origin::ProducerKind::SessionCommand,
                Some(original.expected.into()),
            ),
        )?;
        let before_catalog_cache = (before.catalog.clone(), tables.catalog.clone());
        let after_catalog_cache = (after.catalog.clone(), Arc::new(after_catalog));
        let before_archive_cache = (before.archive.clone(), Arc::new(tables.archive));
        let after_archive_cache = (after.archive.clone(), after_archive);
        let Origin::Single { request } = &entry.origin else {
            return Err(invalid("topology original Request missing"));
        };
        let before_folder_cache = (before.folders.clone(), Arc::new(tables.folders));
        let after_folder_cache = (after.folders.clone(), Arc::new(after_folders));
        change = change.with_reference_entry(history::StoredEntry {
            reference: reference.clone(),
            effect,
            request: request.clone(),
        });
        change = change.with_asset_path_catalogs(before_catalog_cache, after_catalog_cache, b)?;
        change = change.with_resource_archives(before_archive_cache, after_archive_cache, b)?;
        change = change.with_resource_folders(before_folder_cache, after_folder_cache, b)?;
        Ok(change)
    }

    pub(super) async fn saved_entry(
        &mut self,
        reference: &ObjectRef,
        entry: Entry,
        effect: Effect,
        request: RequestData,
        b: &mut Budget,
    ) -> Result<crate::ProjectChangeSet> {
        use db::ReversibleOperation;
        let RequestData::Save {
            value: original,
            expected,
            history: SavePolicy::Checkpoint,
        } = request
        else {
            return Err(invalid(
                "Saved checkpoint requires original Checkpoint request",
            ));
        };
        require(
            !original.dry_run && original.merge_key.is_none() && entry.label == original.label,
            "Saved checkpoint original flags/label",
        )?;
        let Effect::SavedSelection {
            owners: edges,
            settings,
            folders,
            resource_catalog,
            archive,
            frozen_owners,
            frozen_saved,
            witness,
        } = &effect
        else {
            return Err(invalid("Saved checkpoint kind"));
        };
        let tables =
            save_witness::complete_save_source(self.storage, self.project, witness, b).await?;
        require(
            witness.header.cursor == expected
                && frozen_owners.len() == tables.owners.len()
                && frozen_saved.len() == tables.saved.len()
                && frozen_owners.iter().all(|o| {
                    tables
                        .owners
                        .get(&o.owner)
                        .is_some_and(|v| same_owner(o, v))
                })
                && frozen_saved
                    .iter()
                    .all(|o| tables.saved.get(&o.owner).is_some_and(|v| same_saved(o, v)))
                && edges.len() <= MAX_OWNER_SET_DIFFERENCES
                && edges.windows(2).all(|w| w[0].owner < w[1].owner),
            "Saved checkpoint complete sparse source",
        )?;
        let all = matches!(original.command, crate::ProjectCommand::SaveAll);
        let settings_scope = all || matches!(original.command, crate::ProjectCommand::SaveSettings);
        let scope = match original.command {
            crate::ProjectCommand::SaveAll | crate::ProjectCommand::SaveSettings => None,
            crate::ProjectCommand::CommitWorkingCopy { asset, .. } => Some(asset),
            _ => return Err(invalid("Saved checkpoint scope")),
        };
        let physical = tables
            .physical
            .as_ref()
            .ok_or_else(|| invalid("Saved actual physical witness missing"))?;
        require(
            original.expected_revision.value() == physical.publication.publication_generation,
            "Saved original expected PR is actual frozen physical generation",
        )?;
        let physical_catalog = physical.catalog.as_ref();
        let physical_saved = &physical.saved;
        if let Some(owner) = scope {
            require(
                tables.owners.contains_key(&owner)
                    && tables.selected_catalog.assets.contains_key(&owner)
                    && physical_catalog.assets.contains_key(&owner),
                "requires_SaveAll: historical isolated owner missing inventory",
            )?;
        }
        if settings_scope {
            require(
                tables
                    .settings
                    .main
                    .is_none_or(|id| all || physical_catalog.assets.contains_key(&id)),
                "requires_SaveAll: historical Settings main absent physical inventory",
            )?;
        }
        let targeted: Vec<_> = tables
            .owners
            .keys()
            .filter(|id| {
                !matches!(original.command, crate::ProjectCommand::SaveSettings)
                    && scope.is_none_or(|owner| owner == **id)
            })
            .copied()
            .collect();
        let input_binding = save_binding(&original, expected, SavePolicy::Checkpoint, b)?;
        let binding = frozen_save_binding(input_binding, &witness.source, &targeted, b)?;
        let namespace = cell_id::NamespacedIdGenerator::new(self.project.into_raw());
        require(
            entry.logical_id
                == namespace.derive::<db::ChangeSetId>(format!(
                    "reference-save-checkpoint/1/{}/{binding}",
                    original.command_id
                )),
            "Saved checkpoint original identity",
        )?;
        let mut acted_owners = Vec::new();
        let mut desired = tables.saved.clone();
        if all {
            desired.retain(|id, _| tables.owners.contains_key(id));
        }
        let mut requirements = BTreeSet::new();
        crate::external_plan::authorize(self.state, &original.principal, "project.view", None)?;
        for id in &targeted {
            for capability in ["asset.view", "project.domain.commit"] {
                crate::external_plan::authorize(
                    self.state,
                    &original.principal,
                    capability,
                    Some(*id),
                )?;
                requirements.insert(crate::AuthorizationRequirement::asset(
                    &self.state.catalog,
                    capability,
                    *id,
                ));
            }
            let author = &tables.owners[id];
            let before = tables.saved.get(id);
            let reusable = crate::history::reference_resource_save::reusable_candidate(
                author,
                before,
                physical_saved.get(id),
            );
            let after = if let Some(reused) = reusable {
                reused
            } else {
                let id_revision = namespace.derive::<db::AssetRevisionId>(format!(
                    "reference-saved-revision/1/{}/{binding}/{id}/{}",
                    original.command_id, author.image
                ));
                let edge = edges
                    .iter()
                    .find(|e| e.owner == *id)
                    .ok_or_else(|| invalid("Saved new selection edge missing"))?;
                let after = edge
                    .after
                    .as_ref()
                    .ok_or_else(|| invalid("Saved active target is Absent"))?;
                let record = self
                    .state
                    .catalog
                    .revisions
                    .get(&id_revision)
                    .ok_or_else(|| invalid("Saved new immutable record missing"))?;
                let message = match &original.command {
                    crate::ProjectCommand::CommitWorkingCopy { message, .. } => message.as_str(),
                    _ => original.label.as_str(),
                };
                require(
                    after.owner == *id
                        && after.image == author.image
                        && after.author_revision == author.revision
                        && after.revision == id_revision
                        && record.id == id_revision
                        && record.asset_id == *id
                        && record.parent == before.map(|s| s.revision)
                        && record.author == original.principal.principal()
                        && record.created_at == after.updated_at
                        && record.message == message
                        && !tables.catalog.revisions.contains_key(&record.id),
                    "Saved new exact revision producer",
                )?;
                after.clone()
            };
            let acted =
                !crate::history::reference_resource_save::same_optional_saved(before, Some(&after))
                    || !crate::history::reference_resource_save::same_optional_saved(
                        physical_saved.get(id),
                        Some(&after),
                    );
            if acted {
                acted_owners.push(*id);
                let proof = witness
                    .body_targets
                    .iter()
                    .find(|p| p.target.owner == *id)
                    .ok_or_else(|| invalid("Saved acted body proof missing"))?;
                let member = witness
                    .images
                    .iter()
                    .find(|p| p.key == author.image.to_string())
                    .ok_or_else(|| invalid("Saved original target image membership missing"))?;
                self.verify_saved_body_proof(proof, &member.value, author, &after, b)
                    .await?;
            }
            desired.insert(*id, after);
        }
        require(
            witness.body_targets.len() <= MAX_ACTIVE_AUTHORS
                && witness
                    .body_targets
                    .iter()
                    .map(|p| p.target.owner)
                    .collect::<Vec<_>>()
                    == acted_owners,
            "Saved exact acted target set, no header body credit",
        )?;
        let keys: BTreeSet<_> = tables.saved.keys().chain(desired.keys()).copied().collect();
        let expected_edges: Vec<_> =
            keys.into_iter()
                .filter_map(|owner| {
                    let before = tables.saved.get(&owner);
                    let after = desired.get(&owner);
                    (!crate::history::reference_resource_save::same_optional_saved(before, after))
                        .then(|| SelectionChange {
                            owner,
                            before: before.cloned(),
                            after: after.cloned(),
                        })
                })
                .collect();
        require(
            codec::encode(&expected_edges, CONTROL_BYTES, b)?
                == codec::encode(edges, CONTROL_BYTES, b)?,
            "Saved exact sparse difference",
        )?;
        let resource_dirty = crate::history::reference_resources::resource_projection_token(
            tables.catalog.as_ref(),
            b,
        )? != crate::history::reference_resources::resource_projection_token(
            tables.selected_catalog.as_ref(),
            b,
        )?;
        require(
            resource_catalog.is_some() == (all && resource_dirty),
            "Saved resource selection scope",
        )?;
        if let Some(edge) = resource_catalog {
            require(
                edge.before == witness.header.selected_resource_catalog
                    && edge.after == witness.header.catalog,
                "Saved resource frozen endpoints",
            )?;
        }
        let folder_dirty = witness.header.folders != witness.header.selected_folders;
        require(
            folders.is_some() == (all && folder_dirty),
            "Saved Folders selection scope",
        )?;
        if let Some(edge) = folders {
            require(
                witness.header.selected_folders.as_ref() == Some(&edge.before)
                    && witness.header.folders.as_ref() == Some(&edge.after),
                "Saved Folders frozen endpoints",
            )?;
        }
        require(
            archive.is_some() == (all && witness.header.archive != witness.header.selected_archive),
            "Saved Archive selection scope",
        )?;
        if let Some(edge) = archive {
            require(
                edge.before == witness.header.selected_archive
                    && edge.after == witness.header.archive,
                "Saved Archive frozen endpoints",
            )?;
        }
        require(
            settings.is_some()
                == (settings_scope
                    && selected_settings(&witness.header) != &witness.header.settings),
            "Saved Settings selection scope",
        )?;
        if let Some(edge) = settings {
            require(
                edge.before == *selected_settings(&witness.header)
                    && edge.after == witness.header.settings,
                "Saved Settings frozen endpoints",
            )?;
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.settings.edit",
            ));
            if let Some(id) = tables.settings.main {
                requirements.insert(crate::AuthorizationRequirement::asset(
                    &self.state.catalog,
                    "asset.view",
                    id,
                ));
            }
        }
        if folders.is_some() || resource_catalog.is_some() || archive.is_some() {
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.domain.commit",
            ));
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.view",
            ));
        }
        if all {
            for id in tables
                .saved
                .keys()
                .filter(|id| !tables.owners.contains_key(id))
            {
                for capability in ["asset.view", "project.domain.commit"] {
                    requirements.insert(crate::AuthorizationRequirement::asset(
                        &self.state.catalog,
                        capability,
                        *id,
                    ));
                }
            }
        }
        require(
            !edges.is_empty()
                || settings.is_some()
                || folders.is_some()
                || resource_catalog.is_some()
                || archive.is_some(),
            "empty logical Saved checkpoint forbidden",
        )?;
        let mut forward = Vec::new();
        let mut reverse = Vec::new();
        for edge in edges {
            if let Some(author) = tables.owners.get(&edge.owner) {
                forward.push(crate::ProjectChange::AssetRevisionChanged {
                    asset: edge.owner,
                    before: edge.before.as_ref().map(|s| s.revision),
                    after: edge.after.as_ref().map(|s| s.revision),
                });
                forward.push(crate::ProjectChange::WorkingCopyChanged {
                    asset: edge.owner,
                    dirty: edge.after.as_ref().is_none_or(|s| s.image != author.image),
                });
            }
        }
        for edge in edges.iter().rev() {
            if let Some(author) = tables.owners.get(&edge.owner) {
                reverse.push(crate::ProjectChange::AssetRevisionChanged {
                    asset: edge.owner,
                    before: edge.after.as_ref().map(|s| s.revision),
                    after: edge.before.as_ref().map(|s| s.revision),
                });
                reverse.push(crate::ProjectChange::WorkingCopyChanged {
                    asset: edge.owner,
                    dirty: edge.before.as_ref().is_none_or(|s| s.image != author.image),
                });
            }
        }
        if let Some(edge) = settings {
            forward.push(crate::ProjectChange::SettingsSavedSelectionChanged {
                before: edge.before.digest,
                after: edge.after.digest,
            });
            reverse.push(crate::ProjectChange::SettingsSavedSelectionChanged {
                before: edge.after.digest,
                after: edge.before.digest,
            });
        }
        if let Some(edge) = folders {
            forward.push(crate::ProjectChange::FoldersSavedSelectionChanged {
                before: edge.before.digest,
                after: edge.after.digest,
            });
            reverse.push(crate::ProjectChange::FoldersSavedSelectionChanged {
                before: edge.after.digest,
                after: edge.before.digest,
            });
        }
        if resource_catalog.is_some() {
            let before = crate::history::reference_resources::resource_projection_token(
                tables.selected_catalog.as_ref(),
                b,
            )?;
            let after = crate::history::reference_resources::resource_projection_token(
                tables.catalog.as_ref(),
                b,
            )?;
            forward.push(crate::ProjectChange::ResourceSavedSelectionChanged { before, after });
            reverse.push(crate::ProjectChange::ResourceSavedSelectionChanged {
                before: after,
                after: before,
            });
        }
        if let Some(edge) = archive {
            forward.push(crate::ProjectChange::ResourceArchiveSavedSelectionChanged {
                before: edge.before.digest,
                after: edge.after.digest,
            });
            reverse.push(crate::ProjectChange::ResourceArchiveSavedSelectionChanged {
                before: edge.after.digest,
                after: edge.before.digest,
            });
        }
        if all
            && (!crate::history::reference_resource_save::same_resource_business(
                tables.catalog.as_ref(),
                physical_catalog,
            ) || witness.header.folders != physical.publication.folders
                || witness.header.archive != physical.publication.archive)
        {
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.domain.commit",
            ));
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.view",
            ));
        }
        if settings_scope && witness.header.settings != physical.publication.settings {
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.settings.edit",
            ));
            if let Some(id) = tables.settings.main {
                requirements.insert(crate::AuthorizationRequirement::asset(
                    &self.state.catalog,
                    "asset.view",
                    id,
                ));
            }
        }
        for id in crate::history::reference_resource_save::physical_changed_owners(
            &original.command,
            &tables.owners,
            &tables.saved,
            physical_saved,
        ) {
            for capability in ["asset.view", "project.domain.commit"] {
                requirements.insert(crate::AuthorizationRequirement::asset(
                    physical_catalog,
                    capability,
                    id,
                ));
            }
        }
        let requirements: Vec<_> = requirements.into_iter().collect();
        require(
            entry.forward_requirements == requirements
                && entry.reverse_requirements == requirements,
            "Saved exact current capability requirements",
        )?;
        let mut change = crate::ProjectChangeSet::from_reference_selection(
            entry.logical_id,
            &entry.label,
            edges.iter().map(|e| e.owner).collect(),
            forward,
            reverse,
            requirements,
        );
        require(
            change.estimated_bytes() as u64 == entry.charge,
            "Saved verified charge",
        )?;
        authorize_entry(self.state, &original.principal, &change, false)?;
        change = change.with_fresh_entry_producer(
            crate::entry_origin::EntryProducer::from_validated_request(
                self.project,
                &original,
                crate::entry_origin::ProducerKind::ExplicitSaveCheckpoint,
                Some(expected.into()),
            ),
        )?;
        let Origin::Single { request } = &entry.origin else {
            return Err(invalid("Saved original request missing"));
        };
        let resource_cache = resource_catalog.as_ref().map(|edge| {
            (
                (edge.before.clone(), tables.selected_catalog.clone()),
                (edge.after.clone(), tables.catalog.clone()),
            )
        });
        let mut folder_cache = None;
        if let Some(edge) = folders {
            let before: Folders =
                codec::read(self.storage, &edge.before, self.project, Role::Folders, b).await?;
            let after: Folders =
                codec::read(self.storage, &edge.after, self.project, Role::Folders, b).await?;
            folder_cache = Some((
                (edge.before.clone(), Arc::new(before)),
                (edge.after.clone(), Arc::new(after)),
            ));
        }
        let mut settings_cache = None;
        if let Some(edge) = settings {
            let before: db::ProjectSettings =
                codec::read(self.storage, &edge.before, self.project, Role::Settings, b).await?;
            let after: db::ProjectSettings =
                codec::read(self.storage, &edge.after, self.project, Role::Settings, b).await?;
            settings_cache = Some((
                (edge.before.clone(), Arc::new(before)),
                (edge.after.clone(), Arc::new(after)),
            ));
        }
        let mut archive_cache = None;
        if let Some(edge) = archive {
            let (before, _) = self
                .hydrate_archive(&edge.before, tables.selected_catalog.as_ref(), b)
                .await?;
            let (after, _) = self
                .hydrate_archive(&edge.after, tables.catalog.as_ref(), b)
                .await?;
            archive_cache = Some(((edge.before.clone(), before), (edge.after.clone(), after)));
        }
        // 两份context Archive无论是否有选择边都是真FULL owning proof。
        self.hydrate_archive(&witness.header.archive, tables.catalog.as_ref(), b)
            .await?;
        self.hydrate_archive(
            &witness.header.selected_archive,
            tables.selected_catalog.as_ref(),
            b,
        )
        .await?;
        change = change.with_reference_entry(history::StoredEntry {
            reference: reference.clone(),
            effect,
            request: request.clone(),
        });
        if let Some((before, after)) = resource_cache {
            change = change.with_asset_path_catalogs(before, after, b)?;
        }
        if let Some((before, after)) = folder_cache {
            change = change.with_resource_folders(before, after, b)?;
        }
        if let Some((before, after)) = settings_cache {
            change = change.with_resource_settings(before, after, b)?;
        }
        if let Some((before, after)) = archive_cache {
            change = change.with_resource_archives(before, after, b)?;
        }
        Ok(change)
    }
}
