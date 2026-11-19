//! R4B reference folders real Provider/cold/frozen-prefix tests.
use super::*;
async fn setting_source(f: &Fixture, source: ProjectSettingsSource) -> ProjectSettingsSourceView {
    f.session
        .query_project_settings_source(
            &f.principal,
            &ProjectSettingsSourceQuery {
                project: f.session.state.catalog.project_id,
                expected_revision: f.session.revision(),
                expected_cursor: f.session.edit_cursor(),
                source,
            },
        )
        .await
        .unwrap()
}
async fn assert_cold(f: &Fixture) {
    let cold = ProjectResourceSession::open_with_domains(
        FaultFs::new(&f.root),
        ProjectAccessMode::ReadOnly,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(Adapter)],
        None,
    )
    .await
    .unwrap();
    assert_eq!(cold.edit_cursor(), f.session.edit_cursor());
    assert_eq!(cold.history_state(), f.session.history_state());
    assert_eq!(cold.state.catalog, f.session.state.catalog);
    for source in [
        ProjectSettingsSource::Author,
        ProjectSettingsSource::SelectedSaved,
        ProjectSettingsSource::Published,
    ] {
        let expected = setting_source(f, source).await;
        let actual = cold
            .query_project_settings_source(
                &f.principal,
                &ProjectSettingsSourceQuery {
                    project: expected.project,
                    expected_revision: cold.revision(),
                    expected_cursor: cold.edit_cursor(),
                    source,
                },
            )
            .await
            .unwrap();
        assert_eq!(actual.settings, expected.settings);
        assert_eq!(actual.source_token, expected.source_token);
        assert_eq!(
            actual.author_dirty_vs_selected,
            expected.author_dirty_vs_selected
        );
    }
    for source in [
        ProjectFoldersSource::Author,
        ProjectFoldersSource::SelectedSaved,
        ProjectFoldersSource::Published,
    ] {
        let expected = folder_source(f, source).await;
        let actual = cold
            .query_project_folders_source(
                &f.principal,
                &ProjectFoldersSourceQuery {
                    project: expected.project,
                    expected_revision: cold.revision(),
                    expected_cursor: cold.edit_cursor(),
                    source,
                },
            )
            .await
            .unwrap();
        assert_eq!(actual.folders, expected.folders);
        assert_eq!(actual.source_token, expected.source_token);
        assert_eq!(actual.folders_token, expected.folders_token);
        assert_eq!(actual.archive_token, expected.archive_token);
        assert_eq!(actual.explicit_root, expected.explicit_root);
        assert_eq!(actual.seed_catalog_token, expected.seed_catalog_token);
        assert_eq!(
            actual.author_dirty_vs_selected,
            expected.author_dirty_vs_selected
        );
    }
    let warm = f.session.reference.as_ref().unwrap();
    let reopened = cold.reference.as_ref().unwrap();
    let warm_facts: BTreeMap<_, _> = warm
        .result_facts
        .iter()
        .map(|(id, fact)| (*id, serde_json::to_value(fact.as_ref()).unwrap()))
        .collect();
    let cold_facts: BTreeMap<_, _> = reopened
        .result_facts
        .iter()
        .map(|(id, fact)| (*id, serde_json::to_value(fact.as_ref()).unwrap()))
        .collect();
    assert_eq!(cold_facts, warm_facts);
    let history_ids = |history: &db::OperationHistory<ProjectChangeSet>| {
        let (undo, redo) = history.entries_for_backup();
        let undo = undo
            .into_iter()
            .map(|entry| {
                let stored = entry.reference_entry().unwrap();
                (entry.id, stored.reference.clone(), stored.request.clone())
            })
            .collect::<Vec<_>>();
        let redo = redo
            .into_iter()
            .map(|entry| {
                let stored = entry.reference_entry().unwrap();
                (entry.id, stored.reference.clone(), stored.request.clone())
            })
            .collect::<Vec<_>>();
        (undo, redo)
    };
    assert_eq!(history_ids(&cold.history), history_ids(&f.session.history));
    for owner in [f.a, f.b] {
        let current = f
            .session
            .read_domain_document(&f.principal, owner)
            .await
            .unwrap();
        let restored = cold
            .read_domain_document(&f.principal, owner)
            .await
            .unwrap();
        assert_eq!(restored, current);
    }
}
fn request(f: &Fixture, command: ProjectCommand) -> ProjectSessionEditRequest {
    ProjectSessionEditRequest {
        expected: f.session.edit_cursor(),
        command: ProjectCommandRequest {
            command_id: SystemIdGenerator.generate(),
            expected_revision: f.session.revision(),
            principal: f.principal.clone(),
            label: "R4B exact folders".into(),
            merge_key: None,
            dry_run: false,
            command,
        },
    }
}
async fn folder_source(f: &Fixture, source: ProjectFoldersSource) -> ProjectFoldersSourceView {
    f.session
        .query_project_folders_source(
            &f.principal,
            &ProjectFoldersSourceQuery {
                project: f.session.state.catalog.project_id,
                expected_revision: f.session.revision(),
                expected_cursor: f.session.edit_cursor(),
                source,
            },
        )
        .await
        .unwrap()
}
async fn create(f: &mut Fixture, name: &str) -> ProjectSessionEditRequest {
    let req = request(
        f,
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: f.session.state.catalog.project_id,
            },
            name: name.into(),
        },
    );
    let before = folder_source(f, ProjectFoldersSource::Author).await;
    let result = f.session.accept_in_session(&req).await;
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
    assert_eq!(result.command_id, req.command.command_id);
    assert_eq!(result.to.seq, req.expected.seq + 1);
    let mut expected = before.folders;
    expected.push(AssetPath::new(name).unwrap());
    expected.sort();
    assert_eq!(
        folder_source(f, ProjectFoldersSource::Author).await.folders,
        expected
    );
    req
}
async fn history_move(f: &mut Fixture, undo: bool) -> ProjectSessionEditResult {
    let req = request(
        f,
        if undo {
            ProjectCommand::Undo
        } else {
            ProjectCommand::Redo
        },
    );
    let result = f.session.accept_in_session(&req).await;
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
    result
}
fn rename(path: &str, name: &str) -> ProjectCommand {
    ProjectCommand::RenameEntry {
        target: ProjectEntryRef::Folder {
            path: AssetPath::new(path).unwrap(),
        },
        name: name.into(),
    }
}
async fn accept(f: &mut Fixture, command: ProjectCommand) -> ProjectSessionEditRequest {
    let req = request(f, command);
    let result = f.session.accept_in_session(&req).await;
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
    assert_eq!(result.command_id, req.command.command_id);
    assert_eq!(result.to.seq, req.expected.seq + 1);
    req
}
#[test]
fn folder_moves_frozen_n_tail_m_checkpoint_preserve_exact_cold() {
    pollster::block_on(async {
        for policy in [
            ProjectSessionSaveHistory::Checkpoint,
            ProjectSessionSaveHistory::Preserve,
        ] {
            let mut f = Fixture::new().await;
            create(&mut f, "Parent").await;
            let child = ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Folder {
                    path: AssetPath::new("Parent").unwrap(),
                },
                name: "Empty".into(),
            };
            accept(&mut f, child).await;
            let initial = folder_source(&f, ProjectFoldersSource::SelectedSaved).await;
            let original = accept(&mut f, rename("Parent", "FrozenN")).await;
            let n = folder_source(&f, ProjectFoldersSource::Author).await;
            let save = request(&f, ProjectCommand::SaveAll).command;
            let plan = f
                .session
                .prepare_session_save_with_history(&save, n.cursor, policy)
                .await
                .unwrap();
            let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
            let project = f.session.state.catalog.project_id;
            create(&mut f, "Destination").await;
            let tail = accept(
                &mut f,
                ProjectCommand::MoveEntries {
                    targets: vec![ProjectEntryRef::Folder {
                        path: AssetPath::new("FrozenN").unwrap(),
                    }],
                    destination: ProjectEntryRef::Folder {
                        path: AssetPath::new("Destination").unwrap(),
                    },
                },
            )
            .await;
            let m = folder_source(&f, ProjectFoldersSource::Author).await;
            let storage = f.session.storage.clone();
            let result = f
                .session
                .complete_session_save(frozen.publish(&storage).await);
            assert_eq!(
                result.command.status,
                ProjectCommandStatus::Applied,
                "{result:?}"
            );
            assert_eq!(
                folder_source(&f, ProjectFoldersSource::Author)
                    .await
                    .source_token,
                m.source_token
            );
            for source in [
                ProjectFoldersSource::SelectedSaved,
                ProjectFoldersSource::Published,
            ] {
                assert_eq!(folder_source(&f, source).await.source_token, n.source_token);
            }
            assert_eq!(f.session.state.catalog.project_id, project);
            for id in [
                original.command.command_id,
                tail.command.command_id,
                save.command_id,
            ] {
                assert!(
                    f.session
                        .reference
                        .as_ref()
                        .unwrap()
                        .result_facts
                        .contains_key(&id)
                );
            }
            f.session.flush_recovery().await.unwrap();
            assert_cold(&f).await;
            history_move(&mut f, true).await; // tail move
            history_move(&mut f, true).await; // Destination creation (also tail)
            assert_eq!(
                folder_source(&f, ProjectFoldersSource::Author)
                    .await
                    .source_token,
                n.source_token
            );
            if policy == ProjectSessionSaveHistory::Checkpoint {
                let undo_save = history_move(&mut f, true).await;
                assert!(undo_save.changes.iter().any(|c|matches!(c,ProjectChange::FoldersSavedSelectionChanged {before,after} if *before==n.folders_token && *after==initial.folders_token)));
                assert_eq!(
                    folder_source(&f, ProjectFoldersSource::Published)
                        .await
                        .source_token,
                    n.source_token
                );
                f.session.flush_recovery().await.unwrap();
                assert_cold(&f).await;
                history_move(&mut f, false).await;
            }
            history_move(&mut f, false).await;
            history_move(&mut f, false).await;
            assert_eq!(
                folder_source(&f, ProjectFoldersSource::Author)
                    .await
                    .source_token,
                m.source_token
            );
            f.session.flush_recovery().await.unwrap();
            assert_cold(&f).await;
            f.assert_b_unchanged().await;
        }
    });
}
#[test]
fn folder_moves_recheck_current_permissions_and_prepare_drop_purity() {
    pollster::block_on(async {
        for capability in ["project.resource.rename", "project.resource.move"] {
            let mut f = Fixture::new().await;
            create(&mut f, "Parent").await;
            create(&mut f, "Destination").await;
            let command = if capability.ends_with("rename") {
                rename("Parent", "Renamed")
            } else {
                ProjectCommand::MoveEntries {
                    targets: vec![ProjectEntryRef::Folder {
                        path: AssetPath::new("Parent").unwrap(),
                    }],
                    destination: ProjectEntryRef::Folder {
                        path: AssetPath::new("Destination").unwrap(),
                    },
                }
            };
            let folders = f.session.state.folders.clone();
            let catalog = f.session.state.catalog.clone();
            let cursor = f.session.edit_cursor();
            let history = f.session.history_state();
            let req = request(&f, command.clone());
            let prepared = f.session.prepare_session_edit(&req).await.unwrap();
            drop(prepared);
            assert_eq!(f.session.state.folders, folders);
            assert_eq!(f.session.state.catalog, catalog);
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(f.session.history_state(), history);
            let apply_request = request(&f, command.clone());
            let apply_plan = f
                .session
                .prepare_session_edit(&apply_request)
                .await
                .unwrap();
            let rule = SystemIdGenerator.generate();
            let scope = db::project_scope(&f.session.state.catalog).unwrap();
            f.session
                .state
                .catalog
                .policies
                .insert(cell_permission::PolicyRule::new(
                    rule,
                    SubjectSelector::Principal(f.principal.principal()),
                    capability.parse().unwrap(),
                    scope,
                    Effect::Deny,
                ))
                .unwrap();
            let denied = request(&f, command.clone());
            assert!(f.session.prepare_session_edit(&denied).await.is_err());
            let noop = if capability.ends_with("rename") {
                rename("Parent", "Parent")
            } else {
                ProjectCommand::MoveEntries {
                    targets: vec![ProjectEntryRef::Folder {
                        path: AssetPath::new("Parent").unwrap(),
                    }],
                    destination: ProjectEntryRef::Project {
                        id: f.session.state.catalog.project_id,
                    },
                }
            };
            let denied_noop = request(&f, noop);
            assert!(f.session.prepare_session_edit(&denied_noop).await.is_err());
            let refused_apply = f.session.apply_prepared_session_edit(apply_plan).await;
            assert_ne!(
                refused_apply.status,
                ProjectSessionEditStatus::AcceptedInSession
            );

            f.session.state.catalog.policies.remove(rule).unwrap();
            assert_eq!(f.session.state.folders, folders);
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(f.session.history_state(), history);
            accept(&mut f, command).await;
            let accepted_folders = f.session.state.folders.clone();
            let cursor = f.session.edit_cursor();
            let history = f.session.history_state();
            let rule = SystemIdGenerator.generate();
            let scope = db::project_scope(&f.session.state.catalog).unwrap();
            f.session
                .state
                .catalog
                .policies
                .insert(cell_permission::PolicyRule::new(
                    rule,
                    SubjectSelector::Principal(f.principal.principal()),
                    capability.parse().unwrap(),
                    scope,
                    Effect::Deny,
                ))
                .unwrap();
            let undo = request(&f, ProjectCommand::Undo);
            assert!(f.session.prepare_session_edit(&undo).await.is_err());
            f.session.state.catalog.policies.remove(rule).unwrap();
            assert_eq!(f.session.state.folders, accepted_folders);
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(f.session.history_state(), history);
            history_move(&mut f, true).await;
            assert_eq!(f.session.state.folders, folders);
            history_move(&mut f, false).await;
            assert_eq!(f.session.state.folders, accepted_folders);
        }
    });
}

