//! Settings publication exercises the actual Core, immutable store and Head gate.
use super::*;
fn fixture() -> Fixture {
    Fixture::new_configured(true, true, true)
}
fn settings(f: &mut Fixture, name: &str) {
    let mut settings = super::super::super::settings::current_settings(&f.session.state);
    settings.name = name.into();
    settings.raytracing_enabled = true;
    let expected_manifest = f
        .session
        .published_state
        .as_ref()
        .unwrap_or(&f.session.state)
        .catalog
        .project_manifest_hash
        .unwrap();
    f.accept(ProjectCommand::UpdateProjectSettings {
        settings,
        expected_manifest,
    });
}
fn prepare(
    f: &mut Fixture,
) -> (
    ProjectCommandRequest,
    ProjectPreparedSessionSave<SequenceIdGenerator>,
) {
    let request = f.request(ProjectCommand::SaveSettings);
    let plan = pollster::block_on(
        f.session
            .prepare_session_save(&request, f.session.edit_cursor()),
    )
    .unwrap();
    assert_eq!(plan.scope(), ProjectSessionSaveScope::Settings);
    (request, plan)
}
fn pending_catalog(f: &mut Fixture) {
    let project = f.session.state.catalog.project_id;
    f.accept(ProjectCommand::CreateFolder {
        parent: crate::ProjectEntryRef::Project { id: project },
        name: "PendingFolder".into(),
    });
    f.accept(ProjectCommand::RenameEntry {
        target: crate::ProjectEntryRef::Asset { id: f.other },
        name: "pending-other.bin".into(),
    });
    f.accept(ProjectCommand::MoveEntries {
        targets: vec![crate::ProjectEntryRef::Asset { id: f.other }],
        destination: crate::ProjectEntryRef::Folder {
            path: AssetPath::new("PendingFolder").unwrap(),
        },
    });
    let deleted = f
        .session
        .state
        .catalog
        .assets
        .values()
        .find(|a| a.display_name == "settings-retire.bin")
        .unwrap()
        .id;
    f.accept(ProjectCommand::DeleteEntries {
        targets: vec![crate::ProjectEntryRef::Asset { id: deleted }],
    });
    f.accept(ProjectCommand::CreateAsset {
        parent: crate::ProjectEntryRef::Project { id: project },
        name: "pending-new.bin".into(),
        kind: AssetKind::Binary,
    });
}
#[test]
fn settings_scope_preserves_two_dirty_documents_catalog_history_and_reopen() {
    let mut f = fixture();
    f.edit(f.selected, 10);
    f.edit(f.other, 20);
    pending_catalog(&mut f);
    settings(&mut f, "Settings published");
    let author = f.session.state.clone();
    let history = history_records(&f.session);
    let cursor = f.session.edit_cursor();
    let before_head = f.storage.head();
    let before_ids = f.session.ids.clone().next_raw();
    let before_prefix = f.session.saved_through_seq;
    let (_, plan) = prepare(&mut f);
    assert_eq!(f.session.state, author);
    assert_eq!(f.session.edit_cursor(), cursor);
    assert_eq!(f.session.ids.clone().next_raw(), before_ids);
    assert_eq!(f.storage.head(), before_head);
    assert!(!f.session.session_save_in_progress());
    let expected = plan.preview().changes.clone();
    let result = pollster::block_on(f.session.apply_prepared_session_save(plan));
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    assert_eq!(result.command.diff.changes, expected);
    assert_eq!(result.saved_through.seq, before_prefix);
    assert_eq!(f.session.edit_cursor(), cursor);
    assert_eq!(history_records(&f.session), history);
    assert_eq!(f.session.state.working_copies, author.working_copies);
    assert_eq!(f.session.state.catalog.assets, author.catalog.assets);
    assert_eq!(f.session.state.folders, author.folders);
    assert_eq!(
        f.session.state.catalog.retired_assets,
        author.catalog.retired_assets
    );
    assert_eq!(f.session.state.tombstones, author.tombstones);
    let published = f.session.published_state.as_ref().unwrap();
    assert_eq!(published.catalog.project_name, "Settings published");
    assert!(
        published
            .catalog
            .project_metadata
            .as_ref()
            .unwrap()
            .raytracing_enabled
    );
    assert_ne!(published.catalog.assets, f.session.state.catalog.assets);
    assert!(
        !published
            .folders
            .contains(&AssetPath::new("PendingFolder").unwrap())
    );
    assert!(
        !f.session
            .session_is_fully_published(f.session.state.catalog.project_id, cursor)
            .unwrap()
    );
    let reopened = f.reopen(ProjectAccessMode::Writable);
    assert_eq!(reopened.state, f.session.state);
    assert_eq!(history_records(&reopened), history);
    assert_eq!(reopened.published_state, f.session.published_state);
    assert_eq!(reopened.edit_cursor(), cursor);
    assert_eq!(reopened.saved_through_seq, before_prefix);
    assert_eq!(reopened.accepted_edit_ids, f.session.accepted_edit_ids);
    // Undo the accepted settings edit against the new Published baseline.
    f.accept(ProjectCommand::Undo);
    assert_eq!(f.session.state.catalog.project_name, "Scoped document save");
    assert!(
        !f.session
            .state
            .catalog
            .project_metadata
            .as_ref()
            .unwrap()
            .raytracing_enabled
    );
    assert_eq!(f.session.state.working_copies, author.working_copies);
    f.accept(ProjectCommand::Redo);
    assert_eq!(f.session.state.catalog.project_name, "Settings published");
}
#[test]
fn settings_main_unpublished_asset_and_revoked_grants_reject_without_mutation() {
    let mut f = fixture();
    pending_catalog(&mut f);
    let new = *f
        .session
        .state
        .catalog
        .assets
        .keys()
        .find(|id| {
            !f.session
                .published_state
                .as_ref()
                .unwrap()
                .catalog
                .assets
                .contains_key(id)
        })
        .unwrap();
    // A Main candidate is checked against the actual Published catalog.
    f.session
        .register_entrypoint_policy(crate::ProjectEntrypointPolicy {
            role: "main".into(),
            allowed_kinds: vec![AssetKind::Binary],
        })
        .unwrap();
    let mut value = super::super::super::settings::current_settings(&f.session.state);
    value.main = Some(new);
    let expected_manifest = f
        .session
        .published_state
        .as_ref()
        .unwrap()
        .catalog
        .project_manifest_hash
        .unwrap();
    f.accept(ProjectCommand::UpdateProjectSettings {
        settings: value,
        expected_manifest,
    });
    let state = f.session.state.clone();
    let head = f.storage.head();
    let history = history_records(&f.session);
    let ids = f.session.ids.clone().next_raw();
    let cursor = f.session.edit_cursor();
    let req = f.request(ProjectCommand::SaveSettings);
    let error = pollster::block_on(f.session.prepare_session_save(&req, cursor))
        .err()
        .unwrap();
    assert_eq!(error.code, ProjectErrorCode::InvalidTarget);
    assert_eq!(f.session.state, state);
    assert_eq!(f.storage.head(), head);
    assert_eq!(history_records(&f.session), history);
    assert_eq!(f.session.ids.clone().next_raw(), ids);
    f.accept(ProjectCommand::Undo);
    settings(&mut f, "Denied");
    let (_, plan) = prepare(&mut f);
    f.session
        .state
        .catalog
        .policies
        .insert(PolicyRule::new(
            f.ids.generate(),
            SubjectSelector::Principal(f.principal.principal()),
            "project.settings.edit".parse().unwrap(),
            db::project_scope(&f.session.state.catalog).unwrap(),
            Effect::Deny,
        ))
        .unwrap();
    let state = f.session.state.clone();
    let head = f.storage.head();
    let result = pollster::block_on(f.session.apply_prepared_session_save(plan));
    assert_ne!(result.command.status, ProjectCommandStatus::Applied);
    assert!(
        result
            .command
            .diagnostics
            .iter()
            .any(|d| d.code == ProjectErrorCode::PermissionDenied)
    );
    assert_eq!(f.session.state, state);
    assert_eq!(f.storage.head(), head);
}
#[test]
fn settings_sealed_tail_unknown_original_request_reconciles_without_second_head_write() {
    let mut f = fixture();
    f.edit(f.selected, 10);
    f.edit(f.other, 20);
    pending_catalog(&mut f);
    settings(&mut f, "Frozen settings");
    let (_, plan) = prepare(&mut f);
    let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
    f.storage.arm();
    let store = f.storage.clone();
    let worker = std::thread::spawn(move || pollster::block_on(frozen.publish(&store)));
    f.storage.entered();
    f.edit(f.other, 21);
    f.accept(ProjectCommand::Undo);
    f.accept(ProjectCommand::Redo);
    f.storage.release();
    let result = f.session.complete_session_save(worker.join().unwrap());
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    body(&f.session, f.selected, b"10", true);
    body(&f.session, f.other, b"21", true);
    pollster::block_on(f.session.flush_recovery()).unwrap();
    let paths = pollster::block_on(f.session.recovery_candidates())
        .unwrap()
        .into_iter()
        .find(|c| c.base_matches_current_head)
        .unwrap()
        .paths;
    let before = f.session.state.clone();
    let history = history_records(&f.session);
    let prefix = f.session.saved_through_seq;
    let mut recovered = f.reopen(ProjectAccessMode::Writable);
    let report =
        pollster::block_on(recovered.restore_recovery_segments(&f.principal, &paths)).unwrap();
    assert_eq!(report.saved_through_seq, prefix);
    assert_eq!(recovered.state, before);
    assert_eq!(history_records(&recovered), history);
    assert_eq!(recovered.published_state, f.session.published_state);
    assert!(
        !recovered
            .session_is_fully_published(recovered.state.catalog.project_id, recovered.edit_cursor())
            .unwrap()
    );
    drop(recovered);
    settings(&mut f, "Unknown settings");
    let (request, plan) = prepare(&mut f);
    f.storage.0.fail_after_head.store(true, Ordering::SeqCst);
    let failed = pollster::block_on(f.session.apply_prepared_session_save(plan));
    assert_ne!(failed.command.status, ProjectCommandStatus::Applied);
    assert!(f.session.recovery_required());
    let wrong = f.request(ProjectCommand::SaveSettings);
    assert!(
        pollster::block_on(
            f.session
                .prepare_session_save(&wrong, f.session.edit_cursor())
        )
        .is_err()
    );
    let writes = f.storage.0.head_writes.load(Ordering::SeqCst);
    let plan = pollster::block_on(
        f.session
            .prepare_session_save(&request, f.session.edit_cursor()),
    )
    .unwrap();
    assert!(plan.is_reconciliation());
    let result = pollster::block_on(f.session.apply_prepared_session_save(plan));
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    assert_eq!(f.storage.0.head_writes.load(Ordering::SeqCst), writes);
    body(&f.session, f.selected, b"10", true);
    body(&f.session, f.other, b"21", true);
}

#[path = "session_retention_gc_tests.rs"]
mod retention_gc_tests;
