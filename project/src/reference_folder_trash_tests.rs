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
    assert_eq!(
        serde_json::to_value(&cold.state.tombstones).unwrap(),
        serde_json::to_value(&f.session.state.tombstones).unwrap()
    );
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
        assert_eq!(actual.deleted_subtrees, expected.deleted_subtrees);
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
fn folder(path: &str) -> ProjectEntryRef {
    ProjectEntryRef::Folder {
        path: AssetPath::new(path).unwrap(),
    }
}
fn delete(paths: &[&str]) -> ProjectCommand {
    ProjectCommand::DeleteEntries {
        targets: paths.iter().map(|p| folder(p)).collect(),
    }
}
fn restore(paths: &[&str]) -> ProjectCommand {
    ProjectCommand::RestoreEntries {
        targets: paths.iter().map(|p| folder(p)).collect(),
    }
}
#[test]
fn trash_frozen_delete_n_restore_tail_m_checkpoint_preserve_exact_cold() {
    pollster::block_on(async {
        for policy in [
            ProjectSessionSaveHistory::Checkpoint,
            ProjectSessionSaveHistory::Preserve,
        ] {
            let mut f = Fixture::new().await;
            create(&mut f, "Parent").await;
            accept(
                &mut f,
                ProjectCommand::CreateFolder {
                    parent: folder("Parent"),
                    name: "Empty".into(),
                },
            )
            .await;
            let selected = folder_source(&f, ProjectFoldersSource::SelectedSaved).await;
            let original = accept(&mut f, delete(&["Parent"])).await;
            let n = folder_source(&f, ProjectFoldersSource::Author).await;
            assert_eq!(n.deleted_subtrees.len(), 1);
            let save = request(&f, ProjectCommand::SaveAll).command;
            let plan = f
                .session
                .prepare_session_save_with_history(&save, n.cursor, policy)
                .await
                .unwrap();
            let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
            let tail = accept(&mut f, restore(&["Parent"])).await;
            let m = folder_source(&f, ProjectFoldersSource::Author).await;
            assert!(m.deleted_subtrees.is_empty());
            let storage = f.session.storage.clone();
            let completed = frozen.publish(&storage).await;
            let saved = f.session.complete_session_save(completed);
            assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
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
                let v = folder_source(&f, source).await;
                assert_eq!(v.source_token, n.source_token);
                assert_eq!(v.deleted_subtrees, n.deleted_subtrees);
            }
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
            history_move(&mut f, true).await;
            assert_eq!(
                folder_source(&f, ProjectFoldersSource::Author)
                    .await
                    .source_token,
                n.source_token
            );
            if policy == ProjectSessionSaveHistory::Checkpoint {
                let undo = history_move(&mut f, true).await;
                // N删除Parent后与最初selected的活动目录相同，变化在归档墓碑层。
                assert_eq!(n.folders_token, selected.folders_token);
                assert_ne!(n.archive_token, selected.archive_token);
                assert_ne!(n.source_token, selected.source_token);
                assert!(
                    !undo
                        .changes
                        .iter()
                        .any(|c| matches!(c, ProjectChange::FoldersSavedSelectionChanged { .. }))
                );
                assert!(undo.changes.iter().any(|c| matches!(c, ProjectChange::ResourceArchiveSavedSelectionChanged { before, after }
                    if *before == n.archive_token && *after == selected.archive_token)));
                let restored_selection =
                    folder_source(&f, ProjectFoldersSource::SelectedSaved).await;
                assert_eq!(restored_selection.source_token, selected.source_token);
                assert_eq!(restored_selection.folders_token, selected.folders_token);
                assert_eq!(restored_selection.archive_token, selected.archive_token);
                assert_eq!(restored_selection.folders, selected.folders);
                assert_eq!(
                    restored_selection.deleted_subtrees,
                    selected.deleted_subtrees
                );
                assert_eq!(
                    folder_source(&f, ProjectFoldersSource::Published)
                        .await
                        .source_token,
                    n.source_token
                );
                let publication = folder_source(&f, ProjectFoldersSource::Published).await;
                assert_eq!(publication.folders_token, n.folders_token);
                assert_eq!(publication.archive_token, n.archive_token);
                assert_eq!(publication.deleted_subtrees, n.deleted_subtrees);
                f.session.flush_recovery().await.unwrap();
                assert_cold(&f).await;
                history_move(&mut f, false).await;
            }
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
fn trash_delete_restore_prepare_apply_history_recheck_current_permissions() {
    pollster::block_on(async {
        for capability in ["project.resource.delete", "project.resource.restore"] {
            let mut f = Fixture::new().await;
            create(&mut f, "Parent").await;
            if capability.ends_with("restore") {
                accept(&mut f, delete(&["Parent"])).await;
            }
            let command = if capability.ends_with("delete") {
                delete(&["Parent"])
            } else {
                restore(&["Parent"])
            };
            let before = serde_json::to_value(&f.session.state).unwrap();
            let cursor = f.session.edit_cursor();
            let history = f.session.history_state();
            let req = request(&f, command.clone());
            let cancelled = f.session.prepare_session_edit(&req).await.unwrap();
            drop(cancelled);
            assert_eq!(serde_json::to_value(&f.session.state).unwrap(), before);
            let req = request(&f, command.clone());
            let plan = f.session.prepare_session_edit(&req).await.unwrap();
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
            let result = f.session.apply_prepared_session_edit(plan).await;
            assert_ne!(result.status, ProjectSessionEditStatus::AcceptedInSession);
            f.session.state.catalog.policies.remove(rule).unwrap();
            assert_eq!(serde_json::to_value(&f.session.state).unwrap(), before);
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(f.session.history_state(), history);
            accept(&mut f, command).await;
            // Undo uses the inverse capability; Redo uses the original capability.
            let inverse = if capability.ends_with("delete") {
                "project.resource.restore"
            } else {
                "project.resource.delete"
            };
            let accepted = serde_json::to_value(&f.session.state).unwrap();
            let rule = SystemIdGenerator.generate();
            let scope = db::project_scope(&f.session.state.catalog).unwrap();
            f.session
                .state
                .catalog
                .policies
                .insert(cell_permission::PolicyRule::new(
                    rule,
                    SubjectSelector::Principal(f.principal.principal()),
                    inverse.parse().unwrap(),
                    scope,
                    Effect::Deny,
                ))
                .unwrap();
            let undo = request(&f, ProjectCommand::Undo);
            assert!(f.session.prepare_session_edit(&undo).await.is_err());
            f.session.state.catalog.policies.remove(rule).unwrap();
            assert_eq!(serde_json::to_value(&f.session.state).unwrap(), accepted);
            history_move(&mut f, true).await;
            let mut restored = serde_json::to_value(&f.session.state).unwrap();
            // topology Undo恢复作者值；原Catalog出版时间按max保持单调，不回拨。
            let restored_time: chrono::DateTime<chrono::Utc> = restored["catalog"]["updated_at"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap();
            let accepted_time: chrono::DateTime<chrono::Utc> = accepted["catalog"]["updated_at"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap();
            let before_time: chrono::DateTime<chrono::Utc> = before["catalog"]["updated_at"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap();
            assert!(restored_time >= accepted_time && accepted_time >= before_time);
            restored["catalog"]["updated_at"] = before["catalog"]["updated_at"].clone();
            assert_eq!(restored, before);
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
            let redo = request(&f, ProjectCommand::Redo);
            assert!(f.session.prepare_session_edit(&redo).await.is_err());
            f.session.state.catalog.policies.remove(rule).unwrap();
            history_move(&mut f, false).await;
            assert_eq!(serde_json::to_value(&f.session.state).unwrap(), accepted);
        }
    });
}

#[test]
fn trash_checkpoint_actual_bundle_and_diff_missing_corrupt_restore_cold() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        create(&mut f, "Parent").await;
        accept(
            &mut f,
            ProjectCommand::CreateFolder {
                parent: folder("Parent"),
                name: "Empty".into(),
            },
        )
        .await;
        accept(&mut f, delete(&["Parent"])).await;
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
        let deleted_folders_token = folder_source(&f, ProjectFoldersSource::Author)
            .await
            .folders_token;
        for entry in undo {
            if let crate::reference_format::Effect::ResourceTopology {
                before,
                after,
                forward_diff,
                reverse_diff,
                ..
            } = &entry.reference_entry().unwrap().effect
            {
                if after.folders.digest != deleted_folders_token {
                    continue;
                }
                assert!(refs.is_none(), "one exact delete effect");
                assert_ne!(before.folders.digest, after.folders.digest);
                assert_ne!(before.archive.digest, after.archive.digest);
                assert_ne!(forward_diff.digest, reverse_diff.digest);
                refs = Some([
                    after.folders.clone(),
                    forward_diff.clone(),
                    reverse_diff.clone(),
                    after.archive.clone(),
                ]);
            }
        }
        let refs = refs.expect("real retained resource delete effect");
        assert_eq!(refs[0].role, crate::reference_format::Role::Folders);
        assert_eq!(refs[1].role, crate::reference_format::Role::Diff);
        assert_eq!(refs[2].role, crate::reference_format::Role::Diff);
        assert_eq!(refs[3].role, crate::reference_format::Role::ResourceArchive);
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
                    let archive: crate::reference_format::ResourceArchive =
                        crate::reference_format::read_mixed(
                            &f.session.storage,
                            &f.session.reference.as_ref().unwrap().pending,
                            &f.session.reference.as_ref().unwrap().archive,
                            r.project,
                            crate::reference_format::Role::ResourceArchive,
                            &mut crate::reference_format::Budget::cold(),
                        )
                        .await
                        .unwrap();
                    let tombstones: Vec<_> = archive
                        .entries
                        .into_iter()
                        .map(|entry| {
                            let ProjectEntryRef::Folder { path } = entry.target else {
                                panic!("pure folder archive target")
                            };
                            assert!(entry.assets.is_empty());
                            assert!(entry.owners.is_empty());
                            ProjectFolderTombstone {
                                root: path,
                                folders: entry.folders,
                            }
                        })
                        .collect();
                    assert_eq!(
                        tombstones,
                        folder_source(&f, ProjectFoldersSource::Author)
                            .await
                            .deleted_subtrees
                    );
                }
                crate::reference_format::Role::ResourceArchive => {
                    let envelope: crate::reference_format::Envelope<
                        crate::reference_format::ResourceArchive,
                    > = crate::reference_format::decode_object_for_test(
                        &bytes,
                        r.role,
                        &mut crate::reference_format::Budget::cold(),
                    )
                    .unwrap();
                    assert_eq!(envelope.project, r.project);
                    assert_eq!(envelope.role, r.role);
                    assert_eq!(envelope.version, r.version);
                    assert_eq!(
                        envelope.payload,
                        *f.session.reference.as_ref().unwrap().archive_value
                    );
                    assert_eq!(envelope.payload.entries.len(), 1);
                    assert_eq!(envelope.payload.entries[0].target, folder("Parent"));
                    assert_eq!(
                        envelope.payload.entries[0].folders,
                        ["Parent", "Parent/Empty"].map(|p| AssetPath::new(p).unwrap())
                    );
                    assert!(envelope.payload.entries[0].assets.is_empty());
                    assert!(envelope.payload.entries[0].owners.is_empty());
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
                    let expected = match material {
                        1 => vec![ProjectChange::EntryRemoved {
                            target: folder("Parent"),
                        }],
                        2 => ["Parent", "Parent/Empty"]
                            .into_iter()
                            .map(|p| ProjectChange::EntryCreated {
                                entry: Box::new(crate::transaction::folder_snapshot(
                                    f.session.state.catalog.project_id,
                                    AssetPath::new(p).unwrap(),
                                )),
                            })
                            .collect(),
                        _ => panic!("unexpected Diff material index {material}"),
                    };
                    assert_eq!(envelope.payload, expected);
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
