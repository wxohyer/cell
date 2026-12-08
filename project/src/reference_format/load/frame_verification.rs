//! WAL 帧状态转移校验模块：按帧类型验证 ResultOnly、Execute、Undo、Redo 与 Save 的状态前后端点。

use super::*;

pub(super) async fn verify_frame<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    frame_ref: &ObjectRef,
    frame: &WalFrame,
    before: &ValidatedState,
    after: &ValidatedState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    ready: bool,
    b: &mut Budget,
) -> Result<Option<VerifiedCoverage>> {
    if matches!(frame.kind, WalKind::Save) {
        require(
            frame.from == before.root.cursor && frame.to == after.root.cursor,
            "Save WAL current cursor",
        )?;
        return Box::pin(save::verify(
            storage,
            project,
            frame_ref,
            frame,
            after,
            domains,
            before.history.limits(),
            None,
            None,
            b,
        ))
        .await
        .map(Some);
    }
    require(frame.save.is_none(), "ordinary WAL carries Save proof")?;
    require(
        frame.from == before.root.cursor && frame.to == after.root.cursor,
        "WAL author cursor continuity",
    )?;
    require(
        frame.from.session == frame.epoch && frame.to.session == frame.epoch,
        "WAL author session",
    )?;
    require(
        before.root.selected_settings.is_none() || after.root.selected_settings.is_some(),
        "ordinary WAL cannot remove explicit Settings selection",
    )?;
    require(
        (before.root.folders.is_none() || after.root.folders.is_some())
            && (before.root.selected_folders.is_none() || after.root.selected_folders.is_some()),
        "ordinary WAL cannot remove explicit Folders roots",
    )?;

    let terminal: TerminalResult =
        codec::read(storage, &frame.terminal, project, Role::TerminalResult, b).await?;
    require(
        terminal.command_id == frame.command_id
            && terminal.binding == frame.binding
            && terminal.from == frame.from
            && terminal.to == frame.to
            && terminal.snapshot_catalog == after.root.catalog
            && terminal.snapshot_settings == after.root.settings
            && terminal.snapshot_folders == after.root.folders
            && terminal.snapshot_selected_folders == after.root.selected_folders
            && terminal.snapshot_selected_resource_catalog == after.root.selected_resource_catalog
            && terminal.snapshot_archive == after.root.archive
            && terminal.snapshot_selected_archive == after.root.selected_archive
            && terminal.snapshot_owners.len() == after.owners.len()
            && terminal.snapshot_saved.len() == after.selections.len()
            && terminal.snapshot_owners.iter().all(|value| {
                after
                    .owners
                    .get(&value.owner)
                    .is_some_and(|actual| same_owner(value, actual))
            })
            && terminal.snapshot_saved.iter().all(|value| {
                after
                    .selections
                    .get(&value.owner)
                    .is_some_and(|actual| same_saved(value, actual))
            })
            && terminal
                .snapshot_owners
                .windows(2)
                .all(|w| w[0].owner < w[1].owner)
            && terminal
                .snapshot_saved
                .windows(2)
                .all(|w| w[0].owner < w[1].owner),
        "WAL terminal binding/cursors/actual snapshots",
    )?;
    let request_data: RequestData =
        codec::read(storage, &terminal.request, project, Role::Request, b).await?;
    let RequestData::Author { value: original } = request_data else {
        return Err(invalid("expected original author request"));
    };
    require(
        original.command.command_id == frame.command_id && original.expected == frame.from,
        "WAL original request",
    )?;
    b.work(128)?;
    b.stage(128)?;
    b.resident(128)?;
    if ready {
        results_delta::verify_ready_append(
            &before.results,
            &after.results,
            &frame.command_id.to_string(),
            &frame.terminal,
            Role::TerminalResult,
            b,
        )?;
    } else {
        results_delta::verify_result_append(
            &before.results,
            &after.results,
            &frame.command_id.to_string(),
            &frame.terminal,
            b,
        )?;
    }
    let changes: Vec<crate::ProjectChange> =
        codec::read(storage, &terminal.actual_diff, project, Role::Diff, b).await?;
    let old_undo = history_entry_ids(&before.history, true)?;
    let old_redo = history_entry_ids(&before.history, false)?;
    let new_undo = history_entry_ids(&after.history, true)?;
    let new_redo = history_entry_ids(&after.history, false)?;
    match frame.kind {
        WalKind::ResultOnly => {
            require(
                frame.from == frame.to
                    && before.root.catalog == after.root.catalog
                    && before.root.settings == after.root.settings
                    && selected_settings(&before.root) == selected_settings(&after.root)
                    && before.root.selected_resource_catalog
                        == after.root.selected_resource_catalog
                    && before.root.folders == after.root.folders
                    && before.root.selected_folders == after.root.selected_folders
                    && before.state.folders == after.state.folders
                    && before.state.tombstones == after.state.tombstones
                    && same_index(&before.root.saved, &after.root.saved)
                    && same_index(&before.root.author, &after.root.author)
                    && same_index(&before.root.images, &after.root.images)
                    && before.root.history == after.root.history
                    && changes.is_empty(),
                "no-op changed author/history",
            )?;
            if let crate::ProjectCommand::UpdateProjectSettings {
                settings,
                expected_manifest,
            } = &original.command.command
            {
                require(
                    *expected_manifest == before.root.settings.digest
                        && settings == &before.settings
                        && !original.command.dry_run
                        && original.command.merge_key.is_none(),
                    "Settings exact no-op source",
                )?;
                charge_settings_candidate(&before.root.catalog, b)?;
                crate::history::reference_folders::reserve_state(&before.state, 1, b)?;
                let change = crate::settings::settings_change(
                    &before.state,
                    settings,
                    crate::history::reference_settings::logical_id(
                        project,
                        &original,
                        &before.root.settings,
                        b,
                    )?,
                    &original.command.label,
                )?;
                authorize_entry(&before.state, &original.command.principal, &change, false)?;
                return Ok(None);
            }
            if crate::history::reference_asset_paths::is_joint_path_command(
                &before.state,
                &original.command.command,
            ) {
                let change = crate::history::reference_asset_paths::change_with_request(
                    &before.state,
                    &original,
                    crate::history::reference_asset_paths::logical_id(
                        project,
                        &original,
                        &before.root.catalog,
                        b,
                    )?,
                    b,
                )?;
                require(
                    change.operations().is_empty()
                        && change.forward_changes().is_empty()
                        && change.reverse_changes().is_empty(),
                    "asset paths exact no-op candidate",
                )?;
                authorize_entry(&before.state, &original.command.principal, &change, false)?;
                return Ok(None);
            }
            if crate::history::reference_folders::capability(&original.command.command).is_some() {
                require(
                    !original.command.dry_run && original.command.merge_key.is_none(),
                    "Folders no-op original input",
                )?;
                let change = crate::history::reference_folders::change(
                    &before.state,
                    &original.command.command,
                    crate::history::reference_folders::logical_id(
                        project,
                        &original,
                        &before.folders,
                        b,
                    )?,
                    &original.command.label,
                    b,
                )?;
                require(
                    change.operations().is_empty()
                        && change.forward_changes().is_empty()
                        && change.reverse_changes().is_empty(),
                    "Folders exact no-op candidate",
                )?;
                authorize_entry(&before.state, &original.command.principal, &change, false)?;
                return Ok(None);
            }
            let crate::ProjectCommand::ApplySemanticAction { asset, request } =
                &original.command.command
            else {
                return Err(invalid("result-only command profile"));
            };
            let adapter = runtime::adapter(&before.state, *asset, domains)?;
            crate::external_plan::authorize(
                &before.state,
                &original.command.principal,
                "project.domain.edit",
                Some(*asset),
            )?;
            let copy = before
                .state
                .working_copies
                .get(asset)
                .ok_or_else(|| invalid("no-op owner"))?;
            let reducer = copy
                .bytes
                .working_state()
                .ok_or_else(|| invalid("no-op reducer"))?;
            require(
                adapter.supports_noop_action(request),
                "domain did not opt in to no-op proof",
            )?;
            let prepare_context = crate::ProjectDomainPrepareContext::new(
                project,
                *asset,
                original.command.command_id,
                original.expected,
            );
            let prepared = reducer
                .prepare_action_with_context(
                    *asset,
                    copy.revision,
                    request,
                    Some(&prepare_context),
                )?
                .ok_or_else(|| invalid("no-op action unsupported"))?;
            require(
                crate::domain::verified_noop_action(
                    reducer.as_ref(),
                    *asset,
                    copy.revision,
                    request,
                    &prepared,
                )?,
                "disk no-op proof failed",
            )?;
        }
        WalKind::Execute | WalKind::Undo | WalKind::Redo => {
            require(
                frame.from.seq.checked_add(1) == Some(frame.to.seq),
                "mutation cursor step",
            )?;
            let (entry, undo) = match frame.kind {
                WalKind::Execute => {
                    let step = after
                        .history
                        .next_undo()
                        .ok_or_else(|| invalid("execute has no new entry"))?;
                    let stored = step
                        .reference_entry()
                        .ok_or_else(|| invalid("execute immutable entry"))?;
                    require(
                        stored.request == terminal.request,
                        "execute creator original request",
                    )?;
                    require(
                        new_redo.is_empty() && !new_undo.is_empty(),
                        "execute stack transition",
                    )?;
                    let retained = &new_undo[..new_undo.len() - 1];
                    require(
                        retained.len() <= old_undo.len()
                            && retained == &old_undo[old_undo.len() - retained.len()..],
                        "execute may only trim oldest undo prefix",
                    )?;
                    (step, false)
                }
                WalKind::Undo => {
                    require(
                        matches!(original.command.command, crate::ProjectCommand::Undo),
                        "undo request kind",
                    )?;
                    let step = before
                        .history
                        .next_undo()
                        .ok_or_else(|| invalid("undo source top"))?;
                    require(
                        !old_undo.is_empty()
                            && new_undo == old_undo[..old_undo.len() - 1]
                            && new_redo.len() == old_redo.len() + 1
                            && new_redo[..old_redo.len()] == old_redo
                            && new_redo.last() == old_undo.last(),
                        "undo moves exact original immutable entry",
                    )?;
                    (step, true)
                }
                WalKind::Redo => {
                    require(
                        matches!(original.command.command, crate::ProjectCommand::Redo),
                        "redo request kind",
                    )?;
                    let step = before
                        .history
                        .next_redo()
                        .ok_or_else(|| invalid("redo source top"))?;
                    require(
                        !old_redo.is_empty()
                            && new_redo == old_redo[..old_redo.len() - 1]
                            && new_undo.len() == old_undo.len() + 1
                            && new_undo[..old_undo.len()] == old_undo
                            && new_undo.last() == old_redo.last(),
                        "redo moves exact original immutable entry",
                    )?;
                    (step, false)
                }
                _ => return Err(invalid("WAL dispatch")),
            };
            require(
                frame.entry.as_ref() == entry.reference_entry().map(|e| &e.reference),
                "WAL exact entry/move reference",
            )?;
            let effect = &entry
                .reference_entry()
                .ok_or_else(|| invalid("entry source proof"))?
                .effect;
            authorize_entry(&before.state, &original.command.principal, entry, undo)?;
            if let Effect::Folders {
                before_archive,
                before_settings,
                before_catalog,
                before: old,
                after: new,
                ..
            } = effect
            {
                let original_paths: db::ResourceCatalog =
                    codec::read(storage, before_catalog, project, Role::Catalog, b).await?;
                require(
                    crate::history::reference_asset_paths::same_paths(
                        before.catalog_value.as_ref(),
                        &original_paths,
                    ) && (!matches!(frame.kind, WalKind::Execute)
                        || *before_catalog == before.root.catalog),
                    "Folders WAL original raw source and path context",
                )?;
                let (source, target) = if undo { (new, old) } else { (old, new) };
                require(
                    before.root.archive == *before_archive
                        && after.root.archive == *before_archive
                        && before.root.settings == *before_settings
                        && after.root.settings == *before_settings
                        && before.folders == *source
                        && after.root.folders.as_ref() == Some(target)
                        && after.root.selected_folders.is_some()
                        && before.selected_folders == after.selected_folders
                        && before.root.selected_resource_catalog
                            == after.root.selected_resource_catalog
                        && before.root.catalog == after.root.catalog
                        && before.root.settings == after.root.settings
                        && selected_settings(&before.root) == selected_settings(&after.root)
                        && same_index(&before.root.author, &after.root.author)
                        && same_index(&before.root.saved, &after.root.saved)
                        && same_index(&before.root.images, &after.root.images),
                    "Folders WAL exact endpoints and unchanged metadata/owner selections",
                )?;
                // 只有首个目录命令可以把旧 seed 物化为显式根。
                require(
                    before.root.selected_folders == after.root.selected_folders
                        || (before.root.folders.is_none()
                            && before.root.selected_folders.is_none()
                            && matches!(frame.kind, WalKind::Execute)
                            && after.root.selected_folders.as_ref()
                                == Some(&before.selected_folders)),
                    "Folders WAL exact selected root shape",
                )?;
                let expected = if undo {
                    entry.reverse_changes()
                } else {
                    entry.forward_changes()
                };
                codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)
                    .map_err(|error| exact_context(error, "cold load.rs original L3016: "))?;
                return Ok(None);
            }
            if let Effect::AssetPaths {
                before_catalog,
                after_catalog,
                before_folders,
                after_folders,
                before_archive,
                before_settings,
                ..
            } = effect
            {
                let (source_catalog, target_catalog, source_folders, target_folders) = if undo {
                    (after_catalog, before_catalog, after_folders, before_folders)
                } else {
                    (before_catalog, after_catalog, before_folders, after_folders)
                };
                let old: db::ResourceCatalog =
                    codec::read(storage, source_catalog, project, Role::Catalog, b).await?;
                let new: db::ResourceCatalog =
                    codec::read(storage, target_catalog, project, Role::Catalog, b).await?;
                require(
                    before.folders == *source_folders
                        && after.folders == *target_folders
                        && before.root.archive == *before_archive
                        && after.root.archive == *before_archive
                        && before.root.settings == *before_settings
                        && after.root.settings == *before_settings
                        && crate::history::reference_asset_paths::same_paths(
                            before.catalog_value.as_ref(),
                            &old,
                        )
                        && crate::history::reference_asset_paths::same_paths(
                            after.catalog_value.as_ref(),
                            &new,
                        )
                        && (!matches!(frame.kind, WalKind::Execute)
                            || before.root.catalog == *before_catalog)
                        && before.root.selected_resource_catalog
                            == after.root.selected_resource_catalog
                        && before.root.selected_archive == after.root.selected_archive
                        && before.root.selected_folders == after.root.selected_folders
                        && selected_settings(&before.root) == selected_settings(&after.root)
                        && same_index(&before.root.author, &after.root.author)
                        && same_index(&before.root.saved, &after.root.saved)
                        && same_index(&before.root.images, &after.root.images),
                    "joint path WAL exact original source/owned endpoints",
                )?;
                let candidate = crate::history::reference_asset_paths::project_catalog_paths(
                    before.catalog_value.as_ref(),
                    &new,
                    b,
                )?;
                codec::expected_reference(
                    project,
                    Role::Catalog,
                    candidate.as_ref(),
                    &after.root.catalog,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L3076: "))?;
                let expected = if undo {
                    entry.reverse_changes()
                } else {
                    entry.forward_changes()
                };
                codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)
                    .map_err(|error| exact_context(error, "cold load.rs original L3088: "))?;
                return Ok(None);
            }
            if let Effect::ResourceTopology {
                before: old,
                after: new,
                before_owners,
                after_owners,
                source,
                ..
            } = effect
            {
                let (start, target, old_owners, new_owners) = if undo {
                    (new, old, after_owners, before_owners)
                } else {
                    (old, new, before_owners, after_owners)
                };
                let old_catalog: db::ResourceCatalog =
                    codec::read(storage, &start.catalog, project, Role::Catalog, b).await?;
                let target_catalog: db::ResourceCatalog =
                    codec::read(storage, &target.catalog, project, Role::Catalog, b).await?;
                require(
                    before.folders == start.folders
                        && after.folders == target.folders
                        && before.root.archive == start.archive
                        && after.root.archive == target.archive
                        && before.root.settings == start.settings
                        && after.root.settings == target.settings
                        && crate::history::reference_resources::resource_projection_token(
                            before.catalog_value.as_ref(),
                            b,
                        )? == crate::history::reference_resources::resource_projection_token(
                            &old_catalog,
                            b,
                        )?
                        && crate::history::reference_resources::resource_projection_token(
                            after.catalog_value.as_ref(),
                            b,
                        )? == crate::history::reference_resources::resource_projection_token(
                            &target_catalog,
                            b,
                        )?
                        && before.owners.len() == old_owners.len()
                        && old_owners.iter().all(|o| {
                            before
                                .owners
                                .get(&o.owner)
                                .is_some_and(|a| same_owner(o, a))
                        })
                        && after.owners.len() == new_owners.len()
                        && new_owners
                            .iter()
                            .all(|o| after.owners.get(&o.owner).is_some_and(|a| same_owner(o, a)))
                        && before.root.selected_resource_catalog
                            == after.root.selected_resource_catalog
                        && before.root.selected_archive == after.root.selected_archive
                        && before.root.selected_folders == after.root.selected_folders
                        && selected_settings(&before.root) == selected_settings(&after.root)
                        && same_index(&before.root.saved, &after.root.saved),
                    "topology WAL exact semantic endpoints/selections",
                )?;
                if matches!(frame.kind, WalKind::Execute) {
                    require(
                        source.source == before.reference
                            && old.catalog == before.root.catalog
                            && source.header.cursor == before.root.cursor,
                        "topology Execute exact original raw source",
                    )?;
                }
                crate::history::reference_folders::reserve_state(&before.state, 1, b)?;
                crate::history::reference_settings::reserve_catalog_copy(
                    &before.state.catalog,
                    1,
                    b,
                )?;
                let mut candidate = before.state.clone();
                let mut replay = entry.clone();
                use db::ReversibleOperation;
                if undo {
                    replay.revert(&mut candidate).map_err(io)?;
                } else {
                    replay.apply(&mut candidate).map_err(io)?;
                }
                crate::history::reference_resources::normalize_active_from_sparse(
                    &mut candidate,
                    &after.owners,
                    &before.selections,
                )?;
                require(
                    candidate.folders == after.state.folders
                        && candidate.tombstones == after.state.tombstones
                        && candidate.entrypoints == after.state.entrypoints,
                    "topology WAL actual narrow state transition",
                )?;
                let raw = crate::history::reference_resources::raw_resource_candidate(
                    before.catalog_value.as_ref(),
                    &candidate,
                    b,
                )?;
                codec::expected_reference(
                    project,
                    Role::Catalog,
                    raw.as_ref(),
                    &after.root.catalog,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L3193: "))?;
                // 原Entry Diff属于original SourceSaved；终态回执视图属于当前重排后的SparseSaved。
                let original_changes = if undo {
                    entry.reverse_changes()
                } else {
                    entry.forward_changes()
                };
                let expected = crate::history::reference_resources::resource_transition_changes(
                    original_changes,
                    &before.owners,
                    &after.owners,
                    &before.selections,
                    b,
                )?;
                codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)
                    .map_err(|error| exact_context(error, "cold load.rs original L3213: "))?;
                return Ok(None);
            }
            if let Effect::Settings {
                before_archive,
                before_catalog,
                before_folders,
                before: old,
                after: new,
                ..
            } = effect
            {
                let original_paths: db::ResourceCatalog =
                    codec::read(storage, before_catalog, project, Role::Catalog, b).await?;
                require(
                    before.folders == *before_folders
                        && crate::history::reference_asset_paths::same_paths(
                            before.catalog_value.as_ref(),
                            &original_paths,
                        )
                        && (!matches!(frame.kind, WalKind::Execute)
                            || *before_catalog == before.root.catalog),
                    "Settings WAL original raw source/folder/path context",
                )?;
                let (source, target) = if undo { (new, old) } else { (old, new) };
                require(
                    before.root.archive == *before_archive
                        && after.root.archive == *before_archive
                        && before.root.settings == *source
                        && after.root.settings == *target
                        && after.root.selected_settings.is_some()
                        && selected_settings(&before.root) == selected_settings(&after.root)
                        && before.root.folders == after.root.folders
                        && before.root.selected_folders == after.root.selected_folders
                        && before.root.selected_resource_catalog
                            == after.root.selected_resource_catalog
                        && before.state.folders == after.state.folders
                        && before.state.tombstones == after.state.tombstones
                        && same_index(&before.root.author, &after.root.author)
                        && same_index(&before.root.saved, &after.root.saved)
                        && same_index(&before.root.images, &after.root.images),
                    "Settings WAL exact endpoints and unchanged owner selections",
                )?;
                // UndoSave reifies logical pins only in state. The immutable
                // Settings effect and WAL Catalog retain the exact raw pins;
                // apply metadata over the verified raw source, never over the
                // interpreted logical Catalog or an older effect endpoint.
                let candidate = crate::history::reference_settings::project_catalog_metadata(
                    before.catalog_value.as_ref(),
                    &after.state,
                    b,
                )?;
                codec::expected_reference(
                    project,
                    Role::Catalog,
                    candidate.as_ref(),
                    &after.root.catalog,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L3271: "))?;
                let expected = if undo {
                    entry.reverse_changes()
                } else {
                    entry.forward_changes()
                };
                codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)
                    .map_err(|error| exact_context(error, "cold load.rs original L3283: "))?;
                return Ok(None);
            }
            require(
                before.root.archive == after.root.archive
                    && before.root.catalog == after.root.catalog
                    && before.root.settings == after.root.settings,
                "non-Settings ordinary WAL cannot change project metadata",
            )?;
            require(
                before.root.folders == after.root.folders
                    && before.state.folders == after.state.folders
                    && before.state.tombstones == after.state.tombstones,
                "non-Folders ordinary WAL changed author active/trash directories",
            )?;
            if let Effect::SavedSelection {
                owners: selected,
                settings: settings_edge,
                folders: folders_edge,
                resource_catalog: resource_edge,
                archive: archive_edge,
                ..
            } = effect
            {
                require(
                    !matches!(frame.kind, WalKind::Execute),
                    "Saved checkpoint created only by Save",
                )?;
                require(
                    same_index(&before.root.images, &after.root.images)
                        && same_index(&before.root.author, &after.root.author),
                    "Saved replay changed Author images",
                )?;
                let mut desired = before.selections.clone();
                for edge in selected {
                    let target = if undo { &edge.before } else { &edge.after };
                    if let Some(target) = target {
                        desired.insert(edge.owner, target.clone());
                    } else {
                        desired.remove(&edge.owner);
                    }
                }
                require(
                    desired.len() == after.selections.len()
                        && desired.iter().all(|(id, s)| {
                            after.selections.get(id).is_some_and(|a| same_saved(s, a))
                        }),
                    "Saved replay exact complete sparse interpretation",
                )?;
                let target_resource = resource_edge
                    .as_ref()
                    .map(|e| if undo { &e.before } else { &e.after })
                    .unwrap_or(&before.root.selected_resource_catalog);
                let target_archive = archive_edge
                    .as_ref()
                    .map(|e| if undo { &e.before } else { &e.after })
                    .unwrap_or(&before.root.selected_archive);
                let target_settings = settings_edge
                    .as_ref()
                    .map(|e| if undo { &e.before } else { &e.after })
                    .unwrap_or(selected_settings(&before.root));
                let target_folders = folders_edge
                    .as_ref()
                    .map(|e| if undo { &e.before } else { &e.after })
                    .unwrap_or(&before.selected_folders);
                require(
                    after.root.selected_resource_catalog == *target_resource
                        && after.root.selected_archive == *target_archive
                        && selected_settings(&after.root) == target_settings
                        && after.selected_folders == *target_folders,
                    "Saved replay all selection target roots",
                )?;
                if let Some(edge) = resource_edge {
                    let actual: db::ResourceCatalog =
                        codec::read(storage, &edge.after, project, Role::Catalog, b).await?;
                    require(
                        crate::history::reference_resources::resource_projection_token(
                            before.catalog_value.as_ref(),
                            b,
                        )? == crate::history::reference_resources::resource_projection_token(
                            &actual, b,
                        )?,
                        "Saved replay resource semantic endpoint",
                    )?;
                }
                if let Some(edge) = archive_edge {
                    require(
                        before.root.archive == edge.after,
                        "Saved replay Archive semantic endpoint",
                    )?;
                }
                if let Some(edge) = settings_edge {
                    require(
                        before.root.settings == edge.after,
                        "Saved replay Settings semantic endpoint",
                    )?;
                }
                if let Some(edge) = folders_edge {
                    require(
                        before.folders == edge.after,
                        "Saved replay Folders semantic endpoint",
                    )?;
                }
                let mut expected = Vec::new();
                for (id, owner) in &before.owners {
                    let old = &before.state.catalog.assets[id];
                    let target = desired.get(id);
                    let pin = target.map(|s| s.revision);
                    let dirty = target.is_none_or(|s| s.image != owner.image);
                    require(
                        after.state.catalog.assets[id].current_revision == pin
                            && after.state.working_copies[id].dirty == dirty,
                        "Saved replay normalized active pin/dirty",
                    )?;
                    if old.current_revision != pin {
                        expected.push(crate::ProjectChange::AssetRevisionChanged {
                            asset: *id,
                            before: old.current_revision,
                            after: pin,
                        });
                    }
                    if before.state.working_copies[id].dirty != dirty {
                        expected
                            .push(crate::ProjectChange::WorkingCopyChanged { asset: *id, dirty });
                    }
                }
                if selected_settings(&before.root) != target_settings {
                    expected.push(crate::ProjectChange::SettingsSavedSelectionChanged {
                        before: selected_settings(&before.root).digest,
                        after: target_settings.digest,
                    });
                }
                if before.selected_folders != *target_folders {
                    expected.push(crate::ProjectChange::FoldersSavedSelectionChanged {
                        before: before.selected_folders.digest,
                        after: target_folders.digest,
                    });
                }
                let old = crate::history::reference_resources::resource_projection_token(
                    before.selected_resource_catalog_value.as_ref(),
                    b,
                )?;
                let new = crate::history::reference_resources::resource_projection_token(
                    after.selected_resource_catalog_value.as_ref(),
                    b,
                )?;
                if old != new {
                    expected.push(crate::ProjectChange::ResourceSavedSelectionChanged {
                        before: old,
                        after: new,
                    });
                }
                if before.root.selected_archive != *target_archive {
                    expected.push(crate::ProjectChange::ResourceArchiveSavedSelectionChanged {
                        before: before.root.selected_archive.digest,
                        after: target_archive.digest,
                    });
                }
                codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)
                    .map_err(|error| exact_context(error, "cold load.rs original L3447: "))?;
                return Ok(None);
            }
            require(
                same_index(&before.root.saved, &after.root.saved)
                    && selected_settings(&before.root) == selected_settings(&after.root)
                    && before.root.selected_folders == after.root.selected_folders
                    && before.root.selected_resource_catalog
                        == after.root.selected_resource_catalog,
                "domain replay changed Saved interpretation",
            )?;
            let (Effect::Domain {
                owner,
                before: old_image,
                after: new_image,
                before_revision,
                after_revision,
                ..
            }
            | Effect::DomainFull {
                owner,
                before: old_image,
                after: new_image,
                before_revision,
                after_revision,
                ..
            }) = effect
            else {
                return Err(invalid("selection replay verifier not installed"));
            };
            if matches!(frame.kind, WalKind::Execute) {
                if let Effect::Domain {
                    source: Some(source),
                    ..
                } = effect
                {
                    require(
                        source.source == before.reference
                            && source.header.cursor == before.root.cursor,
                        "domain Execute actual original Absent source",
                    )?;
                }
            }
            if matches!(frame.kind, WalKind::Execute) {
                if let Effect::DomainFull { source, .. } = effect {
                    require(
                        source.source == before.reference
                            && source.header.cursor == before.root.cursor,
                        "Full Execute actual original source",
                    )?;
                }
            }
            let (source, target, source_rev, target_rev) = if undo {
                (new_image, old_image, after_revision, before_revision)
            } else {
                (old_image, new_image, before_revision, after_revision)
            };
            require(
                before
                    .owners
                    .get(owner)
                    .is_some_and(|o| o.image == *source && o.revision == *source_rev)
                    && after
                        .owners
                        .get(owner)
                        .is_some_and(|o| o.image == *target && o.revision == *target_rev),
                "WAL exact semantic endpoints",
            )?;
            for (id, slot) in &before.owners {
                if id != owner {
                    require(
                        after.owners.get(id).is_some_and(|v| same_owner(slot, v)),
                        "WAL changed unrelated owner",
                    )?;
                }
            }
            for required in entry.authorization_requirements(undo) {
                require(
                    before
                        .state
                        .catalog
                        .policies
                        .authorize(cell_permission::AuthorizationRequest::new(
                            &original.command.principal,
                            &required.capability,
                            &required.scope,
                        ))
                        .is_allowed(),
                    "WAL mover authorization",
                )?;
            }
            let mut expected = if undo {
                entry.reverse_changes().to_vec()
            } else {
                entry.forward_changes().to_vec()
            };
            let dirty = after
                .selections
                .get(owner)
                .is_none_or(|saved| *target != saved.image);
            for c in &mut expected {
                if let crate::ProjectChange::WorkingCopyChanged { asset, dirty: flag } = c {
                    if asset == owner {
                        *flag = dirty;
                    }
                }
            }
            codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)
                .map_err(|error| exact_context(error, "cold load.rs original L3543: "))?;
            if matches!(frame.kind, WalKind::Execute) {
                b.work(128)?;
                b.stage(128)?;
                b.resident(128)?;
                let key = new_image.to_string();
                let added = after
                    .images
                    .get(&key, b)?
                    .ok_or_else(|| invalid("execute new image missing"))?;
                added.check(project, Role::Image)?;
                if ready {
                    results_delta::verify_ready_append(
                        &before.images,
                        &after.images,
                        &key,
                        added,
                        Role::Image,
                        b,
                    )?;
                } else {
                    results_delta::verify_image_append(
                        &before.images,
                        &after.images,
                        &key,
                        added,
                        b,
                    )?;
                }
            } else {
                require(
                    same_index(&before.root.images, &after.root.images),
                    "move changed image representations",
                )?;
            }
        }
        WalKind::Save => return Err(invalid("Save dispatched before ordinary WAL decoder")),
    }
    Ok(None)
}