#[test]
fn folder_moves_checkpoint_actual_effect_missing_corrupt_restores_exact_cold() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        create(&mut f, "Original").await;
        accept(&mut f, rename("Original", "ExclusiveFolders")).await;
        let save = request(&f, ProjectCommand::SaveAll).command;
        let plan = f
            .session
            .prepare_session_save(&save, f.session.edit_cursor())
            .await
            .unwrap();
        let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
        let storage = f.session.storage.clone();
        let completed = frozen.publish(&storage).await;
        assert_eq!(
            f.session.complete_session_save(completed).command.status,
            ProjectCommandStatus::Applied
        );
        assert_cold(&f).await;
        let (undo, redo) = f.session.history.entries_for_backup();
        assert_eq!(redo.into_iter().count(), 0);
        let mut refs = None;
        let renamed_folders_token = folder_source(&f, ProjectFoldersSource::Author)
            .await
            .folders_token;
        for entry in undo {
            if let crate::reference_format::Effect::Folders {
                before,
                after,
                forward_diff,
                reverse_diff,
                ..
            } = &entry.reference_entry().unwrap().effect
            {
                if after.digest != renamed_folders_token {
                    continue;
                }
                assert!(refs.is_none(), "one exact rename effect");
                assert_ne!(before.digest, after.digest);
                assert_ne!(forward_diff.digest, reverse_diff.digest);
                refs = Some([after.clone(), forward_diff.clone(), reverse_diff.clone()]);
            }
        }
        let refs = refs.expect("real retained Folder effect");
        assert_eq!(refs[0].role, crate::reference_format::Role::Folders);
        assert_eq!(refs[1].role, crate::reference_format::Role::Diff);
        assert_eq!(refs[2].role, crate::reference_format::Role::Diff);
        for (material, r) in refs.into_iter().enumerate() {
            assert_eq!(r.project, f.session.state.catalog.project_id);
            let hex = r.digest.hex();
            let path = f.root.join(".cell/objects").join(&hex[..2]).join(&hex);
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(bytes.len() as u64, r.length);
            assert_eq!(BlobId::for_bytes(&bytes), r.digest);
            match r.role {
                crate::reference_format::Role::Folders => {
                    let envelope: crate::reference_format::Envelope<
                        crate::reference_format::Folders,
                    > = crate::reference_format::decode_object_for_test(
                        &bytes,
                        r.role,
                        &mut crate::reference_format::Budget::cold(),
                    )
                    .unwrap();
                    assert_eq!(envelope.role, r.role);
                    assert_eq!(envelope.project, r.project);
                    assert_eq!(envelope.version, r.version);
                    assert_eq!(
                        envelope.payload.paths,
                        f.session.state.folders.iter().cloned().collect::<Vec<_>>()
                    );
                }
                crate::reference_format::Role::Diff => {
                    let envelope: crate::reference_format::Envelope<Vec<ProjectChange>> =
                        crate::reference_format::decode_object_for_test(
                            &bytes,
                            r.role,
                            &mut crate::reference_format::Budget::cold(),
                        )
                        .unwrap();
                    assert_eq!(envelope.role, r.role);
                    assert_eq!(envelope.project, r.project);
                    assert_eq!(envelope.version, r.version);
                    let (target, before, after) = match material {
                        1 => ("Original", "Original", "ExclusiveFolders"),
                        2 => ("ExclusiveFolders", "ExclusiveFolders", "Original"),
                        _ => panic!("unexpected Diff material index {material}"),
                    };
                    assert_eq!(
                        envelope.payload,
                        vec![ProjectChange::EntryRenamed {
                            target: ProjectEntryRef::Folder {
                                path: AssetPath::new(target).unwrap()
                            },
                            before: before.into(),
                            after: after.into(),
                        }]
                    );
                }
                other => panic!("unexpected folder effect material role {other:?}"),
            }
            for corrupt in [false, true] {
                if corrupt {
                    let mut bad = bytes.clone();
                    let last = bad.len() - 1;
                    bad[last] ^= 1;
                    std::fs::write(&path, bad).unwrap();
                } else {
                    std::fs::remove_file(&path).unwrap();
                }
                let failed = ProjectResourceSession::open_with_domains(
                    FaultFs::new(&f.root),
                    ProjectAccessMode::ReadOnly,
                    SystemIdGenerator,
                    db::HistoryLimits::default(),
                    vec![Arc::new(Adapter)],
                    None,
                )
                .await;
                std::fs::write(&path, &bytes).unwrap();
                assert!(
                    failed.is_err(),
                    "role={:?} corrupt={corrupt} must fail cold",
                    r.role
                );
                if let Err(error) = failed {
                    println!("R4B {:?} corrupt={corrupt}: {error:?}", r.role);
                }
                assert_cold(&f).await;
            }
        }
    });
}

