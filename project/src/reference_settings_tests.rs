//! R4A Settings frozen N / accepted M through the real reference Session writer.
//! Parent owns the formal Provider fixture and its actual catalog-derived principal.
use super::*;

fn settings_request(f: &Fixture, command: ProjectCommand) -> ProjectCommandRequest {
    ProjectCommandRequest {
        command_id: SystemIdGenerator.generate(),
        expected_revision: f.session.revision(),
        principal: f.principal.clone(),
        label: "R4A settings frozen source".into(),
        merge_key: None,
        dry_run: false,
        command,
    }
}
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
async fn settings_edit(f: &mut Fixture, version: &str) -> ProjectSessionEditRequest {
    let before = setting_source(f, ProjectSettingsSource::Author).await;
    let mut settings = before.settings.clone();
    settings.name = format!("R4A {version}");
    settings.author = format!("Author {version}");
    settings.description = format!("Description {version}");
    settings.version = version.into();
    settings.raytracing_enabled = !settings.raytracing_enabled;
    let request = ProjectSessionEditRequest {
        expected: f.session.edit_cursor(),
        command: settings_request(
            f,
            ProjectCommand::UpdateProjectSettings {
                settings: settings.clone(),
                expected_manifest: before.source_token,
            },
        ),
    };
    let result = f.session.accept_in_session(&request).await;
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
    assert_eq!(result.command_id, request.command.command_id);
    assert_eq!(
        result.changes,
        vec![ProjectChange::ProjectSettingsChanged {
            before: Box::new(before.settings),
            after: Box::new(settings),
        }]
    );
    request
}
async fn history_move(f: &mut Fixture, undo: bool) -> ProjectSessionEditResult {
    let request = ProjectSessionEditRequest {
        expected: f.session.edit_cursor(),
        command: settings_request(
            f,
            if undo {
                ProjectCommand::Undo
            } else {
                ProjectCommand::Redo
            },
        ),
    };
    let result = f.session.accept_in_session(&request).await;
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
    result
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

#[test]
fn settings_frozen_n_tail_m_undo_save_keeps_three_sources_and_original_facts() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let initial = setting_source(&f, ProjectSettingsSource::Author).await;
        let n_request = settings_edit(&mut f, "N").await;
        let n = setting_source(&f, ProjectSettingsSource::Author).await;
        let save_request = settings_request(&f, ProjectCommand::SaveSettings);
        // The async public Core review owns and consumes the exact N projection ticket.
        // Only after Ready(plan) may the original plan freeze; M remains a genuine tail.
        let plan = f
            .session
            .prepare_session_save(&save_request, n.cursor)
            .await
            .unwrap();
        assert_eq!(plan.expected_edit(), n.cursor);
        assert_eq!(
            plan.expected_published_revision(),
            save_request.expected_revision
        );
        let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
        let m_request = settings_edit(&mut f, "M").await;
        let m = setting_source(&f, ProjectSettingsSource::Author).await;
        let storage = f.session.storage.clone();
        let completed = frozen.publish(&storage).await;
        let saved = f.session.complete_session_save(completed);
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{saved:?}"
        );
        assert_eq!(saved.command.command_id, save_request.command_id);
        assert_eq!(
            setting_source(&f, ProjectSettingsSource::Author)
                .await
                .source_token,
            m.source_token
        );
        assert_eq!(
            setting_source(&f, ProjectSettingsSource::SelectedSaved)
                .await
                .source_token,
            n.source_token
        );
        assert_eq!(
            setting_source(&f, ProjectSettingsSource::Published)
                .await
                .source_token,
            n.source_token
        );
        assert!(
            setting_source(&f, ProjectSettingsSource::Author)
                .await
                .author_dirty_vs_selected
        );
        for request in [&n_request, &m_request] {
            assert!(
                f.session
                    .reference
                    .as_ref()
                    .unwrap()
                    .result_facts
                    .contains_key(&request.command.command_id)
            );
        }
        // Frozen SaveN is inserted before replayed tail M: N -> SaveN -> M.
        let undo_m = history_move(&mut f, true).await;
        assert!(undo_m.changes.iter().any(|c| matches!(c, ProjectChange::ProjectSettingsChanged { before, after } if **before == m.settings && **after == n.settings)));
        assert_eq!(
            setting_source(&f, ProjectSettingsSource::Author)
                .await
                .source_token,
            n.source_token
        );
        assert_eq!(
            setting_source(&f, ProjectSettingsSource::SelectedSaved)
                .await
                .source_token,
            n.source_token
        );
        let undo_save = history_move(&mut f, true).await;
        assert!(undo_save.changes.iter().any(|change| matches!(change,
            ProjectChange::SettingsSavedSelectionChanged { before, after }
                if *before == n.source_token && *after == initial.source_token)));
        assert!(
            !undo_save
                .changes
                .iter()
                .any(|c| matches!(c, ProjectChange::ProjectSettingsChanged { .. }))
        );
        assert_eq!(
            setting_source(&f, ProjectSettingsSource::Author)
                .await
                .source_token,
            n.source_token
        );
        assert_eq!(
            setting_source(&f, ProjectSettingsSource::SelectedSaved)
                .await
                .source_token,
            initial.source_token
        );
        assert_eq!(
            setting_source(&f, ProjectSettingsSource::Published)
                .await
                .source_token,
            n.source_token
        );
        f.session.flush_recovery().await.unwrap();
        assert_cold(&f).await;
        history_move(&mut f, false).await; // Redo SaveN.
        assert_eq!(
            setting_source(&f, ProjectSettingsSource::SelectedSaved)
                .await
                .source_token,
            n.source_token
        );
        assert_eq!(
            setting_source(&f, ProjectSettingsSource::Author)
                .await
                .source_token,
            n.source_token
        );
        history_move(&mut f, false).await; // Redo original M.
        assert_eq!(
            setting_source(&f, ProjectSettingsSource::Author)
                .await
                .source_token,
            m.source_token
        );
        f.session.flush_recovery().await.unwrap();
        assert_cold(&f).await;
        // A new K branch after Undo M + UndoSave explicitly retires redo.
        history_move(&mut f, true).await;
        history_move(&mut f, true).await;
        settings_edit(&mut f, "K").await;
        assert_eq!(f.session.history_state().redo_len, 0);
        let author = setting_source(&f, ProjectSettingsSource::Author).await;
        let selected = setting_source(&f, ProjectSettingsSource::SelectedSaved).await;
        let published = setting_source(&f, ProjectSettingsSource::Published).await;
        assert_eq!(selected.source_token, initial.source_token);
        assert_eq!(published.source_token, n.source_token);
        assert_ne!(author.source_token, selected.source_token);
        assert_ne!(author.source_token, published.source_token);
        assert_ne!(selected.source_token, published.source_token);
        f.session.flush_recovery().await.unwrap();
        assert_cold(&f).await;
        f.assert_b_unchanged().await;
    });
}

