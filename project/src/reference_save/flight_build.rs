//! `ReferenceSaveFlight` 的物理层与归档层发布计划构建逻辑。

use super::*;

impl ReferenceSaveFlight {
    pub(super) async fn build<S: AsyncStorage>(
        &self,
        storage: &S,
        live: LiveSnapshot,
        tail: &[AcceptedSaveTail],
        prepared: PreparedSelection,
        b: &mut refs::Budget,
    ) -> Result<(Arc<refs::PreparedPublication>, Arc<SaveCandidate>), ProjectCommandError> {
        use db::ReversibleOperation;
        let capture = &self.capture;
        let binding = &capture.binding;
        let project = binding.project;
        live.runtime.fence.check(project)?;
        refs::require(
            live.runtime.head.bytes.as_ref() == capture.live.runtime.head.bytes.as_ref(),
            "Save lane physical source changed",
        )?;
        let PreparedSelection {
            witness,
            baseline_updates,
            objects: selected_objects,
            image_refs,
            records,
            selected,
            body_targets,
            mut physical,
            physical_selections,
        } = prepared;
        refs::require(
            live.runtime.results.len() < 4096,
            "settled result details need compaction/backpressure",
        )?;
        let mut objects = projected_prefix_objects(&live.runtime.pending, b)?;
        let prefix_objects: BTreeSet<_> = objects.refs.keys().cloned().collect();
        objects.merge(selected_objects, b)?;
        let mut images = live.runtime.images.clone();
        for (id, reference) in image_refs {
            images = images.put(id.to_string(), reference, b)?;
        }
        let published_time = binding.at.max(live.catalog_time);
        physical.catalog.updated_at = published_time;
        // Unselected physical slots and metadata are copied from the actual
        // previous publication, never from a whole logical Saved-root switch.
        for (owner, old) in &live.runtime.physical {
            let owns_physical_slot = match &binding.request.command {
                ProjectCommand::SaveAll => true,
                ProjectCommand::CommitWorkingCopy { asset, .. } => asset == owner,
                ProjectCommand::SaveSettings => false,
                _ => return Err(refs::invalid("Save scope unsupported")),
            };
            if !owns_physical_slot {
                refs::require(
                    physical_selections
                        .get(owner)
                        .is_some_and(|now| same_selection(old, now)),
                    "unselected physical Saved metadata changed",
                )?;
            }
        }
        let revision = self
            .capture
            .live
            .runtime
            .head
            .head
            .root_view
            .published_commit
            .clone();
        let predecessor: refs::PublishedCommit = refs::read_mixed(
            storage,
            &objects,
            &revision,
            project,
            refs::Role::PublishedCommit,
            b,
        )
        .await?;
        let next_revision = ProjectRevision::new(
            predecessor
                .publication_generation
                .checked_add(1)
                .ok_or_else(|| refs::budget("publication revision"))?,
        );
        physical
            .validate()
            .map_err(|e| refs::invalid(e.to_string()))?;
        let physical_catalog = objects.put(project, refs::Role::Catalog, &physical.catalog, b)?;
        let physical_settings = if matches!(
            binding.request.command,
            ProjectCommand::SaveAll | ProjectCommand::SaveSettings
        ) {
            capture.live.runtime.settings.clone()
        } else {
            predecessor.settings.clone()
        };
        let mut physical_index = refs::Index::default();
        for (owner, selection) in &physical_selections {
            let r = objects.put(project, refs::Role::SavedOwner, selection, b)?;
            physical_index = physical_index.put(owner.to_string(), r, b)?;
        }
        let published = refs::PublishedCommit {
            archive: if matches!(binding.request.command, ProjectCommand::SaveAll) {
                capture.live.runtime.archive.clone()
            } else {
                predecessor.archive.clone()
            },
            folders: if matches!(binding.request.command, ProjectCommand::SaveAll) {
                capture.live.runtime.folders.clone()
            } else {
                predecessor.folders.clone()
            },
            parent: Some(live.runtime.head.head.root_view.published_commit.clone()),
            publication_generation: next_revision.value(),
            catalog: physical_catalog.clone(),
            settings: physical_settings,
            owners: physical_index.project(project, &mut objects, b)?,
            principal: binding.request.principal.clone(),
            at: published_time,
        };
        let published_ref = objects.put(project, refs::Role::PublishedCommit, &published, b)?;
        let original = objects.put(
            project,
            refs::Role::Request,
            &refs::RequestDataBorrowed::Save {
                value: &binding.request,
                expected: binding.expected,
                history: binding.policy.into(),
            },
            b,
        )?;
        let checkpoint_change = if binding.checkpoint_id.is_some() {
            let effect = refs::Effect::SavedSelection {
                folders: binding.folders.clone(),
                resource_catalog: binding.resource_catalog.clone(),
                archive: binding.archive.clone(),
                settings: binding.settings.clone(),
                owners: selected.clone(),
                frozen_owners: capture.live.runtime.owners.values().cloned().collect(),
                frozen_saved: capture.live.runtime.selections.values().cloned().collect(),
                witness,
            };
            let effect_ref = objects.put(project, refs::Role::Effect, &effect, b)?;
            let mut forward = Vec::new();
            let mut reverse = Vec::new();
            for edge in &selected {
                if let Some(author) = capture.live.runtime.owners.get(&edge.owner) {
                    forward.push(ProjectChange::AssetRevisionChanged {
                        asset: edge.owner,
                        before: edge.before.as_ref().map(|s| s.revision),
                        after: edge.after.as_ref().map(|s| s.revision),
                    });
                    forward.push(ProjectChange::WorkingCopyChanged {
                        asset: edge.owner,
                        dirty: edge.after.as_ref().is_none_or(|s| s.image != author.image),
                    });
                }
            }
            for edge in selected.iter().rev() {
                if let Some(author) = capture.live.runtime.owners.get(&edge.owner) {
                    reverse.push(ProjectChange::AssetRevisionChanged {
                        asset: edge.owner,
                        before: edge.after.as_ref().map(|s| s.revision),
                        after: edge.before.as_ref().map(|s| s.revision),
                    });
                    reverse.push(ProjectChange::WorkingCopyChanged {
                        asset: edge.owner,
                        dirty: edge.before.as_ref().is_none_or(|s| s.image != author.image),
                    });
                }
            }
            if let Some(edge) = &binding.settings {
                forward.push(ProjectChange::SettingsSavedSelectionChanged {
                    before: edge.before.digest,
                    after: edge.after.digest,
                });
                reverse.push(ProjectChange::SettingsSavedSelectionChanged {
                    before: edge.after.digest,
                    after: edge.before.digest,
                });
            }
            if let Some(edge) = &binding.folders {
                forward.push(ProjectChange::FoldersSavedSelectionChanged {
                    before: edge.before.digest,
                    after: edge.after.digest,
                });
                reverse.push(ProjectChange::FoldersSavedSelectionChanged {
                    before: edge.after.digest,
                    after: edge.before.digest,
                });
            }
            if binding.resource_catalog.is_some() {
                let before = super::super::reference_resources::resource_projection_token(
                    capture
                        .live
                        .runtime
                        .selected_resource_catalog_value
                        .as_ref(),
                    b,
                )?;
                let after = super::super::reference_resources::resource_projection_token(
                    capture.live.runtime.catalog_value.as_ref(),
                    b,
                )?;
                forward.push(ProjectChange::ResourceSavedSelectionChanged { before, after });
                reverse.push(ProjectChange::ResourceSavedSelectionChanged {
                    before: after,
                    after: before,
                });
            }
            if let Some(edge) = &binding.archive {
                forward.push(ProjectChange::ResourceArchiveSavedSelectionChanged {
                    before: edge.before.digest,
                    after: edge.after.digest,
                });
                reverse.push(ProjectChange::ResourceArchiveSavedSelectionChanged {
                    before: edge.after.digest,
                    after: edge.before.digest,
                });
            }
            let producer = crate::entry_origin::EntryProducer::from_validated_request(
                project,
                &binding.request,
                crate::entry_origin::ProducerKind::ExplicitSaveCheckpoint,
                Some(binding.expected.into()),
            );
            let change = ProjectChangeSet::from_reference_selection(
                binding
                    .checkpoint_id
                    .ok_or_else(|| refs::invalid("genuine Save checkpoint ID missing"))?,
                &binding.request.label,
                selected.iter().map(|edge| edge.owner).collect(),
                forward,
                reverse,
                binding.requirements.clone(),
            )
            .with_fresh_entry_producer(producer)?;
            let wire = refs::Entry {
                logical_id: change.id,
                label: change.label.clone(),
                origin: refs::Origin::Single {
                    request: original.clone(),
                },
                effect: effect_ref,
                forward_requirements: binding.requirements.clone(),
                reverse_requirements: binding.requirements.clone(),
                charge: change.estimated_bytes() as u64,
            };
            let reference = objects.put(project, refs::Role::HistoryEntry, &wire, b)?;
            objects.ledger_entry(&reference, &wire, &effect);
            let change = change.with_reference_entry(refs::StoredEntry {
                reference,
                effect,
                request: original.clone(),
            });
            let change = if let Some(edge) = &binding.resource_catalog {
                change.with_asset_path_catalogs(
                    (
                        edge.before.clone(),
                        capture.live.runtime.selected_resource_catalog_value.clone(),
                    ),
                    (
                        edge.after.clone(),
                        capture.live.runtime.catalog_value.clone(),
                    ),
                    b,
                )?
            } else {
                change
            };
            let change = if let Some(edge) = &binding.folders {
                change.with_resource_folders(
                    (
                        edge.before.clone(),
                        capture.live.runtime.selected_folders_value.clone(),
                    ),
                    (
                        edge.after.clone(),
                        capture.live.runtime.folders_value.clone(),
                    ),
                    b,
                )?
            } else {
                change
            };
            let change = if let Some(edge) = &binding.archive {
                change.with_resource_archives(
                    (
                        edge.before.clone(),
                        capture.live.runtime.selected_archive_value.clone(),
                    ),
                    (
                        edge.after.clone(),
                        capture.live.runtime.archive_value.clone(),
                    ),
                    b,
                )?
            } else {
                change
            };
            let change = if let Some(edge) = &binding.settings {
                let before: db::ProjectSettings = refs::read_mixed(
                    storage,
                    &objects,
                    &edge.before,
                    project,
                    refs::Role::Settings,
                    b,
                )
                .await?;
                let after: db::ProjectSettings = refs::read_mixed(
                    storage,
                    &objects,
                    &edge.after,
                    project,
                    refs::Role::Settings,
                    b,
                )
                .await?;
                change.with_resource_settings(
                    (edge.before.clone(), Arc::new(before)),
                    (edge.after.clone(), Arc::new(after)),
                    b,
                )?
            } else {
                change
            };
            Some(change)
        } else {
            None
        };
        let mut paths = refs::AssetPathsReplay::new(
            super::super::reference_resources::resource_projection_token(
                capture.live.runtime.catalog_value.as_ref(),
                b,
            )?,
            capture.live.runtime.selected_resource_catalog_ref.clone(),
            capture.live.runtime.archive.clone(),
            capture.live.runtime.selected_archive.clone(),
        );
        paths.register(
            &capture.live.runtime.catalog,
            capture.live.runtime.catalog_value.as_ref(),
            b,
        )?;
        paths.register(
            &capture.live.runtime.selected_resource_catalog_ref,
            capture
                .live
                .runtime
                .selected_resource_catalog_value
                .as_ref(),
            b,
        )?;
        paths.register(
            &live.runtime.catalog,
            live.runtime.catalog_value.as_ref(),
            b,
        )?;
        paths.register(
            &live.runtime.selected_resource_catalog_ref,
            live.runtime.selected_resource_catalog_value.as_ref(),
            b,
        )?;
        if let Some(change) = &checkpoint_change {
            paths
                .read_effect(
                    storage,
                    &objects,
                    project,
                    &change
                        .reference_entry()
                        .ok_or_else(|| refs::invalid("path checkpoint missing"))?
                        .effect,
                    b,
                )
                .await?;
        }
        for accepted in tail {
            if let Some(entry) = &accepted.entry {
                paths
                    .read_effect(
                        storage,
                        &objects,
                        project,
                        &entry
                            .operation()
                            .reference_entry()
                            .ok_or_else(|| refs::invalid("path tail entry missing"))?
                            .effect,
                        b,
                    )
                    .await?;
            }
        }
        let (history, selections, selected_settings, selected_folders_ref) = replay_history(
            capture,
            &live,
            tail,
            checkpoint_change.as_ref(),
            &selected,
            &mut paths,
        )?;
        refs::require(
            paths.author
                == super::super::reference_resources::resource_projection_token(
                    live.runtime.catalog_value.as_ref(),
                    b,
                )?,
            "Save tail preserves M paths",
        )?;
        let selected_resource_catalog_ref = paths.selected.clone();
        let selected_resource_catalog = selected_resource_catalog_ref.clone();
        let selected_resource_catalog_value: db::ResourceCatalog = refs::read_mixed(
            storage,
            &objects,
            &selected_resource_catalog,
            project,
            refs::Role::Catalog,
            b,
        )
        .await?;
        let selected_resource_catalog_value = Arc::new(selected_resource_catalog_value);
        let selected_archive = paths.selected_archive.clone();
        let selected_archive_value: refs::ResourceArchive = refs::read_mixed(
            storage,
            &objects,
            &selected_archive,
            project,
            refs::Role::ResourceArchive,
            b,
        )
        .await?;
        let selected_archive_value = Arc::new(selected_archive_value);
        let archive = live.runtime.archive.clone();
        let archive_value = live.runtime.archive_value.clone();
        refs::require(paths.archive == archive, "Save tail exact author Archive M")?;
        let mut saved = refs::Index::default();
        for (owner, selection) in &selections {
            let r = objects.put(project, refs::Role::SavedOwner, selection, b)?;
            saved = saved.put(owner.to_string(), r, b)?;
        }
        // Save的C仅覆盖冻结来源当前可达图；旧热缓存可能含早先声明后已不可达的节点。
        // 全部有界history节点metadata实际编码进本D/ledger/CAS，沿原Save预算付费；
        // 不重编码Entry/领域正文，普通编辑热路径仍保留原cache。
        let mut history_objects = refs::ObjectBatch::default();
        let history_ref = refs::HistoryProjection::default().project(
            &history,
            project,
            published_ref.clone(),
            &mut history_objects,
            b,
        )?;
        objects.merge_charged(&history_objects, b)?;
        let mut history_baseline = live.runtime.history_baseline.clone();
        history_baseline.retain(|id, _| physical_selections.contains_key(id));
        history_baseline.extend(baseline_updates);
        let history_ledger = live.runtime.history_ledger.transition(
            project,
            objects.borrowed_ledger_plan(b)?,
            history_ref.clone(),
            &history_baseline.values().cloned().collect::<Vec<_>>(),
            b,
        )?;
        // Author Catalog保留M作者metadata，只应用本次逻辑Saved选择/修订；
        // physical Catalog独立保留实际N发布，不能把Saved伪造成current。
        let author_settings: db::ProjectSettings = refs::read_mixed(
            storage,
            &objects,
            &live.runtime.settings,
            project,
            refs::Role::Settings,
            b,
        )
        .await?;
        super::super::reference_settings::reserve_catalog_copy(live.runtime.catalog_value.as_ref(), 1, b)?;
        let mut author_catalog = live.runtime.catalog_value.as_ref().clone();
        for (id, record) in &physical.catalog.revisions {
            if let Some(old) = author_catalog.revisions.get(id) {
                refs::require(old == record, "Save immutable record rebound")?;
            } else {
                author_catalog.revisions.insert(*id, record.clone());
            }
        }
        author_catalog.project_metadata = Some(author_settings.metadata());
        author_catalog.project_name = author_settings.name;
        author_catalog.updated_at = author_catalog.updated_at.max(physical.catalog.updated_at);
        for (owner, asset) in &mut author_catalog.assets {
            if let Some(selection) = selections.get(owner) {
                asset.current_revision = Some(selection.revision);
                asset.updated_at = asset.updated_at.max(selection.updated_at);
            } else {
                asset.current_revision = None;
            }
            if let Some(published) = physical
                .catalog
                .assets
                .get(owner)
                .or_else(|| physical.catalog.retired_assets.get(owner))
            {
                asset.updated_at = asset.updated_at.max(published.updated_at);
            }
        }
        super::super::reference_resource_save::retain_publication_times(
            &mut author_catalog,
            &physical.catalog,
        )?;
        super::super::reference_resources::normalize_known_pins_from_sparse(
            &mut author_catalog,
            &selections,
        )?;
        let catalog = objects.put(project, refs::Role::Catalog, &author_catalog, b)?;
        let author_catalog = Arc::new(author_catalog);
        let settings = live.runtime.settings.clone();
        let mut changes = actual_selection_changes(&live, &selections)?;
        if selected_settings != live.runtime.selected_settings {
            changes.push(ProjectChange::SettingsSavedSelectionChanged {
                before: live.runtime.selected_settings.digest,
                after: selected_settings.digest,
            });
        }
        if selected_folders_ref != live.runtime.selected_folders_ref {
            changes.push(ProjectChange::FoldersSavedSelectionChanged {
                before: live.runtime.selected_folders_ref.digest,
                after: selected_folders_ref.digest,
            });
        }
        let before_paths = super::super::reference_resources::resource_projection_token(
            live.runtime.selected_resource_catalog_value.as_ref(),
            b,
        )?;
        let after_paths = super::super::reference_resources::resource_projection_token(
            selected_resource_catalog_value.as_ref(),
            b,
        )?;
        if before_paths != after_paths {
            changes.push(ProjectChange::ResourceSavedSelectionChanged {
                before: before_paths,
                after: after_paths,
            });
        }
        let folders = live.runtime.folders.clone();
        let folders_ref = live.runtime.folders_ref.clone();
        let selected_folders =
            if live.runtime.selected_folders.is_some() || binding.folders.is_some() {
                Some(selected_folders_ref.clone())
            } else {
                None
            };
        let folder_value = super::super::reference_folders::resolve_folders(
            storage,
            &objects,
            project,
            folders.as_ref(),
            &catalog,
            author_catalog.as_ref(),
            b,
        )
        .await?;
        refs::require(
            folder_value.reference == folders_ref,
            "Save author folders exact M",
        )?;
        let author_directories = super::super::reference_folders::validate_state(
            &folder_value.value,
            author_catalog.as_ref(),
            b,
        )?;
        let author_folders = author_directories.folders;
        let author_tombstones = live.tombstones.clone();
        let selected_directories = super::super::reference_folders::resolve_folders(
            storage,
            &objects,
            project,
            selected_folders.as_ref(),
            &selected_resource_catalog_ref,
            selected_resource_catalog_value.as_ref(),
            b,
        )
        .await?;
        refs::require(
            selected_directories.reference == selected_folders_ref,
            "Save selected folders exact selected paths source",
        )?;
        let selected_folders_value: refs::Folders = refs::read_mixed(
            storage,
            &objects,
            &selected_folders_ref,
            project,
            refs::Role::Folders,
            b,
        )
        .await?;
        let selected_folders_value = Arc::new(selected_folders_value);
        let folders_value = live.runtime.folders_value.clone();
        let selected_settings_value: db::ProjectSettings = refs::read_mixed(
            storage,
            &objects,
            &selected_settings,
            project,
            refs::Role::Settings,
            b,
        )
        .await?;
        let selected_settings_value = Arc::new(selected_settings_value);
        let selected_layer = super::super::reference_resources::project_resource_metadata(
            author_catalog.as_ref(),
            selected_resource_catalog_value.as_ref(),
            b,
        )?;
        super::super::reference_resource_save::validate_archive_layer(
            selected_archive_value.as_ref(),
            selected_layer.as_ref(),
            b,
        )?;
        refs::require(
            selected_settings_value
                .main
                .is_none_or(|id| selected_layer.assets.contains_key(&id)),
            "Save selected main membership",
        )?;
        if selected_archive != live.runtime.selected_archive {
            changes.push(ProjectChange::ResourceArchiveSavedSelectionChanged {
                before: live.runtime.selected_archive.digest,
                after: selected_archive.digest,
            });
        }
        let actual_diff = objects.put(project, refs::Role::Diff, &changes, b)?;
        let sequence = live
            .runtime
            .sequence
            .checked_add(1)
            .ok_or_else(|| refs::budget("Save WAL sequence"))?;
        let terminal = refs::TerminalResult {
            snapshot_folders: folders.clone(),
            snapshot_selected_folders: selected_folders.clone(),
            snapshot_selected_resource_catalog: selected_resource_catalog.clone(),
            snapshot_archive: archive.clone(),
            snapshot_selected_archive: selected_archive.clone(),
            wal_sequence: sequence,
            snapshot_owners: Vec::new(),
            snapshot_saved: Vec::new(),
            snapshot_catalog: catalog.clone(),
            snapshot_settings: settings.clone(),
            request: original.clone(),
            command_id: binding.request.command_id,
            binding: binding.digest,
            outcome: refs::TerminalOutcome::Publication {
                status: ProjectCommandStatus::Applied,
                saved_through: binding.saved_through,
            },
            published_revision: next_revision,
            from: live.cursor,
            to: live.cursor,
            history_summary: history_state(&history),
            actual_diff: actual_diff.clone(),
            changed_images: Vec::new(),
        };
        let terminal_ref = objects.put(project, refs::Role::TerminalResult, &terminal, b)?;
        // Details before this Save boundary retire; this Save's own receipt
        // stays available until the next Save. Proof/WAL roots remain independent.
        let result_ledger = refs::admit_result_details(
            &refs::QuotaSet::default(),
            project,
            &[terminal.request.clone(), actual_diff],
            b,
        )?;
        let result_fact_ledger = refs::admit_result_facts(
            &live.runtime.result_fact_ledger,
            project,
            &[terminal_ref.clone()],
            b,
        )?;
        let fact_metadata = terminal_ref
            .length
            .checked_add(128)
            .ok_or_else(|| refs::budget("Save fact metadata"))?;
        b.work(fact_metadata)?;
        b.stage(fact_metadata)?;
        b.resident(fact_metadata)?;
        let terminal_fact = Arc::new(terminal);
        let principal_bytes =
            refs::encode(&binding.request.principal, refs::DATA_BYTES, b)?.len() as u64;
        b.work(principal_bytes)?;
        b.stage(principal_bytes)?;
        b.resident(principal_bytes)?;
        let receipt_principal = Arc::new(binding.request.principal.clone());
        let results = live.runtime.results.put(
            binding.request.command_id.to_string(),
            terminal_ref.clone(),
            b,
        )?;
        let root = refs::StateRoot {
            folders: folders.clone(),
            selected_folders: selected_folders.clone(),
            selected_settings: Some(selected_settings.clone()),
            selected_resource_catalog: selected_resource_catalog.clone(),
            archive: archive.clone(),
            selected_archive: selected_archive.clone(),
            expired_result_snapshots_through: sequence,
            author: live.runtime.author.project(project, &mut objects, b)?,
            saved: saved.project(project, &mut objects, b)?,
            images: images.project(project, &mut objects, b)?,
            results: results.project(project, &mut objects, b)?,
            history: history_ref,
            catalog: catalog.clone(),
            settings: settings.clone(),
            cursor: live.cursor,
            saved_through: binding.saved_through,
        };
        let state = objects.put(project, refs::Role::StateRoot, &root, b)?;
        let save = refs::SaveCompletion {
            body_targets: body_targets.clone(),
            at: binding.at,
            archive: binding.archive.clone(),
            archive_at: binding.archive.as_ref().map(|_| binding.at),
            resource_catalog: binding.resource_catalog.clone(),
            resource_catalog_at: binding.resource_catalog.as_ref().map(|_| binding.at),
            folders: binding.folders.clone(),
            folders_at: binding.folders.as_ref().map(|_| binding.at),
            original,
            frozen_state: binding.source.state.clone(),
            frozen_binding: binding.frozen_digest,
            frozen_cursor: binding.expected,
            frozen_sequence: capture.live.runtime.sequence,
            frozen_previous: binding.source.previous_frame,
            through_state: live
                .runtime
                .state
                .clone()
                .ok_or_else(|| refs::invalid("Save M projection missing"))?,
            history: binding.policy.into(),
            selected: selected.clone(),
            settings: binding.settings.clone(),
            settings_at: binding.settings.as_ref().map(|_| binding.at),
            records: records.clone(),
            checkpoint_entry: checkpoint_change
                .as_ref()
                .and_then(|c| c.reference_entry())
                .map(|e| e.reference.clone()),
            tail: tail
                .iter()
                .map(|t| {
                    t.frame
                        .clone()
                        .ok_or_else(|| refs::invalid("Save tail frame missing"))
                })
                .collect::<Result<_, _>>()?,
            published_commit: published_ref.clone(),
        };
        objects.check_inventory(project, b)?;
        let frame = refs::WalFrame {
            save: Some(save),
            source: live
                .runtime
                .state
                .clone()
                .ok_or_else(|| refs::invalid("Save M projection missing"))?,
            entry: checkpoint_change
                .as_ref()
                .and_then(|c| c.reference_entry())
                .map(|e| e.reference.clone()),
            new_objects: objects
                .refs
                .iter()
                // 本次实际编码的最终history图必须进D；早先pending声明不等于冻结N的C覆盖。
                .filter(|(key, _)| {
                    !prefix_objects.contains(key) || history_objects.refs.contains_key(key)
                })
                .map(|(_, value)| value.clone())
                .collect(),
            epoch: live.cursor.session,
            sequence,
            previous: live
                .runtime
                .projection_source
                .as_ref()
                .ok_or_else(|| refs::invalid("Save M projection missing"))?
                .previous_frame,
            command_id: binding.request.command_id,
            binding: binding.digest,
            kind: refs::WalKind::Save,
            from: live.cursor,
            to: live.cursor,
            state: state.clone(),
            terminal: terminal_ref,
        };
        let frame = objects.put(project, refs::Role::WalFrame, &frame, b)?;
        let checkpoint = objects.put(
            project,
            refs::Role::Checkpoint,
            &refs::Checkpoint {
                save_proof: Some(frame.clone()),
                source_state_digest: state.digest,
                reanchored: Vec::new(),
                state: state.clone(),
                epoch: live.cursor.session,
                covered_sequence: sequence,
                covered_frame_id: Some(frame.digest),
            },
            b,
        )?;
        let mut head = live.runtime.head.head.clone();
        head.root_view.published_commit = published_ref;
        head.root_view.checkpoint = checkpoint;
        head.root_view.covered_sequence = sequence;
        head.root_view.covered_frame_id = Some(frame.digest);
        head.root_view.last_sequence = sequence;
        head.root_view.wal_tip = None;
        let next_epoch = live
            .epoch
            .checked_add(1)
            .ok_or_else(|| refs::budget("Save completion epoch"))?;
        let plan = Arc::new(
            refs::PreparedPublication::prepare(
                storage,
                project,
                Some(live.runtime.head.bytes.to_vec()),
                head,
                binding.request.command_id,
                vec![state.clone()],
                objects,
                b,
            )
            .await?,
        );
        let candidate = Arc::new(SaveCandidate {
            images,
            saved,
            results,
            result_ledger,
            result_fact_ledger,
            history_ledger,
            history_baseline,
            selections,
            physical_selections,
            history,
            catalog,
            settings,
            selected_settings,
            selected_settings_value,
            archive,
            selected_archive,
            archive_value,
            selected_archive_value,
            folders_value,
            selected_folders_value,
            selected_resource_catalog,
            selected_resource_catalog_value,
            folders,
            selected_folders,
            folders_ref,
            selected_folders_ref,
            author_folders,
            author_tombstones,
            author_catalog,
            state,
            sequence,
            next_revision,
            physical,
            physical_archive: published.archive.clone(),
            physical_folders: published
                .folders
                .clone()
                .ok_or_else(|| refs::invalid("new Published Folders missing"))?,
            physical_settings: published.settings.clone(),
            records,
            changes,
            terminal_fact,
            receipt_principal,
            live,
            expired: sequence,
            next_epoch,
        });
        Ok((plan, candidate))
    }
}

