//! R4C1 real reference-session path proofs; execution belongs to the QA owner.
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
        ProjectAssetPathsSource::Author,
        ProjectAssetPathsSource::SelectedSaved,
        ProjectAssetPathsSource::Published,
    ] {
        let expected = path_source(f, source).await;
        let actual = cold
            .query_project_asset_paths_source(
                &f.principal,
                &ProjectAssetPathsSourceQuery {
                    project: expected.project,
                    expected_revision: cold.revision(),
                    expected_cursor: cold.edit_cursor(),
                    source,
                },
            )
            .await
            .unwrap();
        assert_eq!(actual.records, expected.records);
        assert_eq!(actual.source_token, expected.source_token);
        assert_eq!(actual.explicit_root, expected.explicit_root);
        assert_eq!(actual.catalog_token, expected.catalog_token);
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
async fn path_source(f: &Fixture, source: ProjectAssetPathsSource) -> ProjectAssetPathsSourceView {
    f.session
        .query_project_asset_paths_source(
            &f.principal,
            &ProjectAssetPathsSourceQuery {
                project: f.session.state.catalog.project_id,
                expected_revision: f.session.revision(),
                expected_cursor: f.session.edit_cursor(),
                source,
            },
        )
        .await
        .unwrap()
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

fn rename(id: AssetId, name: &str) -> ProjectCommand {
    ProjectCommand::RenameEntry {
        target: ProjectEntryRef::Asset { id },
        name: name.into(),
    }
}
#[test]
fn asset_paths_frozen_n_tail_m_checkpoint_preserve_exact_cold() {
    pollster::block_on(async {
        for policy in [
            ProjectSessionSaveHistory::Checkpoint,
            ProjectSessionSaveHistory::Preserve,
        ] {
            let mut f = Fixture::new().await;
            let initial = path_source(&f, ProjectAssetPathsSource::SelectedSaved).await;
            let a = f.a;
            let original = accept(&mut f, rename(a, "FrozenN.bp")).await;
            let n = path_source(&f, ProjectAssetPathsSource::Author).await;
            let save = request(&f, ProjectCommand::SaveAll).command;
            let plan = f
                .session
                .prepare_session_save_with_history(&save, n.cursor, policy)
                .await
                .unwrap();
            let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
            let project = f.session.state.catalog.project_id;

            let tail = accept(&mut f, rename(a, "TailM.bp")).await;
            let m = path_source(&f, ProjectAssetPathsSource::Author).await;
            let storage = f.session.storage.clone();
            let result = f
                .session
                .complete_session_save(frozen.publish(&storage).await);
            assert_eq!(
                result.command.status,
                ProjectCommandStatus::Applied,
                "{result:?}"
            );
            let saved_resource_changes: Vec<_> = result
                .command
                .diff
                .changes
                .iter()
                .filter_map(|change| match change {
                    ProjectChange::ResourceSavedSelectionChanged { before, after } => {
                        Some((*before, *after))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                saved_resource_changes.len(),
                1,
                "one exact resource Saved selection change"
            );
            let (saved_before, saved_after) = saved_resource_changes[0];
            assert_ne!(
                saved_before, saved_after,
                "Save selects a distinct business resource projection"
            );
            assert_eq!(
                path_source(&f, ProjectAssetPathsSource::Author)
                    .await
                    .source_token,
                m.source_token
            );
            for source in [
                ProjectAssetPathsSource::SelectedSaved,
                ProjectAssetPathsSource::Published,
            ] {
                assert_eq!(path_source(&f, source).await.source_token, n.source_token);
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
            assert_eq!(
                path_source(&f, ProjectAssetPathsSource::Author)
                    .await
                    .source_token,
                n.source_token
            );
            if policy == ProjectSessionSaveHistory::Checkpoint {
                let undo_save = history_move(&mut f, true).await;
                let undo_resource_changes: Vec<_> = undo_save
                    .changes
                    .iter()
                    .filter_map(|change| match change {
                        ProjectChange::ResourceSavedSelectionChanged { before, after } => {
                            Some((*before, *after))
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    undo_resource_changes,
                    vec![(saved_after, saved_before)],
                    "UndoSave reports the exact inverse of the applied Save resource Diff"
                );
                assert_eq!(
                    path_source(&f, ProjectAssetPathsSource::SelectedSaved)
                        .await
                        .source_token,
                    initial.source_token,
                    "SelectedSaved paths return to the initial path projection",
                );
                assert_eq!(
                    path_source(&f, ProjectAssetPathsSource::Published)
                        .await
                        .source_token,
                    n.source_token
                );
                f.session.flush_recovery().await.unwrap();
                assert_cold(&f).await;
                history_move(&mut f, false).await;
            }
            history_move(&mut f, false).await;
            assert_eq!(
                path_source(&f, ProjectAssetPathsSource::Author)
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
fn asset_paths_recheck_current_permissions_and_prepare_drop_purity() {
    pollster::block_on(async {
        for capability in [
            "project.resource.rename",
            "project.resource.move",
            "asset.view",
            "project.view",
        ] {
            let mut f = Fixture::new().await;
            let a = f.a;
            // Match both leaf and display before claiming same-name no-op.
            accept(&mut f, rename(a, "A.bin")).await;
            let project = f.session.state.catalog.project_id;
            accept(
                &mut f,
                ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project { id: project },
                    name: "Destination".into(),
                },
            )
            .await;
            let command = if capability != "project.resource.move" {
                rename(a, "Renamed.bin")
            } else {
                ProjectCommand::MoveEntries {
                    targets: vec![ProjectEntryRef::Asset { id: a }],
                    destination: ProjectEntryRef::Folder {
                        path: AssetPath::new("Destination").unwrap(),
                    },
                }
            };
            let original_paths = f.session.state.catalog.assets.clone();
            let catalog = f.session.state.catalog.clone();
            let cursor = f.session.edit_cursor();
            let history = f.session.history_state();
            let req = request(&f, command.clone());
            let prepared = f.session.prepare_session_edit(&req).await.unwrap();
            drop(prepared);
            assert_eq!(f.session.state.catalog.assets, original_paths);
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
            let scope = if capability == "project.view" {
                db::project_scope(&f.session.state.catalog).unwrap()
            } else {
                db::asset_scope(&f.session.state.catalog, a).unwrap()
            };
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
            if capability.ends_with("view") {
                for source in [
                    ProjectAssetPathsSource::Author,
                    ProjectAssetPathsSource::SelectedSaved,
                    ProjectAssetPathsSource::Published,
                ] {
                    let query = ProjectAssetPathsSourceQuery {
                        project: f.session.state.catalog.project_id,
                        expected_revision: f.session.revision(),
                        expected_cursor: f.session.edit_cursor(),
                        source,
                    };
                    assert!(
                        f.session
                            .query_project_asset_paths_source(&f.principal, &query)
                            .await
                            .is_err()
                    );
                }
            }
            let denied = request(&f, command.clone());
            assert!(
                f.session.prepare_session_edit(&denied).await.is_err(),
                "prepare must recheck current {capability}"
            );
            let noop = if capability != "project.resource.move" {
                rename(a, &f.session.state.catalog.assets[&a].display_name)
            } else {
                ProjectCommand::MoveEntries {
                    targets: vec![ProjectEntryRef::Asset { id: a }],
                    destination: ProjectEntryRef::Project {
                        id: f.session.state.catalog.project_id,
                    },
                }
            };
            let denied_noop = request(&f, noop);
            assert!(
                f.session.prepare_session_edit(&denied_noop).await.is_err(),
                "no-op must recheck current {capability}"
            );
            let refused_apply = f.session.apply_prepared_session_edit(apply_plan).await;
            assert_ne!(
                refused_apply.status,
                ProjectSessionEditStatus::AcceptedInSession
            );

            f.session.state.catalog.policies.remove(rule).unwrap();
            assert_eq!(f.session.state.catalog.assets, original_paths);
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(f.session.history_state(), history);
            accept(&mut f, command).await;
            let accepted_paths = f.session.state.catalog.assets.clone();
            let cursor = f.session.edit_cursor();
            let history = f.session.history_state();
            let rule = SystemIdGenerator.generate();
            let scope = if capability == "project.view" {
                db::project_scope(&f.session.state.catalog).unwrap()
            } else {
                db::asset_scope(&f.session.state.catalog, a).unwrap()
            };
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
            assert_eq!(f.session.state.catalog.assets, accepted_paths);
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(f.session.history_state(), history);
            history_move(&mut f, true).await;
            assert_eq!(f.session.state.catalog.assets, original_paths);
            let redo_cursor = f.session.edit_cursor();
            let redo_history = f.session.history_state();
            let rule = SystemIdGenerator.generate();
            let scope = if capability == "project.view" {
                db::project_scope(&f.session.state.catalog).unwrap()
            } else {
                db::asset_scope(&f.session.state.catalog, a).unwrap()
            };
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
            assert_eq!(f.session.edit_cursor(), redo_cursor);
            assert_eq!(f.session.history_state(), redo_history);
            history_move(&mut f, false).await;
            assert_eq!(f.session.state.catalog.assets, accepted_paths);
        }
    });
}
#[test]
fn asset_paths_checkpoint_actual_catalog_diff_missing_corrupt_and_restored_cold() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let a = f.a;
        let before_catalog = f.session.state.catalog.clone();
        let original = accept(&mut f, rename(a, "ExclusivePath.bin")).await;
        let save = request(&f, ProjectCommand::SaveAll).command;
        let plan = f
            .session
            .prepare_session_save(&save, f.session.edit_cursor())
            .await
            .unwrap();
        let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
        let storage = f.session.storage.clone();
        assert_eq!(
            f.session
                .complete_session_save(frozen.publish(&storage).await)
                .command
                .status,
            ProjectCommandStatus::Applied
        );
        assert_cold(&f).await;
        let (undo, redo) = f.session.history.entries_for_backup();
        assert!(redo.is_empty());
        let mut proof = None;
        for entry in undo {
            if let crate::reference_format::Effect::AssetPaths {
                before_catalog,
                after_catalog,
                forward_diff,
                reverse_diff,
                before_folders,
                after_folders,
                before_settings,
                before_archive,
            } = &entry.reference_entry().unwrap().effect
            {
                assert!(proof.is_none(), "one original path effect");
                assert_eq!(
                    before_folders, after_folders,
                    "asset-only rename keeps folders"
                );
                assert_eq!(
                    before_settings,
                    &f.session.reference.as_ref().unwrap().settings
                );
                assert_eq!(
                    before_archive,
                    &f.session.reference.as_ref().unwrap().archive
                );
                proof = Some([
                    before_catalog.clone(),
                    after_catalog.clone(),
                    forward_diff.clone(),
                    reverse_diff.clone(),
                    before_folders.clone(),
                ]);
            }
        }
        let proof = proof.expect("retained actual path effect");
        assert_ne!(proof[0], proof[1]);
        assert_ne!(proof[2], proof[3]);
        for (index, r) in proof.into_iter().enumerate() {
            assert_eq!(r.project, f.session.state.catalog.project_id);
            let hex = r.digest.hex();
            let path = f.root.join(".cell/objects").join(&hex[..2]).join(&hex);
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(bytes.len() as u64, r.length);
            assert_eq!(BlobId::for_bytes(&bytes), r.digest);
            assert_eq!(
                r.role,
                if index < 2 {
                    crate::reference_format::Role::Catalog
                } else if index < 4 {
                    crate::reference_format::Role::Diff
                } else {
                    crate::reference_format::Role::Folders
                }
            );
            if index < 2 {
                let wire: crate::reference_format::Envelope<db::ResourceCatalog> =
                    crate::reference_format::decode_object_for_test(
                        &bytes,
                        r.role,
                        &mut crate::reference_format::Budget::cold(),
                    )
                    .unwrap();
                assert_eq!(wire.project, r.project);
                assert_eq!(wire.role, r.role);
                assert_eq!(wire.version, r.version);
                let mut expected = before_catalog.clone();
                if index == 1 {
                    expected.assets.get_mut(&a).unwrap().path =
                        AssetPath::new("ExclusivePath.bin").unwrap();
                    expected.assets.get_mut(&a).unwrap().display_name = "ExclusivePath.bin".into();
                }
                assert_eq!(
                    wire.payload, expected,
                    "actual endpoint changes path/name only"
                );
            } else if index == 4 {
                let wire: crate::reference_format::Envelope<crate::reference_format::Folders> =
                    crate::reference_format::decode_object_for_test(
                        &bytes,
                        r.role,
                        &mut crate::reference_format::Budget::cold(),
                    )
                    .unwrap();
                assert_eq!(wire.project, r.project);
                assert_eq!(wire.role, r.role);
                assert_eq!(wire.version, r.version);
                assert_eq!(
                    wire.payload.paths,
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
                assert!(archive.entries.is_empty());
            } else {
                let wire: crate::reference_format::Envelope<Vec<ProjectChange>> =
                    crate::reference_format::decode_object_for_test(
                        &bytes,
                        r.role,
                        &mut crate::reference_format::Budget::cold(),
                    )
                    .unwrap();
                assert_eq!(wire.project, r.project);
                assert_eq!(wire.role, r.role);
                assert_eq!(wire.version, r.version);
                let old = before_catalog.assets[&a].display_name.clone();
                let new = "ExclusivePath.bin".to_string();
                let (before, after) = if index == 2 { (old, new) } else { (new, old) };
                assert_eq!(
                    wire.payload,
                    vec![ProjectChange::EntryRenamed {
                        target: ProjectEntryRef::Asset { id: a },
                        before,
                        after
                    }]
                );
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
                    "actual role {:?} corrupt={corrupt} must reject",
                    r.role
                );
                assert_eq!(std::fs::read(&path).unwrap(), bytes);
                assert_cold(&f).await;
            }
        }
        assert!(
            f.session
                .reference
                .as_ref()
                .unwrap()
                .result_facts
                .contains_key(&original.command.command_id)
        );
    });
}
