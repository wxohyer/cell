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
#[test]
fn folders_query_rejects_missing_roots_even_with_a_valid_catalog() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let runtime = f.session.reference.as_mut().unwrap();
        runtime.folders = None;
        runtime.selected_folders = None;
        for source in [
            ProjectFoldersSource::Author,
            ProjectFoldersSource::SelectedSaved,
        ] {
            let error = f
                .session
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
                .unwrap_err();
            assert_eq!(error.code, crate::ProjectErrorCode::InvalidRequest);
            assert!(error.message.contains("explicit Folders root required"));
        }
    });
}

#[test]
fn folders_frozen_n_tail_m_checkpoint_and_preserve_keep_exact_sources_history() {
    pollster::block_on(async {
        for policy in [
            ProjectSessionSaveHistory::Checkpoint,
            ProjectSessionSaveHistory::Preserve,
        ] {
            let mut f = Fixture::new().await;
            let initial = folder_source(&f, ProjectFoldersSource::Author).await;
            let original = create(&mut f, "FrozenN").await;
            let n = folder_source(&f, ProjectFoldersSource::Author).await;
            let save = request(&f, ProjectCommand::SaveAll).command;
            let plan = f
                .session
                .prepare_session_save_with_history(&save, n.cursor, policy)
                .await
                .unwrap();
            let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
            let tail = create(&mut f, "TailM").await;
            let m = folder_source(&f, ProjectFoldersSource::Author).await;
            let storage = f.session.storage.clone();
            let completed = frozen.publish(&storage).await;
            let result = f.session.complete_session_save(completed);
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
            assert_eq!(
                folder_source(&f, ProjectFoldersSource::SelectedSaved)
                    .await
                    .source_token,
                n.source_token
            );
            assert_eq!(
                folder_source(&f, ProjectFoldersSource::Published)
                    .await
                    .source_token,
                n.source_token
            );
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
            history_move(&mut f, true).await; // Tail M before Save checkpoint.
            assert_eq!(
                folder_source(&f, ProjectFoldersSource::Author)
                    .await
                    .source_token,
                n.source_token
            );
            if policy == ProjectSessionSaveHistory::Checkpoint {
                let undone = history_move(&mut f, true).await;
                assert!(undone.changes.iter().any(|c| matches!(c,ProjectChange::FoldersSavedSelectionChanged{before,after} if *before==n.folders_token&&*after==initial.folders_token)));
                assert_eq!(
                    folder_source(&f, ProjectFoldersSource::Author)
                        .await
                        .source_token,
                    n.source_token
                );
                assert_eq!(
                    folder_source(&f, ProjectFoldersSource::SelectedSaved)
                        .await
                        .source_token,
                    initial.source_token
                );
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
fn folders_checkpoint_folder_and_reverse_diff_missing_corrupt_restore_exact_cold() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        create(&mut f, "ExclusiveFolders").await;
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
        for entry in undo {
            if let crate::reference_format::Effect::Folders {
                before,
                after,
                forward_diff,
                reverse_diff,
                ..
            } = &entry.reference_entry().unwrap().effect
            {
                assert!(refs.is_none());
                assert_ne!(before.digest, after.digest);
                assert_ne!(forward_diff.digest, reverse_diff.digest);
                refs = Some([after.clone(), reverse_diff.clone()]);
            }
        }
        let refs = refs.expect("real retained Folder effect");
        assert_eq!(refs[0].role, crate::reference_format::Role::Folders);
        assert_eq!(refs[1].role, crate::reference_format::Role::Diff);
        for r in refs {
            assert_eq!(r.project, f.session.state.catalog.project_id);
            let bytes = crate::reference_format::read_packed_resource(
                &storage,
                r.project,
                r.digest,
                r.length,
                &mut crate::reference_format::Budget::cold(),
                &OperationContext::default(),
            )
            .await
            .unwrap();
            assert_eq!(bytes.len() as u64, r.length);
            assert_eq!(BlobId::for_bytes(&bytes), r.digest);
            let envelope: crate::reference_format::Envelope<serde_json::Value> =
                crate::reference_format::inspect_object(&bytes, r.role).unwrap();
            assert_eq!(envelope.role, r.role);
            assert_eq!(envelope.project, r.project);
            assert_eq!(envelope.version, r.version);
            if r.role == crate::reference_format::Role::Folders {
                assert_eq!(
                    envelope.payload,
                    serde_json::json!({"paths":f.session.state.folders.iter().collect::<Vec<_>>() })
                );
            }
            for corrupt in [false, true] {
                let reader = FaultFs::new(&f.root);
                *reader.packed_record_fault.lock().unwrap() = Some((r.digest, r.length, corrupt));
                let failed = ProjectResourceSession::open_with_domains(
                    reader.clone(),
                    ProjectAccessMode::ReadOnly,
                    SystemIdGenerator,
                    db::HistoryLimits::default(),
                    vec![Arc::new(Adapter)],
                    None,
                )
                .await;
                assert!(
                    reader.packed_record_fault.lock().unwrap().is_none(),
                    "cold open must read the targeted record"
                );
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

#[test]
fn folders_create_and_reverse_recheck_current_create_delete_permissions() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        // Current-policy injection is the existing Core authorization test mechanism,
        // not a claim that policy editing is an authored R4B operation.
        for (capability, undo) in [
            ("project.resource.create", false),
            ("project.resource.delete", true),
        ] {
            if undo {
                create(&mut f, "AuthorizedThenDeniedUndo").await;
            }
            let before_folders = f.session.state.folders.clone();
            let cursor = f.session.edit_cursor();
            let history = f.session.history_state();
            let policy_id = SystemIdGenerator.generate();
            let scope = db::project_scope(&f.session.state.catalog).unwrap();
            f.session
                .state
                .catalog
                .policies
                .insert(cell_permission::PolicyRule::new(
                    policy_id,
                    SubjectSelector::Principal(f.principal.principal()),
                    capability.parse().unwrap(),
                    scope,
                    Effect::Deny,
                ))
                .unwrap();
            let command = if undo {
                ProjectCommand::Undo
            } else {
                ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project {
                        id: f.session.state.catalog.project_id,
                    },
                    name: "DeniedCreate".into(),
                }
            };
            let original = request(&f, command);
            let refused = f.session.prepare_session_edit(&original).await;
            f.session.state.catalog.policies.remove(policy_id).unwrap();
            assert!(
                refused.is_err(),
                "current {capability} denial must refuse original prepare"
            );
            assert_eq!(f.session.state.folders, before_folders);
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(f.session.history_state(), history);
            if undo {
                history_move(&mut f, true).await;
                assert!(
                    !f.session
                        .state
                        .folders
                        .contains(&AssetPath::new("AuthorizedThenDeniedUndo").unwrap())
                );
            }
        }
    });
}

#[test]
fn folders_codec_preflight_rejects_excess_items_and_accepts_escaped_legal_name() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let project = f.session.state.catalog.project_id;
        // The widened grammar does not replace the original semantic active limit.
        let active_overflow = crate::reference_format::Folders {
            paths: (0..=PROJECT_FOLDERS_MAX_COUNT)
                .map(|n| AssetPath::new(format!("F{n:04}")).unwrap())
                .collect(),
        };
        assert!(
            crate::history::reference_folders::validate_state(
                &active_overflow,
                &f.session.state.catalog,
                &mut crate::reference_format::Budget::cold()
            )
            .is_err()
        );
        // Serialize the actual typed envelope canonically; do not ask encode to
        // admit the over-limit input before the decode preflight under test.
        let too_many = crate::reference_format::Envelope {
            role: crate::reference_format::Role::Folders,
            version: crate::reference_format::VERSION,
            project,
            payload: crate::reference_format::Folders {
                paths: (0..(12 * PROJECT_FOLDERS_MAX_COUNT + 27))
                    .map(|n| AssetPath::new(format!("T{n:06}")).unwrap())
                    .collect(),
            },
        };
        let bytes = crate::reference_format::encode_object_for_test(&too_many).unwrap();
        let mut budget = crate::reference_format::Budget::cold();
        let before = budget.remaining_allowance();
        let decoded: std::result::Result<
            crate::reference_format::Envelope<crate::reference_format::Folders>,
            _,
        > = crate::reference_format::decode_object_for_test(
            &bytes,
            crate::reference_format::Role::Folders,
            &mut budget,
        );
        let error = decoded.expect_err(
            "over-count envelope must fail lexical items before typed Vec construction",
        );
        assert!(
            error.message.contains("items"),
            "expected lexical items rejection, got {error:?}"
        );
        assert_eq!(
            budget.remaining_allowance().resident,
            before.resident,
            "lexical rejection must precede typed parse resident/node reservation"
        );
        assert_eq!(budget.remaining_allowance().stage, before.stage);

        let escaped_name = "\u{1}".repeat(200);
        assert_eq!(escaped_name.len(), 200);
        let escaped_source = serde_json::to_vec(&escaped_name).unwrap();
        assert!(escaped_source.len() > PROJECT_FOLDERS_MAX_PATH_BYTES);
        // Actual CreateFolder goes through the existing name/path reducer. It
        // does not invent a control-character ban absent from that command.
        create(&mut f, &escaped_name).await;
        let value = crate::history::reference_folders::from_state_folders(
            &f.session.state.folders,
            &mut crate::reference_format::Budget::cold(),
        )
        .unwrap();
        let envelope = crate::reference_format::Envelope {
            role: crate::reference_format::Role::Folders,
            version: crate::reference_format::VERSION,
            project,
            payload: value,
        };
        let encoded = crate::reference_format::encode_object(
            &envelope,
            &mut crate::reference_format::Budget::cold(),
        )
        .unwrap();
        let restored: crate::reference_format::Envelope<crate::reference_format::Folders> =
            crate::reference_format::decode_object_for_test(
                &encoded,
                crate::reference_format::Role::Folders,
                &mut crate::reference_format::Budget::cold(),
            )
            .unwrap();
        assert_eq!(restored.project, project);
        assert_eq!(restored.role, envelope.role);
        assert_eq!(restored.version, envelope.version);
        assert_eq!(restored.payload.paths, envelope.payload.paths);
        let validated = crate::history::reference_folders::validate(
            &restored.payload,
            &f.session.state.catalog,
            &mut crate::reference_format::Budget::cold(),
        )
        .unwrap();
        assert_eq!(validated, f.session.state.folders);
        assert!(validated.contains(&AssetPath::new(escaped_name.clone()).unwrap()));
        let tombstones = vec![
            ProjectFolderTombstone {
                root: AssetPath::new("Gone").unwrap(),
                folders: vec![AssetPath::new("Gone").unwrap()],
            },
            ProjectFolderTombstone {
                root: AssetPath::new("Gone/Child").unwrap(),
                folders: vec![
                    AssetPath::new("Gone/Child").unwrap(),
                    AssetPath::new(format!("Gone/Child/{escaped_name}")).unwrap(),
                ],
            },
        ];
        let nested = crate::reference_format::ResourceArchive {
            entries: tombstones
                .iter()
                .map(|t| crate::reference_format::ResourceArchiveEntry {
                    target: ProjectEntryRef::Folder {
                        path: t.root.clone(),
                    },
                    folders: t.folders.clone(),
                    assets: Vec::new(),
                    dependencies: Vec::new(),
                    entrypoints: BTreeMap::new(),
                    owners: Vec::new(),
                })
                .collect(),
        };
        let nested_envelope = crate::reference_format::Envelope {
            role: crate::reference_format::Role::ResourceArchive,
            version: crate::reference_format::VERSION,
            project,
            payload: nested,
        };
        let bytes = crate::reference_format::encode_object(
            &nested_envelope,
            &mut crate::reference_format::Budget::cold(),
        )
        .unwrap();
        let decoded: crate::reference_format::Envelope<crate::reference_format::ResourceArchive> =
            crate::reference_format::decode_object_for_test(
                &bytes,
                crate::reference_format::Role::ResourceArchive,
                &mut crate::reference_format::Budget::cold(),
            )
            .unwrap();
        assert_eq!(decoded.payload, nested_envelope.payload);
        super::super::reference_resource_archive::validate_archive_metadata(
            &decoded.payload,
            &f.session.state.catalog,
            &mut crate::reference_format::Budget::cold(),
        )
        .unwrap();
        assert_eq!(validated, f.session.state.folders);
        assert_eq!(decoded.payload.entries.len(), 2);
        for (actual, expected) in decoded.payload.entries.iter().zip(&tombstones) {
            assert_eq!(
                actual.target,
                ProjectEntryRef::Folder {
                    path: expected.root.clone()
                }
            );
            assert_eq!(actual.folders, expected.folders);
        }
    });
}
