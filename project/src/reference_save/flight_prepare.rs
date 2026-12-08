//! `ReferenceSaveFlight` 的状态辅助、历史重放与选中资源准备。

use super::*;

impl ReferenceSaveFlight {
    pub(super) fn retained_prepublication_failure(data: &SaveFlightData) -> bool {
        data.phase == ReferenceSavePhase::KnownFailed
            && data.prepublication_failure
            && data
                .outcome
                .as_ref()
                .is_some_and(|outcome| outcome.is_err())
    }

    pub(crate) fn acceptance_gate(&self) -> Result<(), ProjectCommandError> {
        let data = self
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?;
        if data.phase == ReferenceSavePhase::Preparing && data.tail.len() < 256 {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::OperationFailed,
                "Save publication Busy; command has not been accepted",
            ))
        }
    }
    pub(crate) fn needs_reconcile(&self) -> bool {
        self.data
            .lock()
            .map(|data| {
                matches!(
                    data.phase,
                    ReferenceSavePhase::Unknown | ReferenceSavePhase::Confirmed
                ) || ((matches!(
                    data.phase,
                    ReferenceSavePhase::Preparing | ReferenceSavePhase::Sealed
                ) || Self::retained_prepublication_failure(&data))
                    && data.publisher.upgrade().is_none())
            })
            .unwrap_or(true)
    }
    pub(crate) fn uncertain(&self) -> bool {
        self.data
            .lock()
            .map(|d| d.phase == ReferenceSavePhase::Unknown)
            .unwrap_or(true)
    }
    pub(crate) fn owns_transition(
        &self,
        source: &[u8],
        actual: &[u8],
    ) -> Result<bool, ProjectCommandError> {
        let data = self
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?;
        Ok(data
            .plan
            .as_ref()
            .is_some_and(|p| p.source() == Some(source) && p.recognizes_head(actual)))
    }
}

pub(super) fn same_owner(a: &refs::AuthorOwner, b: &refs::AuthorOwner) -> bool {
    a.owner == b.owner
        && a.image == b.image
        && a.revision == b.revision
        && a.auxiliary == b.auxiliary
        && a.pinned_content == b.pinned_content
}
pub(super) fn same_selection(a: &refs::SavedOwner, b: &refs::SavedOwner) -> bool {
    a.owner == b.owner
        && a.image == b.image
        && a.author_revision == b.author_revision
        && a.revision == b.revision
        && a.updated_at == b.updated_at
}
pub(super) fn actual_selection_changes(
    live: &LiveSnapshot,
    selections: &BTreeMap<AssetId, refs::SavedOwner>,
) -> Result<Vec<ProjectChange>, ProjectCommandError> {
    let mut changes = Vec::new();
    for (owner, image) in &live.runtime.owners {
        let before = live
            .asset_publication
            .get(owner)
            .ok_or_else(|| refs::invalid("completion active publication source missing"))?;
        let after = selections.get(owner);
        let pin = after.map(|s| s.revision);
        if before.0 != pin {
            changes.push(ProjectChange::AssetRevisionChanged {
                asset: *owner,
                before: before.0,
                after: pin,
            });
        }
        let dirty = after.is_none_or(|s| image.image != s.image);
        if live
            .copies
            .get(owner)
            .ok_or_else(|| refs::invalid("completion active body missing"))?
            .dirty
            != dirty
        {
            changes.push(ProjectChange::WorkingCopyChanged {
                asset: *owner,
                dirty,
            });
        }
    }
    Ok(changes)
}
pub(super) fn replay_history(
    capture: &SaveCapture,
    live: &LiveSnapshot,
    tail: &[AcceptedSaveTail],
    checkpoint: Option<&ProjectChangeSet>,
    published: &[refs::SelectionChange],
    paths: &mut refs::AssetPathsReplay,
) -> Result<
    (
        OperationHistory<ProjectChangeSet>,
        BTreeMap<AssetId, refs::SavedOwner>,
        refs::ObjectRef,
        refs::ObjectRef,
    ),
    ProjectCommandError,