/// Metadata-only upper-bound guard for Save's fresh projection. Synthetic typed
/// entry references are graph inputs, not CAS/domain validation or 1000 edits.
#[test]
fn fresh_history_projection_maximum_entry_metadata_fits_original_budget() {
    use crate::reference_format as refs;
    use db::ReversibleOperation;
    fn reference(project: db::ProjectId, role: refs::Role, label: &str) -> refs::ObjectRef {
        refs::ObjectRef {
            project,
            role,
            version: refs::VERSION,
            digest: BlobId::for_bytes(label.as_bytes()),
            length: 128,
        }
    }
    fn check_node(
        r: &refs::ObjectRef,
        project: db::ProjectId,
        objects: &refs::ObjectBatch,
        entries: &BTreeMap<BlobId, u64>,
        seen_nodes: &mut BTreeSet<BlobId>,
        seen_entries: &mut BTreeSet<BlobId>,
        budget: &mut refs::Budget,
    ) -> (u64, u64, u32) {
        assert!(
            seen_nodes.insert(r.digest),
            "every owning tree node appears once"
        );
        assert_eq!(r.project, project);
        assert_eq!(r.role, refs::Role::HistoryNode);
        let bytes = objects
            .objects
            .get(&r.digest)
            .expect("fresh batch emits every reachable node");
        assert_eq!(bytes.len() as u64, r.length);
        assert_eq!(BlobId::for_bytes(bytes), r.digest);
        let wire: refs::Envelope<refs::HistoryNode> =
            refs::decode_object_for_test(bytes, r.role, budget).unwrap();
        assert_eq!(wire.project, project);
        assert_eq!(wire.role, r.role);
        assert_eq!(wire.version, r.version);
        match wire.payload {
            refs::HistoryNode::Leaf { entry } => {
                assert_eq!(entry.project, project);
                assert_eq!(entry.role, refs::Role::HistoryEntry);
                assert!(seen_entries.insert(entry.digest));
                (
                    1,
                    *entries
                        .get(&entry.digest)
                        .expect("original exact entry reference"),
                    1,
                )
            }
            refs::HistoryNode::Branch {
                left,
                right,
                count,
                charge,
                height,
            } => {
                let l = check_node(
                    &left,
                    project,
                    objects,
                    entries,
                    seen_nodes,
                    seen_entries,
                    budget,
                );
                let r = check_node(
                    &right,
                    project,
                    objects,
                    entries,
                    seen_nodes,
                    seen_entries,
                    budget,
                );
                assert_eq!(count, l.0 + r.0);
                assert_eq!(charge, l.1 + r.1);
                assert_eq!(height, 1 + l.2.max(r.2));
                (count, charge, height)
            }
        }
    }
    assert_eq!(refs::HISTORY_COUNT, 1000, "original production limit");
    let fixture = pollster::block_on(Fixture::new());
    let project = fixture.session.state.catalog.project_id;
    let before_catalog = fixture.session.reference.as_ref().unwrap().catalog.clone();
    let publication = reference(project, refs::Role::PublishedCommit, "publication-context");
    let folders = reference(project, refs::Role::Folders, "metadata-only-folders");
    let diff = reference(project, refs::Role::Diff, "metadata-only-diff");
    let request = reference(project, refs::Role::Request, "metadata-only-request");
    let mut history = db::OperationHistory::<ProjectChangeSet>::new(db::HistoryLimits::default());
    let mut entries = BTreeMap::new();
    for n in 0..refs::HISTORY_COUNT {
        let entry = reference(project, refs::Role::HistoryEntry, &format!("entry-{n}"));
        let operation = ProjectChangeSet::from_reference_selection(
            SystemIdGenerator.generate(),
            "metadata-only entry",
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
        .with_reference_entry(refs::StoredEntry {
            reference: entry.clone(),
            request: request.clone(),
            effect: refs::Effect::Folders {
                before_settings: fixture.session.reference.as_ref().unwrap().settings.clone(),
                before_archive: fixture.session.reference.as_ref().unwrap().archive.clone(),
                before_catalog: before_catalog.clone(),
                before: folders.clone(),
                after: folders.clone(),
                forward_diff: diff.clone(),
                reverse_diff: diff.clone(),
            },
        });
        entries.insert(
            entry.digest,
            <ProjectChangeSet as ReversibleOperation<ProjectResourceState>>::estimated_bytes(
                &operation,
            ) as u64,
        );
        let plan = history
            .prepare_record::<ProjectResourceState>(operation)
            .unwrap();
        history.commit_prepared::<ProjectResourceState>(plan);
    }
    assert_eq!(history.undo_len() as u64, refs::HISTORY_COUNT);
    assert_eq!(history.redo_len(), 0);
    let mut history_objects = refs::ObjectBatch::default();
    let mut budget = refs::Budget::cold();
    let before = budget.remaining_allowance();
    let root = refs::HistoryProjection::default()
        .project(
            &history,
            project,
            publication.clone(),
            &mut history_objects,
            &mut budget,
        )
        .unwrap();
    let before_merge = budget.remaining_allowance();
    // Save assembles a separate actual history batch and pays the original
    // job again for the merged Arc/map/ledger metadata containers.
    let mut combined_batch = refs::ObjectBatch::default();
    combined_batch
        .merge_charged(&history_objects, &mut budget)
        .unwrap();
    let projected = budget.remaining_allowance();
    assert!(projected.work < before_merge.work);
    assert!(projected.stage < before_merge.stage);
    assert_eq!(combined_batch.refs, history_objects.refs);
    assert_eq!(combined_batch.objects, history_objects.objects);
    let objects = combined_batch;
    assert_eq!(
        objects
            .refs
            .keys()
            .filter(|(role, _)| *role == refs::Role::HistoryNode)
            .count() as u64,
        2 * refs::HISTORY_COUNT - 1
    );
    assert_eq!(objects.objects.len() as u64, 2 * refs::HISTORY_COUNT);
    let bytes = objects.objects.get(&root.digest).unwrap();
    assert_eq!(root.length, bytes.len() as u64);
    assert_eq!(root.digest, BlobId::for_bytes(bytes));
    let wire: refs::Envelope<refs::HistoryRoot> =
        refs::decode_object_for_test(bytes, refs::Role::HistoryRoot, &mut budget).unwrap();
    assert_eq!(wire.project, project);
    assert_eq!(wire.role, refs::Role::HistoryRoot);
    assert_eq!(wire.version, root.version);
    assert_eq!(wire.payload.undo_count, refs::HISTORY_COUNT);
    assert_eq!(wire.payload.redo_count, 0);
    assert!(wire.payload.redo.is_none());
    assert_eq!(wire.payload.publication_context, publication);
    let mut seen_nodes = BTreeSet::new();
    let mut seen_entries = BTreeSet::new();
    let (count, charge, _) = check_node(
        wire.payload.undo.as_ref().unwrap(),
        project,
        &objects,
        &entries,
        &mut seen_nodes,
        &mut seen_entries,
        &mut budget,
    );
    assert_eq!(count, refs::HISTORY_COUNT);
    assert_eq!(charge, wire.payload.charged_bytes);
    assert!(charge <= refs::HISTORY_BYTES);
    assert_eq!(seen_nodes.len() as u64, 2 * refs::HISTORY_COUNT - 1);
    assert_eq!(seen_entries.len(), entries.len());
    let after = budget.remaining_allowance();
    for (initial, projected, final_left) in [
        (before.visits, projected.visits, after.visits),
        (before.logical_io, projected.logical_io, after.logical_io),
        (before.work, projected.work, after.work),
        (before.stage, projected.stage, after.stage),
        (before.resident, projected.resident, after.resident),
    ] {
        assert!(final_left <= projected && projected <= initial);
        assert!(
            final_left > 0,
            "original production budget remains finite and unexhausted"
        );
    }
}

/// Shared legacy resource wrapper regression, independent of reference's
/// asset-free folder producer admission. No legacy Session::create fallback.
#[test]
fn shared_resource_path_wrapper_preserves_asset_identity_clocks_and_reversal() {
    use db::ReversibleOperation;
    pollster::block_on(async {
        let f = Fixture::new().await;
        let mut state = f.session.state.clone();
        let epoch = chrono::DateTime::from_timestamp(0, 0).unwrap();
        state.catalog.updated_at = epoch;
        for (id, path) in [(f.a, "Source/A.bin"), (f.b, "Source/Child/B.bin")] {
            let asset = state.catalog.assets.get_mut(&id).unwrap();
            asset.path = AssetPath::new(path).unwrap();
            asset.updated_at = epoch;
        }
        for path in ["Source", "Source/Child", "Destination"] {
            state.folders.insert(AssetPath::new(path).unwrap());
        }
        state.validate().unwrap();
        let project = state.catalog.project_id;
        let folder = |path: &str| ProjectEntryRef::Folder {
            path: AssetPath::new(path).unwrap(),
        };
        let root = ProjectEntryRef::Project { id: project };
        let cases = [
            (
                ProjectCommand::RenameEntry {
                    target: ProjectEntryRef::Asset { id: f.a },
                    name: "Renamed.bin".into(),
                },
                vec![ProjectChange::EntryRenamed {
                    target: ProjectEntryRef::Asset { id: f.a },
                    before: state.catalog.assets[&f.a].display_name.clone(),
                    after: "Renamed.bin".into(),
                }],
                vec![ProjectChange::EntryRenamed {
                    target: ProjectEntryRef::Asset { id: f.a },
                    before: "Renamed.bin".into(),
                    after: state.catalog.assets[&f.a].display_name.clone(),
                }],
                vec![f.a],
            ),
            (
                ProjectCommand::MoveEntries {
                    targets: vec![folder("Source")],
                    destination: folder("Destination"),
                },
                vec![ProjectChange::EntryMoved {
                    target: folder("Source"),
                    before_parent: Some(root.clone()),
                    after_parent: Some(folder("Destination")),
                }],
                vec![ProjectChange::EntryMoved {
                    target: folder("Destination/Source"),
                    before_parent: Some(folder("Destination")),
                    after_parent: Some(root),
                }],
                vec![f.a, f.b],
            ),
        ];
        let mut ids = SystemIdGenerator;
        for (command, forward, reverse, affected) in cases {
            let before = state.clone();
            let before_json = serde_json::to_value(&before).unwrap();
            let pure =
                crate::transaction::prepare_resource_path_candidate(&before, &command).unwrap();
            assert_eq!(pure.forward, forward);
            assert_eq!(pure.reverse, reverse);
            assert_eq!(pure.state.catalog.updated_at, before.catalog.updated_at);
            for id in [f.a, f.b] {
                assert_eq!(
                    pure.state.catalog.assets[&id].updated_at,
                    before.catalog.assets[&id].updated_at
                );
            }
            let started = chrono::Utc::now();
            let mut change = crate::transaction::prepare_resource_change_set(
                &before,
                &command,
                "shared path wrapper",
                None,
                f.principal.principal(),
                &mut ids,
            )
            .unwrap();
            let finished = chrono::Utc::now();
            assert_eq!(change.forward_changes(), forward);
            assert_eq!(change.reverse_changes(), reverse);
            change.apply(&mut state).unwrap();
            assert!(state.catalog.updated_at >= started && state.catalog.updated_at <= finished);
            let mut normalized = state.clone();
            normalized.catalog.updated_at = before.catalog.updated_at;
            for id in [f.a, f.b] {
                let actual = &state.catalog.assets[&id];
                let original = &before.catalog.assets[&id];
                assert_eq!(actual.id, original.id);
                assert_eq!(actual.current_revision, original.current_revision);
                assert_eq!(actual.created_at, original.created_at);
                if affected.contains(&id) {
                    assert!(actual.updated_at >= started && actual.updated_at <= finished);
                } else {
                    assert_eq!(actual.updated_at, original.updated_at);
                }
                normalized.catalog.assets.get_mut(&id).unwrap().updated_at = original.updated_at;
            }
            assert_eq!(
                serde_json::to_value(&normalized).unwrap(),
                serde_json::to_value(&pure.state).unwrap(),
                "wrapper differs from pure candidate only by original clock policy"
            );
            assert_eq!(state.catalog.revisions, before.catalog.revisions);
            assert_eq!(
                serde_json::to_value(&state.working_copies).unwrap(),
                serde_json::to_value(&before.working_copies).unwrap()
            );
            match &command {
                ProjectCommand::RenameEntry { .. } => assert_eq!(
                    state.catalog.assets[&f.a].path.as_str(),
                    "Source/Renamed.bin"
                ),
                ProjectCommand::MoveEntries { .. } => {
                    assert_eq!(
                        state.catalog.assets[&f.a].path.as_str(),
                        "Destination/Source/A.bin"
                    );
                    assert_eq!(
                        state.catalog.assets[&f.b].path.as_str(),
                        "Destination/Source/Child/B.bin"
                    );
                    assert!(
                        state
                            .folders
                            .contains(&AssetPath::new("Destination/Source/Child").unwrap())
                    );
                    assert!(!state.folders.contains(&AssetPath::new("Source").unwrap()));
                }
                _ => unreachable!(),
            }
            change.revert(&mut state).unwrap();
            assert_eq!(
                serde_json::to_value(&state).unwrap(),
                before_json,
                "apply then revert restores the complete original state"
            );
        }
    });
}
