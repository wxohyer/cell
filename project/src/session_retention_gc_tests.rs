//! Destructive GC is confined to an isolated, stopped/gated test writer.
//! Production retention reports never authorize deletion.
use super::*;
fn orphan(store: &GateStorage) -> db::BlobId {
    let bytes = b"deliberate-unreachable-GC-canary";
    let hash = db::BlobId::for_bytes(bytes);
    store
        .write_atomic(
            &path(&format!(".cell/objects/{}", hash.hex())),
            bytes,
            &Default::default(),
        )
        .unwrap();
    hash
}
fn collect(
    store: &GateStorage,
    session: Option<&Session>,
    canary: db::BlobId,
) -> crate::retention::ProjectRetentionReport {
    let report = pollster::block_on(async {
        match session {
            Some(s) => s.retention_report().await,
            None => crate::retention::project_retention_report(store, &[]).await,
        }
    })
    .unwrap();
    assert!(
        !report.deletion_authorized,
        "test GC must not masquerade as production permission"
    );
    assert!(
        report
            .objects
            .iter()
            .any(|o| o.hash == canary && !o.reachable)
    );
    let mut removed = 0;
    for object in report.objects.iter().filter(|o| !o.reachable) {
        store.remove(&path(&object.path)).unwrap();
        removed += 1;
    }
    assert!(removed > 0, "this must actually delete an object");
    assert!(matches!(
        store.read(
            &path(&format!(".cell/objects/{}", canary.hex())),
            &Default::default()
        ),
        Err(StorageError::NotFound(_))
    ));
    report
}
fn reachable(report: &crate::retention::ProjectRetentionReport, hash: db::BlobId) {
    assert!(
        report.objects.iter().any(|o| o.hash == hash && o.reachable),
        "live CAS object not rooted: {hash}"
    );
}
#[test]
fn true_gc_persisted_retained_root_reopens_undo_redo_and_restores_suffix() {
    let mut f = fixture();
    f.edit(f.selected, 10);
    f.edit(f.other, 20);
    pending_catalog(&mut f);
    settings(&mut f, "GC settings");
    let (_, plan) = prepare(&mut f);
    let result = pollster::block_on(f.session.apply_prepared_session_save(plan));
    assert_eq!(result.command.status, ProjectCommandStatus::Applied);
    // No volatile Session roots: Head/journals/retained-author references must suffice.
    let pubreader =
        crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(&f.storage));
    let (_, _, image) = pollster::block_on(pubreader.load_state()).unwrap().unwrap();
    let value: serde_json::Value = serde_json::from_slice(&image).unwrap();
    let root: db::BlobId =
        serde_json::from_value(value["retained_author"]["blob"].clone()).unwrap();
    let state = f.session.state.clone();
    let history = history_records(&f.session);
    let canary = orphan(&f.storage);
    let report = collect(&f.storage, None, canary);
    reachable(&report, root);
    reachable(&report, db::BlobId::for_bytes(b"10"));
    reachable(&report, db::BlobId::for_bytes(b"20"));
    let mut opened = f.reopen(ProjectAccessMode::Writable);
    assert_eq!(opened.state, state);
    assert_eq!(history_records(&opened), history);
    let req = f.request(ProjectCommand::Undo);
    let edit = ProjectSessionEditRequest {
        command: ProjectCommandRequest {
            expected_revision: opened.revision(),
            ..req
        },
        expected: opened.edit_cursor(),
    };
    let undo = pollster::block_on(opened.accept_in_session(&edit));
    assert_eq!(undo.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(opened.state.working_copies, state.working_copies);
    let req = f.request(ProjectCommand::Redo);
    let edit = ProjectSessionEditRequest {
        command: ProjectCommandRequest {
            expected_revision: opened.revision(),
            ..req
        },
        expected: opened.edit_cursor(),
    };
    let redo = pollster::block_on(opened.accept_in_session(&edit));
    assert_eq!(redo.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(opened.state, state);
    pollster::block_on(opened.flush_recovery()).unwrap();
    let paths = pollster::block_on(opened.recovery_candidates())
        .unwrap()
        .into_iter()
        .find(|c| c.base_matches_current_head)
        .unwrap()
        .paths;
    let expected = opened.state.clone();
    let expected_history = history_records(&opened);
    let canary = orphan(&f.storage);
    collect(&f.storage, None, canary);
    let mut recovered = f.reopen(ProjectAccessMode::Writable);
    pollster::block_on(recovered.restore_recovery_segments(&f.principal, &paths)).unwrap();
    assert_eq!(recovered.state, expected);
    assert_eq!(history_records(&recovered), expected_history);
}
#[test]
fn true_gc_pre_journal_and_unknown_flight_keeps_original_root_and_dirty_bodies() {
    let mut f = fixture();
    f.edit(f.selected, 10);
    f.edit(f.other, 20);
    settings(&mut f, "Prejournal");
    let (_, plan) = prepare(&mut f);
    let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
    f.storage.arm_after_retained();
    let store = f.storage.clone();
    let worker = std::thread::spawn(move || pollster::block_on(frozen.publish(&store)));
    f.storage.entered();
    f.edit(f.other, 21);
    let canary = orphan(&f.storage);
    let report = collect(&f.storage, Some(&f.session), canary);
    // The Root metadata has been written but no publication journal names it yet.
    let metadata = report
        .objects
        .iter()
        .find(|o| {
            let physical = f
                .storage
                .read(&path(&o.path), &Default::default())
                .unwrap_or_default();
            let bytes = o
                .path
                .strip_prefix(".cell/publication/objects/")
                .and_then(|name| format!("blob:{name}").parse::<db::BlobId>().ok())
                .and_then(|hash| {
                    crate::object_codec::decode(
                        physical.clone(),
                        hash,
                        crate::object_codec::MAX_OBJECT_BYTES,
                    )
                    .ok()
                })
                .unwrap_or(physical);
            serde_json::from_slice::<serde_json::Value>(&bytes)
                .is_ok_and(|v| v.get("accepted_ids").is_some() && v.get("record").is_some())
        })
        .unwrap();
    assert!(metadata.reachable);
    reachable(&report, db::BlobId::for_bytes(b"20"));
    f.storage.release();
    let saved = f.session.complete_session_save(worker.join().unwrap());
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    body(&f.session, f.other, b"21", true);
    settings(&mut f, "Unknown rooted");
    let (request, plan) = prepare(&mut f);
    f.storage.0.fail_after_head.store(true, Ordering::SeqCst);
    let failed = pollster::block_on(f.session.apply_prepared_session_save(plan));
    assert_ne!(failed.command.status, ProjectCommandStatus::Applied);
    let canary = orphan(&f.storage);
    collect(&f.storage, Some(&f.session), canary);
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
    body(&f.session, f.other, b"21", true);
}
#[test]
fn true_gc_binary_recovery_log_roots_pending_import_then_real_restore() {
    let mut f = fixture();
    let project = f.session.state.catalog.project_id;
    f.accept(ProjectCommand::ImportFiles {
        destination: crate::ProjectEntryRef::Project { id: project },
        files: vec![crate::ProjectImportFile {
            name: "recovery-only.bin".into(),
            bytes: b"29".to_vec(),
        }],
    });
    pollster::block_on(f.session.flush_recovery()).unwrap();
    let paths = pollster::block_on(f.session.recovery_candidates())
        .unwrap()
        .into_iter()
        .find(|c| c.base_matches_current_head)
        .unwrap()
        .paths;
    let state = f.session.state.clone();
    let history = history_records(&f.session);
    let canary = orphan(&f.storage);
    let report = collect(&f.storage, None, canary);
    reachable(&report, db::BlobId::for_bytes(b"29"));
    let mut reopened = f.reopen(ProjectAccessMode::Writable);
    pollster::block_on(reopened.restore_recovery_segments(&f.principal, &paths)).unwrap();
    assert_eq!(reopened.state, state);
    assert_eq!(history_records(&reopened), history);
}