> {
    refs::require(tail.len() <= 256, "accepted Save tail bound")?;
    let mut original_history = capture.binding.history.clone();
    let mut original_state = capture.binding.source.state.clone();
    let mut original_live = capture.binding.live_source.clone();
    let mut sequence = capture.live.runtime.sequence;
    let mut cursor = capture.binding.expected;
    let mut history = capture.binding.history.clone();
    let mut owners = capture.live.runtime.owners.clone();
    let mut selections = capture.live.runtime.selections.clone();
    let mut settings = capture.live.runtime.settings.clone();
    let mut selected_settings = capture.live.runtime.selected_settings.clone();
    let mut folders = capture.live.runtime.folders_ref.clone();
    let mut selected_folders = capture.live.runtime.selected_folders_ref.clone();
    if let Some(checkpoint) = checkpoint {
        let effect = &checkpoint
            .reference_entry()
            .ok_or_else(|| refs::invalid("Save checkpoint proof"))?
            .effect;
        refs::interpret_save_effect(
            effect,
            false,
            &mut owners,
            &mut selections,
            &mut settings,
            &mut selected_settings,
            &mut folders,
            &mut selected_folders,
            paths,
        )?;
        let plan = history
            .prepare_record::<ProjectResourceState>(checkpoint.clone())
            .map_err(history_error)?;
        history.commit_prepared::<ProjectResourceState>(plan);
    }
    if checkpoint.is_none() {
        if let Some(edge) = &capture.binding.archive {
            paths.selected_archive = edge.after.clone();
        }
        if let Some(edge) = &capture.binding.resource_catalog {
            paths.selected = edge.after.clone();
        }
        if let Some(edge) = &capture.binding.folders {
            selected_folders = edge.after.clone();
        }
        if let Some(edge) = &capture.binding.settings {
            selected_settings = edge.after.clone();
        }
        for edge in published {
            if let Some(after) = &edge.after {
                selections.insert(edge.owner, after.clone());
            } else {
                selections.remove(&edge.owner);
            }
        }
    }
    for accepted in tail {
        refs::require(
            sequence.checked_add(1) == Some(accepted.sequence)
                && accepted.before.as_ref() == Some(&original_state)
                && accepted.live_before == original_live
                && accepted.live_after == original_live.next_event(accepted.sequence)?
                && accepted.from == cursor
                && accepted.before_history.shares_root_with(&original_history),
            "continuous actual accepted Save tail",
        )?;
        refs::replay_save_step(
            match accepted.kind {
                AcceptedTailKind::Execute => refs::SaveReplayKind::Execute,
                AcceptedTailKind::Undo => refs::SaveReplayKind::Undo,
                AcceptedTailKind::Redo => refs::SaveReplayKind::Redo,
                AcceptedTailKind::Noop => refs::SaveReplayKind::Noop,
            },
            accepted.entry.as_ref(),
            checkpoint,
            &mut history,
            &mut owners,
            &mut selections,
            &mut settings,
            &mut selected_settings,
            &mut folders,
            &mut selected_folders,
            paths,
        )?;
        if !matches!(accepted.kind, AcceptedTailKind::Noop) {
            refs::require(
                accepted.from.seq.checked_add(1) == Some(accepted.to.seq),
                "tail author step",
            )?;
        }
        sequence = accepted.sequence;
        cursor = accepted.to;
        original_state = accepted
            .after
            .clone()
            .ok_or_else(|| refs::invalid("Save tail projection missing"))?;
        original_live = accepted.live_after.clone();
        original_history = accepted.after_history.clone();
    }
    refs::require(
        sequence == live.runtime.sequence
            && cursor == live.cursor
            && live.runtime.state.as_ref() == Some(&original_state)
            && original_live == live.runtime.live_source
            && original_history.shares_root_with(&live.history),
        "completion source is exact accepted tail, not refreshed freeze baseline",
    )?;
    refs::require(
        owners.len() == live.runtime.owners.len()
            && owners.iter().all(|(owner, a)| {
                live.runtime
                    .owners
                    .get(owner)
                    .is_some_and(|b| same_owner(a, b))
            }),
        "Save changed actual accepted semantic endpoints",
    )?;
    for (owner, selection) in &live.runtime.selections {
        if !published.iter().any(|s| s.owner == *owner) {
            refs::require(
                selections
                    .get(owner)
                    .is_some_and(|s| same_selection(s, selection)),
                "Save overwrote unselected owner metadata",
            )?;
        }
    }
    refs::require(
        settings == live.runtime.settings,
        "Save tail preserves active author Settings",
    )?;
    refs::require(
        folders == live.runtime.folders_ref,
        "Save tail preserves active author folders",
    )?;
    Ok((history, selections, selected_settings, selected_folders))
}