#[test]
fn settings_cold_missing_selected_object_rejects_then_original_materials_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        settings_edit(&mut f, "Saved").await;
        let request = settings_request(&f, ProjectCommand::SaveSettings);
        let plan = f
            .session
            .prepare_session_save(&request, f.session.edit_cursor())
            .await
            .unwrap();
        let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
        let storage = f.session.storage.clone();
        let completed = frozen.publish(&storage).await;
        assert_eq!(
            f.session.complete_session_save(completed).command.status,
            ProjectCommandStatus::Applied
        );
        settings_edit(&mut f, "Author").await;
        f.session.flush_recovery().await.unwrap();
        assert_cold(&f).await;
        let selected = f
            .session
            .reference
            .as_ref()
            .unwrap()
            .selected_settings
            .clone();
        let hex = selected.digest.hex();
        let path = f.root.join(".cell/objects").join(&hex[..2]).join(&hex);
        let original = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let failed = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(Adapter)],
            None,
        )
        .await;
        // Restore before asserting so even a first red keeps the original published fixture usable.
        std::fs::write(&path, original).unwrap();
        assert!(
            failed.is_err(),
            "missing exact selected Settings object must fail closed"
        );
        assert_cold(&f).await;
    });
}

#[test]
fn settings_checkpoint_reverse_diff_missing_or_corrupt_fails_cold_and_restores_exact_state() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let original_request = settings_edit(&mut f, "ReverseDiffWitness").await;
        let request = settings_request(&f, ProjectCommand::SaveSettings);
        let plan = f
            .session
            .prepare_session_save(&request, f.session.edit_cursor())
            .await
            .unwrap();
        let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
        let storage = f.session.storage.clone();
        let completed = frozen.publish(&storage).await;
        let saved = f.session.complete_session_save(completed);
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{saved:?}"
        );
        assert_eq!(
            f.session.history_state().undo_len,
            2,
            "Settings author entry and actual Save checkpoint must both survive"
        );
        assert_cold(&f).await;
        let (undo, redo) = f.session.history.entries_for_backup();
        assert_eq!(redo.into_iter().count(), 0);
        let mut reverse = None;
        let mut expected_changes = None;
        let mut effects = Vec::new();
        for entry in undo {
            let stored = entry.reference_entry().unwrap();
            effects.push(serde_json::to_value(&stored.effect).unwrap());
            if let crate::reference_format::Effect::Settings {
                forward_diff,
                reverse_diff,
                ..
            } = &stored.effect
            {
                assert!(reverse.is_none(), "exactly one Settings producer");
                assert_ne!(forward_diff.digest, reverse_diff.digest);
                reverse = Some(reverse_diff.clone());
                expected_changes = Some(entry.reverse_changes().to_vec());
            }
        }
        let reverse = reverse.expect("retained actual Settings effect");
        assert_eq!(reverse.project, f.session.state.catalog.project_id);
        assert_eq!(reverse.role, crate::reference_format::Role::Diff);
        assert_eq!(reverse.version, crate::reference_format::VERSION);
        fn occurrences(value: &serde_json::Value, target: &serde_json::Value) -> usize {
            usize::from(value == target)
                + match value {
                    serde_json::Value::Array(values) => {
                        values.iter().map(|v| occurrences(v, target)).sum()
                    }
                    serde_json::Value::Object(values) => {
                        values.values().map(|v| occurrences(v, target)).sum()
                    }
                    _ => 0,
                }
        }
        let target = serde_json::to_value(&reverse).unwrap();
        assert_eq!(
            effects
                .iter()
                .map(|v| occurrences(v, &target))
                .sum::<usize>(),
            1,
            "reverse Diff is exclusive to the retained Settings effect, not another history read"
        );
        let hex = reverse.digest.hex();
        let path = f.root.join(".cell/objects").join(&hex[..2]).join(&hex);
        let original = std::fs::read(&path).unwrap();
        assert_eq!(original.len() as u64, reverse.length);
        assert_eq!(BlobId::for_bytes(&original), reverse.digest);
        let actual: crate::reference_format::Envelope<Vec<ProjectChange>> =
            crate::reference_format::decode_object_for_test(
                &original,
                crate::reference_format::Role::Diff,
                &mut crate::reference_format::Budget::cold(),
            )
            .unwrap();
        assert_eq!(actual.project, reverse.project);
        assert_eq!(actual.role, reverse.role);
        assert_eq!(actual.version, reverse.version);
        assert_eq!(actual.payload, expected_changes.unwrap());
        for corrupt in [false, true] {
            if corrupt {
                let mut damaged = original.clone();
                assert!(!damaged.is_empty());
                let last = damaged.len() - 1;
                damaged[last] ^= 1;
                assert_eq!(damaged.len(), original.len());
                assert_ne!(BlobId::for_bytes(&damaged), reverse.digest);
                std::fs::write(&path, damaged).unwrap();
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
            // Keep the original successful project intact even if the negative first-reds.
            std::fs::write(&path, &original).unwrap();
            assert!(
                failed.is_err(),
                "Settings checkpoint reverse_diff {} must fail cold",
                if corrupt { "corruption" } else { "absence" }
            );
            if let Err(error) = failed {
                println!("R4A reverse_diff corrupt={corrupt} cold error: {error:?}");
            }
            assert_cold(&f).await;
            assert!(
                f.session
                    .reference
                    .as_ref()
                    .unwrap()
                    .result_facts
                    .contains_key(&original_request.command.command_id)
            );
            println!(
                "R4A reverse_diff corrupt={corrupt} original bytes restored; full cold oracle passed"
            );
        }
    });
}