/// Aggregate owning Arc metadata only after the original Save budget is leased.
pub(super) fn projected_prefix_objects(
    pending: &refs::PendingReservations,
    budget: &mut refs::Budget,
) -> Result<refs::ObjectBatch, ProjectCommandError> {
    let mut objects = refs::ObjectBatch::default();
    for row in pending.ordered(budget)? {
        let event = row
            .projected()
            .ok_or_else(|| refs::invalid("Save prefix projection pending"))?;
        objects.merge_charged(&event.objects, budget)?;
    }
    Ok(objects)
}

/// Materialized frozen K, prepared before sealing the actual accepted tail.
/// The one cold budget is moved into final construction; no phase borrows a
/// fresh allowance for work already performed here.
pub(super) struct PreparedSelection {
    pub(super) witness: refs::FrozenSaveWitness,
    pub(super) baseline_updates: BTreeMap<AssetId, refs::ObjectRef>,
    pub(super) objects: refs::ObjectBatch,
    pub(super) image_refs: Vec<(refs::ImageId, refs::ObjectRef)>,
    pub(super) records: Vec<db::AssetRevision>,
    pub(super) selected: Vec<refs::SelectionChange>,
    pub(super) body_targets: Vec<refs::SavedBodyProof>,
    pub(super) physical: ProjectResourceState,
    pub(super) physical_selections: BTreeMap<AssetId, refs::SavedOwner>,
}
impl ReferenceSaveFlight {
    pub(super) async fn prepare_selected<S: AsyncStorage>(
        &self,
        storage: &S,
        b: &mut refs::Budget,
    ) -> Result<PreparedSelection, ProjectCommandError> {
        let capture = &self.capture;
        let binding = &capture.binding;
        let project = binding.project;
        capture.live.runtime.fence.check(project)?;
        let mut objects = projected_prefix_objects(&capture.live.runtime.pending, b)?;
        let header: refs::StateRoot = refs::read_mixed(
            storage,
            &objects,
            &binding.source.state,
            project,
            refs::Role::StateRoot,
            b,
        )
        .await?;
        refs::require(header.cursor == binding.expected, "frozen header cursor")?;
        let mut author_paths = Vec::new();
        let mut saved_paths = Vec::new();
        let mut image_paths = BTreeMap::new();
        for (owner, author) in &capture.live.runtime.owners {
            author_paths.push(capture.live.runtime.author.membership(
                &owner.to_string(),
                project,
                &mut objects,
                b,
            )?);
            let key = author.image.to_string();
            if !image_paths.contains_key(&key) {
                image_paths.insert(
                    key.clone(),
                    capture
                        .live
                        .runtime
                        .images
                        .membership(&key, project, &mut objects, b)?,
                );
            }
        }
        for (owner, saved) in &capture.live.runtime.selections {
            saved_paths.push(capture.live.runtime.saved.membership(
                &owner.to_string(),
                project,
                &mut objects,
                b,
            )?);
            let key = saved.image.to_string();
            if !image_paths.contains_key(&key) {
                image_paths.insert(
                    key.clone(),
                    capture
                        .live
                        .runtime
                        .images
                        .membership(&key, project, &mut objects, b)?,
                );
            }
        }
        let actual_publication: refs::PublishedCommit = refs::read_mixed(
            storage,
            &objects,
            &capture.live.runtime.head.head.root_view.published_commit,
            project,
            refs::Role::PublishedCommit,
            b,
        )
        .await?;
        let actual_index =
            refs::Index::load(storage, &actual_publication.owners, project, b).await?;
        let mut physical_paths = Vec::new();
        for owner in capture.live.runtime.physical.keys() {
            physical_paths.push(actual_index.membership(
                &owner.to_string(),
                project,
                &mut objects,
                b,
            )?);
        }
        let physical_witness = refs::FrozenPhysicalWitness {
            publication: capture
                .live
                .runtime
                .head
                .head
                .root_view
                .published_commit
                .clone(),
            catalog: actual_publication.catalog.clone(),
            owners: physical_paths,
        };
        let mut image_refs = Vec::new();
        let mut baseline_updates = BTreeMap::new();
        let mut records = Vec::new();
        let mut selected = Vec::new();
        let mut body_targets = Vec::new();
        super::super::reference_folders::reserve_state(&capture.physical, 1, b)?;
        let mut physical = capture.physical.clone();
        let all = matches!(binding.request.command, ProjectCommand::SaveAll);
        let settings_scope = all || matches!(binding.request.command, ProjectCommand::SaveSettings);
        let business = if all {
            &capture.author.catalog
        } else {
            &capture.physical.catalog
        };
        physical.catalog = (*super::super::reference_resources::project_resource_metadata(
            &capture.author.catalog,
            business,
            b,
        )?)
        .clone();
        let settings_source = if settings_scope {
            &capture.author
        } else {
            &capture.physical
        };
        physical
            .catalog
            .project_name
            .clone_from(&settings_source.catalog.project_name);
        physical
            .catalog
            .project_metadata
            .clone_from(&settings_source.catalog.project_metadata);
        physical
            .entrypoints
            .clone_from(&settings_source.entrypoints);
        if all {
            super::super::reference_folders::reserve_state(&capture.author, 1, b)?;
            physical.folders.clone_from(&capture.author.folders);
            physical.tombstones.clone_from(&capture.author.tombstones);
        }
        physical
            .working_copies
            .retain(|id, _| physical.catalog.assets.contains_key(id));
        let mut physical_selections = capture.live.runtime.physical.clone();
        if all {
            physical_selections.retain(|id, _| capture.author.catalog.assets.contains_key(id));
        }
        let mut logical_after = capture.live.runtime.selections.clone();
        if all {
            logical_after.retain(|id, _| capture.author.catalog.assets.contains_key(id));
        }
        for selection in &binding.selected {
            if !selection.acted {
                let existing = selection.reuse.as_ref().ok_or_else(|| {
                    refs::invalid("unchanged target cannot require a new revision")
                })?;
                logical_after.insert(selection.owner, existing.clone());
                physical_selections.insert(selection.owner, existing.clone());
                continue;
            }
            let (after, saved_body) = if let Some(reuse) = &selection.reuse {
                let record = capture
                    .author
                    .catalog
                    .revisions
                    .get(&reuse.revision)
                    .ok_or_else(|| {
                        refs::invalid("reused immutable revision absent from known library")
                    })?;
                let raw = refs::saved_content_reference(project, reuse, record, b)?;
                let image_ref = capture
                    .live
                    .runtime
                    .images
                    .get(&reuse.image.to_string(), b)?
                    .ok_or_else(|| refs::invalid("reused Saved image absent"))?;
                let image: refs::Image =
                    refs::read_mixed(storage, &objects, image_ref, project, refs::Role::Image, b)
                        .await?;
                refs::verify_saved_image(
                    project,
                    reuse,
                    &raw,
                    &image,
                    selection.domain.as_ref(),
                    b,
                )?;
                let bytes = refs::read_mixed_raw(storage, &objects, &raw, project, b).await?;
                baseline_updates.insert(selection.owner, raw);
                let body = if let Some(state) = selection.body.working_state() {
                    crate::ProjectDocumentBytes::with_baseline(state.clone(), bytes)
                } else {
                    bytes.into()
                };
                (reuse.clone(), body)
            } else {
                let descriptor = selection
                    .domain
                    .persistence_descriptor()
                    .ok_or_else(|| refs::invalid("selected domain profile missing"))?;
                let bound = selection.body.size_upper_bound() as u64;
                refs::require(
                    bound <= descriptor.max_body_bytes,
                    "selected body before allocation",
                )?;
                // 先从原父预算锁定本次同步工作的完整峰值；结束只返还未使用部分。
                // 原排版可比规范输出短，不能分配输出后才尝试取得驻留额度，也不能
                // 对两个微小 owner 永久扣掉两份领域最大正文。
                let output_bound = descriptor.max_body_bytes;
                let upper = refs::BudgetAllowance {
                    visits: 0,
                    logical_io: 0,
                    work: bound
                        .checked_mul(3)
                        .and_then(|input| input.checked_add(output_bound.checked_mul(4)?))
                        .and_then(|work| work.checked_add(512))
                        .ok_or_else(|| refs::budget("selected canonical work upper"))?,
                    stage: bound
                        .checked_add(
                            output_bound
                                .checked_mul(5)
                                .ok_or_else(|| refs::budget("selected canonical stage upper"))?,
                        )
                        .and_then(|stage| stage.checked_add(512))
                        .ok_or_else(|| refs::budget("selected canonical stage upper"))?,
                    resident: bound
                        .checked_add(
                            output_bound
                                .checked_mul(3)
                                .ok_or_else(|| refs::budget("selected canonical resident upper"))?,
                        )
                        .and_then(|resident| resident.checked_add(512))
                        .ok_or_else(|| refs::budget("selected canonical resident upper"))?,
                };
                let (raw, saved_body) = b.with_escrow(upper, |scope| {
                    scope.stage(bound)?;
                    // materialize、原输入校验和canonical解码先收费；输出编码/校验
                    // 按已锁的领域上界保守收费，失败也不退款已执行的codec工作。
                    scope.work(
                        bound
                            .checked_mul(3)
                            .and_then(|input| input.checked_add(output_bound.checked_mul(2)?))
                            .ok_or_else(|| refs::budget("selected canonical domain passes"))?,
                    )?;
                    let bytes = selection.body.materialize(output_bound as usize)?;
                    scope.resident(bytes.len() as u64)?;
                    let canonical = match refs::canonical_author_content(
                        selection.domain.as_ref(),
                        selection.owner,
                        bytes,
                    ) {
                        Ok(value) => value,
                        Err(error) => {
                            // 输出容量未知，但helper可能已经分配/校验；保留相应
                            // 上界费用，不能把失败当作未发生任何输出工作。
                            scope.stage(output_bound.checked_mul(2).ok_or_else(|| {
                                refs::budget("failed selected canonical staging")
                            })?)?;
                            scope.resident(output_bound)?;
                            return Err(error);
                        }
                    };
                    scope.stage(
                        (canonical.capacity() as u64)
                            .checked_mul(2)
                            .ok_or_else(|| refs::budget("selected canonical vector staging"))?,
                    )?;
                    scope.resident(canonical.capacity() as u64)?;
                    let metadata = (std::mem::size_of::<crate::ProjectDocumentBytes>()
                        + std::mem::size_of::<Vec<u8>>()
                        + 12 * std::mem::size_of::<usize>())
                        as u64;
                    scope.work(metadata)?;
                    scope.stage(metadata)?;
                    // 在分配RawBody的Arc及Saved基线之前消费实际峰值。Vec在
                    // 不同字节分支直接move，不能再收一次同payload驻留。
                    scope.resident(
                        (canonical.len() as u64)
                            .checked_add(metadata)
                            .ok_or_else(|| refs::budget("selected canonical RawBody resident"))?,
                    )?;
                    // 比较与raw哈希的费用也只来自本scope。
                    scope.work(canonical.len() as u64)?;
                    let raw = objects.raw(project, Arc::from(canonical.as_slice()), scope)?;
                    let saved_body = if canonical.as_slice() == bytes {
                        selection.body.clone()
                    } else {
                        match selection.body.working_state() {
                            Some(state) => {
                                crate::ProjectDocumentBytes::with_baseline(state.clone(), canonical)
                            }
                            None => canonical.into(),
                        }
                    };
                    Ok((raw, saved_body))
                })?;
                baseline_updates.insert(selection.owner, raw.clone());
                let old_image = capture
                    .live
                    .runtime
                    .images
                    .get(&selection.author.image.to_string(), b)?
                    .ok_or_else(|| refs::invalid("frozen selected image missing"))?;
                let mut image: refs::Image =
                    refs::read_mixed(storage, &objects, old_image, project, refs::Role::Image, b)
                        .await?;
                refs::require(
                    image.id == selection.author.image
                        && image.owner == selection.owner
                        && image.author_revision == selection.author.revision
                        && image.auxiliary == selection.author.auxiliary
                        && image.pinned_content == selection.author.pinned_content,
                    "selected exact frozen image witness",
                )?;
                refs::descriptor_matches(
                    &refs::descriptor(selection.domain.as_ref())?,
                    &image.codec,
                )?;
                image.representation = refs::Representation::Full {
                    body: raw.clone(),
                    semantic_digest: raw.digest,
                };
                let image_ref = objects.put(project, refs::Role::Image, &image, b)?;
                objects.ledger_image(&image_ref, &image);
                image_refs.push((image.id, image_ref));
                let message = match &binding.request.command {
                    ProjectCommand::CommitWorkingCopy { message, .. } => message.clone(),
                    _ => binding.request.label.clone(),
                };
                let record = db::AssetRevision {
                    id: selection.revision,
                    asset_id: selection.owner,
                    parent: selection.before.as_ref().map(|s| s.revision),
                    author: binding.request.principal.principal(),
                    created_at: binding.at,
                    message,
                    blobs: std::iter::once(db::BlobReference {
                        role: "content".into(),
                        blob: raw.digest,
                        len: raw.length,
                    })
                    .chain(selection.author.auxiliary.iter().cloned())
                    .collect(),
                };
                refs::require(
                    !physical.catalog.revisions.contains_key(&record.id),
                    "immutable saved revision already bound",
                )?;
                physical.catalog.revisions.insert(record.id, record.clone());
                records.push(record);
                let after = refs::SavedOwner {
                    owner: selection.owner,
                    image: selection.author.image,
                    author_revision: selection.author.revision,
                    revision: selection.revision,
                    updated_at: binding.at,
                };
                (after, saved_body)
            };
            let member = image_paths
                .get(&selection.author.image.to_string())
                .ok_or_else(|| refs::invalid("acted original target image membership missing"))?;
            let record = physical
                .catalog
                .revisions
                .get(&after.revision)
                .ok_or_else(|| refs::invalid("acted target real revision missing"))?;
            let content = refs::saved_content_reference(project, &after, record, b)?;
            body_targets.push(refs::SavedBodyProof {
                target: refs::ResourceImageProof {
                    owner: selection.owner,
                    image: selection.author.image,
                    reference: member.value.clone(),
                },
                selection: after.clone(),
                content: refs::ResourceContentProof {
                    blob_role: "content".into(),
                    owner: selection.owner,
                    revision: Some(after.revision),
                    content,
                },
            });
            logical_after.insert(selection.owner, after.clone());
            physical_selections.insert(selection.owner, after.clone());
            let asset = physical
                .catalog
                .assets
                .get_mut(&selection.owner)
                .ok_or_else(|| refs::invalid("physical selected asset missing"))?;
            asset.current_revision = Some(after.revision);
            asset.updated_at = asset.updated_at.max(after.updated_at);
            physical.working_copies.insert(
                selection.owner,
                crate::ProjectWorkingCopy {
                    domain: selection.domain.domain().to_string(),
                    revision: selection.author.revision,
                    bytes: saved_body,
                    dirty: false,
                },
            );
        }
        let keys: BTreeSet<_> = capture
            .live
            .runtime
            .selections
            .keys()
            .chain(logical_after.keys())
            .copied()
            .collect();
        for owner in keys {
            let before = capture.live.runtime.selections.get(&owner);
            let after = logical_after.get(&owner);
            if !super::super::reference_resource_save::same_optional_saved(before, after) {
                selected.push(refs::SelectionChange {
                    owner,
                    before: before.cloned(),
                    after: after.cloned(),
                });
            }
        }
        refs::require(
            selected.len() <= refs::MAX_OWNER_SET_DIFFERENCES
                && physical_selections.len() <= refs::MAX_ACTIVE_AUTHORS,
            "saved sparse difference/physical bound",
        )?;
        for (&owner, slot) in &physical_selections {
            let asset = physical.catalog.assets.get_mut(&owner).ok_or_else(|| {
                refs::invalid("physical selected owner missing from target inventory")
            })?;
            asset.current_revision = Some(slot.revision);
            asset.updated_at = asset.updated_at.max(slot.updated_at);
        }
        let witness = refs::FrozenSaveWitness {
            physical: physical_witness,
            body_targets: body_targets.clone(),
            source: binding.source.state.clone(),
            header,
            author: author_paths,
            saved: saved_paths,
            images: image_paths.into_values().collect(),
        };

        Ok(PreparedSelection {
            witness,
            baseline_updates,
            objects,
            image_refs,
            records,
            selected,
            body_targets,
            physical,
            physical_selections,
        })
    }
}
